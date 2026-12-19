// Every `title` in the window, drawn as T3 Code's tooltip rather than the
// system's: a small card over the control, 4 pixels above it (below it where
// there is no room), that fades and grows in, with a shortcut at the end of
// the text drawn as a key.
//
// One layer for the whole window rather than a component at each control:
// the window has hundreds of `title`s, and every one of them is the right
// text already. While the pointer is on a control (or the keyboard has put
// the focus there) its `title` is held here, so the system does not draw its
// own as well, and put back when it leaves.
//
// The timing is Base UI's, which T3 Code's tooltips are: 600 ms before the
// first opens, and none for the next while one has just closed, so running
// the pointer along a row of icons reads each at once.

import { scrolledByHand } from "./byHand";

const OPEN_MS = 600;
const WARM_MS = 400;
const GAP = 4;
const EDGE = 6;
/// The most a control may measure, each way, to open at once after another.
const SMALL = 48;

/// "Send (Enter)", "Search Conversations (Ctrl+Shift+F)": the words, and the
/// shortcut in the brackets at the end when it is one.
const SHORTCUT =
  /^(.*\S)\s*\(((?:Ctrl|Cmd|Command|Option|Alt|Shift|Esc|Enter|Return|Tab|Space|F\d{1,2}|[⌘⌥⇧⌃↵])[^()]*)\)$/;

export function installTooltips() {
  const tip = document.createElement("div");
  tip.className = "tip";
  tip.setAttribute("role", "tooltip");
  tip.setAttribute("aria-hidden", "true");
  document.body.append(tip);

  /// The element whose tip this is, and its words.
  let target: Element | null = null;
  let text = "";
  let timer = 0;
  let closedAt = 0;
  /// Every title held back from the system: each element with one from the
  /// pointer up to the page, and the focused control's. The system draws the
  /// nearest title under a resting pointer, whichever it is, so holding only
  /// the one shown left the row round an icon its title, and a row's tip
  /// came up beside the icon's. Each goes back once the pointer has left it.
  const held = new Map<Element, string>();
  let pointerAt: Element | null = null;
  let focused: Element | null = null;

  const titleOf = (el: Element) => {
    const said = el.getAttribute("title");
    if (said !== null) {
      held.set(el, said);
      el.removeAttribute("title");
    }
    return held.get(el);
  };

  /// Gives back every title but those still under the pointer or focused.
  const release = () => {
    for (const [el, said] of held) {
      const under = pointerAt !== null && el.contains(pointerAt);
      if (under || el === focused) continue;
      if (el.isConnected && !el.hasAttribute("title")) el.setAttribute("title", said);
      held.delete(el);
    }
  };

  /// Holds every title from `at` up, and says the nearest.
  const holdFrom = (at: Element) => {
    let nearest: Element | null = null;
    for (let el: Element | null = at; el; el = el.parentElement) {
      const said = titleOf(el);
      if (!nearest && said?.trim()) nearest = el;
    }
    release();
    return nearest;
  };

  // A title set again while held -- a row's that says how long ago -- is
  // taken back at once, and is what its tip says from then on.
  new MutationObserver((changes) => {
    for (const { target: el } of changes) {
      if (!(el instanceof Element) || !held.has(el) || !el.hasAttribute("title")) continue;
      titleOf(el);
      if (el === target) {
        text = held.get(el) ?? text;
        if (tip.hasAttribute("data-open")) show();
      }
    }
  }).observe(document.documentElement, { subtree: true, attributes: true, attributeFilter: ["title"] });

  /// Puts the tip away. The titles stay held while the pointer is there: a
  /// press or a key closes the tip, and giving them back then had the
  /// system's come up in its place.
  const hide = () => {
    clearTimeout(timer);
    target = null;
    if (tip.hasAttribute("data-open")) {
      tip.removeAttribute("data-open");
      closedAt = Date.now();
    }
  };

  const draw = () => {
    tip.replaceChildren();
    const m = SHORTCUT.exec(text);
    const words = document.createElement("span");
    words.textContent = m ? m[1] : text;
    tip.append(words);
    if (m) {
      const key = document.createElement("kbd");
      key.textContent = m[2];
      tip.append(key);
    }
  };

  const show = () => {
    if (!target || !target.isConnected) return hide();
    draw();
    const r = target.getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = tip;
    let top = r.top - h - GAP;
    let side = "top";
    if (top < EDGE) {
      top = r.bottom + GAP;
      side = "bottom";
    }
    const left = Math.min(Math.max(EDGE, r.left + r.width / 2 - w / 2), window.innerWidth - w - EDGE);
    tip.style.left = `${Math.round(left)}px`;
    tip.style.top = `${Math.round(top)}px`;
    tip.dataset.side = side;
    tip.setAttribute("data-open", "");
  };

  const arm = (el: Element) => {
    if (el === target) return;
    hide();
    const said = held.get(el);
    if (!said || !said.trim()) return;
    target = el;
    text = said;
    // At once after another only for a control the size of an icon, as
    // along a toolbar. A row -- a pull request, a ticket -- waits its turn
    // every time: running the pointer down a list otherwise opened each
    // row's at once, and one was always up until the pointer left the list.
    const { width, height } = el.getBoundingClientRect();
    const warm = Date.now() - closedAt < WARM_MS && width <= SMALL && height <= SMALL;
    timer = window.setTimeout(show, warm ? 0 : OPEN_MS);
  };

  // The nearest title under the pointer is the tip's: a control inside one
  // that has a title of its own -- a branch chip's copy button, an icon on
  // a pull request's row -- takes over from it.
  document.addEventListener(
    "pointerover",
    (e) => {
      const at = e.target as Element | null;
      if (!at) return;
      pointerAt = at;
      const el = holdFrom(at);
      if (el) arm(el);
      else hide();
    },
    true,
  );
  // Out of the window altogether: everything goes back.
  document.addEventListener(
    "pointerout",
    (e) => {
      if (e.relatedTarget) return;
      pointerAt = null;
      hide();
      release();
    },
    true,
  );
  // From the keyboard too, as T3 Code's do, but not for a click's focus.
  document.addEventListener(
    "focusin",
    (e) => {
      const el = e.target as Element | null;
      if (!el || !el.matches(":focus-visible")) return;
      if (titleOf(el)?.trim()) {
        focused = el;
        arm(el);
      }
    },
    true,
  );
  document.addEventListener(
    "focusout",
    (e) => {
      if (e.target !== focused) return;
      if (target === focused) hide();
      focused = null;
      release();
    },
    true,
  );
  // Whatever is done next puts it away: a press, a key, the wheel.
  for (const kind of ["pointerdown", "keydown", "wheel"] as const) {
    document.addEventListener(kind, hide, true);
  }
  // A scroll of yours puts it away; the window scrolling itself -- the
  // conversation keeping up with a reply -- carries the control, and the
  // tip goes with it (see `byHand.ts`).
  window.addEventListener(
    "scroll",
    () => {
      if (scrolledByHand()) hide();
      else if (tip.hasAttribute("data-open")) show();
    },
    true,
  );
  window.addEventListener("blur", hide);
}
