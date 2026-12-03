// What the worktrees have spent and what each account has left, T3 Code's
// usage card: every Claude account's rate-limit windows, the totals, and each
// worktree by what it cost, from the same status polls the sidebar draws
// from, so it moves as they do. Drawn in the settings card
// (`settings/SettingsModal.tsx`) without its nav.
//
// **A window is an account's, read through its worktrees.** Claude Code says
// how much of an allowance is gone only in its answers to the agent, so an
// account's windows are what the worktrees on it last heard; one with none
// running says nothing new. Grouped by the account each worktree was started
// on (`Session.account`), because two accounts' windows side by side would
// otherwise be read as one account's.

import { useEffect, useState } from "react";

import { api } from "./api";
import type { Account } from "./gen/Account";
import type { Poll } from "./gen/Poll";
import type { Session } from "./gen/Session";
import type { Usage } from "./gen/Usage";
import type { Window } from "./gen/Window";
import { cn } from "./lib/cn";
import { SettingsPage, SettingsRow, SettingsSection } from "./settings/layout";

export function UsagePage({
  server,
  sessions,
  polls,
  onOpen,
}: {
  server: string;
  sessions: Session[];
  polls: Record<string, Poll>;
  /// Go to a worktree, from its row.
  onOpen: (name: string) => void;
}) {
  const spent = sessions
    .map((s) => ({ s, usage: polls[s.name]?.usage ?? null }))
    .filter((x): x is { s: Session; usage: Usage } => x.usage !== null)
    .sort((a, b) => (b.usage.cost_usd ?? 0) - (a.usage.cost_usd ?? 0));
  const sum = (pick: (u: Usage) => number | null) => spent.reduce((n, x) => n + (pick(x.usage) ?? 0), 0);
  // The signed-in accounts, so one with nothing running is still listed.
  const [accounts, setAccounts] = useState<Account[]>([]);
  useEffect(() => {
    let live = true;
    api.settings(server).then(
      (v) => live && setAccounts(v.agents.find((a) => a.agent === "claude")?.accounts ?? []),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [server]);
  const byAccount = accountWindows(spent, accounts);

  return (
    <SettingsPage notice="From the worktrees on this server, as their agents last reported.">
      {byAccount.length === 0 ? (
        <SettingsSection title="Accounts">
          <SettingsRow
            title="No limits reported yet"
            description="An agent reports its account's once it has called the API."
          />
        </SettingsSection>
      ) : (
        byAccount.map(({ name, windows, worktrees, isDefault }) => (
          <SettingsSection
            key={name ?? ""}
            title={name ? accountName(name) : "Other worktrees"}
            description={
              name === null
                ? "Started before hura kept which account a worktree runs on, or on the server's own login."
                : worktrees === 0
                  ? "Nothing running on it reports yet: its limits show once a worktree on it calls the API."
                  : `${worktrees} worktree${worktrees === 1 ? "" : "s"} on it${isDefault ? " · the default" : ""}`
            }
          >
            {windows.length > 0 ? (
              windows.map((w) => (
                <SettingsRow
                  key={w.label}
                  title={w.label}
                  description={w.resets_at ? `Resets ${resetsIn(w.resets_at)}` : undefined}
                  control={<Meter pct={w.used_percentage} />}
                />
              ))
            ) : (
              <SettingsRow title="No reading yet" />
            )}
          </SettingsSection>
        ))
      )}

      <SettingsSection title="Spent">
        <SettingsRow title="Cost" control={<Figure>{dollars(sum((u) => u.cost_usd))}</Figure>} />
        <SettingsRow title="Time working" control={<Figure>{duration(sum((u) => u.duration_ms))}</Figure>} />
        <SettingsRow
          title="Lines"
          control={
            <Figure>
              <span className="text-success-foreground">+{sum((u) => u.lines_added).toLocaleString()}</span>{" "}
              <span className="text-destructive-foreground">−{sum((u) => u.lines_removed).toLocaleString()}</span>
            </Figure>
          }
        />
      </SettingsSection>

      <SettingsSection title="By worktree">
        {spent.length === 0 ? (
          <SettingsRow title="Nothing spent yet" description="A worktree's cost shows once its agent has worked." />
        ) : (
          spent.map(({ s, usage }) => (
            <SettingsRow
              key={s.name}
              className="cursor-pointer hover:bg-foreground/3"
              onClick={() => onOpen(s.name)}
              title={s.title ?? s.name}
              description={[
                s.account ? accountName(s.account) : null,
                usage.model,
                usage.duration_ms ? duration(usage.duration_ms) : null,
                usage.lines_added !== null || usage.lines_removed !== null
                  ? `+${usage.lines_added ?? 0} −${usage.lines_removed ?? 0}`
                  : null,
                usage.context_used_percentage !== null ? `${Math.round(usage.context_used_percentage)}% of context` : null,
              ]
                .filter(Boolean)
                .join(" · ")}
              control={<Figure>{dollars(usage.cost_usd ?? 0)}</Figure>}
            />
          ))
        )}
      </SettingsSection>
    </SettingsPage>
  );
}

/// Each account's windows: the signed-in ones whether anything reports for
/// them or not, then any other the worktrees ran on, and last what ran on no
/// known account. Of several readings of one window, the one for the latest
/// window, and in it the highest: use only grows until a window resets, so
/// that is the newest.
function accountWindows(
  spent: { s: Session; usage: Usage }[],
  accounts: Account[],
): { name: string | null; windows: Window[]; worktrees: number; isDefault: boolean }[] {
  const names: (string | null)[] = accounts.map((a) => a.name);
  for (const { s } of spent) {
    const name = s.account ?? null;
    if (!names.includes(name)) names.push(name);
  }
  names.sort((a, b) => (a === null ? 1 : b === null ? -1 : 0));
  return names
    .map((name) => {
      const on = spent.filter(({ s }) => (s.account ?? null) === name);
      const newest = new Map<string, Window>();
      for (const w of on.flatMap(({ usage }) => usage.windows)) {
        const seen = newest.get(w.label);
        const later = (w.resets_at ?? 0) > (seen?.resets_at ?? 0);
        const same = (w.resets_at ?? 0) === (seen?.resets_at ?? 0);
        if (!seen || later || (same && w.used_percentage > seen.used_percentage)) newest.set(w.label, w);
      }
      return {
        name,
        windows: [...newest.values()],
        worktrees: on.length,
        isDefault: accounts.some((a) => a.name === name && a.default),
      };
    })
    .filter((a) => a.name !== null || a.windows.length > 0);
}

const accountName = (credential: string) =>
  credential.startsWith("claude:") ? credential.slice("claude:".length) : credential;

function Figure({ children }: { children: React.ReactNode }) {
  return <span className="text-sm font-medium text-foreground tabular-nums">{children}</span>;
}

/// A window's use as a bar, amber past four fifths.
function Meter({ pct }: { pct: number }) {
  const used = Math.max(0, Math.min(100, pct));
  return (
    <span className="flex items-center gap-3">
      <span className="h-1.5 w-40 overflow-hidden rounded-full bg-foreground/10">
        <span
          className={cn("block h-full rounded-full", used >= 80 ? "bg-warning" : "bg-primary")}
          style={{ width: `${used}%` }}
        />
      </span>
      <span className="w-10 text-right text-sm font-medium text-foreground tabular-nums">{Math.round(used)}%</span>
    </span>
  );
}

const dollars = (n: number) => `$${n.toFixed(2)}`;

function duration(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return `${minutes}m`;
  const hours = Math.floor(minutes / 60);
  return minutes % 60 ? `${hours}h ${minutes % 60}m` : `${hours}h`;
}

/// When a window starts afresh, relative while it is soon.
function resetsIn(at: number): string {
  const minutes = Math.round((at * 1000 - Date.now()) / 60_000);
  if (minutes <= 0) return "now";
  if (minutes < 60) return `in ${minutes}m`;
  if (minutes < 24 * 60) return `in ${Math.round(minutes / 60)}h`;
  return new Date(at * 1000).toLocaleDateString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });
}
