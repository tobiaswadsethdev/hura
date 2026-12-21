// A reply being written, drawn at an even pace rather than as it arrives.
//
// The stream comes in bursts: a few words, nothing for a tenth of a second,
// a sentence. Drawn as it came, the reply stuttered, and the conversation
// under it jumped a line at a time to keep up. So the text is let out a
// little every frame, at a speed that would use up what is waiting in about
// `LAG_MS` -- the speed set again whenever more comes, so a burst is spread
// over the gap after it instead of landing at once -- and the conversation
// glides to its bottom rather than leaping there.

import { type RefObject, useCallback, useEffect, useRef, useState } from "react";

import { lessMotion } from "../Fold";

/// How far behind the stream the drawn text runs, at most and about.
const LAG_MS = 250;
/// The slowest it is let out, in characters a millisecond, so the last few
/// words of a burst do not crawl.
const SLOWEST = 0.04;

/// As much of `text` as has been let out so far: all of it at once when
/// motion is turned down, or when it is not growing (`text` that is not the
/// last one's continuation is another text, and starts again).
export function useSmoothText(text: string): string {
  const [shown, setShown] = useState(0);
  const at = useRef({ shown: 0, speed: SLOWEST, text: "" });
  const frame = useRef(0);

  useEffect(() => {
    const s = at.current;
    if (!text.startsWith(s.text)) s.shown = 0;
    s.text = text;
    if (lessMotion()) {
      s.shown = text.length;
      setShown(text.length);
      return;
    }
    s.speed = Math.max(SLOWEST, (text.length - s.shown) / LAG_MS);
    if (frame.current) return;
    let last = performance.now();
    const step = (now: number) => {
      const s = at.current;
      s.shown = Math.min(s.text.length, s.shown + s.speed * (now - last));
      last = now;
      setShown(Math.floor(s.shown));
      frame.current = s.shown < s.text.length ? requestAnimationFrame(step) : 0;
    };
    frame.current = requestAnimationFrame(step);
  }, [text]);
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    },
    [],
  );

  return text.slice(0, shown);
}

/// Whether the foot of `el` is too far below to glide to.
export function farFromFoot(el: HTMLElement): boolean {
  return el.scrollHeight - el.clientHeight - el.scrollTop > el.clientHeight * 0.75;
}

/// Keeps `scroller` at its bottom by gliding there: each frame a share of
/// the way that is left, so a new line slides into view. A long way -- a
/// conversation opened, a card that came in tall -- is jumped, since gliding
/// a screenful at a time only makes it slow.
///
/// Returns the call that starts it, and the check the scroll handler asks
/// whether a scroll was this one's own rather than someone's who has moved.
export function useGlide(scroller: RefObject<HTMLElement | null>) {
  const frame = useRef(0);
  /// Where this last put the scroll, to tell its own scroll events apart.
  const placed = useRef<number | null>(null);

  const glide = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    if (farFromFoot(el) || lessMotion()) {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      el.scrollTop = el.scrollHeight;
      placed.current = el.scrollTop;
      return;
    }
    if (frame.current) return;
    const step = () => {
      const bottom = el.scrollHeight - el.clientHeight;
      const left = bottom - el.scrollTop;
      if (left <= 1) {
        el.scrollTop = bottom;
        placed.current = el.scrollTop;
        frame.current = 0;
        return;
      }
      el.scrollTop += Math.max(1, left * 0.2);
      placed.current = el.scrollTop;
      frame.current = requestAnimationFrame(step);
    };
    frame.current = requestAnimationFrame(step);
  }, [scroller]);

  /// Stops a glide under way: someone has scrolled.
  const stop = useCallback(() => {
    cancelAnimationFrame(frame.current);
    frame.current = 0;
  }, []);

  /// Whether the scroll the handler is told of is where this put it.
  const own = useCallback(() => {
    const el = scroller.current;
    return !!el && placed.current !== null && Math.abs(el.scrollTop - placed.current) < 1;
  }, [scroller]);

  useEffect(() => stop, [stop]);
  return { glide, stop, own };
}
