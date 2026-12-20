//! Toolchains: what a sandbox can build, and what that lets it reach.
//!
//! A sandbox that can only clone and read is a sandbox that can only write code
//! nobody has compiled. The base image carries node and python because the
//! community image does; anything else has to be put there, and it is put in
//! the image, at build time, for the same reason the agent's own version is: no
//! policy template lets a sandbox reach a download host, and widening one far
//! enough for an install to work would hand every session a route to arbitrary
//! tarballs on the internet.
//!
//! **hura owns the mechanism, not the list.** A toolchain is a definition, a
//! TOML file saying how to install it, which registries it reads, which files
//! in a checkout mean it is wanted and which ones pin its version. The four
//! shipped with hura are definitions like any other, in `hurad/toolchains/`,
//! and your own sit beside the config file in `toolchains/`, either as
//! `NAME.toml` or as `NAME/toolchain.toml` with the files its install copies
//! beside it. Nothing in this crate knows what .NET or Rust is. See
//! `docs/toolchains.md` for the format.
//!
//! **A toolchain is three things, not one.** The install, layered onto the base
//! image; the **registry endpoints** it cannot work without, opened for reading
//! on the session that asked for the toolchain and on no other; and the **pin
//! files** that say which version a checkout wants, read from the commit the
//! sandbox will clone (see [`crate::pins`]) and handed to the install, which is
//! the one that knows what they mean.
//!
//! **One image per base, set and pins.** A [`Variant`]'s tag is a digest of the
//! base image it is built on, every file its build reads and the pins handed
//! to it, so a tag that exists is exactly what a session wants, and one built
//! on an earlier base is simply not looked for again. Docker's layer cache is
//! what keeps that cheap: a checkout pinning a .NET SDK shares every layer
//! before the pins with one pinning nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sbx_client::RuleSpec;
use sha2::{Digest, Sha256};

use crate::session::IMAGE_REPO;

/// A package registry a toolchain cannot work without.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    pub host: String,
    pub port: u16,
    /// What on it is read: `/**` for a host that is the registry, a
    /// narrower glob for one shared with everything else, where `/**` would
    /// open far more than the toolchain fetches.
    pub path: String,
}

/// Where a definition came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Shipped with hura, from `hurad/toolchains/`.
    Builtin,
    /// One of your own, from this file.
    User(PathBuf),
}

/// A toolchain installable into a sandbox image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    /// The name on the command line, and the slug in the image tag.
    pub name: String,
    /// One line, for `--help` and the create form.
    pub summary: String,
    /// The Dockerfile fragment layered onto the base image, run as root.
    pub install: String,
    /// The files beside the definition, as (name, content). In the build
    /// context under `NAME/`, so the install copies `NAME/FILE`.
    pub files: Vec<(String, Vec<u8>)>,
    /// What this toolchain has to reach to fetch dependencies.
    pub registries: Vec<Registry>,
    /// Files whose presence in a checkout means this toolchain is wanted.
    ///
    /// A bare name is matched exactly and a `*.ext` entry by extension. See
    /// [`detect`], which is what the create form uses to arrive already ticked.
    pub markers: Vec<String>,
    /// Files that say which version a checkout wants, matched like markers.
    /// Handed to the install in the build context under `NAME/pins/`, at their
    /// paths in the checkout.
    pub pins: Vec<String>,
    /// Environment the toolchain needs, set in the image and in tmux.conf.
    pub env: Vec<(String, String)>,
    /// Toolchains this one is installed after, and brings with it.
    pub requires: Vec<String>,
    pub source: Source,
}

/// A definition shipped with hura: its TOML and the files beside it.
struct Builtin {
    name: &'static str,
    toml: &'static str,
    files: &'static [(&'static str, &'static str)],
}

const BUILTINS: [Builtin; 4] = [
    Builtin {
        name: "dotnet",
        toml: include_str!("../../../hurad/toolchains/dotnet/toolchain.toml"),
        files: &[
            (
                "dotnet-sdk",
                include_str!("../../../hurad/toolchains/dotnet/dotnet-sdk"),
            ),
            (
                "dotnet-pins",
                include_str!("../../../hurad/toolchains/dotnet/dotnet-pins"),
            ),
        ],
    },
    Builtin {
        name: "node",
        toml: include_str!("../../../hurad/toolchains/node/toolchain.toml"),
        files: &[(
            "node-channel",
            include_str!("../../../hurad/toolchains/node/node-channel"),
        )],
    },
    Builtin {
        name: "playwright",
        toml: include_str!("../../../hurad/toolchains/playwright/toolchain.toml"),
        files: &[],
    },
    Builtin {
        name: "rust",
        toml: include_str!("../../../hurad/toolchains/rust/toolchain.toml"),
        files: &[(
            "rust-dist",
            include_str!("../../../hurad/toolchains/rust/rust-dist"),
        )],
    },
];

/// Where a built image records what it carries, one `name version` per line.
///
/// Written by the installs themselves, so the image is the source of truth
/// about itself. Optional for a definition of your own: `hurad doctor` lists
/// what it finds here, and a toolchain that writes nothing is shown by name.
pub const MANIFEST_PATH: &str = "/usr/local/share/hura/toolchains";

/// The directory in a definition's build context the pin files go in.
const PINS_DIR: &str = "pins";

/// The name of the definition in a directory of its own.
const DEFINITION: &str = "toolchain.toml";

/// The toolchains shipped with hura.
pub fn builtins() -> Vec<Toolchain> {
    BUILTINS
        .iter()
        .map(|b| {
            let files = b
                .files
                .iter()
                .map(|(name, content)| (name.to_string(), content.as_bytes().to_vec()))
                .collect();
            parse(b.name, b.toml, files, Source::Builtin)
                .unwrap_or_else(|e| panic!("the built-in toolchain {}: {e}", b.name))
        })
        .collect()
}

/// Where your own definitions go: `$XDG_CONFIG_HOME/hura/toolchains`, beside
/// the config file and the policy templates.
pub fn user_dir() -> PathBuf {
    crate::config::Config::default_path().with_file_name("toolchains")
}

/// A definition of your own that could not be used, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub name: String,
    pub path: PathBuf,
    pub error: String,
}

/// Every toolchain there is: the built-in ones and your own, by name, and
/// those of yours that are broken.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub toolchains: Vec<Toolchain>,
    pub broken: Vec<Broken>,
}

impl Catalog {
    fn find(&self, name: &str) -> Option<&Toolchain> {
        self.toolchains.iter().find(|t| t.name == name)
    }
}

/// The catalog, read each time rather than once, so a definition dropped in
/// or edited while `hurad` runs is what the next create uses.
pub fn catalog() -> Catalog {
    catalog_in(&user_dir())
}

