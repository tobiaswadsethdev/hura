// An image that opens on its own, over the window, when clicked: a screenshot
// fitted to the width of a message is too small to read, as on the phone. And
// one fitted to the window can still be, so it zooms.

import { useEffect, useRef, useState, type ImgHTMLAttributes } from "react";
import { createPortal } from "react-dom";
import { Close, Minus, Plus } from "./icons";

/// An `<img>` a click enlarges. Takes what an `<img>` takes.
export function Zoomable({ className, ...img }: ImgHTMLAttributes<HTMLImageElement>) {
  const [open, setOpen] = useState(false);
  const show = (e: React.SyntheticEvent) => {
    // Not also the card or row it is in, which may open on a click of its own.
    e.stopPropagation();
    e.preventDefault();
    setOpen(true);
  };
  return (
    <>
      <img
        {...img}
        className={className ? `${className} zoomable` : "zoomable"}
        role="button"
        tabIndex={0}
        onClick={show}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && show(e)}
      />
      {open && img.src && <Enlarged src={img.src} alt={img.alt} onClose={() => setOpen(false)} />}
    </>
  );
}

/// The most it zooms in, over the size that fits.
const MOST = 8;

/// The image as large as the window has room for, and no larger than it is,
/// to zoom into as Preview does: a pinch, or the wheel with ⌘ (Ctrl off a
/// Mac), about the pointer; a click on it to its actual size there and back;
/// +, − and 0. Zoomed, a drag or the wheel moves it. A click beside it or
/// Escape puts it away.
function Enlarged({ src, alt, onClose }: { src: string; alt?: string; onClose: () => void }) {
  const scrim = useRef<HTMLDivElement>(null);
  const picture = useRef<HTMLImageElement>(null);
  /// How far it is zoomed, 1 being the size that fits, and how far it is
  /// moved from the middle, in pixels.
  const [view, setView] = useState({ scale: 1, x: 0, y: 0 });
  /// How much of its own size the size that fits is, so the zoom can be said
  /// as Preview says it: 100% is pixel for pixel.
  const [fit, setFit] = useState(1);
  const latest = useRef(view);
  latest.current = view;
  /// A drag under way, and whether it has moved enough not to be a click.
  const drag = useRef<{ x: number; y: number; from: { x: number; y: number }; moved: boolean } | null>(null);
  // Focus in it, off whatever opened it, but on no button: a button given
  // focus wears its ring, as if it had been reached from the keyboard.
  useEffect(() => scrim.current?.focus(), []);

  /// Kept from wandering off: an edge comes no further in than the window's,
  /// and smaller than the window, it stays in the middle.
  const clamp = (scale: number, x: number, y: number) => {
    const img = picture.current;
    const room = scrim.current;
    if (!img || !room) return { scale, x: 0, y: 0 };
    const spare = (size: number, of: number) => Math.max(0, (size * scale - of) / 2);
    const sx = spare(img.offsetWidth, room.clientWidth);
    const sy = spare(img.offsetHeight, room.clientHeight);
    return { scale, x: Math.min(sx, Math.max(-sx, x)), y: Math.min(sy, Math.max(-sy, y)) };
  };

  /// To `scale`, with the point under (`px`, `py`) on the screen staying
  /// under it; the middle of the window when there is no point.
  const zoomTo = (scale: number, px?: number, py?: number) => {
    const img = picture.current;
    const v = latest.current;
    const next = Math.min(MOST, Math.max(1, scale));
    if (!img || next === v.scale) return;
    const box = img.getBoundingClientRect();
    // The picture's middle with no move, which the point is measured from.
    const cx = box.left + box.width / 2 - v.x;
    const cy = box.top + box.height / 2 - v.y;
    const qx = px === undefined ? 0 : px - cx;
    const qy = py === undefined ? 0 : py - cy;
    const k = next / v.scale;
    setView(clamp(next, qx - (qx - v.x) * k, qy - (qy - v.y) * k));
  };
  /// Its own size, as against the size that fits; at least twice that, for
  /// a picture smaller than the window.
  const actual = () => {
    const img = picture.current;
    return img && img.offsetWidth ? Math.max(2, img.naturalWidth / img.offsetWidth) : 2;
  };

  useEffect(() => {
    // Capturing, so it is answered before the screen under it sees Escape.
    const onKey = (e: KeyboardEvent) => {
      const v = latest.current;
      if (e.key === "Escape") onClose();
      else if (e.key === "+" || e.key === "=") zoomTo(v.scale * 1.5);
      else if (e.key === "-") zoomTo(v.scale / 1.5);
      else if (e.key === "0") setView({ scale: 1, x: 0, y: 0 });
      else return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
    // `zoomTo` reads what it needs through refs.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onClose]);

  useEffect(() => {
    const room = scrim.current;
    if (!room) return;
    // Not passive, so the window's own zoom and scroll do not also happen.
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const v = latest.current;
      // A pinch on a trackpad comes as the wheel with Ctrl held.
      if (e.ctrlKey || e.metaKey) {
        if (!pinching) zoomTo(v.scale * Math.exp(-e.deltaY / 100), e.clientX, e.clientY);
      }
      else if (v.scale > 1) setView(clamp(v.scale, v.x - e.deltaX, v.y - e.deltaY));
    };
    // WebKit's own pinch, where it does not come as the wheel. While one is
    // under way the wheel's Ctrl is the same pinch, and is not counted twice.
    let from = 1;
    let pinching = false;
    const onGestureStart = (e: Event) => {
      e.preventDefault();
      pinching = true;
      from = latest.current.scale;
    };
    const onGestureEnd = () => (pinching = false);
    const onGesture = (e: Event) => {
      e.preventDefault();
      const g = e as Event & { scale: number; clientX: number; clientY: number };
      zoomTo(from * g.scale, g.clientX, g.clientY);
    };
    room.addEventListener("wheel", onWheel, { passive: false });
    room.addEventListener("gesturestart", onGestureStart);
    room.addEventListener("gesturechange", onGesture);
    room.addEventListener("gestureend", onGestureEnd);
    // Fitted again to a window of another size, from the middle.
    const fitAgain = () => {
      const img = picture.current;
      if (img?.naturalWidth) setFit(img.offsetWidth / img.naturalWidth);
      setView({ scale: 1, x: 0, y: 0 });
    };
    window.addEventListener("resize", fitAgain);
    return () => {
      room.removeEventListener("wheel", onWheel);
      room.removeEventListener("gesturestart", onGestureStart);
      room.removeEventListener("gesturechange", onGesture);
      room.removeEventListener("gestureend", onGestureEnd);
      window.removeEventListener("resize", fitAgain);
    };
    // As above.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A portal's events still bubble through React to whatever the image is in.
  const stop = (e: React.SyntheticEvent) => e.stopPropagation();
  const zoomed = view.scale > 1;
  return createPortal(
    <div
      ref={scrim}
      className="picture-scrim"
      role="dialog"
      aria-modal="true"
      aria-label={alt || "Image"}
      tabIndex={-1}
      onMouseDown={stop}
      onClick={(e) => {
        stop(e);
        onClose();
      }}
    >
      <img
        ref={picture}
        src={src}
        alt={alt ?? ""}
        draggable={false}
        className={zoomed ? "zoomed" : undefined}
        style={{ transform: `translate(${view.x}px, ${view.y}px) scale(${view.scale})` }}
        onLoad={(e) => {
          const img = e.currentTarget;
          if (img.naturalWidth) setFit(img.offsetWidth / img.naturalWidth);
        }}
        onPointerDown={(e) => {
          if (e.button !== 0 || !zoomed) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { x: e.clientX, y: e.clientY, from: { x: view.x, y: view.y }, moved: false };
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          const dx = e.clientX - d.x;
          const dy = e.clientY - d.y;
          if (!d.moved && Math.hypot(dx, dy) < 4) return;
          d.moved = true;
          setView(clamp(latest.current.scale, d.from.x + dx, d.from.y + dy));
        }}
        onPointerUp={() => {
          // Left for the click that follows, to tell it apart from a drag.
          setTimeout(() => (drag.current = null));
        }}
        onClick={(e) => {
          stop(e);
          if (drag.current?.moved) return;
          if (zoomed) setView({ scale: 1, x: 0, y: 0 });
          else zoomTo(actual(), e.clientX, e.clientY);
        }}
      />
      <div className="picture-zoom" onClick={stop}>
        <button title="Zoom Out (−)" aria-label="Zoom out" disabled={!zoomed} onClick={() => zoomTo(view.scale / 1.5)}>
          <Minus />
        </button>
        <button
          className="picture-zoom-level"
          title="Fit to the Window (0)"
          aria-label="Fit to the window"
          onClick={() => setView({ scale: 1, x: 0, y: 0 })}
        >
          {Math.round(view.scale * fit * 100)}%
        </button>
        <button
          title="Zoom In (+)"
          aria-label="Zoom in"
          disabled={view.scale >= MOST}
          onClick={() => zoomTo(view.scale * 1.5)}
        >
          <Plus />
        </button>
      </div>
      <button className="picture-close" aria-label="Close" title="Close (Esc)">
        <Close />
      </button>
    </div>,
    document.body,
  );
}
