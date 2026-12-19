// Whether a scroll is the person's own, or the window's.
//
// A menu, a list or a tooltip goes away when you scroll: it was about what
// was under it, and that has moved. But the window scrolls by itself too --
// the conversation keeps to its bottom while a reply comes in, and grows as
// a picture or a diff fills in -- and every one of those closed whatever was
// open, at each new line of the reply. A scroll event does not say who
// scrolled, so this watches what a person scrolls with: the wheel or the
// trackpad, a finger, the keys that scroll. A scroll soon after one of those
// is theirs. Dragging a scrollbar starts with a press, which closes a menu by
// itself.

const KEYS = new Set(["PageUp", "PageDown", "Home", "End", "ArrowUp", "ArrowDown", " "]);
/// How long after the wheel, a finger or a key a scroll is still theirs: the
/// momentum after a trackpad flick goes on firing wheel events, so this only
/// needs to cover the gap between one event and the scroll it causes.
const AFTER_MS = 300;

let at = 0;
const mark = () => void (at = performance.now());
for (const kind of ["wheel", "touchmove"] as const) {
  document.addEventListener(kind, mark, { capture: true, passive: true });
}
document.addEventListener("keydown", (e) => KEYS.has(e.key) && mark(), true);

/// Whether the scroll going on now is the person's doing.
export function scrolledByHand(): boolean {
  return performance.now() - at < AFTER_MS;
}
