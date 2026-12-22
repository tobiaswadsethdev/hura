//! The sandbox image.
//!
//! Every file the image needs is embedded in the binary, so `hura` can build it
//! from anywhere once installed rather than only from a checkout.
//!
//! They are written to a temporary directory and handed to `docker build` as a
//! context, rather than being piped in on stdin. A context is needed because
//! `COPY` has nothing to copy from without one, and the alternative -- heredocs
//! in the Dockerfile -- silently requires BuildKit: the legacy builder ignores
//! the `# syntax=` directive and fails with "no source files were specified".
//!
//! **Two kinds of image.** The base, `hura-sandbox:latest`, is what a session
//! with no toolchain runs. A *variant* is the base plus the toolchains a
//! session asked for, built here from their definitions (see
//! [`crate::toolchain`]) and tagged with their names and a digest of what it
//! was built from: the base, the definitions and the checkout's pin files.
//! `hura-sandbox:dotnet-rust-3f2a9c1e04b7` is exactly one thing, so a tag that
//! exists is what a session wants, and a new base simply means new tags. The
//! base is a prerequisite of every variant, which is why making one ready
//! makes the base ready first.
//!
//! **Two stores.** Docker builds the images and keeps them, because the sandbox
//! runtime cannot build. A session's sandbox is made from the runtime's own
//! store, so every image is loaded into it after it is built, and an image
//! counts as ready only when the runtime holds the same one Docker does. A
//! rebuild that was never loaded would otherwise leave every new session on
//! the previous build, with nothing to say so.
//!
//! **Two sources, for the base.** It is published, built nightly from `main`
//! by `.github/workflows/image.yml` and pushed to [`REGISTRY`], so the first
//! session pulls it instead of building it, which takes as long as the
//! download rather than as long as every install in it. A pull that fails
//! falls back to building here, and `image_registry = ""` in the config file
//! builds it here and pulls nothing. `hurad image build` always builds, which
//! is what to run after changing the Dockerfile in a checkout. Variants are
//! not published: there would be one per set of toolchains, and a definition
//! of your own is only on your machine. Docker's layer cache keeps a rebuild
//! to the layers that changed.
//!
//! **Kept current while `hurad serve` runs.** With `auto_update` on, the base
//! is pulled again every few hours and replaced when the published build is
//! newer, the variants built on the one it replaced are built again on the new
//! one, and the old ones are removed. See [`refresh`].

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use sbx_client::Sbx as _;

use crate::session::{IMAGE, IMAGE_REPO};
use crate::toolchain::{self, PinFile, Toolchain, Variant};

const DOCKERFILE: &str = include_str!("../../../hurad/images/hura-base/Dockerfile");
/// Writes `/sandbox/.hura/status.json` from Claude Code's hooks.
const HURA_STATUS: &str = include_str!("../../../hurad/images/hura-base/hura-status");
/// Writes `/sandbox/.hura/usage.json` from Claude Code's status line, which is
/// the only place it hands out what it knows about cost and rate limits.
const HURA_USAGE: &str = include_str!("../../../hurad/images/hura-base/hura-usage");
/// Hook wiring, baked in so a session needs no per-session setup.
const CLAUDE_SETTINGS: &str = include_str!("../../../hurad/images/hura-base/claude-settings.json");
/// The chat agent's host: the Agent SDK, run from inside the sandbox. See
/// [`crate::chat`].
const HURA_AGENT: &str = include_str!("../../../hurad/images/hura-base/hura-agent.mjs");
/// The Codex chat host, which `hura-agent.mjs` runs a Codex chat through.
const HURA_CODEX: &str = include_str!("../../../hurad/images/hura-base/hura-codex.mjs");
/// Codex's configuration and hooks, as `claude-settings.json` is Claude Code's.
const CODEX_CONFIG: &str = include_str!("../../../hurad/images/hura-base/codex-config.toml");
const CODEX_HOOKS: &str = include_str!("../../../hurad/images/hura-base/codex-hooks.json");
/// Records those hooks as trusted while the image is built.
const CODEX_TRUST: &str = include_str!("../../../hurad/images/hura-base/codex-trust.mjs");
/// The stand-in Azure CLI, which answers token requests with a session's
/// placeholders. See [`crate::credentials`].
const AZ: &str = include_str!("../../../hurad/images/hura-base/az");

/// Files making up the build context, as (name in the context, content).
const CONTEXT: [(&str, &str); 10] = [
    ("Dockerfile", DOCKERFILE),
    ("hura-status", HURA_STATUS),
    ("hura-usage", HURA_USAGE),
    ("claude-settings.json", CLAUDE_SETTINGS),
    ("hura-agent.mjs", HURA_AGENT),
    ("hura-codex.mjs", HURA_CODEX),
    ("codex-config.toml", CODEX_CONFIG),
    ("codex-hooks.json", CODEX_HOOKS),
    ("codex-trust.mjs", CODEX_TRUST),
    ("az", AZ),
];

/// Where the images are published: `hura-sandbox:dotnet-node` is
/// `REGISTRY:dotnet-node`. Built nightly from `main`, for amd64 and arm64.
pub const REGISTRY: &str = "ghcr.io/tobiaswadsethdev/hura-sandbox";

/// The label an image able to run a chat session carries.
const CHAT_LABEL: &str = "hura.chat";
/// The label saying which revision of `hura-agent` an image carries, as a
/// number, and the revision a chat session needs.
///
/// `hura.chat` says only that the image has a host at all, and the host has
/// gained things since that the windows draw only when it says it has them:
/// an image from before files in chats starts, chats, and never offers to
/// attach anything, with nothing to say why. So the revision goes up, in the
/// Dockerfile's label and here, and every image below it is replaced the way
/// one without a host is.
///
/// A chat session runs the host `hurad` places in its sandbox rather than the
/// image's (see `chat::place_host`), so a change to the host reaches every new
/// session without this. What raises it now is the host needing something new
/// of the image: a newer Agent SDK, or a tool it runs. The image's own copy is
/// what an older `hurad`, and a sandbox made before hosts were placed, runs.
/// A label of its own rather than a new value for `hura.chat`, which an older
/// `hurad` compares with `1` and would take a `2` as no host at all.
const CHAT_HOST_LABEL: &str = "hura.chat-host";
const CHAT_HOST: u32 = 1;
/// What revision [`CHAT_HOST`] brought, in words that finish "predates ...".
pub const CHAT_HOST_BROUGHT: &str = "files, read receipts and subagents in chats";
/// The label an image carrying the stand-in `az` carries, which a session
/// with an `azure-cli` credential needs; see `hurad/images/hura-base/az`.
const AZURE_LABEL: &str = "hura.azure";
/// The label an image carrying Codex carries, which a session running Codex
/// needs.
const CODEX_LABEL: &str = "hura.codex";

pub fn exists() -> bool {
    exists_tag(IMAGE)
}

/// Whether a particular tag is built. The base image or one of the toolchain
/// variants; see [`crate::toolchain::variant`].
pub fn exists_tag(tag: &str) -> bool {
    docker_id(tag).is_some()
}

