//! Putting settled sessions to sleep, and waking them.
//!
//! A settled worktree is one whose work is done: it is kept for its branch,
//! its diff and its conversation, not for anything it is doing. So once its
//! agent has stopped and nobody has it open, it is hibernated
//! ([`ops::hibernate`]): its sandbox stopped, or a worktree's processes ended,
//! with everything on disk kept.
//!
//! **Asleep is not gone.** Opening its terminal, its chat or a preview wakes
//! it first and keeps it awake while open ([`hold`]); it stays on the shelf,
//! and goes back to sleep [`GRACE`] after the last of those closes. Unsettling
//! it wakes it for good.
//!
//! **Quiet for a while, not for a moment.** An agent between two tool calls
//! reads as idle for a poll or two, and a session someone has just closed is
//! often opened again; neither should cost a boot.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hura_core::backend::Backends;
use hura_core::session::{Kind, Session, State};
use hura_core::store::Store;
use hura_core::{ops, session};

/// How often the sessions are looked at.
const EVERY: Duration = Duration::from_secs(15);

/// How long a settled session has to have been quiet -- its agent neither
/// working nor waiting on you, and nothing holding it open -- before it is
/// put to sleep.
const GRACE: Duration = Duration::from_secs(3 * 60);

/// How often a sleeping sandbox is stopped again. A request that reads one --
/// a diff, a file -- is an exec, which starts it; it stops itself shortly
/// after, but only if the runtime has forgotten it was kept running. Asking
/// again now and then costs nothing when it is already stopped.
const RESTOP: Duration = Duration::from_secs(10 * 60);

/// How many channels have each session open.
fn held() -> &'static Mutex<BTreeMap<String, usize>> {
    static HELD: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
    &HELD
}

/// A channel's claim on a session: while one exists the session is not put
/// to sleep.
pub struct Hold(String);

pub fn hold(name: &str) -> Hold {
    let mut held = held().lock().unwrap_or_else(|e| e.into_inner());
    *held.entry(name.to_string()).or_default() += 1;
    Hold(name.to_string())
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = held().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = held.get_mut(&self.0) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                held.remove(&self.0);
            }
        }
    }
}

fn is_held(name: &str) -> bool {
    held()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(name)
}

/// Wake a session on a thread of its own, for a request that should not wait
/// for a sandbox to start. One that fails is tried again by the sweep.
pub fn wake_soon(name: String) {
    std::thread::spawn(move || {
        if let Err(e) = wake(&crate::rpc::backends(), &name) {
            eprintln!("hurad: {e}");
        }
    });
}

fn wake(backends: &Backends, name: &str) -> Result<(), String> {
    let session = Store::load()
        .map_err(|e| format!("could not read the session cache: {e}"))?
        .get(name)
        .cloned()
        .ok_or_else(|| format!("no session called `{name}`"))?;
    ops::wake(backends.for_session(&session), name)
}

/// What the sweep remembers between looks.
struct Memory {
    /// Since when each settled, awake session has been quiet.
    quiet_since: HashMap<String, Instant>,
    restopped: Instant,
}

/// Look at the sessions until the process ends.
pub async fn run() {
    let mut memory = Some(Memory {
        quiet_since: HashMap::new(),
        restopped: Instant::now(),
    });
    loop {
        tokio::time::sleep(EVERY).await;
        let Some(mut m) = memory.take() else { break };
        match tokio::task::spawn_blocking(move || {
            tick(&mut m);
            m
        })
        .await
        {
            Ok(m) => memory = Some(m),
            Err(e) => {
                eprintln!("hurad: settled sessions were not looked at this time: {e}");
                memory = Some(Memory {
                    quiet_since: HashMap::new(),
                    restopped: Instant::now(),
                });
            }
        }
    }
}

/// Whether there is anything in it to stop, or to start.
fn is_live(s: &Session) -> bool {
    matches!(
        s.state,
        State::Ready | State::Running | State::Waiting | State::Idle
    )
}

fn tick(m: &mut Memory) {
    let Ok(store) = Store::load() else { return };
    let backends = crate::rpc::backends();
    let now = Instant::now();
    let restop = now.duration_since(m.restopped) >= RESTOP;
    if restop {
        m.restopped = now;
    }
    let mut settled = HashSet::new();

    for s in store.list() {
        match (s.triage.settled.is_some(), s.hibernated.is_some()) {
            // Unsettled while asleep, and the wake that should have followed
            // did not happen or did not work.
            (false, true) if is_live(s) => {
                if let Err(e) = ops::wake(backends.for_session(s), &s.name) {
                    eprintln!("hurad: {e}");
                }
            }
            (true, false) => {
                settled.insert(s.name.clone());
                if !is_live(s) || is_held(&s.name) {
                    m.quiet_since.remove(&s.name);
                    continue;
                }
                // A sandbox the runtime already has stopped -- every one of
                // them, after the machine restarts -- is asleep in all but
                // name. Polling it to find out would start it.
                if s.backend == Kind::Sandbox && s.state == State::Idle {
                    m.quiet_since.remove(&s.name);
                    if let Err(e) = ops::hibernate(backends.for_session(s), &s.name) {
                        eprintln!("hurad: {e}");
                    }
                    continue;
                }
                let agent = ops::poll(backends.for_session(s), s)
                    .status
                    .map(|r| r.state);
                // Working, or waiting on you, which brings it back off the
                // shelf in every client: neither is done.
                if matches!(agent, Some(State::Running | State::Waiting)) {
                    m.quiet_since.remove(&s.name);
                    continue;
                }
                let since = *m.quiet_since.entry(s.name.clone()).or_insert(now);
                if now.duration_since(since) >= GRACE {
                    m.quiet_since.remove(&s.name);
                    match ops::hibernate(backends.for_session(s), &s.name) {
                        Ok(()) => eprintln!(
                            "hurad: `{}` is settled and quiet; put to sleep at {}",
                            s.name,
                            session::now_epoch()
                        ),
                        Err(e) => eprintln!("hurad: {e}"),
                    }
                }
            }
            // A worktree's processes are not started by reading it, so only
            // a sandbox needs stopping again.
            (true, true) if restop && s.backend == Kind::Sandbox && !is_held(&s.name) => {
                let _ = backends.for_session(s).hibernate(s);
            }
            _ => {}
        }
    }
    m.quiet_since.retain(|name, _| settled.contains(name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_held_while_any_channel_has_it_open() {
        let name = "hibernate-test-held";
        assert!(!is_held(name));
        let a = hold(name);
        let b = hold(name);
        drop(a);
        assert!(is_held(name));
        drop(b);
        assert!(!is_held(name));
    }
}
