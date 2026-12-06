// The about screen: which versions are talking to each other, and whether a
// newer one is on offer.
//
// Three versions matter and they move independently. This window updates from
// the release page, `hurad` updates itself on the server, and the agent's
// version is whatever the sandbox image carries -- so "which hura is this" is
// three answers, and a mismatch between the first two is the usual reason a
// new button does nothing.
//
// The update check is here, as a button, so that learning about a release does
// not need a restart. See `Update.tsx` for the state behind it.

import { useEffect, useState } from "react";

import { api, kindOf, messageOf, type About as AboutView } from "./api";
import { useConfirm } from "./Confirm";
import type { UpdateView } from "./gen/UpdateView";
import {
  About as AboutGlyph,
  Agent,
  Busy,
  Clean,
  Desktop,
  Docs,
  Elsewhere,
  Heads,
  Notes,
  Refresh,
  Report,
  Servers,
  Toolchain,
  Upgrade,
} from "./icons";
import { Screen } from "./Screen";
import { checkForUpdate, installUpdate, percent, useUpdate } from "./Update";

const REPO = "https://github.com/tobiaswadsethdev/hura";

export function AboutScreen({
  server,
  agent,
  onClose,
}: {
  server: string | null;
  /// The selected session's agent, as its status line reports it. Absent
  /// until one has run.
  agent: { version: string | null; model: string | null } | null;
  onClose: () => void;
}) {
  const [about, setAbout] = useState<AboutView | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Bumped when the server has restarted, so its row says what it came back as.
  const [asked, setAsked] = useState(0);

  useEffect(() => {
    let live = true;
    api
      .about(server)
      .then((a) => live && setAbout(a))
      .catch((e) => live && setError(messageOf(e)));
    return () => {
      live = false;
    };
  }, [server, asked]);

  // The window and the server release on their own, so their versions are not
  // expected to match. The protocol is what has to.
  const differs =
    about?.server_protocol != null && about.server_protocol !== about.protocol;

  return (
    <Screen icon={AboutGlyph} title="About" narrow onClose={onClose}>
      <div className="about-hero">
        <span className="about-mark">hura</span>
        {about && <span className="version-chip">{about.desktop}</span>}
      </div>
      {error && <p className="error">{error}</p>}

      <ul className="about-rows">
        <Row icon={Desktop} label="Desktop" value={about?.desktop} />
        {server && (
          <Row
            icon={Servers}
            label={`hurad · ${server}`}
            value={about?.server_version}
            note={
              about?.server_error ? (
                <span className="error" title={about.server_error}>
                  unreachable
                </span>
              ) : differs ? (
                <span
                  className="about-warn"
                  title={`The server speaks protocol ${about?.server_protocol} and this window speaks ${about?.protocol}. Update whichever is older.`}
                >
                  <Heads /> incompatible
                </span>
              ) : null
            }
          />
        )}
        {agent?.version && (
          <Row icon={Agent} label="Claude Code" value={agent.version} note={agent.model} />
        )}
      </ul>

      {server && about && !about.server_error && (
        <ServerUpdates server={server} onRestarted={() => setAsked((n) => n + 1)} />
      )}
      <Updates supported={about?.updater ?? null} />

      <nav className="about-links">
        <a href={`${REPO}/releases`} target="_blank" rel="noreferrer">
          <Notes /> Releases
        </a>
        <a href={`${REPO}/tree/main/docs`} target="_blank" rel="noreferrer">
          <Docs /> Docs
        </a>
        <a href={`${REPO}/issues/new/choose`} target="_blank" rel="noreferrer">
          <Report /> Report a Bug
        </a>
      </nav>
    </Screen>
  );
}

function Row({
  icon: Icon,
  label,
  value,
  note,
}: {
  icon: React.ComponentType;
  label: string;
  value: string | null | undefined;
  note?: React.ReactNode;
}) {
  return (
    <li>
      <Icon />
      <span className="about-label">{label}</span>
      <code className="about-value">{value ?? "unknown"}</code>
      {note && <span className="about-note">{note}</span>}
    </li>
  );
}

/// Where the server card is. `checked` is when the versions were last asked.
type ServerPhase =
  | { at: "checking" }
  | { at: "shown"; view: UpdateView; checked: number }
  | { at: "downloading"; version: string }
  | { at: "restarting"; version: string }
  | { at: "restarted"; version: string }
  | { at: "unsupported" }
  | { at: "failed"; why: string };

