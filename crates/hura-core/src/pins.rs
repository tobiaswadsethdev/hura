//! The files a checkout pins its toolchains' versions in, as the sandbox's
//! clone will have them.
//!
//! A toolchain names the files that say which version a checkout wants
//! (`global.json`, `rust-toolchain.toml`, `.nvmrc`), and its install reads them
//! at build time; see [`crate::toolchain`]. What this module answers is which
//! files, and with what in them: the ones at the tip of the branch the sandbox
//! will clone, read through a local checkout of the session's remote, fetched
//! first. A checkout's working copy is what the sandbox does *not* get, and one
//! that had fallen behind its remote once pinned a .NET SDK the remote had
//! already moved on from, so every session was missing the one its clone named.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::repos;
use crate::toolchain::{self, PinFile};

/// The most of one file handed to a build. A pin file is a line or a short
/// document; one bigger than this is not one, and the build context is not
/// the place for it.
const MAX_SIZE: usize = 256 * 1024;

/// The pin files matching `patterns` in the commit a sandbox on `remote` will
/// clone: the tip of `branch` there, or of the remote's default branch when it
/// is `None`. Nothing when there are no patterns, so a session whose
/// toolchains pin nothing fetches nothing.
///
/// Read through a checkout on this machine whose `origin` is `remote`, after
/// fetching that one branch into it, the same fetch a worktree session makes
/// before it branches: a remote-tracking ref moves, and no branch of the
/// person's own does. Without the fetch the answer is whatever the checkout
/// last pulled, and with it the answer is the clone's.
///
/// Only when no checkout can name that commit (offline and never fetched, or a
/// checkout with no `origin/HEAD` to say which branch is the default) are the
/// working copies read instead, every one of them, the first to have a path
/// winning, since a repository checked out twice is usually two branches of it
/// and either may be what the session is for.
pub fn read(
    remote: &str,
    branch: Option<&str>,
    roots: &[repos::Root],
    patterns: &[String],
) -> Vec<PinFile> {
    if patterns.is_empty() {
        return Vec::new();
    }
    let checkouts: Vec<PathBuf> = repos::discover_in(roots)
        .into_iter()
        .filter(|r| r.origin.as_deref().is_some_and(|o| same_remote(o, remote)))
        .map(|r| r.path)
        .collect();
    if let Some(found) = checkouts
        .iter()
        .find_map(|c| on_remote(c, branch, patterns))
    {
        return found;
    }
    let mut found: Vec<PinFile> = Vec::new();
    for checkout in checkouts {
        for pin in in_working_copy(&checkout, patterns) {
            if !found.iter().any(|f| f.path == pin.path) {
                found.push(pin);
            }
        }
    }
    found
}

fn wanted(patterns: &[String], path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    toolchain::in_reach(path) && patterns.iter().any(|p| toolchain::matches(p, name))
}

/// The pin files in a checkout's working copy: its root and one level under
/// it, where [`toolchain::detect`] looks for what it is written in.
fn in_working_copy(root: &Path, patterns: &[String]) -> Vec<PinFile> {
    let mut found: Vec<PinFile> = Vec::new();
    toolchain::walk(root, |path, _| {
        let Ok(rel) = path.strip_prefix(root) else {
            return;
        };
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if !wanted(patterns, &rel) {
            return;
        }
        if let Ok(content) = std::fs::read(path)
            && content.len() <= MAX_SIZE
        {
            found.push(PinFile { path: rel, content });
        }
    });
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// The pin files at the tip of `branch` on `checkout`'s `origin`, or of its
/// default branch, read from the commit after fetching it. `None` when the
/// checkout cannot name that commit, fetched or not.
///
/// The fetch is best effort: offline, the remote-tracking ref as last fetched
/// is still a better guess at the remote than the working copy. Never a prompt,
/// since nobody is watching it, and named in full rather than left to the
/// configured refspec, so a single-branch clone fetches the branch all the same.
fn on_remote(checkout: &Path, branch: Option<&str>, patterns: &[String]) -> Option<Vec<PinFile>> {
    let git = |args: &[&str]| -> Option<Vec<u8>> {
        let out = crate::host::command("git")
            .arg("-C")
            .arg(checkout)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        out.status.success().then_some(out.stdout)
    };
    let text = |args: &[&str]| git(args).map(|b| String::from_utf8_lossy(&b).into_owned());
    let branch = match branch {
        Some(b) => b.to_string(),
        None => text(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])?
            .trim()
            .strip_prefix("refs/remotes/origin/")?
            .to_string(),
    };
    let tracking = format!("refs/remotes/origin/{branch}");
    let _ = git(&[
        "fetch",
        "--quiet",
        "--no-tags",
        "origin",
        &format!("+refs/heads/{branch}:{tracking}"),
    ]);
    let commit = text(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{tracking}^{{commit}}"),
    ])?;
    let commit = commit.trim();
    let listing = text(&["ls-tree", "-r", "-z", "--long", commit])?;
    let mut found: Vec<PinFile> = Vec::new();
    for entry in listing.split('\0') {
        // `<mode> blob <object> <size>\t<path>`
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        let size = meta
            .split_whitespace()
            .nth(3)
            .and_then(|s| s.parse::<usize>().ok());
        if !meta.contains(" blob ") || !wanted(patterns, path) || size.is_none_or(|s| s > MAX_SIZE)
        {
            continue;
        }
        if let Some(content) = git(&["show", &format!("{commit}:{path}")]) {
            found.push(PinFile {
                path: path.to_string(),
                content,
            });
        }
    }
    Some(found)
}

