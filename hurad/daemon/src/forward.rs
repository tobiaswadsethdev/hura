//! Previews: a port inside a sandbox, reachable from a client's loopback.
//!
//! The client listens and turns each connection it accepts into a port
//! channel -- see [`hura_proto::stream::Channel::Port`]. This end needs a way
//! into the sandbox for each of them, and that is `hurad relay`: it binds a
//! loopback port here, carries it to the port inside the sandbox, and serves
//! any number of connections until it is stopped.
//!
//! **One forward per port, shared.** A browser opens half a dozen connections
//! to load one page, and a process per connection would be a second of startup
//! in front of every one of them. So a forward is started by the first
//! connection to a port, leased by every connection after it, and stopped once
//! nothing has used it for [`IDLE`].
//!
//! Stopping one is safe: the relay stops its `socat` on the way out, and the
//! published port it leaves behind refuses connections until the next relay
//! on it, so a stopped preview is in the way of nothing that comes after it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hura_core::ports::Loopback;
use hura_core::session::{Kind, Session};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::Mutex as AsyncMutex;

/// How long a forward with no connections is kept for the next one.
///
/// Long enough that a page reloaded after a minute's reading does not pay the
/// startup again; short enough that a sandbox somebody has stopped previewing
/// is not holding a process here for the rest of the day.
const IDLE: Duration = Duration::from_secs(120);

/// How long a forward may take to say which port it bound.
const START: Duration = Duration::from_secs(20);

/// What a forward runs under, so that it cannot outlive this process.
///
/// The registry is a static, and statics are never dropped, so `kill_on_drop`
/// alone left every forward running after `hurad` exited -- measured: one
/// orphan per port after each restart, and `hurad` restarts itself to update.
/// A pipe is the one thing that closes however a process ends, `SIGKILL`
/// included, so the forward runs beside a reader holding this process's end
/// of one: when the read returns, the forward is killed. Closing the pipe is
/// also how [`reap`] stops one.
///
/// The pipe is moved to fd 3 *first*, because a background job in a
/// non-interactive shell has its standard input replaced with `/dev/null` --
/// before its own redirections, so a `3<&0` on the job itself duplicates
/// `/dev/null`, the read returns at once, and the forward is killed as it
/// starts. Measured, which is how this comment came to be.
/// The shell waits on the forward rather than on the reader, so a forward that
/// dies on its own is a process that has exited, which is what [`acquire`]
/// checks for.
///
/// Unix only. Windows has no `sh` to run it and needs none: the forward is put
/// in a Job Object that ends it when this process does ([`crate::job`]), and
/// is stopped by its stdin closing, which `hurad relay` waits for there.
#[cfg(unix)]
const GUARD: &str = r#"exec 3<&0
"$@" 3<&- & c=$!
( read -r _ <&3; kill "$c" 2>/dev/null ) & r=$!
exec 3<&-
wait "$c"; s=$?
kill "$r" 2>/dev/null
exit "$s""#;

type Key = (String, u16, Loopback);

/// One forward, while it is running.
struct Running {
    local: u16,
    child: Child,
    /// This process's end of the guard's pipe. Dropping it stops the forward.
    lifeline: Option<ChildStdin>,
    users: usize,
    idle_since: Instant,
}

/// A slot per key, each with its own lock, so that starting a forward to one
/// port -- a second or so -- does not hold up a connection to another.
type Slot = Arc<AsyncMutex<Option<Running>>>;

fn slots() -> &'static Mutex<HashMap<Key, Slot>> {
    static SLOTS: OnceLock<Mutex<HashMap<Key, Slot>>> = OnceLock::new();
    SLOTS.get_or_init(|| {
        tokio::spawn(reap());
        Mutex::default()
    })
}

/// A connection's claim on a forward. The forward stays up while one exists.
pub struct Lease {
    local: u16,
    /// Whether [`Lease::connect`] may go through `lo` by name. Only a
    /// sandbox's is a port the runtime published; see [`connect`].
    through_lo: bool,
    slot: Slot,
}

