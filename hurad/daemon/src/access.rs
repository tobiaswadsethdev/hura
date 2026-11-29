//! What macOS lets `hurad` do, and asking it for more.
//!
//! On a Mac every agent runs under `hurad`: the LaunchAgent starts it, it
//! starts the tmux servers, and claude and its shells run in those. macOS
//! asks the process responsible for a chain like that -- `hurad` -- whether
//! it may read Downloads, record the screen or click in another app, and with
//! nobody at a window to answer, the command that asked waits for good. So
//! the grants are made once, to `hurad`, ahead of time:
//!
//! - **Full Disk Access**, which takes in Downloads, Desktop and Documents
//!   and every other folder macOS guards, so no folder prompt can hold up a
//!   session. There is no prompt for it; it is added in System Settings.
//! - **Screen Recording**, for an agent taking a screenshot of an app.
//! - **Accessibility**, for an agent clicking or typing in one.
//!
//! A grant is kept against the binary's signature. A release signed with a
//! Developer ID keeps it from one version to the next; an ad-hoc signed
//! binary, which is what `cargo build` makes, is a stranger to macOS again
//! after every update, and is said to be one here.
//!
//! The checks have to be made *by* `hurad`, not by whatever ran it: `hurad
//! doctor` typed in Terminal would otherwise be answered with Terminal's
//! grants, since Terminal is responsible for what runs in it. So both the
//! check and the asking run in a child spawned to be responsible for itself
//! (`responsibility_spawnattrs_setdisclaim`, as Chromium and LLDB spawn
//! theirs), which answers through its exit status.

use hura_core::doctor::Check;

/// What `hurad doctor` adds on a Mac: the signature, and each grant.
pub fn checks() -> Vec<Check> {
    imp::checks()
}

/// `hurad grant`: ask for what is missing, and open System Settings where
/// asking is not possible.
pub fn grant() -> Result<(), String> {
    imp::grant()
}

/// `hurad access-probe`, the child that checks (and with `request`, asks)
/// as `hurad` itself. Exits with [`PROBED`] plus a bit for each grant held.
pub fn probe(request: bool) -> ! {
    imp::probe(request)
}

/// Marks an exit status as the probe's answer rather than a crash or an
/// argument error, which have statuses of their own.
#[cfg(target_os = "macos")]
const PROBED: i32 = 64;
const FULL_DISK: i32 = 1;
const SCREEN: i32 = 2;
const ACCESSIBILITY: i32 = 4;