/// Whether two remote URLs name one repository: alike once the scheme, any
/// user in front of the host, a trailing `.git` and a trailing slash are gone.
/// Azure DevOps puts the organisation in front of the host in the URL it hands
/// out to clone with, and a URL typed by hand usually leaves it off.
fn same_remote(a: &str, b: &str) -> bool {
    fn bare(url: &str) -> String {
        let url = url.trim();
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        format!("{}/{path}", host.to_ascii_lowercase())
    }
    bare(a) == bare(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patterns(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    fn said(found: &[PinFile]) -> Vec<String> {
        found
            .iter()
            .map(|f| format!("{}={}", f.path, String::from_utf8_lossy(&f.content)))
            .collect()
    }

    #[test]
    fn a_remote_is_recognised_however_it_is_written() {
        let azure = "https://org@dev.azure.com/org/Project/_git/Service";
        assert!(same_remote(
            azure,
            "https://dev.azure.com/org/Project/_git/Service"
        ));
        assert!(same_remote(
            azure,
            "https://dev.azure.com/org/Project/_git/Service/"
        ));
        assert!(same_remote(
            "https://github.com/o/r.git",
            "https://GitHub.com/o/r"
        ));
        assert!(!same_remote(
            azure,
            "https://dev.azure.com/org/Project/_git/Admin"
        ));
    }

    #[test]
    fn a_working_copy_is_read_where_its_projects_are() {
        let root = std::env::temp_dir().join(format!("hura-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |rel: &str, text: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("global.json", "a");
        write("Charts/global.json", "b");
        write(".nvmrc", "24");
        // Dependencies and output are not the repository.
        write("node_modules/thing/global.json", "c");
        write("a/b/global.json", "d");
        // Nor is a file no toolchain asked for.
        write("Cargo.toml", "e");

        let got = in_working_copy(&root, &patterns(&["global.json", ".nvmrc"]));
        assert_eq!(
            said(&got),
            [".nvmrc=24", "Charts/global.json=b", "global.json=a"]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A checkout that has fallen behind its remote reads the remote's pins,
    /// the ones the sandbox's clone will have, and is not moved to do it. Run
    /// against real git, because what a clone gets is git's answer and not this
    /// module's.
    #[test]
    fn a_checkout_behind_its_remote_reads_the_pins_the_clone_will_have() {
        let tmp = std::env::temp_dir().join(format!("hura-remote-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let git = |cwd: &Path, args: &[&str]| -> String {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(cwd)
                .output()
                .expect("git");
            assert!(
                out.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let write = |dir: &Path, rel: &str, text: &str| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let wanted = patterns(&["global.json", "rust-toolchain.toml"]);

        // The remote, and somebody else's repository pushing to it.
        let remote = tmp.join("remote.git");
        let url = remote.to_string_lossy().into_owned();
        git(&tmp, &["init", "-q", "--bare", "-b", "main", &url]);
        let upstream = tmp.join("upstream");
        std::fs::create_dir_all(&upstream).unwrap();
        git(&upstream, &["init", "-q", "-b", "main"]);
        git(&upstream, &["remote", "add", "origin", &url]);
        write(&upstream, "global.json", "10.0.403");
        write(&upstream, "Charts/global.json", "10.0.202");
        write(&upstream, "README.md", "not a pin");
        git(&upstream, &["add", "."]);
        git(&upstream, &["commit", "-q", "-m", "pin"]);
        git(&upstream, &["push", "-q", "origin", "main"]);

        // The checkout on this machine, cloned then and not pulled since.
        let dev = tmp.join("dev");
        std::fs::create_dir_all(&dev).unwrap();
        git(&dev, &["clone", "-q", &url, "Service"]);
        let checkout = dev.join("Service");
        let main_before = git(&checkout, &["rev-parse", "main"]);
        let roots = [repos::Root {
            path: dev.clone(),
            depth: 1,
        }];

        // The remote moves on, and grows a branch with a pin of its own.
        write(&upstream, "global.json", "10.0.404");
        write(&upstream, "rust-toolchain.toml", "1.85.0");
        git(&upstream, &["add", "."]);
        git(&upstream, &["commit", "-q", "-m", "newer sdk"]);
        git(&upstream, &["push", "-q", "origin", "main"]);
        git(&upstream, &["switch", "-q", "-c", "release/9"]);
        write(&upstream, "global.json", "9.0.300");
        git(&upstream, &["commit", "-q", "-am", "the older line"]);
        git(&upstream, &["push", "-q", "origin", "release/9"]);

        let newest = [
            "Charts/global.json=10.0.202",
            "global.json=10.0.404",
            "rust-toolchain.toml=1.85.0",
        ];
        // The default branch, named or not, is the remote's newest.
        let mut got = said(&read(&url, None, &roots, &wanted));
        got.sort();
        assert_eq!(got, newest);
        let mut got = said(&read(&url, Some("main"), &roots, &wanted));
        got.sort();
        assert_eq!(got, newest);
        // A base the checkout has never seen is fetched too.
        let mut got = said(&read(&url, Some("release/9"), &roots, &wanted));
        got.sort();
        assert_eq!(
            got,
            [
                "Charts/global.json=10.0.202",
                "global.json=9.0.300",
                "rust-toolchain.toml=1.85.0"
            ]
        );
        // A branch the remote does not have leaves only the working copy.
        assert_eq!(
            said(&read(&url, Some("gone"), &roots, &wanted)),
            ["Charts/global.json=10.0.202", "global.json=10.0.403"]
        );
        // And asking for nothing reads nothing.
        assert!(read(&url, None, &roots, &[]).is_empty());

        // Nothing of the person's own moved: their branch, and the file they
        // see, are where they left them.
        assert_eq!(git(&checkout, &["rev-parse", "main"]), main_before);
        assert_eq!(
            std::fs::read_to_string(checkout.join("global.json")).unwrap(),
            "10.0.403"
        );
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
