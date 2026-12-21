// The setup's screens: where it will go, then installing, then done (or what
// went wrong). One window, no pages to step through: the NSIS installer's
// welcome, folder and finish pages are the two rows here and a button.
//
// The app's updater runs it too. Then it starts installing on its own, since
// the button for that was pressed in the app, and closes once the app is open
// again.
//
// The work is the Rust side's (`src-tauri/src/main.rs`), which runs the NSIS
// installer silently. That installer reports nothing while it runs, so the
// bar says it is busy rather than how far along it is; it takes seconds.

import { invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useLayoutEffect, useRef, useState } from "react";

import mark from "../src-tauri/icons/icon.svg";
import { CaptionClose, CaptionMinimize } from "../src/icons";
import { cn } from "../src/lib/cn";
import { SettingsGroup, SettingsRow } from "../src/settings/layout";
import { Button, InlineButton } from "../src/ui/button";
import { Switch } from "../src/ui/switch";

/// What the Rust side's `about` says.
type About = {
  product: string;
  version: string;
  location: string;
  installed: { version: string | null } | null;
  running: boolean;
  shortcut: boolean;
  unavailable: string | null;
  /// Set when the app's updater started the setup. `restart` when the
  /// installer is to start the app again afterwards, as the app asks it to.
  update: { restart: boolean } | null;
};

type Phase =
  | { at: "ready" }
  | { at: "installing" }
  /// Installed. `opening` while the app is being started, and `error` when
  /// it could not be: it is installed either way, so Open stays to try again.
  | { at: "done"; opening?: boolean; error?: string }
  | { at: "failed"; error: string };

/// Drawn in a browser pointed at `npm run dev:setup`, where there is no Rust
/// side to ask: the first screen, saying it cannot install from there.
const BROWSER: About = {
  product: "hura",
  version: "0.0.0",
  location: "C:\\Users\\you\\AppData\\Local\\hura",
  installed: null,
  running: false,
  shortcut: true,
  unavailable: "Open the setup itself to install.",
  update: null,
};

export function Setup() {
  const [about, setAbout] = useState<About | null>(null);
  const [location, setLocation] = useState("");
  const [shortcut, setShortcut] = useState(true);
  const [phase, setPhase] = useState<Phase>({ at: "ready" });

  useEffect(() => {
    const got = isTauri() ? invoke<About>("about") : Promise.resolve(BROWSER);
    got
      .then((a) => {
        setAbout(a);
        setLocation(a.location);
        setShortcut(a.shortcut);
      })
      .catch((e) => setPhase({ at: "failed", error: String(e) }));
  }, []);

  // The window opens hidden and is shown once there is something in it.
  const drawn = about !== null || phase.at === "failed";
  useLayoutEffect(() => {
    if (drawn && isTauri()) void getCurrentWindow().show();
  }, [drawn]);

  const install = async () => {
    setPhase({ at: "installing" });
    try {
      await invoke("install", { location, shortcut });
      setPhase({ at: "done" });
    } catch (e) {
      setPhase({ at: "failed", error: String(e) });
    }
  };

  // An update installs where the app is and leaves its shortcuts alone, so
  // it has nothing to ask. The installer starts the app again, and this
  // window waits for it rather than leave the screen empty in between.
  const update = async (restart: boolean) => {
    setPhase({ at: "installing" });
    try {
      await invoke("update");
    } catch (e) {
      setPhase({ at: "failed", error: String(e) });
      return;
    }
    if (restart) {
      setPhase({ at: "done", opening: true });
      if (await invoke<boolean>("started").catch(() => false)) {
        await getCurrentWindow().close();
        return;
      }
    }
    setPhase({ at: "done" });
  };

  // Once, for the update the setup was started for. Not again after a
  // failure: Try Again goes back to the button.
  const begun = useRef(false);
  useEffect(() => {
    if (about?.update && !about.unavailable && !begun.current) {
      begun.current = true;
      void update(about.update.restart);
    }
  }, [about]);

  const change = async () => {
    const picked = await invoke<string | null>("choose", { location });
    if (picked) setLocation(picked);
  };

  const product = about?.product ?? "hura";
  const busy = phase.at === "installing";

  // Once it has started, what it was asked to do stays on screen as it was
  // asked, with nothing left to change.
  const locked = phase.at !== "ready";
  const open = () => {
    setPhase({ at: "done", opening: true });
    invoke("open", { location })
      .then(() => getCurrentWindow().close())
      .catch((e) => setPhase({ at: "done", error: String(e) }));
  };

  return (
    <div data-tw className="setup">
      <Controls closable={!busy} />
      <main className="setup-body">
        <div className="setup-mark" data-busy={busy || undefined}>
          <img src={mark} alt="" draggable={false} />
          <span className="setup-glow" aria-hidden />
        </div>
        <div className="setup-hero">
          <h1 className="setup-name">{product}</h1>
          {about && <span className="version-chip">{about.version}</span>}
        </div>
        <p className="setup-line">{about ? line(about, phase) : "\u00a0"}</p>

        {about && (
          <SettingsGroup className="setup-rows">
            <SettingsRow
              title="Location"
              description={<code className="setup-path">{location}</code>}
              control={
                // An installed app is updated where it is: moving it is
                // uninstalling and installing again.
                !about.installed &&
                !locked && (
                  <Button variant="outline" size="sm" disabled={!!about.unavailable} onClick={() => void change()}>
                    Change
                  </Button>
                )
              }
            />
            <SettingsRow
              title="Desktop shortcut"
              description={`A shortcut to ${product} on the desktop.`}
              control={
                // An update leaves the shortcuts as they are, so for one this
                // only says whether there is one.
                <Switch
                  checked={shortcut}
                  disabled={locked || !!about.update}
                  onCheckedChange={setShortcut}
                  aria-label="Desktop shortcut"
                />
              }
            />
          </SettingsGroup>
        )}

        {phase.at === "ready" && about?.installed && about.running && (
          <p className="setup-note">{product} is open, and closes while it is installed.</p>
        )}
        {phase.at === "ready" && about?.unavailable && <p className="setup-note">{about.unavailable}</p>}
        {phase.at === "done" && phase.error && (
          <div className="setup-failed">
            <p className="error">{phase.error}</p>
          </div>
        )}
        {phase.at === "failed" && (
          <div className="setup-failed">
            <p className="error">{phase.error}</p>
            {isTauri() && (
              <InlineButton tone="muted" onClick={() => void invoke("classic")}>
                Use the Standard Installer
              </InlineButton>
            )}
          </div>
        )}

        <div className="setup-foot">
          {phase.at === "ready" && about && (
            <Button
              size="lg"
              disabled={!!about.unavailable}
              autoFocus
              onClick={() => void (about.update ? update(about.update.restart) : install())}
            >
              {action(about)}
            </Button>
          )}
          {busy && (
            <div className="setup-progress" role="progressbar" aria-label="Installing">
              <span />
            </div>
          )}
          {phase.at === "done" && (
            <>
              <Button variant="outline" size="lg" onClick={() => void getCurrentWindow().close()}>
                Close
              </Button>
              <Button size="lg" autoFocus disabled={phase.opening} onClick={open}>
                {phase.opening ? "Opening…" : `Open ${product}`}
              </Button>
            </>
          )}
          {phase.at === "failed" && about && (
            <Button size="lg" autoFocus onClick={() => setPhase({ at: "ready" })}>
              Try Again
            </Button>
          )}
        </div>
      </main>
    </div>
  );
}

