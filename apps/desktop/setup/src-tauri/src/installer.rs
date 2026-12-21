//! The NSIS installer this setup carries, and what it needs to know about the
//! machine before running it.
//!
//! Windows only. Elsewhere the window still builds and opens, which is what
//! working on its page needs, and says it cannot install there.

use std::io;
use std::path::PathBuf;

pub const PRODUCT: &str = env!("HURA_PRODUCT");
pub const VERSION: &str = env!("HURA_VERSION");
pub const BINARY: &str = env!("HURA_BINARY");

/// The NSIS installer, or nothing in a build made without one.
static PAYLOAD: &[u8] = include_bytes!(env!("HURA_SETUP_PAYLOAD"));

pub struct Install {
    pub location: PathBuf,
    pub version: Option<String>,
}

/// An update the installed app's updater started this setup for. It runs
/// whatever installer it fetched as `<it> /P /UPDATE /R /ARGS <the app's
/// arguments>`: `/P` for a progress bar and nothing to click, `/R` to start
/// the app again afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Update {
    /// Whether the installer starts the app again when it is done.
    pub restart: bool,
}

/// The update `arguments` ask for, if they are the updater's and want
/// something on screen. `/S` wants nothing on screen, and arguments without
/// `/UPDATE` are a script's: both go to the NSIS installer as they are.
///
/// Only the installer's own options count, the ones before `/ARGS`. What
/// follows it are the app's arguments, which the updater quotes whenever one
/// holds a `/`. NSIS reads its options without regard to case, and so does
/// this.
fn update_from(arguments: &str) -> Option<Update> {
    let options: Vec<&str> = arguments
        .split_whitespace()
        .take_while(|o| !o.eq_ignore_ascii_case("/ARGS"))
        .collect();
    let has = |wanted: &str| options.iter().any(|o| o.eq_ignore_ascii_case(wanted));
    (has("/UPDATE") && !has("/S")).then(|| Update { restart: has("/R") })
}

/// A folder of this run's own under %TEMP%. Made fresh rather than reused, so
/// nothing put there beforehand is run.
pub fn scratch() -> io::Result<PathBuf> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    for n in 0..100 {
        let dir = base.join(format!("hura-setup-{pid}-{n}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free folder under %TEMP%"))
}