/// The server's update card: whether a newer `hurad` is out, and the buttons
/// that download it and restart the server onto it.
///
/// Asked when the screen opens rather than on a timer, since the answer comes
/// from github. Restarting asks first: sessions keep running, but every window
/// and phone on the server loses its connection for a moment.
function ServerUpdates({ server, onRestarted }: { server: string; onRestarted: () => void }) {
  const [p, setP] = useState<ServerPhase>({ at: "checking" });
  const { ask, dialog } = useConfirm();

  const check = () => {
    setP({ at: "checking" });
    api
      .serverUpdateStatus(server)
      .then((view) => setP({ at: "shown", view, checked: Date.now() }))
      .catch((e) =>
        setP(kindOf(e) === "unsupported" ? { at: "unsupported" } : { at: "failed", why: messageOf(e) }),
      );
  };
  useEffect(check, [server]);

  const restart = (version: string) => {
    setP({ at: "restarting", version });
    api
      .serverRestart(server)
      .then((v) => {
        setP({ at: "restarted", version: v });
        onRestarted();
      })
      .catch((e) => setP({ at: "failed", why: messageOf(e) }));
  };

  /// Download first, so a download that fails is said before anything stops.
  const updateAndRestart = (latest: string) => {
    setP({ at: "downloading", version: latest });
    api
      .serverUpdate(server)
      .then((view) => {
        if (view.staged) restart(view.staged);
        else setP({ at: "failed", why: view.error ?? `hurad ${latest} could not be downloaded` });
      })
      .catch((e) => setP({ at: "failed", why: messageOf(e) }));
  };

  const confirmRestart = (version: string, running: string) =>
    ask({
      title: `Restart hurad on ${server}?`,
      body:
        version === running ? (
          <>Sessions keep running. Every window and phone connected to it reconnects.</>
        ) : (
          <>
            It comes back as <code>{version}</code>. Sessions keep running; every window and phone
            connected to it reconnects.
          </>
        ),
      confirm: version === running ? "Restart" : "Update & Restart",
      onConfirm: () => (version === running ? restart(version) : updateAndRestart(version)),
    });

  const checkButton = (
    <button className="quiet" disabled={p.at === "checking"} onClick={check}>
      <Refresh className={p.at === "checking" ? "turning" : undefined} /> Check
    </button>
  );

  let card: React.ReactNode;
  if (p.at === "unsupported") {
    card = (
      <section className="update-card">
        <Servers />
        <div className="update-text">
          <b>This server cannot update from here</b>
          <span className="hint">
            It is older than remote updates: run <code>hurad update</code> on it, then restart it
          </span>
        </div>
      </section>
    );
  } else if (p.at === "downloading" || p.at === "restarting") {
    card = (
      <section className="update-card found">
        <Busy className="turning" />
        <div className="update-text">
          <b>{p.at === "downloading" ? `Downloading hurad ${p.version}` : "Restarting hurad"}</b>
          <span className="hint">
            {p.at === "downloading" ? "Then the server restarts" : "Sessions keep running · reconnecting"}
          </span>
        </div>
      </section>
    );
  } else if (p.at === "failed") {
    card = (
      <section className="update-card bad">
        <Heads />
        <div className="update-text">
          <b>Server update failed</b>
          <span className="hint" title={p.why}>
            {p.why}
          </span>
        </div>
        {checkButton}
      </section>
    );
  } else if (p.at === "shown" && (p.view.staged || p.view.newer)) {
    const { view } = p;
    // A release already downloaded needs only the restart; a newer one still
    // has to be fetched first.
    const next = view.staged ?? view.latest ?? view.running;
    card = (
      <section className="update-card found">
        <Upgrade />
        <div className="update-text">
          <b>hurad {next} is {view.staged ? "downloaded" : "available"}</b>
          <span className="hint">
            {view.staged ? "Applied when the server restarts" : `${server} runs ${view.running}`}
          </span>
        </div>
        <button className="go" onClick={() => confirmRestart(next, view.running)}>
          <Upgrade /> Update &amp; Restart
        </button>
      </section>
    );
  } else {
    const running = p.at === "shown" ? p.view.running : null;
    card = (
      <section className="update-card">
        {p.at === "checking" ? <Busy className="turning" /> : <Servers />}
        <div className="update-text">
          <b>
            {p.at === "checking"
              ? "Checking the server…"
              : p.at === "restarted"
                ? `Restarted as hurad ${p.version}`
                : p.view.error
                  ? "Could not check for server updates"
                  : "Server up to date"}
          </b>
          {p.at === "shown" && (
            <span className="hint" title={p.view.error ?? undefined}>
              {p.view.error ?? `Checked ${ago(p.checked)}`}
            </span>
          )}
        </div>
        {checkButton}
        {running && (
          <button className="quiet" onClick={() => confirmRestart(running, running)}>
            <Refresh /> Restart
          </button>
        )}
      </section>
    );
  }

  return (
    <>
      {card}
      {dialog}
    </>
  );
}

