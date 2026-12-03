//! Signing the server in for an agent: `claude setup-token`, run for a client.
//!
//! The command is made for a person at a terminal. It prints a link, waits for
//! the code the linked page shows, and prints the token. Here it runs under a
//! pty of its own, with nobody at it: [`begin`] starts it and reads the link
//! out of what it draws, a client opens the link wherever it is -- a phone, a
//! laptop that is not the server -- and [`finish`] types the code in and reads
//! the token back out, into [`agent_auth`]'s file. The token is never in a
//! reply.
//!
//! **Its own browser is kept shut.** Left alone the command opens one on the
//! server, which on a headless machine fails and on the person's own Mac is a
//! second tab beside the one their window opens. `BROWSER` is what it opens
//! with (measured, 2.1.308), so that is set to a command that does nothing, and
//! the link it prints instead is the one whose page shows the code.
//!
//! **One at a time, per server.** A sign-in is the server's, not a
//! connection's: a second [`begin`] replaces the first, which is what pressing
//! the button again means, and every window sees the same link. One left
//! waiting is ended after [`ABANDONED`].

use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hura_core::agent_auth::{self, output};
use portable_pty::{Child, CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};

/// How long the command has to print its link.
const LINK_WAIT: Duration = Duration::from_secs(20);

/// How long it has, once the code is typed in, to print the token. It asks
/// Anthropic for one, which is a request or two (a refusal came back in about
/// four seconds); and the client waiting on this answer gives up at thirty.
const TOKEN_WAIT: Duration = Duration::from_secs(20);

/// How long a sign-in waits for its code before it is given up on: long enough
/// to sign in on a phone, short enough that a forgotten one does not hold a
/// process for the rest of the day.
const ABANDONED: Duration = Duration::from_secs(15 * 60);

/// How often a wait looks at the output again.
const POLL: Duration = Duration::from_millis(100);

/// Wide enough that the link, several hundred characters, is on one line: a
/// terminal of 80 would wrap it, and the wrap is drawn as a line break.
const COLS: u16 = 2000;

struct Pending {
    agent: String,
    /// The account the token is stored as.
    label: String,
    link: String,
    started: Instant,
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn std::io::Write + Send>,
    /// Kept so the pty stays open, and dropped to close it: on Windows that is
    /// what ends the reader.
    _master: Box<dyn MasterPty + Send>,
    /// Everything the command has drawn, as it arrives.
    screen: Arc<Mutex<Vec<u8>>>,
}

impl Pending {
    fn plain(&self) -> String {
        plain(&self.screen)
    }

    fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn plain(screen: &Mutex<Vec<u8>>) -> String {
    let bytes = screen.lock().map(|s| s.clone()).unwrap_or_default();
    output::plain(&String::from_utf8_lossy(&bytes))
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// The sign-in for `agent` waiting on a code, if there is one. One waited on
/// past [`ABANDONED`] is ended here, so it stops being shown.
pub fn pending(agent: &str) -> Option<agent_auth::PendingSignIn> {
    let mut slot = PENDING.lock().ok()?;
    let p = slot.as_mut()?;
    if p.started.elapsed() > ABANDONED || p.exited() {
        *slot = None;
        return None;
    }
    (p.agent == agent).then(|| agent_auth::PendingSignIn {
        label: p.label.clone(),
        link: p.link.clone(),
    })
}

/// Stop a sign-in under way. Stopping none is what was asked for.
pub fn cancel() {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
}

/// Start signing in `agent`'s account `label`, new or not, replacing a
/// sign-in under way, and have its link ready for [`pending`].
pub fn begin(agent: &str, label: &str) -> Result<(), String> {
    if !agent_auth::AGENTS.contains(&agent) {
        return Err(format!("hura has no sign-in for `{agent}`"));
    }
    // Checked before anything runs, so a name that cannot be stored is said
    // now rather than after the person has signed in.
    let label = agent_auth::label(label)?;
    cancel();
    let claude = agent_auth::claude().ok_or(
        "`claude` is not installed on the server, so it cannot sign in from here; \
         run `claude setup-token` somewhere it is and paste the token instead",
    )?;

    let pair = NativePtySystem::default()
        .openpty(PtySize {
            rows: 50,
            cols: COLS,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("could not open a terminal for `claude`: {e}"))?;
    let mut command = CommandBuilder::new(&claude);
    command.arg("setup-token");
    command.cwd(std::env::temp_dir());
    command.env("TERM", "xterm-256color");
    // Nothing on Windows, where there is no `true` to name; the browser it
    // opens there is on the server, as it would be for a person running it.
    if !cfg!(windows) {
        command.env("BROWSER", "true");
    }
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("could not run `claude setup-token`: {e}"))?;
    // The child's now; a copy held here would keep the reader from ever
    // seeing the end.
    drop(pair.slave);
    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("could not read `claude`: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("could not write to `claude`: {e}"))?;

    let screen = Arc::new(Mutex::new(Vec::new()));
    {
        let screen = screen.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut s) = screen.lock() {
                    s.extend_from_slice(&buf[..n]);
                }
            }
        });
    }

    let mut p = Pending {
        agent: agent.to_string(),
        label,
        link: String::new(),
        started: Instant::now(),
        child,
        writer,
        _master: pair.master,
        screen,
    };
    let link = wait(LINK_WAIT, || {
        let plain = p.plain();
        if let Some(link) = output::link(&plain) {
            return Some(Ok(link));
        }
        p.exited().then(|| {
            Err(format!(
                "`claude setup-token` stopped before it gave a link: {}",
                output::tail(&p.plain())
            ))
        })
    })
    .unwrap_or_else(|| {
        Err(format!(
            "`claude setup-token` gave no link in {}s: {}",
            LINK_WAIT.as_secs(),
            output::tail(&p.plain())
        ))
    })?;
    p.link = link;
    *PENDING
        .lock()
        .map_err(|_| "the sign-in state is poisoned")? = Some(p);
    Ok(())
}

/// Type the code the sign-in page showed into the sign-in under way for
/// `agent`, and store the token it answers with. Ends the sign-in, whatever
/// the answer: a code is good once, so one that failed means starting again.
pub fn finish(agent: &str, code: &str) -> Result<(), String> {
    let code = code.trim();
    if code.is_empty() {
        return Err("paste the code the sign-in page showed".into());
    }
    if code.chars().any(char::is_control) {
        return Err("that code has a line break in it".into());
    }
    let mut p = PENDING
        .lock()
        .map_err(|_| "the sign-in state is poisoned")?
        .take()
        .filter(|p| p.agent == agent)
        .ok_or("no sign-in is waiting for a code; start one again")?;

    // What the command already drew, so a token is only looked for in what
    // comes after the code.
    let before = p.screen.lock().map(|s| s.len()).unwrap_or(0);
    p.writer
        .write_all(code.as_bytes())
        .and_then(|()| p.writer.flush())
        .map_err(|e| format!("could not give `claude` the code: {e}"))?;
    // A beat between the code and the Enter, as a paste and a keypress are:
    // an Enter in the same read is taken as part of a paste by some prompts.
    std::thread::sleep(Duration::from_millis(200));
    p.writer
        .write_all(b"\r")
        .and_then(|()| p.writer.flush())
        .map_err(|e| format!("could not give `claude` the code: {e}"))?;

    let after = |p: &Pending| {
        let bytes = p.screen.lock().map(|s| s.clone()).unwrap_or_default();
        output::plain(&String::from_utf8_lossy(&bytes[before.min(bytes.len())..]))
    };
    let token = wait(TOKEN_WAIT, || {
        let said = after(&p);
        if let Some(token) = output::token(&said) {
            return Some(Ok(token));
        }
        if let Some(refusal) = output::refusal(&said) {
            return Some(Err(format!(
                "the code was not accepted ({refusal}); a code works once, so sign in again"
            )));
        }
        p.exited().then(|| {
            // The pty may still hold the last of what it said.
            std::thread::sleep(POLL);
            match output::token(&after(&p)) {
                Some(token) => Ok(token),
                None => Err(format!(
                    "`claude setup-token` did not give a token: {}",
                    output::tail(&after(&p))
                )),
            }
        })
    })
    .unwrap_or_else(|| {
        Err(format!(
            "`claude setup-token` gave no token in {}s: {}",
            TOKEN_WAIT.as_secs(),
            output::tail(&after(&p))
        ))
    })?;
    agent_auth::store(agent, &p.label, &token)?;
    learn_models(agent, &p.label, true);
    Ok(())
}