/// The id Docker gives a built image, as `sha256:` and the hex.
fn docker_id(tag: &str) -> Option<String> {
    let out = crate::host::command("docker")
        .args(["image", "inspect", tag, "--format", "{{.Id}}"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!id.is_empty()).then_some(id)
}

/// Whether the sandbox runtime holds this tag as the image Docker built.
///
/// By id, not by tag: a tag the runtime has from an earlier build is exactly
/// the stale image this exists to catch.
pub fn loaded(tag: &str) -> bool {
    let Some(id) = docker_id(tag) else {
        return false;
    };
    let Ok(templates) = sbx_client::CliClient::new().templates() else {
        return false;
    };
    templates.iter().any(|t| same_image(t, tag, &id))
}

/// Whether a runtime template is this tag at this Docker id.
///
/// The runtime names a local image `docker.io/library/NAME`. Up to v0.50 it
/// shortened the id to twelve characters, the start of Docker's hex; v0.54
/// prints it whole, `sha256:` and all.
fn same_image(t: &sbx_client::Template, tag: &str, docker_id: &str) -> bool {
    let (repo, label) = tag.split_once(':').unwrap_or((tag, "latest"));
    let hex = docker_id.strip_prefix("sha256:").unwrap_or(docker_id);
    let theirs = t.id.strip_prefix("sha256:").unwrap_or(&t.id);
    let named = t.repository == repo || t.repository.ends_with(&format!("/{repo}"));
    named && t.tag == label && !theirs.is_empty() && hex.starts_with(theirs)
}

/// Copy a built image into the sandbox runtime's store.
///
/// Through a file because that is the only way in: `docker save` writes an
/// archive and `sbx template load` reads one. About half a minute for the base
/// image, most of it the save.
pub fn load(tag: &str) -> Result<(), String> {
    let archive = std::env::temp_dir().join(format!(
        "hura-image-{}-{}.tar",
        std::process::id(),
        tag.replace([':', '/'], "-")
    ));
    println!("loading {tag} into the sandbox runtime ...");
    let saved = crate::host::command("docker")
        .args(["save", "-o"])
        .arg(&archive)
        .arg(tag)
        .status()
        .map_err(|e| crate::plain::spawn("docker", &e));
    let result = match saved {
        Ok(status) if status.success() => sbx_client::CliClient::new()
            .load_template(&archive)
            .map_err(|e| format!("could not load {tag} into the sandbox runtime: {e}")),
        Ok(status) => Err(format!("docker save exited with {status}")),
        Err(e) => Err(e),
    };
    let _ = fs::remove_file(&archive);
    result
}

/// Load the tag when the runtime does not hold this build of it. Returns
/// whether it had to.
pub fn ensure_loaded(tag: &str) -> Result<bool, String> {
    if loaded(tag) {
        return Ok(false);
    }
    load(tag)?;
    Ok(true)
}

/// The base image's build context, as (name in the context, content).
fn base_context() -> Vec<(String, Vec<u8>)> {
    CONTEXT
        .iter()
        .map(|(name, content)| (name.to_string(), content.as_bytes().to_vec()))
        .collect()
}

/// Write the context an image is built from into `dir`, for building it
/// somewhere else: `hurad image context`, which is how the nightly workflow
/// gets the same Dockerfile this binary would build, and how a toolchain
/// definition can be looked at before a session builds it. A variant's is
/// written as a checkout pinning nothing would have it, on the base here.
pub fn write_build_context(chains: &[Toolchain], dir: &Path) -> Result<(), String> {
    if chains.is_empty() {
        return write_files(dir, &base_context(), &[]);
    }
    let v = toolchain::variant(chains, &[], &docker_id(IMAGE).unwrap_or_default());
    write_files(dir, &v.files, &v.dirs)
}

fn write_files(dir: &Path, files: &[(String, Vec<u8>)], dirs: &[String]) -> Result<(), String> {
    let create = |dir: &Path| {
        fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))
    };
    create(dir)?;
    for sub in dirs {
        create(&dir.join(sub))?;
    }
    for (name, content) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            create(parent)?;
        }
        fs::write(&path, content)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        // `COPY` keeps a file's mode, and a script copied in is one an install
        // may run directly.
        #[cfg(unix)]
        if content.starts_with(b"#!") {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
        }
    }
    Ok(())
}

/// A fresh temporary directory holding `files`, for one build.
fn temp_context(
    kind: &str,
    files: &[(String, Vec<u8>)],
    dirs: &[String],
) -> Result<PathBuf, String> {
    // The pid and a count keep concurrent builds, in this process or another,
    // from sharing a directory: a refresh builds while a session's create may.
    static BUILDS: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "hura-{kind}-{}-{}",
        std::process::id(),
        BUILDS.fetch_add(1, Ordering::Relaxed)
    ));
    // Remove any leftovers from a previous run that died before cleaning up, so
    // a stale file can never end up in the image.
    let _ = fs::remove_dir_all(&dir);
    write_files(&dir, files, dirs)?;
    Ok(dir)
}

/// Write the embedded context to a fresh directory and return its path.
fn write_context() -> Result<PathBuf, String> {
    temp_context("image", &base_context(), &[])
}

/// Build the image and load it, streaming docker's output so a slow first
/// build shows progress instead of looking hung. The variants built on the
/// base it replaces are removed, since no session asks for them again.
pub fn build() -> Result<(), String> {
    build_base()?;
    load(IMAGE)?;
    let _held = hold();
    for tag in remove_obsolete() {
        println!("removed {tag}, built on the previous {IMAGE}");
    }
    Ok(())
}

fn build_base() -> Result<(), String> {
    let dir = write_context()?;
    // The agent's version is resolved here rather than left to the Dockerfile's
    // own `latest` branch, because docker would answer a rebuild from the cached
    // layer: `latest` inside the build means "whatever was newest the first time
    // this layer was built", which is the staleness the step exists to fix.
    // Passing the concrete version changes the ARG, which invalidates that layer
    // and everything after it exactly when there is something new to install.
    let claude = latest_claude_version();
    match &claude {
        Some(v) => println!("claude {v} (latest release)"),
        // Not fatal: a cached layer can still satisfy the build, and the
        // Dockerfile resolves `latest` itself when nothing was passed in. What
        // must not happen is silently building an old agent while claiming to
        // have fetched the newest.
        None => eprintln!(
            "hura: could not ask {CLAUDE_RELEASES} what the newest claude is; \
             building with whatever docker has cached"
        ),
    }
    let result = run_build(&dir, claude.as_deref());
    // Clean up whether or not the build worked; a failed build's context is not
    // worth keeping, since it is regenerated from constants every time.
    let _ = fs::remove_dir_all(&dir);
    result
}

/// The `docker build` argv. Split out so the build-arg wiring is testable
/// without running docker.
///
/// `--pull`, because Docker rebuilds the base, `sbx/shell-docker-image`, as
/// its contents need fixing, and without it a build keeps whichever one this
/// machine pulled first. A variant's base is this image, which is only here,
/// so only this build asks.
fn build_argv(dir: &Path, claude: Option<&str>) -> Vec<String> {
    build_argv_with(dir, claude, latest_codex_version().as_deref())
}

fn build_argv_with(dir: &Path, claude: Option<&str>, codex: Option<&str>) -> Vec<String> {
    let mut argv = ["build", "--pull", "-t", IMAGE].map(String::from).to_vec();
    if let Some(version) = claude {
        argv.push("--build-arg".to_string());
        argv.push(format!("CLAUDE_VERSION={version}"));
    }
    if let Some(version) = codex {
        argv.push("--build-arg".to_string());
        argv.push(format!("CODEX_VERSION={version}"));
    }
    argv.push(dir.display().to_string());
    argv
}

fn run_build(dir: &Path, claude: Option<&str>) -> Result<(), String> {
    let status = crate::host::command("docker")
        .args(build_argv(dir, claude))
        .status()
        .map_err(|e| crate::plain::spawn("docker", &e))?;
    if !status.success() {
        return Err(format!("docker build exited with {status}"));
    }
    Ok(())
}

/// Build the variant carrying `chains`, and the base image under it if it is
/// not there yet, and load it: `hurad image build --toolchain`.
///
/// As a checkout pinning nothing would have it, which is also what a session
/// with pins builds on: one asking for the same toolchains shares every layer
/// before its pins. Built whether or not its tag exists, since that is what
/// the command is for, and docker answers an unchanged build from its cache.
///
/// Streams docker's output like [`build`], and for the same reason: a
/// toolchain install is a several-hundred-megabyte download, and a build that
/// says nothing for two minutes looks hung.
pub fn build_variant(chains: &[Toolchain]) -> Result<(), String> {
    if chains.is_empty() {
        return build();
    }
    if !exists() {
        build_base()?;
    }
    let base =
        docker_id(IMAGE).ok_or_else(|| format!("{IMAGE} was built, and then was not there"))?;
    let v = toolchain::variant(chains, &[], &base);
    build_variant_image(&v, false)?;
    load(&v.tag)?;
    println!("built {}", v.tag);
    Ok(())
}