impl Lease {
    /// A connection to the forward's local port, made the way its listener
    /// can answer.
    pub async fn connect(&self) -> std::io::Result<tokio::net::TcpStream> {
        connect(self.local, self.through_lo).await
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let slot = self.slot.clone();
        // Dropped from inside a task that may be being aborted, so the
        // bookkeeping goes on a task of its own rather than awaiting here.
        tokio::spawn(async move {
            if let Some(running) = slot.lock().await.as_mut() {
                running.users = running.users.saturating_sub(1);
                if running.users == 0 {
                    running.idle_since = Instant::now();
                }
            }
        });
    }
}

/// A connection to a forward's local port.
///
/// Left to the routing table first, and for a sandbox's, when that is refused,
/// made again through `lo` by name. Docker Sandboxes v0.50.1 binds a published
/// port to that device as well as to `127.0.0.1`, and WSL's mirrored
/// networking routes `127.0.0.1` by way of an interface of its own,
/// `loopback0`, so a connection left to the routing table arrives on the other
/// device and is refused: os error 111 on every session's chat. Measured on
/// WSL, where binding the connecting socket to `lo` gets through, as an
/// ordinary user.
///
/// Only then, because a listener bound to `127.0.0.1` and no device is the
/// other way round. On WSL its answer is routed back by way of `loopback0`
/// too, so a socket held to `lo` never hears it: the connect hangs until the
/// kernel gives up, two minutes on, and the chat never shows. A worktree
/// session's chat host is such a listener, and so, since v0.53, is every port
/// the runtime publishes. Measured on WSL against both. Everywhere else
/// loopback traffic takes `lo` either way, and the first attempt is the one.
pub async fn connect(local: u16, through_lo: bool) -> std::io::Result<tokio::net::TcpStream> {
    let plain = connect_via(local, false).await;
    #[cfg(target_os = "linux")]
    if through_lo
        && let Err(e) = &plain
        && e.kind() == std::io::ErrorKind::ConnectionRefused
    {
        // Bounded, so a port nothing is behind any more is the refusal it
        // was rather than the two-minute hang above.
        return tokio::time::timeout(LO_ATTEMPT, connect_via(local, true))
            .await
            .unwrap_or(plain);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = through_lo;
    plain
}

/// How long the second attempt, through `lo`, may take. It answers at once
/// where it is the way in.
#[cfg(target_os = "linux")]
const LO_ATTEMPT: Duration = Duration::from_secs(3);

async fn connect_via(local: u16, lo: bool) -> std::io::Result<tokio::net::TcpStream> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    // A kernel older than 5.7 refuses this to an unprivileged process. There
    // the routing table decides, as it did before this existed.
    #[cfg(target_os = "linux")]
    if lo {
        let _ = socket.bind_device(Some(b"lo"));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = lo;
    socket
        .connect((std::net::Ipv4Addr::LOCALHOST, local).into())
        .await
}

/// A local port that reaches `port` in the session's sandbox, started if
/// nothing is forwarding there yet.
pub async fn acquire(session: &Session, port: u16, host: Loopback) -> Result<Lease, String> {
    let key = (session.sandbox.clone(), port, host);
    let slot = slots()
        .lock()
        .map_err(|_| "the forward registry is poisoned".to_string())?
        .entry(key)
        .or_default()
        .clone();

    let mut guard = slot.lock().await;
    // A forward whose process has gone, because the sandbox was recreated or
    // the runtime restarted, is started again rather than handed out.
    let alive = match guard.as_mut() {
        Some(running) => matches!(running.child.try_wait(), Ok(None)),
        None => false,
    };
    if !alive {
        *guard = Some(start(session, port, host).await?);
    }
    let running = guard.as_mut().expect("just started");
    running.users += 1;
    let local = running.local;
    drop(guard);
    Ok(Lease {
        local,
        through_lo: session.backend == Kind::Sandbox,
        slot,
    })
}

/// Start a forward's command under [`GUARD`].
#[cfg(unix)]
fn spawn(argv: &[String]) -> std::io::Result<Child> {
    Command::new("sh")
        .arg("-c")
        .arg(GUARD)
        .arg("sh")
        .args(argv)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
}

/// Start a forward's command itself, in the job that ends it with this
/// process, with its stdin held here: closing that is how it is stopped.
#[cfg(windows)]
fn spawn(argv: &[String]) -> std::io::Result<Child> {
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::other("the forward has no command"))?;
    let child = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .creation_flags(hura_core::host::CREATE_NO_WINDOW)
        .spawn()?;
    if let Some(handle) = child.raw_handle()
        && let Err(e) = crate::job::adopt(handle)
    {
        eprintln!("hurad: a forward may outlive this server: {e}");
    }
    Ok(child)
}

