//! What a build leaves in a worktree, and clearing it from one that sleeps.
//!
//! A worktree that has been built is mostly not work. Measured on a .NET
//! repository, 20 of its 21 GB were `bin` and `obj`, and a hundred settled
//! worktrees filled a disk with what one build command makes again. So a
//! worktree session that has been asleep for a while has these cleared, and
//! the source, the commits and whatever is uncommitted stay as they are.
//!
//! **Only what is certain to come back.** A directory goes when git ignores
//! all of it *and* it is recognisably a build's:
//!
//! * `node_modules`;
//! * `target`, with the `CACHEDIR.TAG` Cargo puts in its own;
//! * `bin` and `obj`, beside a .NET project file.
//!
//! Anything else git ignores is left, because ignored is not the same as
//! disposable: a `.env`, a local settings file and a database are ignored too.
//!
//! **Moved aside, then deleted.** Deleting gigabytes takes a while, and the
//! session may be opened in the middle of it. A rename does not, so an agent
//! that wakes finds a build that is there or one that is not, never half of
//! one.

use std::io;
use std::path::{Path, PathBuf};

use crate::host;

/// Clear the build output out of the worktree at `dir`, by way of `aside`: a
/// directory of this module's own, on the same disk, which is deleted. Answers
/// how many directories went.
///
/// `stop` is asked before each one is moved, for a session opened meanwhile.
pub fn clear(dir: &Path, aside: &Path, stop: &dyn Fn() -> bool) -> io::Result<usize> {
    // What an earlier one had moved and not deleted when the server stopped.
    remove_aside(aside)?;
    let found = outputs(dir)?;
    if found.is_empty() {
        return Ok(0);
    }
    std::fs::create_dir_all(aside)?;
    let mut moved = 0;
    let mut failed = None;
    for path in found {
        if stop() {
            break;
        }
        match std::fs::rename(&path, aside.join(moved.to_string())) {
            Ok(()) => moved += 1,
            // The rest are still worth having.
            Err(e) => failed = Some(e),
        }
    }
    remove_aside(aside)?;
    match failed {
        Some(e) if moved == 0 => Err(e),
        _ => Ok(moved),
    }
}

fn remove_aside(aside: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(aside) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The directories in the worktree at `dir` that a build made and would make
/// again.
///
/// None for anything but a linked worktree, whose `.git` is a file: a
/// person's own checkout is never cleared, and without a `.git` at all git
/// would answer for whatever repository is above.
fn outputs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.join(".git").is_file() {
        return Ok(Vec::new());
    }
    // `--directory` names a directory only when nothing in it is tracked, and
    // does not look inside it.
    let out = host::command("git")
        .env("PATH", host::search_path())
        .arg("-C")
        .arg(dir)
        .args([
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ])
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .split('\0')
        // A directory is named with a `/` after it; a link to one is not.
        .filter_map(|p| p.strip_suffix('/'))
        .map(|p| dir.join(p))
        .filter(|p| is_output(p))
        .collect())
}

fn is_output(path: &Path) -> bool {
    match path.file_name().and_then(|n| n.to_str()) {
        Some("node_modules") => true,
        Some("target") => path.join("CACHEDIR.TAG").is_file(),
        Some("bin" | "obj") => path.parent().is_some_and(has_dotnet_project),
        _ => false,
    }
}

fn has_dotnet_project(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            Path::new(&e.file_name())
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| matches!(x, "csproj" | "fsproj" | "vbproj"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let out = host::command("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn write(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    /// A checkout with a linked worktree, both built.
    fn built(tag: &str) -> (PathBuf, PathBuf) {
        let tmp = std::env::temp_dir().join(format!("hura-builds-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let main = tmp.join("main");
        write(main.join("app/App.csproj"));
        write(main.join("tools/bin/run.sh"));
        std::fs::write(
            main.join(".gitignore"),
            "node_modules/\ntarget/\nbin/\nobj/\n.env\n",
        )
        .unwrap();
        git(&main, &["init", "-q"]);
        git(&main, &["add", "-A"]);
        git(&main, &["add", "-f", "tools/bin/run.sh"]);
        git(&main, &["commit", "-qm", "one"]);
        let tree = tmp.join("tree");
        git(
            &main,
            &["worktree", "add", "-q", tree.to_str().unwrap(), "-b", "b"],
        );
        for root in [&main, &tree] {
            for made in [
                "app/bin/Debug/App.dll",
                "app/obj/a.json",
                "web/node_modules/left/index.js",
                "target/CACHEDIR.TAG",
                "target/debug/app",
                // Ignored, and nobody's build.
                "scripts/bin/mine.sh",
                "dbt/target/manifest.json",
                ".env",
                // Work not committed yet.
                "app/New.cs",
            ] {
                write(root.join(made));
            }
        }
        (tmp, tree)
    }

    #[test]
    fn only_what_a_build_makes_again_is_cleared() {
        let (tmp, tree) = built("clear");
        let aside = tmp.join("aside");
        // Left by a server that stopped in the middle.
        write(aside.join("0/old"));

        assert_eq!(clear(&tree, &aside, &|| false).unwrap(), 4);
        for gone in ["app/bin", "app/obj", "web/node_modules", "target"] {
            assert!(!tree.join(gone).exists(), "{gone} is still there");
        }
        for kept in [
            "app/App.csproj",
            "app/New.cs",
            "tools/bin/run.sh",
            "scripts/bin/mine.sh",
            "dbt/target/manifest.json",
            ".env",
        ] {
            assert!(tree.join(kept).exists(), "{kept} went");
        }
        assert!(!aside.exists());
        assert_eq!(clear(&tree, &aside, &|| false).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_checkout_of_ones_own_is_never_cleared() {
        let (tmp, _) = built("main");
        let main = tmp.join("main");
        assert_eq!(clear(&main, &tmp.join("aside"), &|| false).unwrap(), 0);
        assert!(main.join("target/debug/app").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_session_opened_meanwhile_keeps_the_rest() {
        let (tmp, tree) = built("stop");
        assert_eq!(clear(&tree, &tmp.join("aside"), &|| true).unwrap(), 0);
        assert!(tree.join("app/bin/Debug/App.dll").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A linked `node_modules` is another checkout's.
    #[cfg(unix)]
    #[test]
    fn a_link_is_left() {
        let (tmp, tree) = built("link");
        let link = tree.join("app/node_modules");
        std::os::unix::fs::symlink(tmp.join("main/web/node_modules"), &link).unwrap();
        clear(&tree, &tmp.join("aside"), &|| false).unwrap();
        assert!(link.symlink_metadata().is_ok());
        assert!(tmp.join("main/web/node_modules/left/index.js").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
