// The worktree last open on each server, so going back to a server opens it
// again rather than the first in the server's list.
//
// Kept in this window's `localStorage`: which worktree a window was showing
// is the window's, as its layout is, and not the server's to know.

const KEY = "hura.lastWorktree";

function read(): Record<string, string> {
  try {
    const raw: unknown = JSON.parse(window.localStorage.getItem(KEY) ?? "{}");
    return typeof raw === "object" && raw !== null ? (raw as Record<string, string>) : {};
  } catch {
    return {};
  }
}

/// The worktree last open on `server`, if one was.
export function lastWorktree(server: string): string | null {
  const name = read()[server];
  return typeof name === "string" ? name : null;
}

export function keepLastWorktree(server: string, name: string) {
  const all = read();
  if (all[server] === name) return;
  all[server] = name;
  try {
    window.localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // Then it lasts as long as the window.
  }
}