/// The sentence under the name.
function line(about: About, phase: Phase): string {
  const { product, version, installed } = about;
  switch (phase.at) {
    case "installing":
      return about.update ? `Updating ${product} to ${version}…` : `Installing ${product} ${version}…`;
    case "done":
      return `${product} ${version} is installed.`;
    case "failed":
      return `${product} ${version} was not installed.`;
  }
  if (!installed) return `The desktop app, installed for this Windows account.`;
  const was = installed.version;
  if (!was) return `${product} is installed already, and this replaces it.`;
  switch (compare(version, was)) {
    case 0:
      return `${version} is installed already, and this installs it again.`;
    case 1:
      return `Updates ${was} to ${version}.`;
    default:
      return `${was} is installed, which is newer than this.`;
  }
}

/// The button's word for what it will do.
function action(about: About): string {
  const was = about.installed?.version;
  if (!about.installed || !was) return "Install";
  switch (compare(about.version, was)) {
    case 0:
      return "Reinstall";
    case 1:
      return "Update";
    default:
      return `Install ${about.version}`;
  }
}

/// `a` against `b`, as versions: 1 newer, 0 the same, -1 older.
function compare(a: string, b: string): number {
  const parts = (v: string) => v.split(/[.+-]/).slice(0, 3).map((n) => Number.parseInt(n, 10) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i++) {
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0) ? 1 : -1;
  }
  return 0;
}

/// The window's minimize and close, as the app draws its own
/// (`src/shell/WindowControls.tsx`), over a head that drags the window.
/// There is nothing to maximize. Close is gone while installing, since the
/// installer would carry on without anything left to say how it went.
function Controls({ closable }: { closable: boolean }) {
  const button =
    "inline-flex h-full w-[45px] cursor-default items-center justify-center text-foreground transition-[background-color,color] duration-150";
  const win = () => getCurrentWindow();
  return (
    <header className="setup-head" data-tauri-drag-region>
      <div className="flex h-full gap-px" role="group" aria-label="Window">
        <button
          tabIndex={-1}
          className={cn(button, "hover:bg-[rgb(var(--fg)/0.102)] active:bg-[rgb(var(--fg)/0.2)]")}
          title="Minimize"
          aria-label="Minimize"
          onClick={() => void win().minimize()}
        >
          <CaptionMinimize />
        </button>
        {closable && (
          <button
            tabIndex={-1}
            className={cn(button, "hover:bg-[#e81123] hover:text-white active:bg-[rgb(232_17_35/0.596)] active:text-white")}
            title="Close"
            aria-label="Close"
            onClick={() => void win().close()}
          >
            <CaptionClose />
          </button>
        )}
      </div>
    </header>
  );
}