fn build_variant_image(v: &Variant, quiet: bool) -> Result<(), String> {
    let dir = temp_context("variant", &v.files, &v.dirs)?;
    if !quiet {
        println!("building {} ({})", v.tag, v.names.join(", "));
    }
    let result = run_variant_build(&dir, v, quiet);
    let _ = fs::remove_dir_all(&dir);
    result
}

/// The variant `docker build` argv. Split out for the same reason as
/// [`build_argv`]: the wiring is worth a test that does not need docker.
///
/// The labels are what [`refresh`] and `hurad doctor` read the variant by: its
/// toolchains, which a tag shortened to fit would not say whole, and the base
/// it was built on, which a digest cannot be read back from.
fn variant_build_argv(dir: &Path, v: &Variant, quiet: bool) -> Vec<String> {
    let mut argv = vec!["build".to_string()];
    if quiet {
        argv.push("--quiet".to_string());
    }
    argv.extend([
        "--label".to_string(),
        format!("{}={}", toolchain::TOOLCHAINS_LABEL, v.names.join(",")),
        "--label".to_string(),
        format!("{}={}", toolchain::BASE_LABEL, v.base),
        "-t".to_string(),
        v.tag.clone(),
        dir.display().to_string(),
    ]);
    argv
}

/// Run the build, streaming its output, or keeping it for the error when it
/// is a [`refresh`] nobody is watching.
fn run_variant_build(dir: &Path, v: &Variant, quiet: bool) -> Result<(), String> {
    let mut docker = crate::host::command("docker");
    docker.args(variant_build_argv(dir, v, quiet));
    if !quiet {
        let status = docker
            .status()
            .map_err(|e| crate::plain::spawn("docker", &e))?;
        return if status.success() {
            Ok(())
        } else {
            Err(format!("docker build exited with {status}"))
        };
    }
    let out = docker
        .output()
        .map_err(|e| crate::plain::spawn("docker", &e))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let tail: Vec<&str> = said.lines().rev().take(12).collect();
    Err(format!(
        "docker build exited with {}: {}",
        out.status,
        tail.into_iter().rev().collect::<Vec<_>>().join("\n")
    ))
}

/// The toolchains a built image records carrying, as `(name, version)`.
///
/// Read from the image rather than inferred from its tag, because a tag is a
/// claim and the manifest is what the layers actually installed. A container
/// start, so it belongs where the answer is the point -- `hura doctor` -- and
/// never on a path a session waits on.
///
/// An empty vector for the base image, which carries no manifest: that is the
/// honest answer, not a failure.
pub fn toolchains_in(tag: &str) -> Vec<(String, String)> {
    let out = crate::host::command("docker")
        .args([
            "run",
            "--rm",
            "--entrypoint",
            "cat",
            tag,
            toolchain::MANIFEST_PATH,
        ])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, version)| (name.to_string(), version.trim().to_string()))
        .collect()
}

/// Variant tags that exist, newest first, as docker reports them.
pub fn variants() -> Vec<String> {
    let out = crate::host::command("docker")
        .args([
            "image",
            "ls",
            "--filter",
            &format!("reference={IMAGE_REPO}"),
            "--format",
            "{{.Repository}}:{{.Tag}}",
        ])
        .output();
    let Ok(out) = out else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|tag| !tag.is_empty() && *tag != IMAGE && !tag.ends_with(":<none>"))
        .map(str::to_string)
        .collect()
}

/// Variants built on a base image other than the one here now.
///
/// A variant's tag digests the base it was built on, so no session asks for
/// one of these again: they are what pulling or rebuilding the base leaves
/// behind, with any from before tags were digests, which say no base at all.
/// [`refresh`] builds their toolchains again on the new base and removes them,
/// and `hurad doctor` says they are here until something does.
pub fn obsolete_variants() -> Vec<String> {
    let Some(base) = docker_id(IMAGE) else {
        return Vec::new();
    };
    variants()
        .into_iter()
        .filter(|tag| label(tag, toolchain::BASE_LABEL).as_deref() != Some(base.as_str()))
        .collect()
}

/// The toolchains a variant carries, by name: its label, or for one built
/// before there was a label, its tag, which was then only the names.
pub fn carried(tag: &str) -> Vec<String> {
    let listed =
        label(tag, toolchain::TOOLCHAINS_LABEL).filter(|l| !l.is_empty() && l != "<no value>");
    match listed {
        Some(names) => names.split(',').map(str::to_string).collect(),
        None => tag
            .split_once(':')
            .map(|(_, names)| names.split('-').map(str::to_string).collect())
            .unwrap_or_default(),
    }
}

