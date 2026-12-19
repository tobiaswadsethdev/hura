// The pieces a ticket and a pull request are read with, now that both have
// the middle of the window: GitHub's order of things on its new pull request
// page, drawn in this window's own parts.
//
// A bar along the top that names what is open and holds what is done to it;
// a large title, and under it where it stands and whose it is; then a main
// column of what there is to read, and a narrow column beside it of who and
// what is attached. The two screens share the shape so that going from a
// ticket to its pull request is not learning a second page.

import { useEffect, useRef, useState } from "react";

import { copy, type MenuItem, useButtonMenu } from "./ContextMenu";
import { Chosen, Copy, Disclosure } from "./icons";
import { Markdown } from "./Markdown";
import { MarkdownBox } from "./TicketEdit";

/// A button with a second, narrower one welded to its right that opens a
/// menu of the other ways to do it: GitHub's merge button, and its Code
/// button, whose menu is everything else you can do with the branch.
export function SplitButton({
  label,
  icon: Icon,
  title,
  tone = "quiet",
  disabled,
  onClick,
  menu,
  menuLabel,
}: {
  label: React.ReactNode;
  icon?: React.ComponentType<{ "aria-hidden"?: boolean }>;
  title?: string;
  /// `go` for the one thing the page is for, filled; `quiet` outlined.
  tone?: "go" | "quiet";
  disabled?: boolean;
  onClick: () => void;
  /// Read when the menu is opened, so it says what is true then.
  menu: () => MenuItem[];
  menuLabel: string;
}) {
  const open = useButtonMenu();
  return (
    <span className={`split-button split-${tone}`}>
      <button className={tone} disabled={disabled} title={title} onClick={onClick}>
        {Icon && <Icon aria-hidden />}
        {label}
      </button>
      <button
        className={`${tone} split-button-more`}
        disabled={disabled}
        aria-haspopup="menu"
        aria-label={menuLabel}
        title={menuLabel}
        onClick={open(menu)}
      >
        <Disclosure aria-hidden />
      </button>
    </span>
  );
}

/// Puts a short text on the clipboard, and says so with a tick for a moment.
export function CopyButton({ text, title }: { text: string; title: string }) {
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const t = setTimeout(() => setDone(false), 1200);
    return () => clearTimeout(t);
  }, [done]);
  return (
    <button
      className="quiet-icon page-copy"
      title={title}
      aria-label={title}
      onClick={() => {
        copy(text);
        setDone(true);
      }}
    >
      {done ? <Chosen aria-hidden /> : <Copy aria-hidden />}
    </button>
  );
}

/// A control's label, as wide as it is when the control is chosen and drawn
/// bolder, so choosing one does not move the ones beside it.
/// A branch, as the identifier it is: a pull request's, a worktree's.
export function BranchChip({ name, title, copyable }: { name: string; title: string; copyable?: boolean }) {
  return (
    <span className="branch-chip" title={title}>
      <code>{name}</code>
      {copyable && <CopyButton text={name} title="Copy the Branch's Name" />}
    </span>
  );
}

export function Steady({ text }: { text: string }) {
  return (
    <span className="steady" data-text={text}>
      {text}
    </span>
  );
}

/// A few ways to look at one list, side by side: All, Unresolved, Mine.
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: { value: T; label: string; count?: number | null }[];
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <span className="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          role="radio"
          aria-checked={value === o.value}
          className={value === o.value ? "on" : undefined}
          onClick={() => onChange(o.value)}
        >
          <Steady text={o.label} />
          {o.count != null && o.count > 0 && <span className="count">{o.count}</span>}
        </button>
      ))}
    </span>
  );
}

/// One part of the column beside the reading: a small heading, and under it
/// who or what, or a dim line saying there is none.
export function SideSection({
  title,
  children,
  action,
}: {
  title: string;
  children: React.ReactNode;
  /// A small control at the heading's end.
  action?: React.ReactNode;
}) {
  return (
    <section className="side-section">
      <h3>
        {title}
        {action}
      </h3>
      {children}
    </section>
  );
}

