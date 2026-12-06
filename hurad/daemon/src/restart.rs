//! Restarting the server because a client asked: `Request::Restart`, the
//! desktop's and the phone's *Restart* and *Update & Restart*.
//!
//! **The server restarts itself rather than asking whatever supervises it.**
//! That might be systemd, launchd, Task Scheduler or a terminal, and each has
//! its own way to be asked and its own idea of what a stop means -- systemd's
//! `Restart=on-failure` does nothing for a clean exit, and a terminal does
//! nothing at all. So the process stops serving and runs its own binary again
//! in its place, with the arguments it was started with. `main` applies a
//! staged release on the way in, as it does on every start, which is how
//! *Update & Restart* is a download followed by this.
//!
//! On Unix that is `exec`: the same process, so the same PID, and no
//! supervisor ever sees it stop. Windows has no `exec`, so the new server runs
//! as a child in this process's job and this one waits for it, the way a
//! staged release is applied there -- the scheduled task goes on watching the
//! process it started, and stopping the task stops both.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::Notify;

/// How long after the request the server stops listening: long enough for
/// the answer to the request that asked to be written.
const ANSWER: Duration = Duration::from_millis(300);

/// How long connections still open are given to finish once it has. A
/// websocket never finishes on its own, so this is mostly how long the
/// terminals and feeds are given before they are cut.
pub const GRACE: Duration = Duration::from_secs(3);

static WANTED: AtomicBool = AtomicBool::new(false);

fn signal() -> &'static Notify {
    static SIGNAL: OnceLock<Notify> = OnceLock::new();
    SIGNAL.get_or_init(Notify::new)
}

/// Where this binary was when the process started.
///
/// Read once, early, rather than at the restart: by then a `hurad update` may
/// have replaced the file, and Linux then names the running one
/// `.../hurad (deleted)` while Windows names the copy it was moved aside to.
/// The path it was installed at is the one to run, whatever is there now.
pub fn remember_exe() {
    if let Ok(at) = std::env::current_exe() {
        let _ = EXE.set(at);
    }
}

static EXE: OnceLock<PathBuf> = OnceLock::new();

/// Ask the server to restart. Returns at once; the restart happens on the
/// runtime, after the answer has gone.
pub fn request() {
    WANTED.store(true, Ordering::SeqCst);
    // `notify_one` keeps a permit when nothing is waiting yet, so a request
    // that lands before the watcher has started is not lost.
    signal().notify_one();
}

/// Whether a restart was asked for.
pub fn wanted() -> bool {
    WANTED.load(Ordering::SeqCst)
}

/// Resolves once a restart has been asked for and its answer has had time to
/// be written.
pub async fn requested() {
    signal().notified().await;
    tokio::time::sleep(ANSWER).await;
}

/// Run this binary again in this process's place, with its arguments.
///
/// Called once the server has stopped serving. On Unix it returns only if the
/// `exec` failed; on Windows it returns the new server's exit code once it
/// has ended, for this process to leave with.
pub fn relaunch() -> Result<u8, std::io::Error> {
    let at = match EXE.get() {
        Some(at) => at.clone(),
        None => std::env::current_exe()?,
    };
    run_in_place(&at)
}

/// Run `at` in this process's place, with this process's arguments: `exec` on
/// Unix, and a child in the job on Windows that this process waits for.
pub fn run_in_place(at: &Path) -> Result<u8, std::io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(std::process::Command::new(at)
            .args(std::env::args_os().skip(1))
            .exec())
    }
    // The child is put in the job that ends with this process, because this
    // is the process whatever started it watches: a scheduled task stopped,
    // or a `taskkill`, ends this one, and a server left running beneath it
    // would hold the port the next start needs. Measured.
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle as _;
        let mut child = std::process::Command::new(at)
            .args(std::env::args_os().skip(1))
            .spawn()?;
        if let Err(e) = crate::job::adopt(child.as_raw_handle()) {
            eprintln!("hurad: the new server may outlive this one: {e}");
        }
        let status = child.wait()?;
        Ok(status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(1))
    }
}