/// Removes what earlier runs left under %TEMP%: the folders `scratch` made
/// for a setup that is no longer running. One that is still running keeps
/// its own.
pub fn sweep() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let me = std::process::id();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(scratch_owner) else {
            continue;
        };
        if pid != me && !alive(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The process a folder `scratch` made belongs to, from its name.
fn scratch_owner(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix("hura-setup-")?.split_once('-')?;
    n.parse::<u32>().ok()?;
    pid.parse().ok()
}

/// A command line without the program's name at its head: what follows it,
/// from the first thing that is not a space or a tab. The name is split off
/// by the rule Windows itself uses for it, to the closing quote if it opens
/// with one and otherwise to the first space or tab, with no escapes either
/// way. Everything after is left exactly as it was.
#[cfg_attr(not(windows), allow(dead_code))]
fn after_program(line: &[u16]) -> &[u16] {
    let (quote, space, tab) = (b'"' as u16, b' ' as u16, b'\t' as u16);
    let end = if line.first() == Some(&quote) {
        line[1..]
            .iter()
            .position(|&c| c == quote)
            .map_or(line.len(), |n| n + 2)
    } else {
        line.iter()
            .position(|&c| c == space || c == tab)
            .unwrap_or(line.len())
    };
    let rest = &line[end..];
    let start = rest
        .iter()
        .position(|&c| c != space && c != tab)
        .unwrap_or(rest.len());
    &rest[start..]
}

/// The installer written out to run, and removed again when dropped.
#[cfg_attr(not(windows), allow(dead_code))]
struct Unpacked {
    dir: PathBuf,
    exe: PathBuf,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Unpacked {
    fn new() -> io::Result<Self> {
        if PAYLOAD.is_empty() {
            return Err(io::Error::other(
                "this build of the setup carries no installer",
            ));
        }
        let dir = scratch()?;
        let exe = dir.join(format!("{PRODUCT}_{VERSION}_x64-setup.exe"));
        std::fs::write(&exe, PAYLOAD)?;
        Ok(Self { dir, exe })
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Why this setup cannot install, when it cannot.
pub fn unavailable() -> Option<String> {
    if !cfg!(windows) {
        Some("This setup installs on Windows.".into())
    } else if PAYLOAD.is_empty() {
        Some("This build of the setup carries no installer.".into())
    } else {
        None
    }
}

#[cfg(windows)]
pub use windows::*;

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{BINARY, Install, PRODUCT, Unpacked, Update};

    /// What follows the program's name on the command line, exactly as it was
    /// typed. Not `args_os`: NSIS reads its own command line, and `/D=` takes a
    /// path with spaces in it unquoted, which splitting into arguments and
    /// quoting them again would break.
    fn arguments() -> OsString {
        use windows_sys::Win32::System::Environment::GetCommandLineW;
        // SAFETY: the process's command line, which lives as long as it does
        // and ends in a NUL.
        let line = unsafe {
            let p = GetCommandLineW();
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(p, len)
        };
        OsString::from_wide(super::after_program(line))
    }

    pub fn has_arguments() -> bool {
        !arguments().is_empty()
    }

    /// The update the app's updater started this setup for, if it did.
    pub fn requested_update() -> Option<Update> {
        super::update_from(&arguments().to_string_lossy())
    }

    /// Whether a process is running. One that cannot be asked about counts
    /// as running, so that nothing of its is removed.
    pub(super) fn alive(pid: u32) -> bool {
        use windows_sys::Win32::Foundation::{
            CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE,
        };
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        // SAFETY: a handle opened, read and closed here.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                // No process with that id at all; anything else (access
                // denied) means there is one.
                return GetLastError() != ERROR_INVALID_PARAMETER;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(process, &mut code) != 0;
            CloseHandle(process);
            !ok || code == STILL_ACTIVE as u32
        }
    }

    /// Runs the NSIS installer and returns its exit code: with this setup's
    /// own arguments when `pass_arguments`, and otherwise bare, so that it
    /// shows its own pages.
    pub fn hand_over(pass_arguments: bool) -> i32 {
        let unpacked = match Unpacked::new() {
            Ok(u) => u,
            Err(e) => {
                eprintln!("{PRODUCT} setup: {e}");
                return 1;
            }
        };
        let mut command = Command::new(&unpacked.exe);
        let rest = arguments();
        if pass_arguments && !rest.is_empty() {
            command.raw_arg(rest);
        }
        match command.status() {
            Ok(status) => status.code().unwrap_or(1),
            Err(e) => {
                eprintln!("{PRODUCT} setup: could not run the installer: {e}");
                1
            }
        }
    }

    /// Where the NSIS installer last put the app, and which version, from
    /// the entry it writes for Installed apps. The app installs for the
    /// current user, so the entry is the user's.
    pub fn installed() -> Option<Install> {
        let key = windows_registry::CURRENT_USER
            .open(format!(
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{PRODUCT}"
            ))
            .ok()?;
        let location = key.get_string("InstallLocation").ok()?;
        let location = location.trim().trim_matches('"');
        if location.is_empty() {
            return None;
        }
        Some(Install {
            location: PathBuf::from(location),
            version: key
                .get_string("DisplayVersion")
                .ok()
                .filter(|v| !v.is_empty()),
        })
    }

    /// The NSIS installer's own default for an install for the current user.
    pub fn default_location() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join(PRODUCT)
    }

    /// The shortcut the NSIS installer puts on the desktop.
    pub fn desktop_shortcut() -> Option<PathBuf> {
        dirs::desktop_dir().map(|d| d.join(format!("{PRODUCT}.lnk")))
    }

    /// Whether the app is running: by its executable's name, as the NSIS
    /// installer looks for it.
    pub fn running() -> bool {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        };
        let wanted = format!("{BINARY}.exe");
        // SAFETY: a snapshot walked with an entry of the size it says, and
        // closed once.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found = false;
            let mut more = Process32FirstW(snapshot, &mut entry) != 0;
            while more {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = OsString::from_wide(&entry.szExeFile[..len]);
                if name.to_string_lossy().eq_ignore_ascii_case(&wanted) {
                    found = true;
                    break;
                }
                more = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            found
        }
    }

    pub fn pick_folder(window: &tauri::WebviewWindow, from: &Path) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .set_title("Install hura in")
            .set_parent(window);
        // The folder it would go in, or the nearest one above it that is
        // there: a first install's has not been made yet.
        if let Some(start) = from.ancestors().find(|d| d.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_folder()
    }

    /// Installs into `location`: the NSIS installer, silently. It closes the
    /// app if it is open, and makes the Start menu and desktop shortcuts; the
    /// desktop one is taken away again afterwards if it was not wanted.
    pub fn install(location: &Path, shortcut: bool) -> Result<(), String> {
        let unpacked =
            Unpacked::new().map_err(|e| format!("Could not unpack the installer: {e}"))?;
        // `/D=` last and unquoted, spaces and all: NSIS takes the rest of the
        // command line as the path.
        let mut dir = OsString::from("/D=");
        dir.push(location);
        finished(Command::new(&unpacked.exe).arg("/S").raw_arg(dir))?;
        let exe = location.join(format!("{BINARY}.exe"));
        if !exe.is_file() {
            return Err(format!(
                "The installer finished, but {} is not there.",
                exe.display()
            ));
        }
        if !shortcut && let Some(link) = desktop_shortcut() {
            let _ = std::fs::remove_file(link);
        }
        Ok(())
    }

    /// Updates as the app's updater asked: the NSIS installer with the
    /// updater's own arguments, behind `/S` so that this window is the only
    /// one on screen. In update mode the NSIS installer finds the app where
    /// it is, leaves the shortcuts as they are, and with `/R` starts the app
    /// again as it finishes.
    pub fn update() -> Result<(), String> {
        let unpacked =
            Unpacked::new().map_err(|e| format!("Could not unpack the installer: {e}"))?;
        finished(Command::new(&unpacked.exe).arg("/S").raw_arg(arguments()))
    }

    /// Runs the installer to the end, and says how it went.
    fn finished(command: &mut Command) -> Result<(), String> {
        let status = command
            .status()
            .map_err(|e| format!("Could not run the installer: {e}"))?;
        if status.success() {
            return Ok(());
        }
        Err(match status.code() {
            Some(code) => format!("The installer stopped with code {code}."),
            None => "The installer stopped.".into(),
        })
    }
}