/// Writing something to post, as GitHub's comment box has it: Write and
/// Preview over the box, and the buttons under it. Ctrl+Enter or Cmd+Enter
/// sends, which is what `onSend` is.
export function Composer({
  value,
  onChange,
  placeholder,
  forge,
  rows = 4,
  autoFocus,
  onSend,
  children,
}: {
  value: string;
  onChange: (text: string) => void;
  placeholder: string;
  /// The tracker a pull request's images are read through, for the preview.
  forge?: string;
  rows?: number;
  autoFocus?: boolean;
  /// Null while it cannot be sent: empty, or something else in flight.
  onSend: (() => void) | null;
  /// The buttons, under the box on the right.
  children: React.ReactNode;
}) {
  const [preview, setPreview] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  // Back to writing once it is sent and empty again.
  useEffect(() => {
    if (!value) setPreview(false);
  }, [value]);
  return (
    <div
      ref={box}
      className="page-composer"
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && onSend) {
          e.preventDefault();
          onSend();
        }
      }}
    >
      <div className="page-composer-card">
        <nav className="page-composer-tabs" role="tablist" aria-label="Write or preview">
          <button role="tab" aria-selected={!preview} className={preview ? undefined : "on"} onClick={() => setPreview(false)}>
            <Steady text="Write" />
          </button>
          <button
            role="tab"
            aria-selected={preview}
            className={preview ? "on" : undefined}
            onClick={() => setPreview(true)}
          >
            <Steady text="Preview" />
          </button>
          <span className="page-composer-hint">Markdown · Ctrl+Enter sends</span>
        </nav>
        {preview ? (
          <div className="page-composer-preview">
            {value.trim() ? <Markdown text={value} forge={forge} /> : <span className="nobody">Nothing to preview</span>}
          </div>
        ) : (
          <MarkdownBox
            rows={rows}
            autoFocus={autoFocus}
            placeholder={placeholder}
            value={{ text: value, lost: [] }}
            onChange={onChange}
          />
        )}
      </div>
      <div className="comment-compose-actions">{children}</div>
    </div>
  );
}

/// Which way a conversation is read, kept per kind of page across openings.
export type Order = "newest" | "oldest";

export function useOrder(key: string, initial: Order): [Order, (o: Order) => void] {
  const stored = `hura.order.${key}`;
  const [order, setOrder] = useState<Order>(() => {
    const had = localStorage.getItem(stored);
    return had === "newest" || had === "oldest" ? had : initial;
  });
  return [
    order,
    (o) => {
      localStorage.setItem(stored, o);
      setOrder(o);
    },
  ];
}

/// The newest-first or oldest-first choice, as a small menu button.
export function OrderButton({ order, onOrder }: { order: Order; onOrder: (o: Order) => void }) {
  const open = useButtonMenu();
  return (
    <button
      className="page-icon-button"
      title={order === "newest" ? "Newest First" : "Oldest First"}
      aria-label="Order"
      aria-haspopup="menu"
      onClick={open(() => [
        { label: "Newest First", checked: order === "newest", run: () => onOrder("newest") },
        { label: "Oldest First", checked: order === "oldest", run: () => onOrder("oldest") },
      ])}
    >
      <OrderGlyph newest={order === "newest"} />
    </button>
  );
}

/// Lines getting shorter downwards with an arrow beside them: which end of
/// the list is at the top. Drawn here because lucide's sort glyphs read as
/// "sort by" rather than "this way round".
function OrderGlyph({ newest }: { newest: boolean }) {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
      <path d="M2 3.5h5.5M2 7h4M2 10.5h2.5" />
      {newest ? <path d="M10.5 2.5v9M8.5 9.5l2 2 2-2" /> : <path d="M10.5 11.5v-9M8.5 4.5l2-2 2 2" />}
    </svg>
  );
}

/// Additions and deletions in five blocks, as GitHub draws them beside the
/// numbers: green for added, red for removed, and the rest of the five dim
/// when the change is smaller than five lines.
export function DiffStat({ additions, deletions, files }: { additions: number; deletions: number; files?: number | null }) {
  const total = additions + deletions;
  let green = 0;
  let red = 0;
  if (total > 0 && total <= 5) {
    green = additions;
    red = deletions;
  } else if (total > 5) {
    green = Math.round((additions / total) * 5);
    red = Math.min(5 - green, Math.round((deletions / total) * 5));
    if (deletions > 0 && red === 0 && green === 5) {
      green = 4;
      red = 1;
    }
  }
  const blocks = [
    ...Array<string>(green).fill("added"),
    ...Array<string>(red).fill("removed"),
    ...Array<string>(Math.max(0, 5 - green - red)).fill("blank"),
  ];
  return (
    <span
      className="diffstat"
      title={`${files != null ? `${files} ${files === 1 ? "file" : "files"}, ` : ""}${additions} added, ${deletions} removed`}
    >
      <span className="added">+{additions}</span>
      <span className="removed">−{deletions}</span>
      <span className="diffstat-blocks" aria-hidden>
        {blocks.map((b, i) => (
          <span key={i} className={b} />
        ))}
      </span>
    </span>
  );
}

/// A bar split into its parts' shares, for the summary of checks, comments
/// and approvals. Empty, it is hatched: nothing to measure.
export function Bar({ parts }: { parts: { n: number; tone: string }[] }) {
  const shown = parts.filter((p) => p.n > 0);
  return (
    <span className={`page-bar-meter${shown.length === 0 ? " empty" : ""}`} aria-hidden>
      {shown.map((p, i) => (
        <span key={i} className={p.tone} style={{ flexGrow: p.n }} />
      ))}
    </span>
  );
}
