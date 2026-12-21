//! The Windows setup: hura's own window in front of the NSIS installer.
//!
//! The installer `tauri build` makes for the app is compiled into this binary
//! (see `build.rs`), and installing is running it silently. So everything an
//! install leaves behind (the files, the shortcuts, the entry in Installed
//! apps, the uninstaller) is exactly what the NSIS installer does, and the
//! app's updater, which downloads and runs that installer itself, is not
//! touched by any of this. What this adds is only the window.
//!
//! **Given any argument, it is the NSIS installer.** `/S`, `/D=...` and the
//! rest go to it untouched and its exit code comes back, so a script that
//! installed hura silently with the NSIS installer still can with this one.
//! And without WebView2, which this window needs as much as the app does, it
//! hands over to the NSIS installer's own pages, which can install WebView2.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod installer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

use installer::{BINARY, PRODUCT, VERSION};

/// While the installer runs. Closing the window then would leave it running
/// with nothing to say how it went, so the close is refused.
static BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Serialize)]
struct About {
    product: &'static str,
    version: &'static str,
    /// Where it will install: where it is installed already, or the NSIS
    /// installer's default for a first install.
    location: String,
    installed: Option<Installed>,
    /// Whether the app is open. Installing closes it, as the NSIS installer
    /// does when it is run silently.
    running: bool,
    /// Whether the desktop shortcut starts out on.
    shortcut: bool,
    /// Why this setup cannot install, when it cannot.
    unavailable: Option<String>,
}

#[derive(Serialize)]
struct Installed {
    version: Option<String>,
}

#[tauri::command]
fn about() -> About {
    let installed = installer::installed();
    let location = installed
        .as_ref()
        .map(|i| i.location.clone())
        .unwrap_or_else(installer::default_location);
    About {
        product: PRODUCT,
        version: VERSION,
        location: location.display().to_string(),
        // A first install gets a desktop shortcut, as the NSIS installer's
        // last page does by default. A reinstall keeps what was there.
        shortcut: installed.is_none() || installer::desktop_shortcut().is_some_and(|l| l.exists()),
        installed: installed.map(|i| Installed { version: i.version }),
        running: installer::running(),
        unavailable: installer::unavailable(),
    }
}

/// The system's folder picker, starting at `location`. The app goes in a
/// folder of its own, so one named after it is added to the folder picked
/// unless that is already its name, as the NSIS installer's Browse does.
#[tauri::command(async)]
fn choose(window: WebviewWindow, location: String) -> Option<String> {
    let picked = installer::pick_folder(&window, Path::new(&location))?;
    let named = picked
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(PRODUCT));
    let dir = if named { picked } else { picked.join(PRODUCT) };
    Some(dir.display().to_string())
}

#[tauri::command(async)]
fn install(location: String, shortcut: bool) -> Result<(), String> {
    let location = PathBuf::from(location);
    if !location.is_absolute() || location.to_string_lossy().contains('"') {
        return Err(format!(
            "{} is not a folder hura can be installed in.",
            location.display()
        ));
    }
    BUSY.store(true, Ordering::SeqCst);
    let done = installer::install(&location, shortcut);
    BUSY.store(false, Ordering::SeqCst);
    done
}

/// Starts the app that was just installed. The page closes this window
/// after, which ends the setup the way its close button does.
///
/// Off the window's thread: starting an executable that was written a
/// moment ago waits for the antivirus to look at it first, which took four
/// seconds on a machine with Defender, and the window must not freeze for it.
#[tauri::command(async)]
fn open(location: String) -> Result<(), String> {
    let location = PathBuf::from(location);
    std::process::Command::new(location.join(format!("{BINARY}.exe")))
        .current_dir(&location)
        .spawn()
        .map_err(|e| format!("Could not start {PRODUCT}: {e}"))?;
    Ok(())
}

/// The NSIS installer's own pages, for when this window cannot do what is
/// wanted. This window goes away and the setup ends when the installer does.
#[tauri::command]
fn classic(app: AppHandle, window: WebviewWindow) {
    let _ = window.hide();
    std::thread::spawn(move || {
        let code = installer::hand_over(false);
        app.exit(code);
    });
}

fn main() {
    if installer::has_arguments() {
        std::process::exit(installer::hand_over(true));
    }
    if tauri::webview_version().is_err() {
        std::process::exit(installer::hand_over(false));
    }

    // The webview's profile, which would otherwise be left in a folder of
    // its own under %LOCALAPPDATA% for good. It is only this window's. And
    // the ones earlier setups could not remove as they ended, since WebView2
    // was still holding them: see the exit below.
    installer::sweep();
    let scratch = installer::scratch().ok();
    let profile = scratch.clone();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            about, choose, install, open, classic
        ])
        .setup(move |app| {
            let mut window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(format!("{PRODUCT} setup"))
                // At least 640 wide, which is where the app's controls take the
                // sizes they have in the app (Tailwind's `sm`).
                .inner_size(640.0, 520.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .center()
                // Shown by the page once it has drawn, so it never opens as a
                // white rectangle first.
                .visible(false);
            if let Some(dir) = &profile {
                window = window.data_directory(dir.join("webview"));
            }
            let window = window.build()?;
            // And shown anyway if the page never says so, so that a page that
            // failed to load is a window with something wrong in it rather
            // than a setup that seems to do nothing at all.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                let _ = window.show();
            });
            Ok(())
        })
        .on_window_event(|_, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && BUSY.load(Ordering::SeqCst)
            {
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("the setup window")
        .run(move |_, event| {
            if let RunEvent::Exit = event {
                // Best effort: WebView2's own processes can hold the profile
                // for a moment after the window has gone. What they keep is
                // swept up by the next setup to run, or by Windows, since it
                // is in %TEMP%.
                if let Some(dir) = &scratch {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
        });
}