#[cfg(not(windows))]
pub use elsewhere::*;

/// Enough for the window to open and draw, and no more.
#[cfg(not(windows))]
mod elsewhere {
    use std::path::Path;

    use super::*;

    pub fn has_arguments() -> bool {
        std::env::args_os().len() > 1
    }

    /// As on Windows, so that the update screens can be drawn here too.
    pub fn requested_update() -> Option<Update> {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        update_from(&arguments.join(" "))
    }

    pub(super) fn alive(pid: u32) -> bool {
        Path::new(&format!("/proc/{pid}")).exists()
    }

    pub fn hand_over(_pass_arguments: bool) -> i32 {
        eprintln!("{PRODUCT} setup: the installer runs on Windows");
        1
    }

    pub fn installed() -> Option<Install> {
        None
    }

    pub fn default_location() -> PathBuf {
        std::env::temp_dir().join(PRODUCT)
    }

    pub fn desktop_shortcut() -> Option<PathBuf> {
        None
    }

    pub fn running() -> bool {
        false
    }

    pub fn pick_folder(_window: &tauri::WebviewWindow, _from: &Path) -> Option<PathBuf> {
        None
    }

    pub fn install(_location: &Path, _shortcut: bool) -> Result<(), String> {
        Err("This setup installs on Windows.".into())
    }

    pub fn update() -> Result<(), String> {
        Err("This setup installs on Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(line: &str) -> String {
        let wide: Vec<u16> = line.encode_utf16().collect();
        String::from_utf16(after_program(&wide)).unwrap()
    }

    #[test]
    fn the_program_is_split_off_and_the_rest_kept_as_typed() {
        assert_eq!(
            rest(r#""C:\Program Files\x\setup.exe" /S /D=C:\My Apps\hura"#),
            r"/S /D=C:\My Apps\hura"
        );
        assert_eq!(rest(r"C:\x\setup.exe   /S"), "/S");
        assert_eq!(rest("setup.exe\t/P /UPDATE"), "/P /UPDATE");
        // Quotes in the arguments are the installer's business, not ours.
        assert_eq!(rest(r#"setup.exe /ARGS "a b""#), r#"/ARGS "a b""#);
    }

    #[test]
    fn nothing_after_the_program_is_no_arguments() {
        assert_eq!(rest(r#""C:\Program Files\x\setup.exe""#), "");
        assert_eq!(rest(r#""C:\Program Files\x\setup.exe"   "#), "");
        assert_eq!(rest("setup.exe"), "");
        assert_eq!(rest(r#""unterminated"#), "");
        assert_eq!(rest(""), "");
    }

    #[test]
    fn the_updater_s_arguments_are_an_update() {
        let restarting = Some(Update { restart: true });
        // Passive, which is the app's, and the basic UI, which adds nothing.
        assert_eq!(update_from("/P /UPDATE /R /ARGS"), restarting);
        assert_eq!(update_from("/UPDATE /R /ARGS"), restarting);
        assert_eq!(update_from("/p /update /r /args"), restarting);
        // Without restarting the app, the updater leaves out `/R` and `/ARGS`.
        assert_eq!(update_from("/P /UPDATE"), Some(Update { restart: false }));
        // The app's own arguments are not the installer's options.
        assert_eq!(
            update_from(r#"/P /UPDATE /ARGS "/S" "/R" --flag"#),
            Some(Update { restart: false })
        );
    }

    #[test]
    fn a_quiet_update_and_a_script_are_not() {
        assert_eq!(update_from("/S /UPDATE /R /ARGS"), None);
        assert_eq!(update_from("/S"), None);
        assert_eq!(update_from(r"/S /D=C:\My Apps\hura"), None);
        assert_eq!(update_from("/P"), None);
        assert_eq!(update_from(""), None);
    }

    #[test]
    fn only_folders_scratch_made_belong_to_a_process() {
        assert_eq!(scratch_owner("hura-setup-4120-0"), Some(4120));
        assert_eq!(scratch_owner("hura-setup-4120-17"), Some(4120));
        assert_eq!(scratch_owner("hura-setup-check"), None);
        assert_eq!(scratch_owner("hura-setup-4120-x"), None);
        assert_eq!(scratch_owner("hura-setup-4120"), None);
        assert_eq!(scratch_owner("other-4120-0"), None);
    }
}