async fn start(session: &Session, port: u16, host: Loopback) -> Result<Running, String> {
    let argv = {
        let backends = crate::rpc::backends();
        backends
            .for_session(session)
            .forward_argv(session, port, host)
            .map_err(|e| e.to_string())?
    };
    let mut child = spawn(&argv).map_err(|e| format!("could not start a forward: {e}"))?;
    let lifeline = child.stdin.take();

    // The address arrives on one of the two streams and the CLI has moved its
    // messages between them before, so both are read. They keep being read
    // after it has arrived: a warning per refused connection goes there, and a
    // pipe nobody drains is a forward that stops once it fills.
    let (lines, mut said) = tokio::sync::mpsc::unbounded_channel::<String>();
    for stream in [
        child
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
        child
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let lines = lines.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stream).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                let _ = lines.send(line);
            }
        });
    }
    drop(lines);

    let mut heard = Vec::new();
    let found = tokio::time::timeout(START, async {
        while let Some(line) = said.recv().await {
            if let Some(local) = bound_port(&line) {
                return Some(local);
            }
            heard.push(hura_core::ansi::strip(&line).trim().to_string());
        }
        None
    })
    .await;

    match found {
        Ok(Some(local)) => {
            // The rest of what it says is noise from here; drained so the
            // reader tasks above never block on a full channel.
            tokio::spawn(async move { while said.recv().await.is_some() {} });
            Ok(Running {
                local,
                child,
                lifeline,
                users: 0,
                idle_since: Instant::now(),
            })
        }
        Ok(None) => Err(match heard.iter().rev().find(|l| !l.is_empty()) {
            Some(last) => format!("the forward to port {port} stopped: {last}"),
            None => format!("the forward to port {port} stopped without saying why"),
        }),
        Err(_) => Err(format!(
            "the forward to port {port} did not start within {}s",
            START.as_secs()
        )),
    }
}

/// The forwards running into one sandbox, for the ports pane.
///
/// Called from a request handler, which runs on a blocking thread, so the
/// slots are tried rather than awaited: one that is busy is a forward being
/// started this second, and the next look will show it.
pub fn list(sandbox: &str) -> Vec<hura_core::ports::Forward> {
    let Ok(map) = slots().lock() else {
        return Vec::new();
    };
    let mut out: Vec<_> = map
        .iter()
        .filter(|((s, _, _), _)| s == sandbox)
        .filter_map(|((_, port, host), slot)| {
            let mut guard = slot.try_lock().ok()?;
            let running = guard.as_mut()?;
            if !matches!(running.child.try_wait(), Ok(None)) {
                return None;
            }
            Some(hura_core::ports::Forward {
                port: *port,
                host: *host,
                connections: running.users as u32,
                idle_secs: (running.users == 0).then(|| running.idle_since.elapsed().as_secs()),
            })
        })
        .collect();
    out.sort_by_key(|f| f.port);
    out
}