fn catalog_in(dir: &Path) -> Catalog {
    let mut catalog = Catalog {
        toolchains: builtins(),
        broken: Vec::new(),
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return catalog;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let (name, definition) = if path.is_dir() {
            (file_name.to_string(), path.join(DEFINITION))
        } else if let Some(stem) = file_name.strip_suffix(".toml") {
            (stem.to_string(), path.clone())
        } else {
            continue;
        };
        if path.is_dir() && !definition.is_file() {
            continue;
        }
        let broken = |error: String| Broken {
            name: name.clone(),
            path: definition.clone(),
            error,
        };
        if BUILTINS.iter().any(|b| b.name == name) {
            catalog.broken.push(broken(format!(
                "`{name}` is a built-in toolchain, and a shipped name always means the \
                 shipped toolchain; give yours another name"
            )));
            continue;
        }
        if catalog.find(&name).is_some() {
            catalog.broken.push(broken(format!(
                "`{name}` is defined twice, as {name}.toml and as {name}/{DEFINITION}"
            )));
            catalog.toolchains.retain(|t| t.name != name);
            continue;
        }
        match load(&name, &path, &definition) {
            Ok(t) => catalog.toolchains.push(t),
            Err(e) => catalog.broken.push(broken(e)),
        }
    }
    catalog.toolchains.sort_by(|a, b| a.name.cmp(&b.name));
    catalog
}

/// One definition of your own, and the files beside it when it is a
/// directory.
fn load(name: &str, path: &Path, definition: &Path) -> Result<Toolchain, String> {
    let text = std::fs::read_to_string(definition)
        .map_err(|e| format!("could not read {}: {e}", definition.display()))?;
    let mut files = Vec::new();
    if path.is_dir() {
        let entries = std::fs::read_dir(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for file in entries {
            let Some(file_name) = file.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if file_name.starts_with('.') || file_name == DEFINITION {
                continue;
            }
            if file_name == PINS_DIR {
                return Err(format!(
                    "`{PINS_DIR}` beside a definition is where hura puts the checkout's pin \
                     files; rename it"
                ));
            }
            if file.is_dir() {
                return Err(format!(
                    "{} is a directory; only the files beside a definition are copied",
                    file.display()
                ));
            }
            let content = std::fs::read(&file)
                .map_err(|e| format!("could not read {}: {e}", file.display()))?;
            files.push((file_name.to_string(), content));
        }
    }
    parse(name, &text, files, Source::User(definition.to_path_buf()))
}

/// A definition file, exactly: an unknown key is a typo, and a typo in a
/// definition is a registry that silently is not opened.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    summary: String,
    install: String,
    #[serde(default)]
    markers: Vec<String>,
    #[serde(default)]
    pins: Vec<String>,
    #[serde(default)]
    registries: Vec<String>,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Read a definition and check everything about it that can be checked
/// without building it.
fn parse(
    name: &str,
    text: &str,
    files: Vec<(String, Vec<u8>)>,
    source: Source,
) -> Result<Toolchain, String> {
    if !valid_name(name) {
        return Err(format!(
            "`{name}` is not a usable toolchain name: lowercase letters, digits, `_` and `.`, \
             starting with a letter or digit, as it goes in an image tag"
        ));
    }
    let raw: Raw = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
    let summary = raw.summary.trim().to_string();
    if summary.is_empty() || summary.contains('\n') {
        return Err("`summary` has to be one line".into());
    }
    for marker in raw.markers.iter().chain(&raw.pins) {
        if !valid_pattern(marker) {
            return Err(format!(
                "`{marker}` is not a file name or `*.ext`; markers and pins are matched \
                 against names, at a checkout's root and one level under it"
            ));
        }
    }
    let registries = raw
        .registries
        .iter()
        .map(|r| parse_registry(r))
        .collect::<Result<Vec<_>, _>>()?;
    for required in &raw.requires {
        if !valid_name(required) {
            return Err(format!(
                "`requires` names `{required}`, which is not a toolchain name"
            ));
        }
    }
    for (key, value) in &raw.env {
        let key_ok = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !key_ok {
            return Err(format!("`{key}` is not an environment variable name"));
        }
        if value
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\'' | '\\' | '$' | '`'))
        {
            return Err(format!(
                "the value of {key} has a quote, `\\`, `$`, a backtick or a control character \
                 in it, which an image's ENV and tmux.conf would each read differently"
            ));
        }
    }
    check_install(name, &raw.install, &files)?;
    Ok(Toolchain {
        name: name.to_string(),
        summary,
        install: raw.install.trim().to_string(),
        files,
        registries,
        markers: raw.markers,
        pins: raw.pins,
        env: raw.env.into_iter().collect(),
        requires: raw.requires,
        source,
    })
}

/// What a fragment may not do to the image it is layered into, and the files
/// it copies, which have to be beside it.
fn check_install(name: &str, install: &str, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    if install.trim().is_empty() {
        return Err("`install` is empty".into());
    }
    for line in install.lines() {
        let mut words = line.split_whitespace();
        let Some(instruction) = words.next() else {
            continue;
        };
        let instruction = instruction.to_ascii_uppercase();
        if instruction == "FROM" {
            return Err(
                "`install` has a FROM in it; it is layered onto the base image, and a stage of \
                 its own would leave the toolchain out of the image a session runs"
                    .into(),
            );
        }
        if instruction != "COPY" {
            continue;
        }
        let words: Vec<&str> = words.collect();
        if words.iter().any(|w| w.starts_with("--from")) {
            continue;
        }
        let args: Vec<&str> = words
            .into_iter()
            .filter(|w| !w.starts_with("--") && *w != "\\")
            .collect();
        let Some((_, sources)) = args.split_last() else {
            continue;
        };
        for source in sources {
            let Some(file) = source.strip_prefix(&format!("{name}/")) else {
                return Err(format!(
                    "`install` copies `{source}`; a file beside the definition is copied as \
                     `{name}/FILE`, and the checkout's pins as `{name}/{PINS_DIR}/`"
                ));
            };
            let file = file.trim_end_matches('/');
            if file == PINS_DIR || files.iter().any(|(f, _)| f == file) {
                continue;
            }
            return Err(format!(
                "`install` copies `{source}`, and there is no `{file}` beside the definition"
            ));
        }
    }
    Ok(())
}

/// Whether a name can be a toolchain's: it is a component of an image tag,
/// where `-` joins one toolchain to the next.
fn valid_name(name: &str) -> bool {
    name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

/// Whether a marker or pin can match a file name.
fn valid_pattern(pattern: &str) -> bool {
    let name = pattern.strip_prefix('*').unwrap_or(pattern);
    !name.is_empty()
        && !name.contains(['/', '\\', '*'])
        && (!pattern.starts_with('*') || name.starts_with('.'))
}

/// `host`, `host:port`, or either with a path after it: `/**` when there is
/// none, since a host that is the registry is read whole.
fn parse_registry(spec: &str) -> Result<Registry, String> {
    let spec = spec.trim();
    let (authority, path) = match spec.find('/') {
        Some(i) => (&spec[..i], &spec[i..]),
        None => (spec, ANY_PATH),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>()
                .map_err(|_| format!("`{spec}` has a port that is not a number"))?,
        ),
        None => (authority, 443),
    };
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if !host_ok || path.chars().any(char::is_whitespace) {
        return Err(format!(
            "`{spec}` is not a registry: a lowercase host, optionally with a port and a path \
             (`storage.googleapis.com/chrome-for-testing-public/**`)"
        ));
    }
    Ok(Registry {
        host: host.to_string(),
        port,
        path: path.to_string(),
    })
}