/// When an image was built, as docker reports it.
fn created(tag: &str) -> Option<String> {
    let out = crate::host::command("docker")
        .args(["image", "inspect", tag, "--format", "{{.Created}}"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let created = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!created.is_empty()).then_some(created)
}

/// Whether the built image carries the status reporter.
///
/// An image built by an older `hura` is perfectly usable, and nothing about it
/// looks wrong -- sessions start and the diff pane works -- but the state column
/// silently never leaves `ready`. Checking for the script turns that into
/// something `hura doctor` can say out loud.
pub fn reports_status() -> bool {
    crate::host::command("docker")
        .args([
            "run",
            "--rm",
            "--entrypoint",
            "test",
            IMAGE,
            "-x",
            STATUS_SCRIPT_PATH,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Where the Dockerfile installs the reporter.
const STATUS_SCRIPT_PATH: &str = "/usr/local/bin/hura-status";

/// Where Claude Code releases are published. The Dockerfile downloads from the
/// same service; a test keeps the two in step.
const CLAUDE_RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";

/// The newest Claude Code release, as the download service reports it.
///
/// Through `curl` rather than an HTTP client: the whole project is built on
/// subprocesses, and a TLS stack for one line of text would outweigh everything
/// it is used for. Short timeouts, because every caller has something better to
/// do than wait -- `None` means "could not ask", and no caller may read that as
/// "up to date".
pub fn latest_claude_version() -> Option<String> {
    let out = crate::host::command(crate::host::system_tool("curl"))
        .args(["-fsSL", "--connect-timeout", "3", "--max-time", "10"])
        .arg(format!("{CLAUDE_RELEASES}/latest"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    // The service answers an unavailable region with an HTML page rather than an
    // error status, so the shape is checked before the string is believed.
    let looks_like_a_version = version
        .split('.')
        .take(2)
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    (version.contains('.') && looks_like_a_version).then_some(version)
}

/// The newest Codex release, from npm's registry, which the Dockerfile
/// installs it from. `None` when it could not be asked, which leaves the
/// Dockerfile to ask for itself.
pub fn latest_codex_version() -> Option<String> {
    let out = crate::host::command(crate::host::system_tool("curl"))
        .args(["-fsSL", "--connect-timeout", "3", "--max-time", "10"])
        .arg("https://registry.npmjs.org/@openai/codex/latest")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let version = json["version"].as_str()?.to_string();
    let plain = version.split('.').count() == 3
        && version
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    plain.then_some(version)
}

/// The Claude Code version inside the built image.
///
/// A container start, so it is only worth doing where the answer is the point --
/// `hura doctor` -- and never on a path a session waits on.
pub fn claude_version() -> Option<String> {
    let out = crate::host::command("docker")
        .args(["run", "--rm", "--entrypoint", "claude", IMAGE, "--version"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    // `2.1.246 (Claude Code)`
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .map(str::to_string)
}

/// Whether `built` is an older release than `available`.
///
/// Compared component-wise rather than as strings, because `2.1.9` sorts after
/// `2.1.246` lexically. Only *older* counts: an image built from a `--build-arg`
/// ahead of the published release is a deliberate act, and warning about it
/// would be telling the user off for being early. Anything unparseable is
/// treated as not-older, so a version scheme this does not understand stays
/// quiet rather than nagging on every `doctor` run.
pub fn is_older(built: &str, available: &str) -> bool {
    fn parts(v: &str) -> Option<Vec<u32>> {
        // Drop any pre-release suffix: `2.1.246-rc1` compares as `2.1.246`.
        let core = v.split(['-', '+']).next()?;
        core.split('.').map(|p| p.parse::<u32>().ok()).collect()
    }
    match (parts(built), parts(available)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

/// Whether an image can run a chat session: whether it carries `hura-agent`.
///
/// Read from a label rather than by starting a container, because this is on
/// the create path. An image built before chat sessions existed starts and
/// runs a terminal agent perfectly well, and a chat session on it would sit
/// waiting for a host that is not there.
pub fn supports_chat(tag: &str) -> bool {
    has_label(tag, CHAT_LABEL)
}

/// Whether an image's chat host is the revision this `hurad` needs; see
/// [`CHAT_HOST`].
pub fn chat_host_current(tag: &str) -> bool {
    revision(label(tag, CHAT_HOST_LABEL).as_deref()) >= CHAT_HOST
}

/// A revision label's number. An image without the label is from before it,
/// which is revision 0, and so is a value that is not a number.
fn revision(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

/// Whether a built image says `label="1"`. One label per thing a session can
/// need of an image that older images do not have.
fn has_label(tag: &str, label_name: &str) -> bool {
    label(tag, label_name).as_deref() == Some("1")
}

/// A label's value on a built image. Docker answers `<no value>` for a label
/// the image does not have, which no caller takes for anything it wants.
fn label(tag: &str, label: &str) -> Option<String> {
    let format = format!("{{{{index .Config.Labels \"{label}\"}}}}");
    let out = crate::host::command("docker")
        .args(["image", "inspect", "--format", &format, tag])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// What a session needs of its image.
pub struct Need<'a> {
    pub chains: &'a [Toolchain],
    /// Whether the session is a chat, whose host the image has to carry.
    pub chat: bool,
    /// Whether the session has an `azure-cli` credential, whose stand-in
    /// `az` the image has to carry.
    pub azure: bool,
    /// Whether the session runs Codex, which the image has to carry.
    pub codex: bool,
    /// The pin files its checkout has for those toolchains; see
    /// [`crate::pins`].
    pub pins: &'a [PinFile],
}

/// Make the image a session needs ready: the base there and able to run it,
/// the variant carrying its toolchains and pins built on that base, and
/// whichever it runs loaded into the sandbox runtime. Answers the tag to make
/// its sandbox from.
///
/// A command line or a server thread, never the TUI, because a pull or a build
/// streams docker's output. The first session wanting a set of toolchains with
/// a set of pins pays for its image once, and every one after it starts as
/// fast as any other.
pub fn ensure(need: &Need, registry: Option<&str>) -> Result<String, String> {
    let _held = hold();
    if !exists() {
        println!("{IMAGE} is not on this machine yet ...");
        fetch_base(need, registry)?;
    } else if let Some(older) = lacking(need, IMAGE) {
        println!("{IMAGE} predates {older}, replacing it ...");
        fetch_base(need, registry)?;
    }
    if need.chains.is_empty() {
        ensure_loaded(IMAGE)?;
        return Ok(IMAGE.to_string());
    }
    // A variant inherits the base's labels, and is built on the base as it is
    // now, so what the base carries is what the variant does.
    let base = docker_id(IMAGE)
        .ok_or_else(|| format!("{IMAGE} was made ready, and then was not there"))?;
    let v = toolchain::variant(need.chains, need.pins, &base);
    if !exists_tag(&v.tag) {
        build_variant_image(&v, false)?;
    }
    ensure_loaded(&v.tag)?;
    Ok(v.tag)
}

/// What `need` asks of an image that the built `tag` is too old to carry, in
/// words that finish "predates ...". `None` when it carries everything.
fn lacking(need: &Need, tag: &str) -> Option<&'static str> {
    if need.chat && !has_label(tag, CHAT_LABEL) {
        Some("chat sessions")
    } else if need.chat && !chat_host_current(tag) {
        Some(CHAT_HOST_BROUGHT)
    } else if need.azure && !has_label(tag, AZURE_LABEL) {
        Some("azure-cli credentials")
    } else if need.codex && !has_label(tag, CODEX_LABEL) {
        Some("Codex")
    } else {
        None
    }
}

/// [`ensure`] for a session about to be created, which is how both front ends
/// call it, answering the tag its sandbox is made from. A worktree needs no
/// image at all. The pins are read only when a toolchain asked for reads any,
/// from the branch the clone will be on: a pull request's own, or the base it
/// starts from, as the seeder's clone and switch do.
pub fn ensure_session(
    draft: &crate::ops::Draft,
    cfg: &crate::config::Config,
) -> Result<String, String> {
    if draft.worktree {
        return Ok(IMAGE.to_string());
    }
    let patterns = toolchain::pin_patterns(&draft.toolchains);
    let pins = if patterns.is_empty() {
        Vec::new()
    } else {
        let roots = crate::repos::roots(cfg.repo_roots.as_deref());
        let branch = if draft.pull.is_some() {
            draft.branch.as_deref()
        } else {
            draft.base.as_deref()
        };
        crate::pins::read(&draft.repo, branch, &roots, &patterns)
    };
    let azure = draft.providers.iter().any(|name| {
        cfg.credential(name)
            .is_some_and(|c| c.kind == crate::credentials::Kind::AzureCli)
    });
    let need = Need {
        chains: &draft.toolchains,
        chat: matches!(draft.interface, crate::chat::Interface::Chat),
        azure,
        codex: crate::session::is_codex(&draft.agent),
        pins: &pins,
    };
    ensure(&need, cfg.image_registry())
}

/// Come by the base image: pulled when there is a registry, the pull works and
/// what it brings is new enough for `need`, built here otherwise.
fn fetch_base(need: &Need, registry: Option<&str>) -> Result<(), String> {
    if let Some(registry) = registry {
        match pull_image(IMAGE, registry) {
            Ok(()) => match lacking(need, IMAGE) {
                None => return Ok(()),
                Some(older) => {
                    eprintln!("hura: the published {IMAGE} predates {older}; building it here")
                }
            },
            Err(e) => eprintln!("hura: {e}; building {IMAGE} here instead"),
        }
    }
    build_base()
}

/// A tag's published name: the same label, under the registry.
fn published(tag: &str, registry: &str) -> String {
    let label = tag.split_once(':').map_or("latest", |(_, label)| label);
    format!("{registry}:{label}")
}

/// Pull a tag's published build and give it the local name.
///
/// Docker picks the platform this machine runs. Only the local name is kept
/// afterwards: a second name for one image is a second line in `docker image
/// ls` with nothing to add. The layers stay either way, so the next pull
/// fetches only what changed.
fn pull_image(tag: &str, registry: &str) -> Result<(), String> {
    let remote = published(tag, registry);
    println!("pulling {remote} ...");
    let docker = |args: &[&str]| {
        crate::host::command("docker")
            .args(args)
            .status()
            .map_err(|e| crate::plain::spawn("docker", &e))
    };
    let pulled = docker(&["pull", &remote])?;
    if !pulled.success() {
        return Err(format!(
            "could not pull {remote}: docker pull exited with {pulled}"
        ));
    }
    let tagged = docker(&["tag", &remote, tag])?;
    if !tagged.success() {
        return Err(format!("docker tag {remote} {tag} exited with {tagged}"));
    }
    let _ = crate::host::command("docker")
        .args(["image", "rm", &remote])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

/// Pull the published base image and load it: `hurad image pull`. Only the
/// base is published; the variants on it are built here, by the first session
/// wanting each or by [`refresh`].
pub fn pull(registry: &str) -> Result<(), String> {
    pull_image(IMAGE, registry)?;
    load(IMAGE)
}

/// One image change at a time in this process: a session's image made ready
/// by [`ensure`], or one replaced or removed by [`refresh`]. Without it a
/// refresh could move a tag, and load it, while a session's create is loading
/// the same one into the sandbox runtime.
static WORK: Mutex<()> = Mutex::new(());

fn hold() -> MutexGuard<'static, ()> {
    // A panic while holding it left nothing half-done that the next holder
    // cannot redo, so the lock is taken back rather than poisoning every
    // create after it.
    WORK.lock().unwrap_or_else(|e| e.into_inner())
}

/// What one [`refresh`] did.
#[derive(Debug, Default)]
pub struct Refreshed {
    /// The tags replaced by a newer published build.
    pub replaced: Vec<String>,
    /// The variants built again on the new base, so the next session wanting
    /// the same toolchains does not wait for them.
    pub rebuilt: Vec<String>,
    /// The variants removed for being built on an earlier base.
    pub removed: Vec<String>,
    /// The tags that could not be looked at or built, and why.
    pub failed: Vec<(String, String)>,
    /// What removing the builds nothing uses any more freed, as docker says
    /// it, when it freed anything.
    pub freed: Option<String>,
}

/// Bring the base image up to its published build, build the variants on
/// this machine again on it, and remove what that leaves behind.
///
/// What `hurad serve` runs every few hours while `auto_update` is on: the base
/// is rebuilt every night, with the newest Claude Code and Agent SDK, and one
/// pulled once used to stay as it arrived for good. It is pulled only when it
/// is here already, so one never used is not fetched for nothing, and not at
/// all without a registry; the rest happens either way, since a base built
/// here by `hurad image build` leaves its variants behind just the same.
///
/// A variant is built again for its toolchains as a checkout pinning nothing
/// would have it, which is most of what a session wanting them needs: one with
/// pins of its own builds only the layers after them. The toolchains move
/// with it, since every install resolves its newest release afresh on a new
/// base. Quietly, and outside the lock [`ensure`] takes, since a build is
/// minutes and a session being created should not wait behind it; only
/// loading it and removing the old ones hold the lock.
pub fn refresh(registry: Option<&str>) -> Refreshed {
    let mut done = Refreshed::default();
    if let Some(registry) = registry
        && exists()
    {
        match refresh_tag(IMAGE, registry) {
            Ok(true) => done.replaced.push(IMAGE.to_string()),
            Ok(false) => {}
            Err(e) => done.failed.push((IMAGE.to_string(), e)),
        }
    }
    let mut sets: Vec<Vec<String>> = Vec::new();
    for tag in obsolete_variants() {
        let names = carried(&tag);
        if !names.is_empty() && !sets.contains(&names) {
            sets.push(names);
        }
    }
    if let Some(base) = docker_id(IMAGE) {
        for names in sets {
            // A toolchain since removed, renamed or broken has nothing to be
            // built from, and the next session asking for it says why.
            let Ok(chains) = toolchain::resolve(&names) else {
                continue;
            };
            let v = toolchain::variant(&chains, &[], &base);
            if exists_tag(&v.tag) {
                continue;
            }
            let built = build_variant_image(&v, true).and_then(|()| {
                let _held = hold();
                load(&v.tag)
            });
            match built {
                Ok(()) => done.rebuilt.push(v.tag),
                Err(e) => done.failed.push((v.tag, e)),
            }
        }
    }
    {
        let _held = hold();
        done.removed = remove_obsolete();
    }
    done.freed = remove_unused();
    done
}

/// Pull `tag`'s published build, and put it in place when it is newer.
/// Answers whether it did.
fn refresh_tag(tag: &str, registry: &str) -> Result<bool, String> {
    let remote = published(tag, registry);
    let pulled = crate::host::command("docker")
        .args(["pull", "--quiet", &remote])
        .output()
        .map_err(|e| crate::plain::spawn("docker", &e))?;
    if !pulled.status.success() {
        return Err(format!(
            "could not pull {remote}: {}",
            String::from_utf8_lossy(&pulled.stderr).trim()
        ));
    }
    let Some(fresh) = docker_id(&remote) else {
        return Err(format!("{remote} was pulled, and then was not there"));
    };
    let _held = hold();
    let result = replace(tag, &fresh);
    // Only the local name is kept, as [`pull_image`] keeps it. A build that
    // was not taken goes with its name, unless something else holds it.
    let _ = crate::host::command("docker")
        .args(["image", "rm", &remote])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    result
}

/// Put the pulled build `fresh` in `tag`'s place, when it is newer than the
/// one here and no step back from it. By its id rather than its published
/// name, which a session's [`ensure`] pulling the same tag takes away.
fn replace(tag: &str, fresh: &str) -> Result<bool, String> {
    // Gone since it was listed: nothing to bring up to date.
    let Some(old) = docker_id(tag) else {
        return Ok(false);
    };
    if old == fresh {
        // The same build, which the runtime may still have lost.
        return ensure_loaded(tag).map(|_| false);
    }
    // Built here since the published one was, by `hurad image build` from a
    // checkout being worked on. Left until a newer one is published.
    if !newer(created(fresh).as_deref(), created(tag).as_deref()) {
        return Ok(false);
    }
    if let Some(what) = step_back(fresh, tag) {
        return Err(format!(
            "the published build is older than this one about {what}; kept this one"
        ));
    }
    let tagged = crate::host::command("docker")
        .args(["tag", fresh, tag])
        .status()
        .map_err(|e| crate::plain::spawn("docker", &e))?;
    if !tagged.success() {
        return Err(format!("docker tag {fresh} {tag} exited with {tagged}"));
    }
    load(tag)?;
    Ok(true)
}

/// Whether a build made at `fresh` is newer than one made at `here`. Docker
/// says both in RFC 3339, in UTC, where the order of the strings is the order
/// of the times. One that cannot be read is not newer.
fn newer(fresh: Option<&str>, here: Option<&str>) -> bool {
    matches!((fresh, here), (Some(fresh), Some(here)) if fresh > here)
}

/// What the image here carries that the published `fresh` does not, in
/// words that finish "older than this one about ...". A published build from
/// before something this one has would be a step back however new it is.
fn step_back(fresh: &str, tag: &str) -> Option<&'static str> {
    if has_label(tag, CHAT_LABEL) && !has_label(fresh, CHAT_LABEL) {
        Some("chat sessions")
    } else if revision(label(fresh, CHAT_HOST_LABEL).as_deref())
        < revision(label(tag, CHAT_HOST_LABEL).as_deref())
    {
        Some(CHAT_HOST_BROUGHT)
    } else if has_label(tag, AZURE_LABEL) && !has_label(fresh, AZURE_LABEL) {
        Some("azure-cli credentials")
    } else if has_label(tag, CODEX_LABEL) && !has_label(fresh, CODEX_LABEL) {
        Some("Codex")
    } else {
        None
    }
}

/// Remove the variants built on an earlier base, from Docker and from the
/// sandbox runtime, with the lock held. Answers which went.
///
/// No session asks for one again (see [`obsolete_variants`]), and both stores
/// would otherwise keep every one: a digest tag is never loaded over. A
/// sandbox made from one keeps the runtime's own `sandbox-kit-assembled`
/// template of it, so removing the tag takes nothing from a session.
///
/// The runtime is asked what it holds rather than told what Docker lost: one
/// whose removal there failed has already gone from Docker, and would
/// otherwise never be tried again.
fn remove_obsolete() -> Vec<String> {
    let runtime = sbx_client::CliClient::new();
    let mut removed = Vec::new();
    let obsolete = obsolete_variants();
    let current: Vec<String> = variants()
        .into_iter()
        .filter(|tag| !obsolete.contains(tag))
        .collect();
    // Without the base there is no telling which variants are current.
    if exists() {
        for tag in left_in_runtime(&runtime.templates().unwrap_or_default(), &current) {
            if let Err(e) = runtime.remove_template(&tag) {
                eprintln!("hura: {tag} was not removed from the sandbox runtime: {e}");
            }
        }
    }
    for tag in obsolete {
        let gone = crate::host::command("docker")
            .args(["image", "rm", &tag])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if gone {
            removed.push(tag);
        }
    }
    removed
}

/// The variants the sandbox runtime holds that are not among `current`, the
/// ones Docker has on the base here now.
fn left_in_runtime(held: &[sbx_client::Template], current: &[String]) -> Vec<String> {
    let name = IMAGE.split(':').next().unwrap_or(IMAGE);
    held.iter()
        .filter(|t| t.repository == name || t.repository == format!("docker.io/library/{name}"))
        .map(|t| format!("{name}:{}", t.tag))
        .filter(|tag| tag != IMAGE && !tag.ends_with(":<none>") && !current.contains(tag))
        .collect()
}

/// Remove every build of a hura image that has lost its name and that no
/// container uses: each one [`refresh`] replaced, and each one replaced before
/// there was a refresh, by a pull or a build. They are what `hura.chat` labels
/// and nothing names. Answers what that freed, when it freed anything.
///
/// Docker's store alone. The sandbox runtime keeps its own: loading a tag
/// again moves the tag there, and the build it was stays only while a
/// sandbox's own `sandbox-kit-assembled` template, made when the sandbox was,
/// still names it. Those are the runtime's, and in use.
fn remove_unused() -> Option<String> {
    let _held = hold();
    let out = crate::host::command("docker")
        .args([
            "image",
            "prune",
            "--force",
            "--filter",
            &format!("label={CHAT_LABEL}=1"),
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        eprintln!(
            "hura: the images replaced were not removed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    freed(&String::from_utf8_lossy(&out.stdout))
}

/// What `docker image prune` says it freed, unless that was nothing.
fn freed(said: &str) -> Option<String> {
    said.lines()
        .find_map(|l| l.trim().strip_prefix("Total reclaimed space:"))
        .map(|size| size.trim().to_string())
        .filter(|size| !size.is_empty() && size != "0B")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The embedded copy must stay in step with what the image needs; a
    /// Dockerfile without tmux would silently produce sandboxes that cannot
    /// run an agent.
    #[test]
    fn embedded_dockerfile_installs_tmux() {
        assert!(DOCKERFILE.contains("tmux"));
        assert!(DOCKERFILE.contains("FROM sbx/shell-docker-image:latest"));
        assert!(
            DOCKERFILE.trim_end().ends_with("USER agent"),
            "must drop back to the agent user"
        );
    }

    /// Every file `COPY`d must actually be in the context. A missing one fails
    /// the build with "no such file or directory" only when someone next builds
    /// the image, which may be long after the Dockerfile was edited.
    #[test]
    fn every_copied_file_is_in_the_build_context() {
        let copied: Vec<&str> = DOCKERFILE
            .lines()
            .filter_map(|l| l.trim().strip_prefix("COPY "))
            .filter_map(|rest| rest.split_whitespace().next())
            .collect();
        assert!(!copied.is_empty(), "expected the Dockerfile to COPY files");

        for source in copied {
            assert!(
                CONTEXT.iter().any(|(name, _)| *name == source),
                "Dockerfile copies `{source}`, which the build context does not provide"
            );
        }
    }

    /// Only a build made after the one here replaces it, so one made here
    /// from a checkout stays until a newer one is published.
    #[test]
    fn only_a_newer_build_replaces_the_one_here() {
        let night = Some("2026-12-04T04:20:11.512Z");
        let before = Some("2026-12-03T02:21:40.002Z");
        assert!(newer(night, before));
        assert!(!newer(before, night));
        assert!(!newer(night, night));
        assert!(!newer(None, before));
        assert!(!newer(night, None));
    }

    /// Whatever Docker lost track of goes too; the base, the sandboxes' own
    /// templates and other people's images do not.
    #[test]
    fn the_runtime_loses_every_variant_docker_does_not_have() {
        let held: Vec<sbx_client::Template> = serde_json::from_value(serde_json::json!([
            {"id": "sha256:1", "repository": "docker.io/library/hura-sandbox", "tag": "latest"},
            {"id": "sha256:2", "repository": "docker.io/library/hura-sandbox", "tag": "node-new"},
            {"id": "sha256:3", "repository": "docker.io/library/hura-sandbox", "tag": "node-old"},
            {"id": "sha256:4", "repository": "hura-sandbox", "tag": "dotnet"},
            {"id": "sha256:5", "repository": "docker.io/library/sandbox-kit-assembled", "tag": "a1"},
            {"id": "sha256:6", "repository": "docker.io/somebody/hura-sandbox", "tag": "x"},
        ]))
        .unwrap();
        assert_eq!(
            left_in_runtime(&held, &["hura-sandbox:node-new".to_string()]),
            ["hura-sandbox:node-old", "hura-sandbox:dotnet"]
        );
    }

    #[test]
    fn what_a_prune_freed_is_read_from_its_last_line() {
        let said = "Deleted Images:\ndeleted: sha256:3ff0\n\nTotal reclaimed space: 12.35GB\n";
        assert_eq!(freed(said).as_deref(), Some("12.35GB"));
        assert_eq!(freed("Total reclaimed space: 0B\n"), None);
        assert_eq!(freed(""), None);
    }

    /// The heredoc form of `COPY` needs BuildKit, and the legacy builder fails
    /// on it with a message that does not mention the builder at all. Keeping
    /// the context explicit is what makes the build work on both.
    #[test]
    fn the_dockerfile_does_not_rely_on_heredocs() {
        assert!(
            !DOCKERFILE.contains("COPY <<"),
            "heredoc COPY silently requires BuildKit; use a context file"
        );
    }

    #[test]
    fn context_is_written_and_cleaned_up() {
        let dir = write_context().expect("write context");
        for (name, content) in CONTEXT {
            let written = fs::read_to_string(dir.join(name)).expect(name);
            assert_eq!(written, content, "{name} written verbatim");
        }
        fs::remove_dir_all(&dir).expect("cleanup");
        assert!(!dir.exists());
    }

    /// The status line is the only place Claude Code hands out cost and rate
    /// limits, so the wiring is three things that have to agree: a script in
    /// the context, a `COPY` that lands it on PATH, and a `statusLine` in the
    /// settings the agent reads. Any one of them missing is a usage pane that
    /// is empty for ever with nothing to say why.
    #[test]
    fn the_status_line_is_wired_from_the_context_to_the_settings() {
        assert!(
            CONTEXT.iter().any(|(name, _)| *name == "hura-usage"),
            "the script has to be in the build context"
        );
        assert!(
            DOCKERFILE.contains("COPY hura-usage /usr/local/bin/hura-usage"),
            "and land on PATH"
        );
        let settings: serde_json::Value =
            serde_json::from_str(CLAUDE_SETTINGS).expect("valid settings");
        assert_eq!(
            settings["statusLine"]["command"], "hura-usage",
            "and be what the agent's status line runs"
        );
        assert_eq!(settings["statusLine"]["type"], "command");
        // It writes where the poll reads. Both sides of that path are spelled
        // out in their own file, so the assertion is that they match.
        assert!(
            HURA_USAGE.contains("usage.json"),
            "the script must write the file `usage.json` names"
        );
        assert_eq!(
            crate::backend::Paths::in_sandbox().usage(),
            "/sandbox/.hura/usage.json"
        );
    }

    /// The image says which host it carries with the number this binary asks
    /// for. One raised without the other either replaces every image on every
    /// chat session or never replaces a stale one.
    #[test]
    fn the_dockerfile_labels_the_chat_host_revision_this_binary_needs() {
        let labels: Vec<&str> = DOCKERFILE
            .lines()
            .filter_map(|l| l.trim().strip_prefix("LABEL "))
            .flat_map(str::split_whitespace)
            .collect();
        for (name, want) in [
            (CHAT_LABEL, "1".to_string()),
            (CHAT_HOST_LABEL, CHAT_HOST.to_string()),
            (AZURE_LABEL, "1".to_string()),
            (CODEX_LABEL, "1".to_string()),
        ] {
            let pair = format!("{name}=\"{want}\"");
            assert!(
                labels.contains(&pair.as_str()),
                "the Dockerfile must say {pair}; its labels are {labels:?}"
            );
        }
    }

    /// The host's file support came after `hura.chat`, so an image with the
    /// one and not the other is the stale image the revision exists to catch.
    #[test]
    fn an_image_without_a_chat_host_revision_is_revision_zero() {
        assert_eq!(revision(None), 0);
        assert_eq!(revision(Some("<no value>")), 0);
        assert_eq!(revision(Some("")), 0);
        assert_eq!(revision(Some("1")), 1);
        assert_eq!(revision(Some("12\n")), 12);
        assert!(revision(None) < CHAT_HOST);
    }

    /// The host this revision is about says so to the windows, which draw
    /// the attach button only then: without it the label would be raised for
    /// a host that does not offer what it promises.
    #[test]
    fn the_chat_host_offers_what_its_revision_promises() {
        assert!(HURA_AGENT.contains("files: true"));
        assert!(HURA_AGENT.contains("receipts: true"));
    }

    /// `reports_status` probes for this path, so the Dockerfile has to keep
    /// installing it there.
    #[test]
    fn the_dockerfile_installs_the_reporter_where_doctor_looks_for_it() {
        assert!(
            DOCKERFILE.contains(STATUS_SCRIPT_PATH),
            "the reporter must land at {STATUS_SCRIPT_PATH}"
        );
    }

    /// The version story has three halves that have to agree: the Dockerfile
    /// takes a build arg, defaults it to `latest`, and verifies what it
    /// installed. Any one of them missing makes the image quietly ship an
    /// unexpected agent.
    /// A headless browser in a session renders no text without fonts and a
    /// fontconfig to find them, and an agent checking a web UI by screenshot
    /// cannot see what it built. Measured: every page came out blank.
    #[test]
    fn the_image_carries_fonts_for_a_headless_browser() {
        let apt = DOCKERFILE
            .split("RUN apt-get update")
            .nth(1)
            .and_then(|rest| rest.split("rm -rf /var/lib/apt/lists").next())
            .expect("the image's apt-get layer");
        for package in ["fontconfig", "fonts-dejavu-core", "fonts-liberation"] {
            assert!(apt.contains(package), "{package} is not installed: {apt}");
        }
    }

    #[test]
    fn the_dockerfile_installs_a_claude_version_it_was_given() {
        assert!(
            DOCKERFILE.contains("ARG CLAUDE_VERSION=latest"),
            "a plain `docker build` must default to the newest release"
        );
        assert!(
            DOCKERFILE.contains("$version/$platform/claude"),
            "the resolved version must be what is downloaded"
        );
        assert!(
            DOCKERFILE.contains("sha256sum -c -"),
            "the download must be checksummed"
        );
        assert!(
            DOCKERFILE.contains("test \"$installed\" = \"$version\""),
            "the build must verify the binary it ended up with"
        );
        // Both sides fetch from the same service; a change to one is a change to
        // the other.
        assert!(
            DOCKERFILE.contains(CLAUDE_RELEASES),
            "the Dockerfile must download from {CLAUDE_RELEASES}"
        );
    }

    /// Both of these exist to keep the agent's screen readable to `status`:
    /// the width the markers have to fit in, and the update attempt that
    /// otherwise writes a failure line over them. Neither is visible in any
    /// test that does not run a sandbox, so they are asserted here.
    #[test]
    fn the_image_keeps_the_agents_screen_scrapeable() {
        // Wide enough that Claude Code's footer -- where `status.rs` finds
        // `esc to interrupt` -- is not truncated away, and the same size an
        // attach puts the window back to when it detaches.
        let (cols, rows) = crate::session::SCRAPE_SIZE;
        assert!(
            DOCKERFILE.contains(&format!("default-size {cols}x{rows}")),
            "an unattached agent pane must be wide enough for its footer"
        );
        assert!(
            DOCKERFILE.contains("ENV DISABLE_AUTOUPDATER=1"),
            "the agent must not try to update itself inside the sandbox"
        );
        // The embedded terminal detaches by sending the tmux prefix plus `d`,
        // hard-coded as Ctrl-b. If the image ever set its own prefix, that would
        // become two characters typed at the agent instead.
        assert!(
            !DOCKERFILE.contains("set -g prefix"),
            "tui::term sends Ctrl-b to detach; the image must not rebind the prefix"
        );
        // The one the agent reads whatever its environment: the `ENV` above
        // reaches it only because the runtime passes the image's environment
        // through to an exec.
        let settings: serde_json::Value =
            serde_json::from_str(CLAUDE_SETTINGS).expect("valid settings");
        assert_eq!(
            settings["env"]["DISABLE_AUTOUPDATER"], "1",
            "settings.json is what the agent actually reads"
        );
    }

    /// A resolved version has to reach docker as a build arg. Without it the
    /// Dockerfile falls back to its own `latest`, which docker answers from the
    /// cached layer -- an upgrade that silently does nothing.
    #[test]
    fn a_resolved_claude_version_is_passed_to_docker_as_a_build_arg() {
        let dir = Path::new("/tmp/ctx");
        let argv = build_argv_with(dir, Some("2.1.246"), Some("0.179.0"));
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "--build-arg" && w[1] == "CLAUDE_VERSION=2.1.246"),
            "{argv:?}"
        );
        assert!(
            argv.windows(2)
                .any(|w| w[0] == "--build-arg" && w[1] == "CODEX_VERSION=0.179.0"),
            "Codex's version too: {argv:?}"
        );
        assert_eq!(argv.last().unwrap(), "/tmp/ctx", "the context comes last");
        assert!(argv.iter().any(|a| a == "--pull"), "a fresh base: {argv:?}");

        // And nothing invented when the release service could not be reached.
        let argv = build_argv_with(dir, None, None);
        assert!(!argv.iter().any(|a| a == "--build-arg"), "{argv:?}");
        assert_eq!(argv.last().unwrap(), "/tmp/ctx");
    }

    /// A variant is built from a generated Dockerfile and the files beside its
    /// definitions, and it must be tagged with its own digest rather than over
    /// the base image -- a variant built as `hura-sandbox:latest` would replace
    /// the thing it is layered on.
    #[test]
    fn a_variant_builds_from_its_own_context_under_its_own_tag() {
        let chains = toolchain::resolve(&["dotnet".to_string()]).expect("dotnet");
        let v = toolchain::variant(
            &chains,
            &[PinFile {
                path: "src/global.json".into(),
                content: b"{}".to_vec(),
            }],
            "sha256:base",
        );
        let dir = temp_context("variant", &v.files, &v.dirs).expect("write context");
        let written = fs::read_to_string(dir.join("Dockerfile")).expect("Dockerfile");
        assert_eq!(written, toolchain::dockerfile(&chains));
        assert!(dir.join("dotnet/dotnet-sdk").is_file(), "its installer");
        assert!(
            dir.join("dotnet/pins/src/global.json").is_file(),
            "its pins"
        );
        fs::remove_dir_all(&dir).expect("cleanup");

        // A toolchain whose checkout pins nothing still has the directory its
        // install copies.
        let rust = toolchain::resolve(&["rust".to_string()]).expect("rust");
        let v = toolchain::variant(&rust, &[], "sha256:base");
        let dir = temp_context("variant", &v.files, &v.dirs).expect("write context");
        assert!(dir.join("rust/pins").is_dir());
        fs::remove_dir_all(&dir).expect("cleanup");

        let argv = variant_build_argv(Path::new("/tmp/ctx"), &v, false);
        assert_eq!(argv.last().unwrap(), "/tmp/ctx");
        assert!(
            argv.windows(2).any(|w| w[0] == "-t" && w[1] == v.tag),
            "{argv:?}"
        );
        assert!(
            argv.contains(&"hura.toolchains=rust".to_string()),
            "{argv:?}"
        );
        assert!(
            argv.contains(&"hura.base=sha256:base".to_string()),
            "{argv:?}"
        );
        assert_ne!(v.tag, IMAGE, "a variant must not overwrite the base image");
        assert!(variant_build_argv(Path::new("/x"), &v, true).contains(&"--quiet".to_string()));
    }

    /// `variants` lists the toolchain images and not the base, since the base is
    /// reported by its own check and would otherwise be named twice.
    #[test]
    fn the_variant_filter_is_the_image_repository() {
        // The filter docker is given, spelled out here so a rename of either
        // constant is caught by a test rather than by an empty list.
        assert_eq!(IMAGE_REPO, "hura-sandbox");
        assert!(IMAGE.starts_with(IMAGE_REPO));
    }

    /// Reaches the network, so it is not part of the default run. Kept because
    /// the shape of what the service answers is a contract this relies on.
    #[test]
    #[ignore = "requires network"]
    fn the_latest_release_can_be_resolved() {
        let v = latest_claude_version().expect("a version");
        assert!(v.split('.').count() >= 2, "`{v}` does not look like one");
    }

    #[test]
    fn versions_compare_by_component_not_as_strings() {
        assert!(is_older("2.1.143", "2.1.246"));
        // The case string comparison gets wrong.
        assert!(is_older("2.1.9", "2.1.246"));
        assert!(is_older("1.9.0", "2.0.0"));
        assert!(!is_older("2.1.246", "2.1.246"));
        // Ahead of the pin is deliberate, not a problem to report.
        assert!(!is_older("2.2.0", "2.1.246"));
        assert!(!is_older("2.1.246-rc1", "2.1.246"));
        // Nothing understandable to compare: stay quiet rather than nag.
        assert!(!is_older("nightly", "2.1.246"));
        assert!(!is_older("2.1.246", ""));
    }

    /// The script and the Rust parser have to agree on the field names, or
    /// status silently never resolves.
    #[test]
    fn the_reporter_writes_the_fields_the_parser_reads() {
        for field in ["state", "at", "detail"] {
            assert!(
                HURA_STATUS.contains(&format!("\"{field}\"")),
                "hura-status must write a `{field}` field"
            );
        }
        // Every path has to exit 0: a hook that fails is fed back to the model.
        assert!(
            HURA_STATUS.contains("exit 0"),
            "a failing hook must never break the agent"
        );
        assert!(
            HURA_STATUS.contains("mv \"$tmp\""),
            "the file must be renamed into place, not written in place"
        );
    }

    /// The defaults a session starts with, which are the whole point of baking a
    /// Copy-on-select is on unless something says otherwise, and the thing that
    /// says otherwise is the global config file, not `settings.json`.
    #[test]
    fn the_image_turns_copy_on_select_off() {
        assert!(
            DOCKERFILE.contains("copyOnSelect: false"),
            "the generated /home/agent/.claude.json must turn it off"
        );
        assert!(
            !CLAUDE_SETTINGS.contains("copyOnSelect"),
            "settings.json does not carry it; putting it there does nothing"
        );
    }

    /// settings file rather than leaving the agent on its own.
    #[test]
    fn the_baked_settings_choose_a_model_and_a_permission_mode() {
        let v: serde_json::Value =
            serde_json::from_str(CLAUDE_SETTINGS).expect("settings.json must be valid JSON");

        // An alias, not a pinned id: `opus[1m]` follows the newest Opus and keeps
        // the million-token context, where `claude-opus-5[1m]` would go stale the
        // way the image's own Claude Code version did before increment 10.
        assert_eq!(v["model"], "opus[1m]");

        // `auto`, which is its own mode -- not `acceptEdits`, which still stops
        // for anything that is not an edit, and not `bypassPermissions`, which
        // stops asking altogether. Claude Code's own words for auto mode are
        // that it is "only for use in isolated environments", which is the one
        // thing hura can actually promise.
        assert_eq!(v["permissions"]["defaultMode"], "auto");

        // Every one of these exists because the sandbox denies the traffic behind
        // it, and a denial with nothing worth investigating behind it is noise in
        // the events pane.
        for quiet in [
            "DISABLE_AUTOUPDATER",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
            "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL",
        ] {
            assert_eq!(v["env"][quiet], "1", "{quiet}");
        }

        // Empty strings, which is how Claude Code is told to write no
        // attribution at all -- the key being absent means the default trailer,
        // not silence. A sandboxed agent's commits already carry the host's git
        // identity (see `seed::host_git_identity`), so a co-author trailer would
        // credit the tool for work attributed to the person running it, and a
        // branch full of them is a branch that reads as machine-written.
        assert_eq!(v["attribution"]["commit"], "");
        assert_eq!(v["attribution"]["pr"], "");
    }

    #[test]
    fn hook_settings_are_valid_json_covering_the_events_that_matter() {
        let v: serde_json::Value =
            serde_json::from_str(CLAUDE_SETTINGS).expect("settings.json must be valid JSON");
        let hooks = v
            .get("hooks")
            .and_then(|h| h.as_object())
            .expect("a hooks object");

        // Notification is the one that makes a session loud; without Stop a
        // finished turn would stay `running` until the file went stale.
        for event in ["Notification", "Stop", "UserPromptSubmit", "PreToolUse"] {
            assert!(hooks.contains_key(event), "missing the {event} hook");
        }

        // Every hook has to invoke the reporter, or it reports nothing.
        let text = CLAUDE_SETTINGS;
        for state in [
            "hura-status idle",
            "hura-status running",
            "hura-status waiting",
        ] {
            assert!(text.contains(state), "no hook writes `{state}`");
        }
    }

    /// The runtime names a local image by Docker Hub's long form and shortens
    /// its id, and a tag it holds from an earlier build is not the image.
    #[test]
    fn a_template_is_the_built_image_only_by_id() {
        let t = sbx_client::Template {
            id: "411d4058670c".into(),
            repository: "docker.io/library/hura-sandbox".into(),
            tag: "latest".into(),
            flavor: None,
        };
        let built = "sha256:411d4058670c9f6a3b5d0e2c1a7b8f9e0d1c2b3a4f5e6d7c8b9a0f1e2d3c4b5a";
        assert!(same_image(&t, "hura-sandbox:latest", built));
        assert!(!same_image(&t, "hura-sandbox:rust", built));
        assert!(!same_image(
            &t,
            "hura-sandbox:latest",
            "sha256:0000000000009f6a3b5d0e2c1a7b8f9e0d1c2b3a4f5e6d7c8b9a0f1e2d3c4b5a"
        ));

        // v0.54 prints the whole id. Measured on Windows.
        let whole = sbx_client::Template {
            id: built.into(),
            ..t.clone()
        };
        assert!(same_image(&whole, "hura-sandbox:latest", built));
        assert!(!same_image(
            &whole,
            "hura-sandbox:latest",
            "sha256:0000000000009f6a3b5d0e2c1a7b8f9e0d1c2b3a4f5e6d7c8b9a0f1e2d3c4b5a"
        ));
    }
}
