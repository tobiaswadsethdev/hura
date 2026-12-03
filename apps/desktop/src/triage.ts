// Keeping the sidebar to what needs you, T3 Code's way: a worktree can be
// pinned to the top, settled into a shelf at the bottom once its work is
// done, or snoozed until a time, when it comes back by itself.
//
// Kept on the server, on each session's record, so every window and the phone
// draw the same list; and because a settled worktree is one the server may put
// to sleep, which it can only do if it knows. A change is drawn here at once
// and sent, and the server's answer, or the next refresh after a refusal,
// settles it. A session that is waiting on you is never kept out of sight by
// any of it -- a settled or snoozed worktree that asks something comes back to
// its project -- and that is this window's rule, not the record's: the record
// says what was asked for, and the list says what is true now.

import { type Dispatch, type SetStateAction, useCallback, useMemo } from "react";

import { api, messageOf } from "./api";
import type { Session } from "./gen/Session";
import type { Triage as OnRecord } from "./gen/Triage";
import type { TriageChange } from "./gen/TriageChange";

/// A worktree's triage as the sidebar reads it: in milliseconds, as
/// `Date.now()` is, where the record's are in seconds.
export type Triage = {
  pinned?: boolean;
  /// When it was settled.
  settled?: number;
  /// When it comes back.
  snoozedUntil?: number;
};

/// A record's triage in this window's terms.
export function triageOf(s: Session): Triage {
  const t = s.triage;
  if (!t) return {};
  const out: Triage = {};
  if (t.pinned) out.pinned = true;
  if (t.settled) out.settled = t.settled * 1000;
  if (t.snoozed_until) out.snoozedUntil = t.snoozed_until * 1000;
  return out;
}

/// What a change asks of the server. `to` says one thing: a truthy field is
/// doing it and a falsy one undoing it, as the sidebar's controls say them.
function changeOf(to: Triage): TriageChange | null {
  if (to.pinned !== undefined) return to.pinned ? { do: "pin" } : { do: "unpin" };
  if (to.settled !== undefined) return to.settled ? { do: "settle" } : { do: "unsettle" };
  if (to.snoozedUntil !== undefined)
    return to.snoozedUntil ? { do: "snooze", until: Math.round(to.snoozedUntil / 1000) } : { do: "unsnooze" };
  return null;
}

/// A record's triage with a change made to it, by the server's rules: settling
/// unpins and wakes it; snoozing unsettles it; pinning wakes and unsettles it.
/// Only to draw the change before the answer comes, which replaces it.
export function applied(t: OnRecord | undefined, change: TriageChange, now = Date.now()): OnRecord {
  const next: OnRecord = { ...(t ?? {}) };
  switch (change.do) {
    case "pin":
      next.pinned = true;
      next.settled = null;
      next.snoozed_until = null;
      break;
    case "unpin":
      next.pinned = false;
      break;
    case "settle":
      // One already settled keeps when it was, as the server does.
      next.settled = next.settled ?? Math.floor(now / 1000);
      next.pinned = false;
      next.snoozed_until = null;
      break;
    case "unsettle":
      next.settled = null;
      break;
    case "snooze":
      next.snoozed_until = change.until;
      next.settled = null;
      break;
    case "unsnooze":
      next.snoozed_until = null;
      break;
  }
  return next;
}

/// The triage of a server's worktrees, by session name, and changing one.
///
/// Read from the sessions the window already refreshes; `setSessions` is that
/// list's, so a change is drawn before the round trip. A refusal is said with
/// `onError` and left to the next refresh to undo, which is seconds away: one
/// asked for now would clear the error before it could be read.
export function useTriage(
  server: string | null,
  sessions: Session[],
  setSessions: Dispatch<SetStateAction<Session[]>>,
  onError: (message: string) => void,
) {
  const of = useMemo(() => {
    const all: Record<string, Triage> = {};
    for (const s of sessions) {
      const t = triageOf(s);
      if (Object.keys(t).length) all[s.name] = t;
    }
    return all;
  }, [sessions]);
  const change = useCallback(
    (name: string, to: Triage) => {
      const asked = changeOf(to);
      if (!server || !asked) return;
      setSessions((all) => all.map((s) => (s.name === name ? { ...s, triage: applied(s.triage, asked) } : s)));
      api
        .triage(server, name, asked)
        .then(setSessions)
        .catch((e) => onError(messageOf(e)));
    },
    [server, setSessions, onError],
  );
  return [of, change] as const;
}

/// The times a worktree can be snoozed until, from now: an hour, this evening
/// (six o'clock, while it is still before five), tomorrow morning and next
/// Monday morning (nine). In milliseconds; `useTriage` sends seconds.
export function snoozeChoices(now = new Date()): { label: string; until: number }[] {
  const at = (days: number, hour: number) => {
    const d = new Date(now);
    d.setDate(d.getDate() + days);
    d.setHours(hour, 0, 0, 0);
    return d.getTime();
  };
  const monday = (8 - now.getDay()) % 7 || 7;
  return [
    { label: "For an Hour", until: now.getTime() + 3600_000 },
    ...(now.getHours() < 17 ? [{ label: "Until This Evening", until: at(0, 18) }] : []),
    { label: "Until Tomorrow Morning", until: at(1, 9) },
    { label: "Until Next Week", until: at(monday, 9) },
  ];
}