/// A registry read whole, which is what a host that is nothing but the
/// registry wants.
const ANY_PATH: &str = "/**";

/// Names, summaries and where each one is from, for `hurad toolchains`.
pub fn help() -> String {
    help_of(&catalog())
}

fn help_of(catalog: &Catalog) -> String {
    let width = catalog
        .toolchains
        .iter()
        .map(|t| t.name.len())
        .chain(catalog.broken.iter().map(|b| b.name.len()))
        .max()
        .unwrap_or(0)
        + 2;
    let mut lines: Vec<String> = catalog
        .toolchains
        .iter()
        .map(|t| match &t.source {
            Source::Builtin => format!("{:<width$}{}", t.name, t.summary),
            Source::User(path) => format!("{:<width$}{} ({})", t.name, t.summary, path.display()),
        })
        .collect();
    for b in &catalog.broken {
        lines.push(format!(
            "{:<width$}not usable: {} ({})",
            b.name,
            b.error,
            b.path.display()
        ));
    }
    lines.join("\n")
}

/// Comma-separated names, for error messages.
pub fn names() -> String {
    names_of(&catalog())
}

fn names_of(catalog: &Catalog) -> String {
    catalog
        .toolchains
        .iter()
        .map(|t| t.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("no toolchain `{name}`; available: {available}")]
    Unknown { name: String, available: String },
    #[error("the toolchain `{name}` in {path} is not usable: {error}")]
    Broken {
        name: String,
        path: String,
        error: String,
    },
    #[error("the toolchain `{by}` requires `{name}`, and there is no toolchain called that")]
    Missing { name: String, by: String },
    #[error("the toolchains {names} each require the other")]
    Cycle { names: String },
}

/// Resolve names to toolchains: de-duplicated, with what they require, and in
/// the order they are installed.
///
/// Order is imposed rather than preserved, because it decides an image's tag
/// and two spellings of one request must not build two images: a toolchain
/// after the ones it requires, and otherwise by name. Blanks are dropped so
/// `--toolchain ""` and a trailing comma mean "none" rather than being a name
/// that does not exist.
pub fn resolve(names: &[String]) -> Result<Vec<Toolchain>, Error> {
    resolve_from(names, &catalog())
}

fn resolve_from(names: &[String], catalog: &Catalog) -> Result<Vec<Toolchain>, Error> {
    let lookup = |name: &str| -> Result<Toolchain, Error> {
        if let Some(t) = catalog.find(name) {
            return Ok(t.clone());
        }
        if let Some(b) = catalog.broken.iter().find(|b| b.name == name) {
            return Err(Error::Broken {
                name: b.name.clone(),
                path: b.path.display().to_string(),
                error: b.error.clone(),
            });
        }
        Err(Error::Unknown {
            name: name.to_string(),
            available: names_of(catalog),
        })
    };
    let mut wanted: Vec<Toolchain> = Vec::new();
    let mut queue: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    queue.reverse();
    while let Some(name) = queue.pop() {
        if wanted.iter().any(|t| t.name == name) {
            continue;
        }
        let found = lookup(&name)?;
        for required in &found.requires {
            if catalog.find(required).is_none()
                && !catalog.broken.iter().any(|b| &b.name == required)
            {
                return Err(Error::Missing {
                    name: required.clone(),
                    by: found.name.clone(),
                });
            }
            queue.push(required.clone());
        }
        wanted.push(found);
    }
    wanted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut ordered: Vec<Toolchain> = Vec::new();
    while !wanted.is_empty() {
        let next = wanted.iter().position(|t| {
            t.requires
                .iter()
                .all(|r| ordered.iter().any(|o| &o.name == r))
        });
        let Some(i) = next else {
            return Err(Error::Cycle {
                names: wanted
                    .iter()
                    .map(|t| format!("`{}`", t.name))
                    .collect::<Vec<_>>()
                    .join(", "),
            });
        };
        ordered.push(wanted.remove(i));
    }
    Ok(ordered)
}

/// The names of `chains`, for a session record and for display.
pub fn labels(chains: &[Toolchain]) -> Vec<String> {
    chains.iter().map(|t| t.name.clone()).collect()
}

/// The pin-file names any of `chains` reads, for [`crate::pins`] to look for.
pub fn pin_patterns(chains: &[Toolchain]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in chains.iter().flat_map(|t| &t.pins) {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

/// A pin file from a checkout: its path from the checkout's root, with `/`
/// between its parts, and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinFile {
    pub path: String,
    pub content: Vec<u8>,
}

/// An image carrying a set of toolchains, as it is about to be built: its
/// tag, and the build context that makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub tag: String,
    /// The toolchains in it, in the order they are installed.
    pub names: Vec<String>,
    /// The Docker id of the base image it is built on.
    pub base: String,
    /// Every file in the build context, the Dockerfile among them.
    pub files: Vec<(String, Vec<u8>)>,
    /// Directories the context has whether or not anything is in them: each
    /// toolchain's pins, so an install can copy them unconditionally.
    pub dirs: Vec<String>,
}

/// The label naming the toolchains a variant carries, comma-separated.
pub const TOOLCHAINS_LABEL: &str = "hura.toolchains";
/// The label naming the base image a variant was built on, by Docker id.
pub const BASE_LABEL: &str = "hura.base";

/// The variant carrying `chains`, for a checkout with these pin files, on the
/// base image whose Docker id is `base`.
pub fn variant(chains: &[Toolchain], pins: &[PinFile], base: &str) -> Variant {
    let mut files = vec![("Dockerfile".to_string(), dockerfile(chains).into_bytes())];
    let mut dirs = Vec::new();
    for chain in chains {
        for (name, content) in &chain.files {
            files.push((format!("{}/{name}", chain.name), content.clone()));
        }
        dirs.push(format!("{}/{PINS_DIR}", chain.name));
        for pin in pins {
            let name = pin.path.rsplit('/').next().unwrap_or(&pin.path);
            if safe_path(&pin.path) && chain.pins.iter().any(|p| matches(p, name)) {
                files.push((
                    format!("{}/{PINS_DIR}/{}", chain.name, pin.path),
                    pin.content.clone(),
                ));
            }
        }
    }
    let names = labels(chains);
    let tag = tag(&names, base, &files, &dirs);
    Variant {
        tag,
        names,
        base: base.to_string(),
        files,
        dirs,
    }
}

/// A path from a repository that stays inside the directory it is written to.
fn safe_path(path: &str) -> bool {
    !path.is_empty()
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\\'))
}