/// The update card. `supported` is the Rust side's answer, `null` while it is
/// still coming.
function Updates({ supported }: { supported: boolean | null }) {
  const p = useUpdate();
  // Re-rendered now and then so "checked 2m ago" does not stay "just now".
  const [, tick] = useState(0);
  useEffect(() => {
    const id = setInterval(() => tick((n) => n + 1), 30_000);
    return () => clearInterval(id);
  }, []);

  if (supported === false || p.at === "unsupported") {
    return (
      <section className="update-card">
        <Toolchain />
        <div className="update-text">
          <b>Built from source</b>
          <span className="hint">This platform has no installer, so pull and rebuild to update</span>
        </div>
        <a className="quiet" href={`${REPO}/blob/main/docs/install.md`} target="_blank" rel="noreferrer">
          <Elsewhere /> How
        </a>
      </section>
    );
  }

  const checkedAt = "checkedAt" in p ? p.checkedAt : null;
  const checkButton = (
    <button className="quiet" disabled={p.at === "checking"} onClick={() => void checkForUpdate()}>
      <Refresh className={p.at === "checking" ? "turning" : undefined} /> Check
    </button>
  );

  if (p.at === "found") {
    const { found } = p;
    return (
      <section className="update-card found">
        <Upgrade />
        <div className="update-text">
          <b>{found.version} is available</b>
          <span className="hint">
            {found.date
              ? `Released ${new Date(found.date).toLocaleDateString()} · the window restarts to install`
              : "The window restarts to install"}
          </span>
          {found.notes && (
            <details className="update-notes">
              <summary>What's new</summary>
              <pre>{found.notes}</pre>
            </details>
          )}
        </div>
        <button className="go" onClick={() => void installUpdate()}>
          <Upgrade /> Install &amp; Restart
        </button>
      </section>
    );
  }

  if (p.at === "installing") {
    const pct = percent(p.got, p.total);
    return (
      <section className="update-card found">
        <Busy className="turning" />
        <div className="update-text">
          <b>Installing {p.version}</b>
          <span className="hint">{pct ? `Downloaded ${pct}` : "Downloading…"} · restarts on its own</span>
          <span className="update-progress">
            <span style={{ width: pct ?? "0%" }} />
          </span>
        </div>
      </section>
    );
  }

  if (p.at === "failed") {
    return (
      <section className="update-card bad">
        <Heads />
        <div className="update-text">
          <b>{p.version ? `Could not install ${p.version}` : "Could not check for updates"}</b>
          <span className="hint" title={p.why}>
            {p.why}
          </span>
        </div>
        {p.version && (
          <a
            className="quiet"
            href={`${REPO}/releases/tag/desktop-v${p.version}`}
            target="_blank"
            rel="noreferrer"
          >
            <Elsewhere /> Download
          </a>
        )}
        {checkButton}
      </section>
    );
  }

  return (
    <section className="update-card">
      {p.at === "checking" ? <Busy className="turning" /> : <Clean />}
      <div className="update-text">
        <b>{p.at === "checking" ? "Checking…" : p.at === "current" ? "Up to date" : "Not checked yet"}</b>
        {checkedAt && <span className="hint">Checked {ago(checkedAt)}</span>}
      </div>
      {checkButton}
    </section>
  );
}

function ago(at: number): string {
  const s = Math.round((Date.now() - at) / 1000);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
  return new Date(at).toLocaleDateString();
}
