// The window's minimize, maximize and close, on Windows and Linux.
//
// There the window has no frame of its own (`tauri.windows.conf.json`,
// `tauri.linux.conf.json`), so the top of the page is the title bar, as it is
// on macOS: the sidebar's head and the headers beside it are dragged to move
// the window and double-clicked to maximize it. These stand where the system's
// buttons stood, at the top right, over whichever header reaches the window's
// right edge; that header keeps `--window-controls` clear at its end (see
// `style.css`).
//
// Measured from what T3 Code shows on Windows, which is Electron's title bar
// overlay and so Chromium's caption buttons (`win_caption_button.cc`): 45
// pixels wide with a pixel between them, as tall as the top bar, a hover of
// the glyph's own colour at a tenth and a press at a fifth, and close red
// under a white glyph. Linux gets the same three rather than an imitation of
// whichever desktop it is on: they belong to the window's look, not the
// system's.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

import { CaptionClose, CaptionMaximize, CaptionMinimize, CaptionRestore } from "../icons";
import { cn } from "../lib/cn";

/// Whether the page draws the window's buttons: anywhere but a Mac, inside the
/// app rather than a browser pointed at Vite.
export const FRAMELESS = !navigator.userAgent.includes("Mac") && "__TAURI_INTERNALS__" in window;

const button =
  "inline-flex h-full w-[45px] cursor-default items-center justify-center text-foreground transition-[background-color,color] duration-150";

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  // The glyph follows the window however it got there: this button, a
  // double-click on the header, a drag to the top of the screen, a shortcut.
  // Asked on every resize and once more when the resizing has stopped: on
  // GTK the new size can arrive before the window says it is maximized, so
  // the first answer can still be the old one.
  useEffect(() => {
    const win = getCurrentWindow();
    let live = true;
    let unlisten: (() => void) | undefined;
    let again: ReturnType<typeof setTimeout> | undefined;
    const ask = () => {
      win
        .isMaximized()
        .then((m) => live && setMaximized(m))
        .catch(() => {});
    };
    const read = () => {
      ask();
      clearTimeout(again);
      again = setTimeout(ask, 150);
    };
    ask();
    win
      .onResized(read)
      .then((off) => (live ? (unlisten = off) : off()))
      .catch(() => {});
    return () => {
      live = false;
      clearTimeout(again);
      unlisten?.();
    };
  }, []);

  const win = getCurrentWindow();
  return (
    // Above the settings card's backdrop and the palette's (1500), as the
    // system's own buttons would be, and under the tooltips (2000), so their
    // own can be read. Out of the tab order, as the system's are: the
    // keyboard has its own ways to do all three.
    <div data-tw className="fixed top-0 right-0 z-[1900] flex h-(--topbar) gap-px" role="group" aria-label="Window">
      <button
        tabIndex={-1}
        className={cn(button, "hover:bg-[rgb(var(--fg)/0.102)] active:bg-[rgb(var(--fg)/0.2)]")}
        title="Minimize"
        aria-label="Minimize"
        onClick={() => void win.minimize()}
      >
        <CaptionMinimize />
      </button>
      <button
        tabIndex={-1}
        className={cn(button, "hover:bg-[rgb(var(--fg)/0.102)] active:bg-[rgb(var(--fg)/0.2)]")}
        title={maximized ? "Restore" : "Maximize"}
        aria-label={maximized ? "Restore" : "Maximize"}
        onClick={() => void win.toggleMaximize()}
      >
        {maximized ? <CaptionRestore /> : <CaptionMaximize />}
      </button>
      <button
        tabIndex={-1}
        className={cn(button, "hover:bg-[#e81123] hover:text-white active:bg-[rgb(232_17_35/0.596)] active:text-white")}
        title="Close"
        aria-label="Close"
        onClick={() => void win.close()}
      >
        <CaptionClose />
      </button>
    </div>
  );
}