/// The tag of the image built from exactly this: its toolchains' names, so
/// `docker image ls` says something, and a digest of the base and the context.
fn tag(names: &[String], base: &str, files: &[(String, Vec<u8>)], dirs: &[String]) -> String {
    let mut hash = Sha256::new();
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    part(base.as_bytes());
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, content) in sorted {
        part(name.as_bytes());
        part(content);
    }
    for dir in dirs {
        part(dir.as_bytes());
    }
    let digest: String = hash
        .finalize()
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect();
    // A tag is at most 128 characters; the digest is what makes it unique.
    let mut label = names.join("-");
    if label.len() > 100 {
        label.truncate(100);
        label = label.trim_end_matches(['-', '.', '_']).to_string();
    }
    format!("{IMAGE_REPO}:{label}-{digest}")
}

/// The Dockerfile for a variant image: the base, plus each toolchain's install
/// and environment.
///
/// `FROM hura-sandbox:latest` rather than a longer base Dockerfile with
/// conditional steps, so the base is built once and shared by every variant,
/// and the base is what a session with no toolchain runs, byte for byte.
///
/// `USER root` before each install, since one may have changed it, and the
/// agent's user again at the end: ending anywhere else would start every
/// session as root.
pub fn dockerfile(chains: &[Toolchain]) -> String {
    let mut out = String::from("# syntax=docker/dockerfile:1\n");
    out.push_str(
        "#\n# Generated by hura from its toolchain definitions; see docs/toolchains.md.\n",
    );
    out.push_str(&format!("FROM {}\n\n", crate::session::IMAGE));
    // The manifest's directory and the scripts', made once here rather than by
    // each install: they all write there and none of them owns it.
    let manifest_dir = MANIFEST_PATH
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or("/");
    out.push_str(&format!(
        "USER root\nRUN mkdir -p {manifest_dir} /usr/local/lib/hura\n\n"
    ));
    for chain in chains {
        let from = match &chain.source {
            Source::Builtin => "shipped with hura".to_string(),
            Source::User(path) => path.display().to_string(),
        };
        out.push_str(&format!("# {}: {from}\nUSER root\n", chain.name));
        out.push_str(&chain.install);
        out.push_str("\n\n");
        if chain.env.is_empty() {
            continue;
        }
        // Twice, for the reason the base image says its locale twice: `ENV`
        // for anything started from the image, and tmux.conf for the agent,
        // whose environment is the tmux server's.
        out.push_str("ENV");
        for (key, value) in &chain.env {
            out.push_str(&format!(" \\\n    {key}=\"{value}\""));
        }
        out.push_str("\nRUN printf '%s\\n'");
        for (key, value) in &chain.env {
            out.push_str(&format!(
                " \\\n        'set-environment -g {key} \"{value}\"'"
            ));
        }
        out.push_str(" \\\n    >> /etc/tmux.conf\n\n");
    }
    out.push_str("USER agent\n");
    out
}

/// How far into a checkout [`detect`] looks.
///
/// The root and one level under it. `src/Thing/Thing.csproj` is the ordinary
/// shape of a .NET repository and would be missed by the root alone; two levels
/// would find `node_modules/*/package.json` and every vendored crate, and would
/// cost a walk of the whole tree to do it.
const DETECT_DEPTH: usize = 1;

/// Directories never descended into.
///
/// Build output and vendored dependencies, all of which contain exactly the
/// markers being looked for -- `target/package/*/Cargo.toml` is a real path --
/// and none of which says anything about what the repository is written in.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "bin",
    "obj",
    "dist",
    "build",
    "vendor",
];

/// The toolchains a checkout looks like it needs.
///
/// Evidence, not configuration: a repository with a `Cargo.toml` in it needs a
/// Rust toolchain, and making that a question the create form asks from scratch
/// every time is asking something the repository has already answered. The form
/// ticks these and they can be unticked, which is the same shape as the provider
/// guesswork beside it.
///
/// Read from the *local* checkout, which is only ever how a remote was named --
/// the sandbox clones `origin`. The two can disagree, in the same way the form's
/// drift note already says they can: a `Cargo.toml` committed but not pushed
/// would tick rust for a clone that does not have one yet. Harmless in that
/// direction -- an unused toolchain is a bigger image and an endpoint nothing
/// reaches -- and the wrong direction is one keystroke to fix.
pub fn detect(root: &Path) -> Vec<Toolchain> {
    detect_in(root, &catalog())
}

fn detect_in(root: &Path, catalog: &Catalog) -> Vec<Toolchain> {
    let mut found: Vec<&str> = Vec::new();
    walk(root, |_, name| {
        for chain in &catalog.toolchains {
            if chain.markers.iter().any(|m| matches(m, name)) && !found.contains(&&*chain.name) {
                found.push(&chain.name);
            }
        }
    });
    catalog
        .toolchains
        .iter()
        .filter(|t| found.contains(&t.name.as_str()))
        .cloned()
        .collect()
}

/// Every file in the root of a checkout and one level under it, as (path,
/// name), skipping hidden directories and [`SKIP_DIRS`].
///
/// What [`detect`] reads, and what [`crate::pins`] reads for the same reasons:
/// a pin file lives beside the project it pins, and the project lives where the
/// markers are looked for.
pub(crate) fn walk(root: &Path, mut visit: impl FnMut(&Path, &str)) {
    let mut level = vec![root.to_path_buf()];
    for _ in 0..=DETECT_DEPTH {
        let mut next = Vec::new();
        for dir in &level {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    if !name.starts_with('.') && !SKIP_DIRS.contains(&name.as_str()) {
                        next.push(entry.path());
                    }
                    continue;
                }
                visit(&entry.path(), &name);
            }
        }
        level = next;
    }
}

/// Whether [`walk`] would visit `path`, a file's path from a checkout's root
/// with `/` between its parts: in the root or under it no deeper than `walk`
/// goes, and in no directory it skips.
///
/// The same rule for a listing of a commit's tree, which is what
/// [`crate::pins`] reads when it can, and which has no directories to descend.
pub(crate) fn in_reach(path: &str) -> bool {
    let mut dirs: Vec<&str> = path.split('/').collect();
    dirs.pop();
    dirs.len() <= DETECT_DEPTH
        && dirs
            .iter()
            .all(|d| !d.starts_with('.') && !SKIP_DIRS.contains(d))
}

/// Whether a file name satisfies a marker: an exact name, or `*.ext`.
pub(crate) fn matches(marker: &str, name: &str) -> bool {
    match marker.strip_prefix("*") {
        Some(ext) => name.len() > ext.len() && name.ends_with(ext),
        None => marker == name,
    }
}

