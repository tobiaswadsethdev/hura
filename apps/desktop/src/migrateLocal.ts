// Handing the server what this window used to keep for itself.
//
// Triage (`triage.ts`) and groups (`groups.ts`) were once kept per server in
// this window's `localStorage`. They are the server's now, so a window that
// still has some for a server sends them once, the first time it has that
// server's sessions and projects: a worktree's triage where the server has
// none for it, and a project's groups, with the ids its worktrees name, where
// the server has none for it. The server's word wins wherever it has one, so
// a second window doing the same, or the phone having done it, changes
// nothing.
//
// What was kept here is let go only once the server has taken it. A server too
// old to take it answers `unsupported`, and it stays for the day one does.

import { api, kindOf } from "./api";
import type { Project } from "./gen/Project";
import type { Session } from "./gen/Session";

const TRIAGE = "hura.triage";
const GROUPS = "hura.groups";

/// What `triage.ts` kept, by server and then session: milliseconds.
type LocalTriage = Record<string, Record<string, { pinned?: boolean; settled?: number; snoozedUntil?: number }>>;
/// What `groups.ts` kept, by server.
type LocalGroups = Record<
  string,
  { groups?: Record<string, { id: string; name: string }[]>; of?: Record<string, string> }
>;

function read<T>(key: string): T | null {
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(key) ?? "null");
    return typeof raw === "object" && raw !== null ? (raw as T) : null;
  } catch {
    return null;
  }
}

/// This server's entry taken out of what is kept under `key`, and the key
/// gone altogether once no server has one.
function forget(key: string, server: string) {
  const all = read<Record<string, unknown>>(key);
  if (!all || !(server in all)) return;
  delete all[server];
  try {
    if (Object.keys(all).length) window.localStorage.setItem(key, JSON.stringify(all));
    else window.localStorage.removeItem(key);
  } catch {
    // Sent again next time, which changes nothing on the server.
  }
}

/// Whether anything is kept here for this server.
export function hasLocal(server: string): boolean {
  return !!read<LocalTriage>(TRIAGE)?.[server] || !!read<LocalGroups>(GROUPS)?.[server];
}

/// Send this window's own triage and groups for `server` to it, and let them
/// go once it has them. Resolves to whether anything was sent, so the caller
/// knows to refresh; rejects with the server's refusal, after which nothing
/// here has been let go.
export async function migrateLocal(server: string, sessions: Session[], projects: Project[]): Promise<boolean> {
  const bySession = new Map(sessions.map((s) => [s.name, s]));
  const nowSecs = Math.floor(Date.now() / 1000);
  let sent = false;
  try {
    const triage = read<LocalTriage>(TRIAGE)?.[server];
    if (triage) {
      for (const [name, t] of Object.entries(triage)) {
        const s = bySession.get(name);
        // Gone, or already triaged by somebody: nothing to say about it.
        if (!s || (s.triage && Object.keys(s.triage).length)) continue;
        const snooze = t.snoozedUntil ? Math.round(t.snoozedUntil / 1000) : 0;
        // The settle is stamped by the server's clock, so when it was settled
        // here is lost: it reads as settled now.
        const change = t.pinned
          ? ({ do: "pin" } as const)
          : t.settled
            ? ({ do: "settle" } as const)
            : snooze > nowSecs
              ? ({ do: "snooze", until: snooze } as const)
              : null;
        if (!change) continue;
        await api.triage(server, name, change);
        sent = true;
      }
      forget(TRIAGE, server);
    }

    const groups = read<LocalGroups>(GROUPS)?.[server];
    if (groups) {
      for (const [project, mine] of Object.entries(groups.groups ?? {})) {
        const there = projects.find((p) => p.name === project);
        if (!there || (there.groups ?? []).length || mine.length === 0) continue;
        for (const g of mine) {
          await api.group(server, project, { do: "create", id: g.id, name: g.name });
          const members = Object.entries(groups.of ?? {})
            .filter(([name, id]) => id === g.id && bySession.get(name)?.project === project)
            .map(([name]) => name);
          if (members.length) await api.setGroup(server, members, g.id);
        }
        sent = true;
      }
      forget(GROUPS, server);
    }
  } catch (e) {
    // Older than triage and groups on the server: kept here, and not asked
    // again until the window is next opened.
    if (kindOf(e) === "unsupported") return sent;
    throw e;
  }
  return sent;
}
