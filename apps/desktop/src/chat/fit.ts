import { type RefObject, useCallback, useEffect, useLayoutEffect } from "react";

/// A composer that grows with what is typed: a chat's, and the one a new
/// session's task is written in. How far is the stylesheet's `max-height`,
/// past which it scrolls.
///
/// Measured again when the box changes width as well as when `deps` change,
/// because the same words wrap to more lines in a narrower box. When only a
/// change of text measured it, a composer drawn while the middle was squeezed
/// to a sliver took its placeholder at a word to a line, stood at its full
/// height, and stayed that tall and empty after the middle had its width back.
/// Not while hidden: a tab out of sight has no width at all, and it is measured
/// again as it comes back.
export function useFitHeight(box: RefObject<HTMLTextAreaElement | null>, deps: readonly unknown[]) {
  const fit = useCallback(() => {
    const el = box.current;
    if (!el || el.clientWidth === 0) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [box]);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useLayoutEffect(fit, [fit, ...deps]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    let width = el.clientWidth;
    let frame = 0;
    const observer = new ResizeObserver(() => {
      // A change of height is this measuring itself.
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      // In the next frame rather than in here, where setting the height the
      // observer is watching would be reported as a resize loop.
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fit);
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [box, fit]);
}