/// Stop every forward to `port` in a sandbox now, rather than when it has
/// been idle long enough. Every connection through it ends with it, which is
/// the point: a browser's live-reload socket would otherwise keep it in use
/// for as long as the tab is open.
pub fn stop_now(sandbox: &str, port: u16) {
    let Ok(map) = slots().lock() else {
        return;
    };
    let matching: Vec<Slot> = map
        .iter()
        .filter(|((s, p, _), _)| s == sandbox && *p == port)
        .map(|(_, slot)| slot.clone())
        .collect();
    drop(map);
    for slot in matching {
        // A forward still starting holds its slot for a second or so.
        for _ in 0..50 {
            if let Ok(mut guard) = slot.try_lock() {
                if let Some(running) = guard.take() {
                    end_now(running);
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// End a forward at once. On Unix the guard is killed and its reader, which
/// is a process of its own, still stops the relay properly. On Windows the
/// relay is the process, and killing it would leave its `socat` running in
/// the sandbox, so it is asked to stop through its stdin as [`stop`] does,
/// on the runtime this handler was called from.
fn end_now(mut running: Running) {
    #[cfg(windows)]
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(stop(running));
        return;
    }
    drop(running.lifeline.take());
    let _ = running.child.start_kill();
}

/// End a forward: close the pipe, which is what the guard waits for, and
/// kill the guard only if it has not gone a few seconds later.
/// Stop every forward, and wait for them to go: for a server about to
/// restart. On Unix the `exec` would close every guard's pipe anyway; on
/// Windows the old process lives on as the new one's parent, and its forwards
/// with it, until something stops them.
pub async fn stop_all() {
    let all: Vec<Slot> = match slots().lock() {
        Ok(map) => map.values().cloned().collect(),
        Err(_) => return,
    };
    let mut stopping = tokio::task::JoinSet::new();
    for slot in all {
        if let Some(running) = slot.lock().await.take() {
            stopping.spawn(stop(running));
        }
    }
    while stopping.join_next().await.is_some() {}
}

async fn stop(mut running: Running) {
    drop(running.lifeline.take());
    if tokio::time::timeout(Duration::from_secs(5), running.child.wait())
        .await
        .is_err()
    {
        let _ = running.child.kill().await;
    }
}

/// The port out of `✓ Forwarding 127.0.0.1:38076 -> 127.0.0.1:8000 in ...`.
fn bound_port(line: &str) -> Option<u16> {
    let plain = hura_core::ansi::strip(line);
    let rest = plain.split("Forwarding 127.0.0.1:").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|p| *p != 0)
}

/// Stop the forwards nobody has used for a while.
async fn reap() {
    loop {
        tokio::time::sleep(IDLE / 4).await;
        let all: Vec<Slot> = match slots().lock() {
            Ok(map) => map.values().cloned().collect(),
            Err(_) => return,
        };
        for slot in all {
            // Busy means starting or in use: either way, not idle.
            let Ok(mut guard) = slot.try_lock() else {
                continue;
            };
            let stale = guard
                .as_ref()
                .is_some_and(|r| r.users == 0 && r.idle_since.elapsed() >= IDLE);
            if stale && let Some(running) = guard.take() {
                stop(running).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `hurad relay` says, captured from a real one, and before it what
    /// `openshell forward service` 0.0.110 said, colour and all: the relay
    /// kept the line so the parser did not have to change.
    #[test]
    fn the_bound_port_is_read_from_what_the_cli_says() {
        let relay = "Forwarding 127.0.0.1:44620 -> 127.0.0.1:8124 in sandbox hura-e2e-claude";
        assert_eq!(bound_port(relay), Some(44620));
        let line = "\x1b[1m\x1b[32m✓\x1b[39m\x1b[0m Forwarding 127.0.0.1:38076 -> 127.0.0.1:8000 in sandbox fwd-probe via gRPC";
        assert_eq!(bound_port(line), Some(38076));
        let v6 = "✓ Forwarding 127.0.0.1:38608 -> ::1:8001 in sandbox s via gRPC";
        assert_eq!(bound_port(v6), Some(38608));
    }

    #[test]
    fn anything_else_is_not_a_port() {
        for line in [
            "",
            "WARN service forward connection failed",
            "Forwarding 127.0.0.1:0 -> 127.0.0.1:8000",
            "Forwarding 127.0.0.1:abc",
        ] {
            assert_eq!(bound_port(line), None, "{line}");
        }
    }

    const _: () = assert!(
        IDLE.as_secs() >= 30,
        "a reload after reading should not restart it"
    );

    /// A listener bound to `lo`, as Docker Sandboxes v0.50.1 binds a published
    /// port, is reached. On WSL with mirrored networking a connection left to
    /// the routing table is refused here.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_port_bound_to_lo_is_reached() {
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind_device(Some(b"lo")).unwrap();
        socket
            .bind((std::net::Ipv4Addr::LOCALHOST, 0).into())
            .unwrap();
        let listener = socket.listen(1).unwrap();
        let port = listener.local_addr().unwrap().port();

        // The backlog completes the handshake, so a refusal is an error here
        // rather than an accept that never returns.
        connect(port, true).await.unwrap();
        listener.accept().await.unwrap();
    }

    /// A port the runtime published since v0.53 is bound to `127.0.0.1` and
    /// no device, and a sandbox's forward reaches it. On WSL with mirrored
    /// networking a connection held to `lo` hangs here, which is what every
    /// session's chat did on v0.54 before the plain attempt went first.
    #[tokio::test]
    async fn a_sandbox_port_bound_to_no_device_is_reached() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::time::timeout(Duration::from_secs(5), connect(port, true))
            .await
            .expect("connected within five seconds")
            .unwrap();
        listener.accept().await.unwrap();
    }

    /// A sandbox's forward to a port nothing listens on is refused, and soon:
    /// the second attempt, through `lo`, is bounded, since on WSL it would
    /// otherwise hang for two minutes.
    #[tokio::test]
    async fn a_sandbox_port_nothing_listens_on_is_refused_soon() {
        let port = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let said = tokio::time::timeout(Duration::from_secs(10), connect(port, true))
            .await
            .expect("an answer within ten seconds");
        assert!(said.is_err());
    }

    /// A worktree session's forward reaches a listener on `127.0.0.1` bound
    /// to no device, as its chat host is. On WSL with mirrored networking a
    /// connection held to `lo` hangs here instead, so the wait is bounded.
    #[tokio::test]
    async fn a_worktree_forward_reaches_a_plain_listener() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut session = Session::new("wt".into(), String::new(), String::new());
        session.backend = Kind::Worktree;
        session.sandbox = format!("hura-forward-test-{port}");

        let lease = acquire(&session, port, Loopback::V4)
            .await
            .expect("a forward");
        assert_eq!(lease.local, port, "nothing between it and the listener");
        tokio::time::timeout(Duration::from_secs(5), lease.connect())
            .await
            .expect("connected within five seconds")
            .unwrap();
        listener.accept().await.unwrap();

        // Stopped before the runtime goes. On Windows a child's output is
        // read on a blocking thread, which the runtime waits for as it shuts
        // down, and a forward still running would never let that read end.
        drop(lease);
        stop_now(&session.sandbox, port);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// Against a real sandbox: one with something listening, reached
    /// through a forward, by several connections at once that share it.
    ///
    /// ```text
    /// HURA_LIVE_SANDBOX=fwd-probe HURA_LIVE_PORT=8000 \
    ///   cargo test -p hurad -- --ignored forward
    /// ```
    #[tokio::test]
    #[ignore]
    async fn a_forward_is_started_once_and_shared() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let sandbox = std::env::var("HURA_LIVE_SANDBOX").expect("HURA_LIVE_SANDBOX");
        let port: u16 = std::env::var("HURA_LIVE_PORT").map_or(8000, |p| p.parse().unwrap());
        let mut session = Session::new("live".into(), String::new(), String::new());
        session.sandbox = sandbox;

        let mut leases = Vec::new();
        for _ in 0..4 {
            leases.push(
                acquire(&session, port, Loopback::V4)
                    .await
                    .expect("a forward"),
            );
        }
        let local = leases[0].local;
        assert!(
            leases.iter().all(|l| l.local == local),
            "one forward, shared"
        );

        let mut stream = leases[0].connect().await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        // Read what arrives rather than to the end: the forward does not pass
        // on the service closing its side -- measured against 0.0.110, the
        // reply arrives whole and the socket stays open -- so a read to EOF
        // waits for ever. A browser never notices, because a dev server sends
        // a length.
        let mut buf = vec![0u8; 4096];
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf))
            .await
            .expect("a reply within ten seconds")
            .unwrap();
        let reply = String::from_utf8_lossy(&buf[..n]);
        assert!(reply.starts_with("HTTP/1."), "{reply}");
    }

    /// What `hurad relay` says is what this reads the port from.
    #[test]
    fn the_relay_announces_its_port_in_words_this_reads() {
        let line = crate::relay::announce(44620, "127.0.0.1", 5173, "hura-a");
        assert_eq!(bound_port(&line), Some(44620));
    }
}
