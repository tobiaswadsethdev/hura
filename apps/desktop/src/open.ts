// Links leave the window through the system's browser.
//
// A Tauri window has no browser behind it, so an anchor with
// `target="_blank"` -- every link to a ticket, a release, a remote -- was a
// click that did nothing. One listener for the whole document hands such a
// click to the opener plugin instead, so every link in the window works the
// same way without each of them knowing, including the ones in a ticket's
// description. The capability lets it open `http`, `https` and `mailto` and
// nothing else, and this checks the same three before asking.
//
// A link to a ticket or a pull request one of the trackers reads is asked
// about first, and opens beside the sidebar instead (see `openLinksWith`).
// ⌘-click or a middle click still means the browser, as does a link marked
// `data-browser` -- the one in a ticket's own header, which is there to
// leave. A terminal's addresses, which open on a ⌘-click (Ctrl elsewhere),
// are asked about the same way (`openLink`).

import { openUrl } from "@tauri-apps/plugin-opener";

const EXTERNAL = /^(https?:|mailto:)/i;

/// Open an address in the system's browser or mail client. Anything that is
/// not a web or mail address is refused here rather than handed on.
export function openExternal(url: string) {
  if (!EXTERNAL.test(url)) return;
  void openUrl(url).catch((e) => console.error("could not open", url, e));
}

/// Something in the window that opens some links itself, asked before the
/// browser is: whether it took this one.
type Opener = (href: string) => Promise<boolean>;
let opener: Opener | null = null;

/// Ask `open` about every link clicked from now on, before the browser has
/// it; `null` stops asking.
export function openLinksWith(open: Opener | null) {
  opener = open;
}

/// Open an address beside the sidebar when the window takes it, and in the
/// browser when not.
export function openLink(href: string) {
  if (!EXTERNAL.test(href)) return;
  if (!opener) return openExternal(href);
  // A ticket the sidebar has no row for is read before it opens, which
  // takes a moment: the pointer says so meanwhile.
  const root = document.documentElement;
  root.style.cursor = "progress";
  opener(href)
    .then(
      (took) => took || openExternal(href),
      () => openExternal(href),
    )
    .finally(() => (root.style.cursor = ""));
}

/// Route clicks on external links to `openExternal`, for the life of the
/// window. Middle-click as well, which a browser would open in a new tab.
export function routeLinks() {
  const onClick = (e: MouseEvent) => {
    const primary = e.type === "click" && e.button === 0;
    const middle = e.type === "auxclick" && e.button === 1;
    if (e.defaultPrevented || !(primary || middle)) return;
    const a = (e.target as Element | null)?.closest?.("a[href]");
    const href = a?.getAttribute("href");
    if (!href || !EXTERNAL.test(href)) return;
    e.preventDefault();
    const elsewhere = middle || e.metaKey || e.ctrlKey || a?.closest("[data-browser]");
    if (elsewhere) return openExternal(href);
    openLink(href);
  };
  document.addEventListener("click", onClick);
  document.addEventListener("auxclick", onClick);
}