/// Each grant: its bit, the name doctor gives it, what it is for, the System
/// Settings pane it is changed in, and that list's name there.
const GRANTS: [(i32, &str, &str, &str, &str); 3] = [
    (
        FULL_DISK,
        "full disk",
        "reading Downloads, Desktop and Documents without a prompt nobody sees",
        "Privacy_AllFiles",
        "Full Disk Access",
    ),
    (
        SCREEN,
        "screen",
        "screenshots of other apps",
        "Privacy_ScreenCapture",
        "Screen & System Audio Recording",
    ),
    (
        ACCESSIBILITY,
        "accessibility",
        "clicking and typing in other apps",
        "Privacy_Accessibility",
        // Renamed in macOS 27; the pane's address is the same.
        "Accessibility (Device Control and Data Access on macOS 27)",
    ),
];

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    pub fn checks() -> Vec<Check> {
        Vec::new()
    }

    pub fn grant() -> Result<(), String> {
        let _ = (FULL_DISK, SCREEN, ACCESSIBILITY, GRANTS);
        println!("nothing to grant: only macOS asks before a program reads a folder or the screen");
        Ok(())
    }

    pub fn probe(_request: bool) -> ! {
        std::process::exit(2)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;

    use std::ffi::{CString, c_void};
    use std::path::{Path, PathBuf};
    use std::process::Command;

    type CFTypeRef = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: CFTypeRef;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFDictionaryCreate(
            allocator: CFTypeRef,
            keys: *const CFTypeRef,
            values: *const CFTypeRef,
            count: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFTypeRef;
        fn CFRelease(cf: CFTypeRef);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> u8;
        fn CGRequestScreenCaptureAccess() -> u8;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        static kAXTrustedCheckOptionPrompt: CFTypeRef;
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
    }

    // In libSystem since macOS 10.14, and not in a public header.
    unsafe extern "C" {
        fn responsibility_spawnattrs_setdisclaim(
            attrs: *mut libc::posix_spawnattr_t,
            disclaim: libc::c_int,
        ) -> libc::c_int;
    }

    pub fn checks() -> Vec<Check> {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hurad"));
        let mut checks = vec![signature(&exe)];
        match spawn_probe(&exe, false) {
            Ok(held) => checks.extend(GRANTS.iter().map(|&(bit, name, what, _, _)| {
                if held & bit != 0 {
                    Check::ok(name, format!("granted to {}", exe.display()))
                } else {
                    Check::warn(
                        name,
                        format!("not granted to {}; needed for {what}", exe.display()),
                        // An entry made for an earlier, ad-hoc signed hurad
                        // names that build's hash, and switching it on again
                        // does not change that: measured on macOS 27, where
                        // tccd logs "Failed to match existing code
                        // requirement" and denies. Only a new entry is made
                        // against the signature.
                        "hurad grant; if hurad is already in the list, remove it with - and add it again",
                    )
                }
            })),
            Err(e) => checks.push(Check::warn("permissions", e, "run `hurad doctor` again")),
        }
        checks
    }

    /// Whether a grant made now outlives the next update.
    fn signature(exe: &Path) -> Check {
        let out = Command::new("codesign").arg("-dvv").arg(exe).output();
        // codesign describes a signature on stderr.
        let text = match &out {
            Ok(o) => String::from_utf8_lossy(&o.stderr).into_owned(),
            Err(e) => {
                return Check::warn(
                    "signature",
                    format!("codesign: {e}"),
                    "install Xcode's command line tools",
                );
            }
        };
        let team = text
            .lines()
            .find_map(|l| l.strip_prefix("TeamIdentifier="))
            .filter(|t| *t != "not set");
        match team {
            Some(team) => Check::ok(
                "signature",
                format!("signed by team {team}, so a grant outlives an update"),
            ),
            None => Check::warn(
                "signature",
                "ad-hoc signed, so macOS forgets every grant at the next update",
                "install a release with `hurad update` or install.sh; a build of your own has to be granted again each time",
            ),
        }
    }

    pub fn grant() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("where this binary is: {e}"))?;
        // Asking shows macOS's own prompts for what can be prompted for, as
        // `hurad`; the answer is read again after, from System Settings.
        spawn_probe(&exe, true)?;
        let held = spawn_probe(&exe, false)?;
        let missing: Vec<_> = GRANTS.iter().filter(|g| held & g.0 == 0).collect();
        if missing.is_empty() {
            println!("hurad has every permission it asks for: {}", exe.display());
            return Ok(());
        }
        println!(
            "Add {} in System Settings > Privacy & Security, under each of:",
            exe.display()
        );
        for &&(_, _, what, _, list) in &missing {
            println!("  {list}\n      for {what}");
        }
        println!(
            "\nIf hurad is in a list already, select it and remove it with -, then add it again:\n\
             an entry made for an earlier hurad is tied to that build, and turning it on does\n\
             nothing for this one. The + under a list adds a program: press Cmd-Shift-G in the\n\
             file dialog and paste the path above. If a list is not where this says, search\n\
             System Settings for its name.\n\n\
             Opening each pane now. Run `hurad doctor` after to see what took. A session\n\
             started before a grant may need starting again to be given it."
        );
        for &&(_, _, _, pane, _) in &missing {
            let _ = Command::new("open")
                .arg(format!(
                    "x-apple.systempreferences:com.apple.preference.security?{pane}"
                ))
                .status();
        }
        Ok(())
    }

    pub fn probe(request: bool) -> ! {
        if request {
            // SAFETY: plain calls; the dictionary is made from CF's own
            // constants and released after use.
            unsafe {
                CGRequestScreenCaptureAccess();
                let keys = [kAXTrustedCheckOptionPrompt];
                let values = [kCFBooleanTrue];
                let options = CFDictionaryCreate(
                    std::ptr::null(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    1,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                AXIsProcessTrustedWithOptions(options);
                if !options.is_null() {
                    CFRelease(options);
                }
            }
        }
        let mut held = 0;
        if full_disk() {
            held |= FULL_DISK;
        }
        // SAFETY: neither takes arguments or prompts.
        if unsafe { CGPreflightScreenCaptureAccess() } != 0 {
            held |= SCREEN;
        }
        if unsafe { AXIsProcessTrusted() } != 0 {
            held |= ACCESSIBILITY;
        }
        std::process::exit(PROBED + held)
    }

    /// Places that open only with Full Disk Access, where trying asks nobody
    /// -- unlike a look in Downloads, which is the prompt this is about. More
    /// than one, because they come and go between releases: macOS 27 has no
    /// per-user TCC database at all, and the probe that read only that one
    /// said "not granted" to a hurad that had it. Granted when any that is
    /// there opens.
    fn full_disk() -> bool {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let places = [
            PathBuf::from("/Library/Application Support/com.apple.TCC/TCC.db"),
            home.join("Library/Application Support/com.apple.TCC/TCC.db"),
            home.join("Library/Safari"),
            home.join("Library/Mail"),
        ];
        places.iter().any(|p| {
            if p.is_dir() {
                std::fs::read_dir(p).is_ok()
            } else {
                std::fs::File::open(p).is_ok()
            }
        })
    }

    /// Run `hurad access-probe` responsible for itself, and read its answer.
    fn spawn_probe(exe: &Path, request: bool) -> Result<i32, String> {
        let program = CString::new(exe.as_os_str().as_encoded_bytes())
            .map_err(|_| "this binary's path has a NUL in it".to_string())?;
        let mut args = vec![program.clone(), CString::new("access-probe").unwrap()];
        if request {
            args.push(CString::new("--request").unwrap());
        }
        let mut argv: Vec<*mut libc::c_char> = args.iter().map(|a| a.as_ptr().cast_mut()).collect();
        argv.push(std::ptr::null_mut());

        // SAFETY: the attributes are initialised before use and destroyed
        // after; argv is NULL-terminated and outlives the call; the
        // environment is this process's own.
        let status = unsafe {
            let mut attrs: libc::posix_spawnattr_t = std::ptr::null_mut();
            if libc::posix_spawnattr_init(&mut attrs) != 0 {
                return Err("posix_spawnattr_init failed".into());
            }
            responsibility_spawnattrs_setdisclaim(&mut attrs, 1);
            let mut pid: libc::pid_t = 0;
            let spawned = libc::posix_spawn(
                &mut pid,
                program.as_ptr(),
                std::ptr::null(),
                &attrs,
                argv.as_ptr(),
                *libc::_NSGetEnviron(),
            );
            libc::posix_spawnattr_destroy(&mut attrs);
            if spawned != 0 {
                return Err(format!(
                    "starting the permission check: {}",
                    std::io::Error::from_raw_os_error(spawned)
                ));
            }
            let mut status = 0;
            if libc::waitpid(pid, &mut status, 0) < 0 {
                return Err(format!(
                    "waiting on the permission check: {}",
                    std::io::Error::last_os_error()
                ));
            }
            status
        };
        let code = libc::WIFEXITED(status).then(|| libc::WEXITSTATUS(status));
        match code {
            Some(c) if (PROBED..PROBED + 8).contains(&c) => Ok(c - PROBED),
            _ => Err(format!(
                "the permission check ended without an answer ({status})"
            )),
        }
    }
}