/// The accounts whose models are being asked about now, so a form opened
/// twice asks once.
static LEARNING: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// How long after a first answer the account is asked again: Claude Code
/// learns some of an account's models once it has started, and keeps them in
/// the account's home for the next run.
const RELEARN_AFTER: Duration = Duration::from_secs(15);

/// Learn which models an account offers, on a thread of its own, unless that
/// is already under way. `again` asks a second time, [`RELEARN_AFTER`] later,
/// which a new account wants.
pub fn learn_models(agent: &str, label: &str, again: bool) {
    let key = (agent.to_string(), label.to_string());
    {
        let Ok(mut learning) = LEARNING.lock() else {
            return;
        };
        if learning.contains(&key) {
            return;
        }
        learning.push(key.clone());
    }
    std::thread::spawn(move || {
        let (agent, label) = &key;
        if let Err(e) = agent_auth::learn_models(agent, label) {
            eprintln!("hurad: could not learn {agent}:{label}'s models: {e}");
        } else if again {
            std::thread::sleep(RELEARN_AFTER);
            let _ = agent_auth::learn_models(agent, label);
        }
        if let Ok(mut learning) = LEARNING.lock() {
            learning.retain(|k| k != &key);
        }
    });
}

/// Learn again the models of every account whose list is missing or old.
pub fn learn_stale_models() {
    for (agent, label) in agent_auth::stale_in(&agent_auth::dir()) {
        learn_models(&agent, &label, false);
    }
}

/// Ask `check` until it answers or `limit` has passed.
fn wait<T>(limit: Duration, mut check: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(answer) = check() {
            return Some(answer);
        }
        if start.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_until_answered_or_out_of_time() {
        let mut n = 0;
        assert_eq!(
            wait(Duration::from_secs(5), || {
                n += 1;
                (n == 3).then_some(n)
            }),
            Some(3)
        );
        assert_eq!(wait(Duration::ZERO, || None::<()>), None);
    }

    #[test]
    fn finishing_with_nothing_under_way_says_to_start_again() {
        cancel();
        let e = finish("claude", "code#state").unwrap_err();
        assert!(e.contains("start one again"), "{e}");
        assert!(finish("claude", "  ").is_err());
        assert_eq!(pending("claude"), None);
    }

    /// Against the `claude` on this machine: the link comes out of a real
    /// `setup-token`, and cancelling ends it. Nothing is signed in. Ignored,
    /// since it needs `claude` and reaches nothing but this machine.
    #[test]
    #[ignore]
    fn begins_with_the_installed_claude() {
        assert!(begin("claude", "not a label").is_err());
        begin("claude", "probe").unwrap();
        let link = pending("claude").unwrap().link;
        assert!(link.contains("/oauth/authorize?"), "{link}");
        assert!(
            link.contains("redirect_uri=https"),
            "a page that shows the code: {link}"
        );
        cancel();
        assert_eq!(pending("claude"), None);

        // A code Anthropic refuses ends the sign-in with what `claude` said.
        begin("claude", "probe").unwrap();
        let e = finish("claude", "not-a-code#not-a-state").unwrap_err();
        assert!(!e.contains("gave no token in"), "claude's own answer: {e}");
        assert_eq!(pending("claude"), None);
    }
}