/// The rules opening these toolchains' registries, for reading.
///
/// Read-only rather than an allow-list of paths, and rather than open: a
/// registry fetch is thousands of unpredictable paths, so an allow-list would
/// either be wrong or be `/**`, and "read anything here, write nothing" is
/// what is actually meant. Publishing a package is not something a sandboxed
/// agent should be able to do by accident. One rule for every registry read
/// whole, since a rule is for the whole sandbox and not for one toolchain's
/// program, and one more for each narrower path, since a rule has one path.
pub fn rules(chains: &[Toolchain]) -> Vec<RuleSpec> {
    let mut by_path: Vec<(&str, Vec<String>)> = Vec::new();
    for r in chains.iter().flat_map(|t| &t.registries) {
        let endpoint = format!("{}:{}", r.host, r.port);
        match by_path.iter_mut().find(|(p, _)| *p == r.path) {
            Some((_, hosts)) if hosts.contains(&endpoint) => {}
            Some((_, hosts)) => hosts.push(endpoint),
            None => by_path.push((&r.path, vec![endpoint])),
        }
    }
    by_path
        .into_iter()
        .map(|(path, hosts)| {
            let mut rule = crate::policy::read_only(hosts);
            rule.path = Some(path.to_string());
            rule
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of definitions of one's own, removed when dropped.
    struct Dir(PathBuf);

    impl Dir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("hura-toolchains-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }

        fn write(&self, rel: &str, content: &str) -> &Self {
            let path = self.0.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
            self
        }

        fn catalog(&self) -> Catalog {
            catalog_in(&self.0)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn builtin_catalog() -> Catalog {
        Catalog {
            toolchains: builtins(),
            broken: Vec::new(),
        }
    }

    fn spec(catalog: &Catalog, names: &[&str]) -> Result<Vec<String>, Error> {
        let owned: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        resolve_from(&owned, catalog).map(|got| labels(&got))
    }

    const GO: &str = r#"
        summary = "Go and its module proxy"
        markers = ["go.mod"]
        pins = ["go.mod"]
        registries = ["proxy.golang.org", "sum.golang.org"]
        install = '''
        RUN echo go
        '''
        [env]
        GOPATH = "/home/agent/go"
    "#;

    #[test]
    fn every_builtin_is_a_valid_definition_that_can_reach_a_registry() {
        let all = builtins();
        assert_eq!(
            labels(&all),
            ["dotnet", "node", "playwright", "rust"],
            "in BUILTINS order, which is by name"
        );
        for chain in &all {
            assert!(
                !chain.registries.is_empty(),
                "{} has no registry, so it could not restore anything",
                chain.name
            );
            assert!(
                !chain.markers.is_empty(),
                "{} would never be detected in a checkout",
                chain.name
            );
            assert_eq!(chain.source, Source::Builtin);
        }
        assert!(help_of(&builtin_catalog()).contains("dotnet"));
    }

    #[test]
    fn names_are_resolved_deduplicated_and_ordered() {
        let c = builtin_catalog();
        assert_eq!(spec(&c, &["dotnet"]).unwrap(), ["dotnet"]);
        // Order is imposed, not preserved: both spellings must name one image.
        assert_eq!(spec(&c, &["rust", "dotnet"]).unwrap(), ["dotnet", "rust"]);
        assert_eq!(spec(&c, &["dotnet", "rust"]).unwrap(), ["dotnet", "rust"]);
        // Asked for twice is asked for once.
        assert_eq!(spec(&c, &["rust", "rust"]).unwrap(), ["rust"]);
        // A blank is "none", not a name that does not exist -- `--toolchain ""`
        // and a trailing comma both arrive here as one.
        assert_eq!(spec(&c, &["", " "]).unwrap(), [] as [&str; 0]);
        assert_eq!(spec(&c, &[]).unwrap(), [] as [&str; 0]);

        // And a typo names itself, with the alternatives.
        let err = spec(&c, &["dotnett"]).unwrap_err();
        assert_eq!(
            err,
            Error::Unknown {
                name: "dotnett".into(),
                available: "dotnet, node, playwright, rust".into(),
            }
        );
    }

    /// Your own definitions are offered beside the shipped ones, in either
    /// shape, and a file beside one in a directory goes with it.
    #[test]
    fn your_own_definitions_are_read_from_the_config_directory() {
        let dir = Dir::new("own");
        dir.write("go.toml", GO)
            .write(
                "java/toolchain.toml",
                r#"
                summary = "Temurin 21"
                registries = ["repo.maven.apache.org"]
                install = '''
                COPY java/install.sh /tmp/install.sh
                RUN sh /tmp/install.sh
                '''
                "#,
            )
            .write("java/install.sh", "echo java\n")
            .write("README.md", "not a definition");
        let c = dir.catalog();
        assert!(c.broken.is_empty(), "{:#?}", c.broken);
        assert_eq!(
            labels(&c.toolchains),
            ["dotnet", "go", "java", "node", "playwright", "rust"]
        );
        let go = c.find("go").unwrap();
        assert_eq!(go.source, Source::User(dir.0.join("go.toml")));
        assert_eq!(
            go.env,
            [("GOPATH".to_string(), "/home/agent/go".to_string())]
        );
        assert_eq!(go.registries[1].host, "sum.golang.org");
        let java = c.find("java").unwrap();
        assert_eq!(
            java.files,
            [("install.sh".to_string(), b"echo java\n".to_vec())]
        );
        assert!(help_of(&c).contains(&format!("({})", dir.0.join("go.toml").display())));
    }

    /// A definition that cannot be used says why, against its name, rather than
    /// vanishing from the list and leaving "no toolchain `go`" to explain it.
    #[test]
    fn a_broken_definition_says_what_is_wrong_with_it() {
        let dir = Dir::new("broken");
        dir.write("dotnet.toml", GO)
            .write("go.toml", "summary = \"go\"\ninstal = 'RUN true'\n")
            .write("Bad-Name.toml", GO)
            .write(
                "copies.toml",
                "summary = \"x\"\ninstall = 'COPY install.sh /tmp/'\n",
            )
            .write(
                "missing/toolchain.toml",
                "summary = \"x\"\ninstall = 'COPY missing/install.sh /tmp/'\n",
            )
            .write("stage.toml", "summary = \"x\"\ninstall = 'FROM alpine'\n")
            .write(
                "env.toml",
                "summary = \"x\"\ninstall = 'RUN true'\n[env]\nX = \"$(id)\"\n",
            );
        let c = dir.catalog();
        let why = |name: &str| {
            c.broken
                .iter()
                .find(|b| b.name == name)
                .unwrap_or_else(|| panic!("{name} is not broken: {:#?}", c.broken))
                .error
                .clone()
        };
        assert!(why("dotnet").contains("built-in"), "{}", why("dotnet"));
        assert!(why("go").contains("instal"), "{}", why("go"));
        assert!(why("Bad-Name").contains("not a usable toolchain name"));
        assert!(
            why("copies").contains("copies `install.sh`"),
            "{}",
            why("copies")
        );
        assert!(
            why("missing").contains("no `install.sh`"),
            "{}",
            why("missing")
        );
        assert!(why("stage").contains("FROM"));
        assert!(why("env").contains("X"));
        // The shipped dotnet is still the one there is.
        assert_eq!(c.find("dotnet").unwrap().source, Source::Builtin);

        let err = spec(&c, &["go"]).unwrap_err();
        assert!(matches!(err, Error::Broken { .. }), "{err}");
        assert!(help_of(&c).contains("not usable"));
    }

    /// A toolchain that needs another at build time brings it, and is
    /// installed after it whatever their names.
    #[test]
    fn a_required_toolchain_comes_with_it_and_goes_first() {
        let dir = Dir::new("requires");
        dir.write(
            "angular.toml",
            "summary = \"x\"\nrequires = [\"node\"]\ninstall = 'RUN npm i -g @angular/cli'\n",
        )
        .write(
            "a.toml",
            "summary = \"x\"\nrequires = [\"b\"]\ninstall = 'RUN true'\n",
        )
        .write(
            "b.toml",
            "summary = \"x\"\nrequires = [\"a\"]\ninstall = 'RUN true'\n",
        )
        .write(
            "lonely.toml",
            "summary = \"x\"\nrequires = [\"nothing\"]\ninstall = 'RUN true'\n",
        );
        let c = dir.catalog();
        assert_eq!(spec(&c, &["angular"]).unwrap(), ["node", "angular"]);
        assert_eq!(
            spec(&c, &["rust", "angular"]).unwrap(),
            ["node", "angular", "rust"]
        );
        assert!(matches!(spec(&c, &["a"]), Err(Error::Cycle { .. })));
        assert!(matches!(spec(&c, &["lonely"]), Err(Error::Missing { .. })));
    }

    /// The tag is what decides whether an image is built, so it has to be a
    /// function of everything the build reads and nothing else.
    #[test]
    fn the_tag_names_the_set_and_digests_what_the_build_reads() {
        let c = builtin_catalog();
        let chains = |names: &[&str]| {
            resolve_from(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &c).unwrap()
        };
        let pin = |content: &str| PinFile {
            path: "global.json".into(),
            content: content.as_bytes().to_vec(),
        };
        let dotnet = variant(&chains(&["dotnet"]), &[], "sha256:aaa");
        assert!(
            dotnet.tag.starts_with("hura-sandbox:dotnet-"),
            "{}",
            dotnet.tag
        );
        assert_eq!(dotnet.tag.len(), "hura-sandbox:dotnet-".len() + 12);
        assert_eq!(
            variant(&chains(&["dotnet"]), &[], "sha256:aaa").tag,
            dotnet.tag,
            "one input, one tag"
        );
        assert_ne!(
            variant(&chains(&["dotnet"]), &[], "sha256:bbb").tag,
            dotnet.tag,
            "another base is another image"
        );
        let pinned = variant(&chains(&["dotnet"]), &[pin("{}")], "sha256:aaa");
        assert_ne!(pinned.tag, dotnet.tag, "the pins are in the image");
        assert_ne!(
            variant(&chains(&["dotnet"]), &[pin("{ }")], "sha256:aaa").tag,
            pinned.tag
        );
        // A pin file no toolchain asked for changes nothing.
        let other = PinFile {
            path: ".nvmrc".into(),
            content: b"24".to_vec(),
        };
        assert_eq!(
            variant(
                &chains(&["dotnet"]),
                std::slice::from_ref(&other),
                "sha256:aaa"
            )
            .tag,
            dotnet.tag
        );
        let node = variant(&chains(&["node"]), &[other], "sha256:aaa");
        assert!(
            node.files
                .iter()
                .any(|(name, content)| name == "node/pins/.nvmrc" && content == b"24")
        );
        assert_eq!(
            variant(&chains(&["rust", "dotnet"]), &[], "x").tag,
            variant(&chains(&["dotnet", "rust"]), &[], "x").tag,
            "one set, one image"
        );
        assert!(
            variant(&chains(&["dotnet", "rust"]), &[], "x")
                .tag
                .starts_with("hura-sandbox:dotnet-rust-")
        );
    }

    /// A pin's path comes from a repository, and is a path the build context
    /// is written to.
    #[test]
    fn a_pin_cannot_escape_its_directory() {
        let chains = resolve_from(&["dotnet".to_string()], &builtin_catalog()).unwrap();
        let pin = |path: &str| PinFile {
            path: path.into(),
            content: b"{}".to_vec(),
        };
        let v = variant(
            &chains,
            &[
                pin("../global.json"),
                pin("/global.json"),
                pin("src/global.json"),
            ],
            "x",
        );
        let pins: Vec<&str> = v
            .files
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| name.starts_with("dotnet/pins/"))
            .collect();
        assert_eq!(pins, ["dotnet/pins/src/global.json"]);
        assert_eq!(v.dirs, ["dotnet/pins"]);
    }

    /// A variant is the base image plus installs, and it must drop back to the
    /// sandbox user -- the base ends as `agent`, every install needs root, and
    /// ending as root would hand the agent a root shell.
    #[test]
    fn the_generated_dockerfile_layers_onto_the_base_and_drops_privileges() {
        let chains = resolve_from(
            &["dotnet".to_string(), "rust".to_string()],
            &builtin_catalog(),
        )
        .unwrap();
        let df = dockerfile(&chains);

        assert!(
            df.contains(&format!("FROM {}", crate::session::IMAGE)),
            "{df}"
        );
        assert!(
            df.trim_end().ends_with("USER agent"),
            "a variant must end as the sandbox user:\n{df}"
        );
        let dir = df.find("mkdir -p /usr/local/share/hura").expect("mkdir");
        let first = df.find("ARG DOTNET_SDKS").expect("the dotnet install");
        assert!(dir < first, "the manifest dir comes first");
        assert!(
            df.contains("ARG RUST_CHANNEL"),
            "the rust install is missing"
        );
        assert!(
            !df.contains("NODE_CHANNEL"),
            "node was not asked for:\n{df}"
        );

        // The environment, in both places, after the install it belongs to.
        assert!(df.contains("    CARGO_HOME=\"/home/agent/.cargo\""), "{df}");
        assert!(
            df.contains("'set-environment -g CARGO_HOME \"/home/agent/.cargo\"'"),
            "{df}"
        );
        assert!(df.contains("    DOTNET_NOLOGO=\"1\""), "{df}");
    }

    /// Every built-in install records itself, or `hurad doctor` reads an
    /// image that looks empty and says a variant carries nothing.
    #[test]
    fn every_builtin_writes_the_manifest_the_doctor_reads() {
        for chain in builtins() {
            let install = std::iter::once(chain.install.clone())
                .chain(
                    chain
                        .files
                        .iter()
                        .map(|(_, c)| String::from_utf8_lossy(c).into_owned()),
                )
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                install.contains(MANIFEST_PATH),
                "the {} install must append to {MANIFEST_PATH}",
                chain.name
            );
            assert!(
                install.contains(&format!("printf '{} %s\\n'", chain.name)),
                "the {} install must record its own name and version",
                chain.name
            );
        }
    }

    /// The TOML a fragment lives in must not eat its line continuations, which
    /// is what a basic multi-line string does to a backslash at a line's end.
    #[test]
    fn a_builtin_install_keeps_its_line_continuations() {
        for chain in builtins() {
            if chain.install.contains("RUN set -eu;") {
                assert!(chain.install.contains("; \\\n"), "{}", chain.name);
            }
        }
    }

    #[test]
    fn registries_are_opened_for_reading() {
        let chains = resolve_from(
            &["dotnet".to_string(), "rust".to_string()],
            &builtin_catalog(),
        )
        .unwrap();
        let rules = rules(&chains);
        assert_eq!(rules.len(), 1, "{rules:#?}");
        assert_eq!(
            rules[0].resources,
            [
                "api.nuget.org:443",
                "index.crates.io:443",
                "static.crates.io:443"
            ]
        );
        assert_eq!(rules[0].methods, crate::policy::READ_METHODS);
        assert_eq!(rules[0].path.as_deref(), Some("/**"));
    }

    /// Playwright's browser downloads are read like any registry, but the
    /// Chrome for Testing bucket is a path on a host every public bucket
    /// shares, so it is a rule of its own rather than the whole host.
    #[test]
    fn a_registry_on_a_shared_host_is_opened_for_its_path_alone() {
        let chains = resolve_from(
            &["node".to_string(), "playwright".to_string()],
            &builtin_catalog(),
        )
        .unwrap();
        let rules = rules(&chains);
        assert_eq!(rules.len(), 2, "{rules:#?}");
        assert_eq!(
            rules[0].resources,
            [
                "registry.npmjs.org:443",
                "cdn.playwright.dev:443",
                "playwright.download.prss.microsoft.com:443"
            ]
        );
        assert_eq!(rules[1].resources, ["storage.googleapis.com:443"]);
        assert_eq!(
            rules[1].path.as_deref(),
            Some("/chrome-for-testing-public/**")
        );
    }

    #[test]
    fn a_registry_is_a_host_with_an_optional_port_and_path() {
        let r = parse_registry("registry.example.com:8443/npm/**").unwrap();
        assert_eq!(
            (r.host.as_str(), r.port, r.path.as_str()),
            ("registry.example.com", 8443, "/npm/**")
        );
        assert_eq!(parse_registry("pypi.org").unwrap().path, "/**");
        assert!(parse_registry("https://pypi.org").is_err());
        assert!(parse_registry("PyPI.org").is_err());
        assert!(parse_registry("pypi.org:https").is_err());
        assert!(parse_registry("").is_err());
    }

    #[test]
    fn no_toolchains_means_no_rules() {
        assert!(rules(&[]).is_empty());
    }

    /// The form arrives ticked from evidence, so the evidence has to be the
    /// shapes real repositories actually have -- including the .NET one, whose
    /// project files are a level down from the root.
    #[test]
    fn a_checkout_is_read_for_what_it_is_written_in() {
        let root = Dir::new("detect");
        let c = builtin_catalog();
        let names = |path: &Path| -> Vec<String> { labels(&detect_in(path, &c)) };
        let touch = |rel: &str| {
            root.write(rel, "");
        };

        assert!(
            names(&root.0).is_empty(),
            "an empty checkout asks for nothing"
        );

        touch("Cargo.toml");
        assert_eq!(names(&root.0), ["rust"]);

        // One level down, which is where a .NET project usually lives.
        touch("src/Thing/Thing.csproj");
        assert_eq!(names(&root.0), ["rust"], "two levels down is not looked at");
        touch("src/Thing.csproj");
        assert_eq!(names(&root.0), ["dotnet", "rust"]);

        // Build output and vendored dependencies hold every marker there is, and
        // say nothing about the repository.
        let _ = std::fs::remove_file(root.0.join("Cargo.toml"));
        let _ = std::fs::remove_file(root.0.join("src/Thing.csproj"));
        touch("node_modules/left-pad/package.json");
        touch("target/package/thing-1.0.0/Cargo.toml");
        assert!(names(&root.0).is_empty(), "output is not evidence");

        touch("package.json");
        assert_eq!(names(&root.0), ["node"]);

        // A missing directory is not an error; the picker can point at a path
        // that has since gone.
        assert!(names(&root.0.join("gone")).is_empty());

        // And your own markers count the same.
        let dir = Dir::new("detect-own");
        dir.write("go.toml", GO);
        touch("go.mod");
        assert_eq!(labels(&detect_in(&root.0, &dir.catalog())), ["go", "node"]);
    }

    /// `*.ext` must not match the extension on its own: a file literally called
    /// `.sln` is not a solution, and matching it would tick dotnet for a
    /// repository holding an editor config.
    #[test]
    fn a_marker_extension_needs_something_in_front_of_it() {
        assert!(matches("*.sln", "Thing.sln"));
        assert!(!matches("*.sln", ".sln"));
        assert!(!matches("*.sln", "sln"));
        assert!(matches("Cargo.toml", "Cargo.toml"));
        assert!(
            !matches("Cargo.toml", "cargo.toml"),
            "case matters on Linux"
        );
        assert!(!matches("Cargo.toml", "Cargo.toml.orig"));
        assert!(valid_pattern("*.sln"));
        assert!(valid_pattern(".nvmrc"));
        assert!(!valid_pattern("*"));
        assert!(!valid_pattern("src/*.csproj"));
        assert!(!valid_pattern("*sln"));
    }

    /// Run a built-in toolchain's helper script with these pin files, as its
    /// install does. `None` without a python3 to run it on, which the base
    /// image has and a machine running the tests may not.
    fn helper(
        toolchain: &str,
        script: &str,
        pins: &[(&str, &str)],
        args: &[&str],
    ) -> Option<String> {
        let chain = builtins()
            .into_iter()
            .find(|t| t.name == toolchain)
            .unwrap();
        let (_, content) = chain.files.iter().find(|(name, _)| name == script).unwrap();
        let dir = Dir::new(&format!(
            "helper-{toolchain}-{}",
            args.join("-").replace(['/', '.'], "_")
        ));
        dir.write(script, &String::from_utf8_lossy(content));
        for (path, text) in pins {
            dir.write(&format!("pins/{path}"), text);
        }
        std::fs::create_dir_all(dir.0.join("pins")).unwrap();
        let out = std::process::Command::new("python3")
            .arg("-I")
            .arg(dir.0.join(script))
            .args(
                args.iter()
                    .map(|a| a.replace("PINS", &dir.0.join("pins").display().to_string())),
            )
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "{script} {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// The SDKs a checkout's `global.json` files ask for that the installed
    /// ones do not meet, `rollForward` and all: what was `dotnet.rs`, now the
    /// dotnet toolchain's own business.
    #[test]
    fn dotnet_adds_only_the_sdks_no_installed_one_meets() {
        let pin = |version: &str, roll: &str| {
            format!(r#"{{"sdk": {{"version": "{version}", "rollForward": "{roll}"}}}}"#)
        };
        let missing = |pins: &[(&str, &str)], installed: &[&str]| {
            let mut args = vec!["PINS"];
            args.extend(installed);
            helper("dotnet", "dotnet-pins", pins, &args)
        };
        let Some(none) = missing(&[], &["10.0.403"]) else {
            return;
        };
        assert_eq!(none, "", "nothing pinned, nothing added");

        // 10.0.401 is added for its exact pin, and then meets the
        // `latestPatch` one too, so 10.0.400 is not added beside it.
        let (a, b, c, d) = (
            pin("10.0.400", "latestPatch"),
            pin("10.0.401", "disable"),
            pin("10.0.301", "disable"),
            pin("10.0.403", "disable"),
        );
        let pins = [
            ("global.json", a.as_str()),
            ("a/global.json", b.as_str()),
            ("b/global.json", c.as_str()),
            ("c/global.json", d.as_str()),
        ];
        assert_eq!(missing(&pins, &["10.0.403"]).unwrap(), "10.0.301\n10.0.401");
        assert_eq!(
            missing(&pins, &["10.0.403", "10.0.401", "10.0.301"]).unwrap(),
            ""
        );

        // How far each policy rolls forward from 10.0.403.
        for (version, roll, met) in [
            ("10.0.400", "patch", true),
            ("10.0.300", "patch", false),
            ("10.0.405", "patch", false),
            ("10.0.300", "latestFeature", true),
            ("9.0.300", "feature", false),
            ("9.0.300", "minor", false),
            ("9.0.300", "latestMajor", true),
            ("11.0.100-rc.2", "major", false),
        ] {
            let text = pin(version, roll);
            let got = missing(&[("global.json", &text)], &["10.0.403"]).unwrap();
            assert_eq!(got.is_empty(), met, "{version} with {roll}: {got:?}");
        }

        // Comments are allowed, as the `dotnet` host allows them, and a
        // missing `rollForward` is `latestPatch`.
        let commented = r#"{
          // the version CI builds with
          "msbuild-sdks": {"x": "http://example.com"},
          "sdk": { "version": "10.0.400" } /* rolls */
        }"#;
        assert_eq!(
            missing(&[("global.json", commented)], &["10.0.403"]).unwrap(),
            ""
        );
        // What reaches a command line has to be a version.
        let evil = pin("10.0.401; rm -rf /", "disable");
        assert_eq!(
            missing(&[("global.json", &evil)], &["10.0.403"]).unwrap(),
            ""
        );
        let rc = pin("11.0.100-rc.2.25502.107", "disable");
        assert_eq!(
            missing(&[("global.json", &rc)], &["10.0.403"]).unwrap(),
            "11.0.100-rc.2.25502.107"
        );
    }

    #[test]
    fn node_reads_the_release_a_checkout_pins() {
        let channel = |pins: &[(&str, &str)]| helper("node", "node-channel", pins, &["PINS"]);
        let Some(none) = channel(&[]) else {
            return;
        };
        assert_eq!(none, "lts");
        assert_eq!(channel(&[(".nvmrc", "v24.3.1\n")]).unwrap(), "24.3.1");
        assert_eq!(channel(&[(".nvmrc", "22")]).unwrap(), "22");
        assert_eq!(channel(&[(".nvmrc", "lts/Iron")]).unwrap(), "lts:iron");
        assert_eq!(channel(&[(".nvmrc", "lts/*")]).unwrap(), "lts");
        assert_eq!(channel(&[(".node-version", "node")]).unwrap(), "current");
        assert_eq!(
            channel(&[(".tool-versions", "python 3.13\nnodejs 20.11.0\n")]).unwrap(),
            "20.11.0"
        );
        // The root's wins over one a level down, and `.nvmrc` over the rest.
        assert_eq!(
            channel(&[("web/.nvmrc", "20"), (".node-version", "22")]).unwrap(),
            "22"
        );
        assert_eq!(
            channel(&[(".nvmrc", "24"), (".node-version", "22")]).unwrap(),
            "24"
        );
        // Anything else is not a release, and is not a command either.
        assert_eq!(channel(&[(".nvmrc", "$(id)")]).unwrap(), "lts");
    }

    #[test]
    fn rust_reads_the_channel_a_checkout_pins() {
        let channel =
            |pins: &[(&str, &str)]| helper("rust", "rust-dist", pins, &["channel", "PINS"]);
        let Some(none) = channel(&[]) else {
            return;
        };
        assert_eq!(none, "stable");
        let toml = "[toolchain]\nchannel = \"1.85.0\"\ncomponents = [\"rustfmt\"]\n";
        assert_eq!(channel(&[("rust-toolchain.toml", toml)]).unwrap(), "1.85.0");
        assert_eq!(
            channel(&[("rust-toolchain", "nightly-2026-01-15\n")]).unwrap(),
            "nightly-2026-01-15"
        );
        assert_eq!(
            channel(&[("rust-toolchain", "1.85-x86_64-unknown-linux-gnu")]).unwrap(),
            "1.85"
        );
        assert_eq!(
            channel(&[(".tool-versions", "rust 1.86.0\n")]).unwrap(),
            "1.86.0"
        );
        assert_eq!(
            channel(&[
                ("crates/x/rust-toolchain", "beta"),
                ("rust-toolchain.toml", toml)
            ])
            .unwrap(),
            "1.85.0"
        );
        assert_eq!(channel(&[("rust-toolchain", "$(id)")]).unwrap(), "stable");

        let manifest = |c: &str| helper("rust", "rust-dist", &[], &["manifest", c]).unwrap();
        assert_eq!(
            manifest("1.85"),
            "https://static.rust-lang.org/dist/channel-rust-1.85.toml"
        );
        assert_eq!(
            manifest("nightly-2026-01-15"),
            "https://static.rust-lang.org/dist/2026-01-15/channel-rust-nightly.toml"
        );

        let dir = Dir::new("rust-manifest");
        dir.write(
            "channel.toml",
            "[pkg.rust]\nversion = \"1.86.0-nightly (2b4694a69 2026-01-14)\"\n\
             [pkg.rust.target.x86_64-unknown-linux-gnu]\navailable = true\n\
             url = \"https://static.rust-lang.org/x.tar.gz\"\nhash = \"abc\"\n",
        );
        let path = dir.0.join("channel.toml").display().to_string();
        assert_eq!(
            helper(
                "rust",
                "rust-dist",
                &[],
                &["target", &path, "x86_64-unknown-linux-gnu"]
            )
            .unwrap(),
            "1.86.0-nightly https://static.rust-lang.org/x.tar.gz abc"
        );
    }

    /// A path in a commit's tree is in reach exactly when `walk` would have
    /// visited the same file on disk.
    #[test]
    fn a_path_in_a_tree_is_in_reach_where_walk_would_go() {
        assert!(in_reach("global.json"));
        assert!(in_reach("Charts/global.json"));
        // A hidden file is visited; only hidden directories are skipped.
        assert!(in_reach(".env"));
        assert!(!in_reach("a/b/global.json"));
        assert!(!in_reach("node_modules/global.json"));
        assert!(!in_reach(".github/global.json"));
    }
}
