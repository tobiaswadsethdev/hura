//! Putting settled sessions to sleep, and waking them.
//!
//! A settled worktree is one whose work is done: it is kept for its branch,
//! its diff and its conversation, not for anything it is doing. So once its
//! agent has stopped and nobody has it open, it is hibernated
//! ([`ops::hibernate`]): its sandbox stopped, or a worktree's processes ended,
//! with everything on disk kept.
//!
//! **What a build left does not stay for good.** A worktree that has slept for
//! [`CLEAR_AFTER`] has its build output cleared, which is most of its size and
//! none of its work: see [`hura_core::builds`].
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

/// How long a session sleeps before what its builds left is cleared. Longer
/// than [`GRACE`], because a session settled by mistake, or looked at once
/// more, should not cost a build.
const CLEAR_AFTER: Duration = Duration::from_secs(60 * 60);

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
    /// The sleeping sessions whose builds were cleared, and since when each
    /// had slept: one woken and put to sleep again may have built again.
    cleared: HashMap<String, u64>,
}

impl Memory {
    fn new() -> Self {
        Memory {
            quiet_since: HashMap::new(),
            restopped: Instant::now(),
            cleared: HashMap::new(),
        }
    }
}

/// Whether a session asleep since `since` is due to have its builds cleared.
fn due(since: u64, now: u64, cleared: Option<u64>) -> bool {
    cleared != Some(since) && now.saturating_sub(since) >= CLEAR_AFTER.as_secs()
}

/// Clear what builds left in a sleeping session, unless it is opened first.
fn clear(backends: &Backends, s: &Session) {
    let opened = || is_held(&s.name) || !hura_core::store::is_hibernated(&s.name);
    match backends.for_session(s).clear_builds(s, &opened) {
        Ok(0) => {}
        Ok(n) => eprintln!(
            "hurad: `{}` is asleep; cleared {n} directories its builds left",
            s.name
        ),
        Err(e) => eprintln!("hurad: `{}` kept what its builds left: {e}", s.name),
    }
}

/// Look at the sessions until the process ends.
pub async fn run() {
    let mut memory = Some(Memory::new());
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
                memory = Some(Memory::new());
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
    let mut asleep = HashSet::new();
    let mut clearing = None;

    for s in store.list() {
        if let Some(since) = s.hibernated {
            asleep.insert(s.name.clone());
            if clearing.is_none()
                && s.backend == Kind::Worktree
                && !is_held(&s.name)
                && due(since, session::now_epoch(), m.cleared.get(&s.name).copied())
            {
                clearing = Some((s, since));
            }
        }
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
    m.cleared.retain(|name, _| asleep.contains(name));

    // One a look, and last: a server that has just learnt to do this may have
    // a hundred to go through, and sleeping and waking should not wait for
    // them.
    if let Some((s, since)) = clearing {
        m.cleared.insert(s.name.clone(), since);
        clear(&backends, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_are_cleared_once_a_sleep_and_not_at_once() {
        let hour = CLEAR_AFTER.as_secs();
        assert!(!due(1_000, 1_000 + hour - 1, None));
        assert!(due(1_000, 1_000 + hour, None));
        assert!(!due(1_000, 1_000 + 2 * hour, Some(1_000)));
        // Woken since, and asleep again.
        assert!(due(5_000, 5_000 + hour, Some(1_000)));
    }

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
