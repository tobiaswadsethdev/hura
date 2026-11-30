// Whether a strip of tabs is drawn as their glyphs alone: their names, until
// the names do not fit, rather than the last tab scrolled out of reach. The
// panel's tabs (`Dock.tsx`) and the tickets column's (`Inbox.tsx`), which on
// Windows and Linux both lose the width of the window's buttons when they are
// at its right edge.
//
// How wide the tabs were with their names is kept from the last time they
// were drawn with them, so widening the strip past that brings the names back.

import { type RefObject, useLayoutEffect, useRef, useState } from "react";

/// `shape` is whatever else the names' width depends on: which tabs there
/// are, a count beside one, the strip being there at all. Another shape is
/// measured afresh, with the names.
export function useBareTabs(strip: RefObject<HTMLElement | null>, shape: string): boolean {
  const named = useRef(0);
  const [bare, setBare] = useState(false);
  useLayoutEffect(() => setBare(false), [shape]);
  useLayoutEffect(() => {
    const el = strip.current;
    if (!el) return;
    const fit = () => {
      if (!bare && el.scrollWidth > el.clientWidth) {
        named.current = el.scrollWidth;
        setBare(true);
      } else if (bare && named.current <= el.clientWidth) {
        setBare(false);
      }
    };
    fit();
    // The strip, for its own width, and the tabs, for a font or a size
    // changed in the settings. A tab drawn at another width than when it was
    // first seen here, while the names are off, means the width they need has
    // changed too, smaller as likely as larger: they are measured again.
    const seen = new Map<Element, number>();
    const watch = new ResizeObserver((entries) => {
      for (const { target, contentRect } of entries) {
        if (target === el) continue;
        const was = seen.get(target);
        seen.set(target, contentRect.width);
        if (bare && was !== undefined && was !== contentRect.width) {
          setBare(false);
          return;
        }
      }
      fit();
    });
    watch.observe(el);
    for (const tab of el.children) watch.observe(tab);
    return () => watch.disconnect();
  }, [bare, shape, strip]);
  return bare;
}
