// The sidebar, in T3 Code's shape: its `SidebarChrome` and `SidebarThreadHeader`
// (apps/web/src/components/sidebar there), with hura's contents.
//
// Top to bottom: a head with the toggle that collapses it and the name, which
// is the way to the about screen and says which build this is; a search field
// that narrows the list as it is typed into, with the two ways to start
// something beside it; the list (`Tree`, passed in); and a foot that says
// where you are (docs/design/foot.html, "B · You, then the inbox"): the
// server and whether it answers, a menu of the servers and of everything
// that is not a worktree behind it, and the tickets and pull requests as two
// toggles with their counts, the pull requests' in amber while some wait on
// you. They open the tickets column on that view, and a second press puts it
// away.
//
// The width is the one the window's preferences hold, fitted by `layout.ts`;
// the handle on its right edge is `Split`, drawn by `App` beside it.

import { type ComponentType, type ReactNode } from "react";

import { Avatar } from "../Avatar";
import { type MenuItem, useButtonMenu } from "../ContextMenu";
import {
  Account,
  Chevron,
  Close,
  Find,
  Integrations,
  NewProject,
  NewSession,
  PullRequest,
  Servers,
  UsageGlyph,
  Settings,
  SidebarHide,
  Tracker,
} from "../icons";
import { cn } from "../lib/cn";
import { Button } from "../ui/button";

/// The screens the foot opens, by the names `App` keeps them under.
export type Place = "search" | "integrations" | "servers" | "account" | "settings" | "usage";

type Keys = { label: string; aria: string };

export function Sidebar({
  width,
  version,
  aboutOn,
  onAbout,
  onCollapse,
  update,
  query,
  onQuery,
  newProject,
  newSession,
  place,
  onPlace,
  serverReady,
  searchKeys,
  tickets,
  pulls,
  servers,
  server,
  onServer,
  reached,
  account,
  children,
}: {
  width: number;
  version: string | null;
  aboutOn: boolean;
  onAbout: () => void;
  onCollapse: () => void;
  /// The update badge, when there is one to show.
  update: ReactNode;
  query: string;
  onQuery: (query: string) => void;
  newProject: { disabled: boolean; onClick: () => void };
  /// A new worktree in the project in front, or a chat when there is no
  /// project to put one in.
  newSession: { project: string | null; disabled: boolean; onClick: () => void };
  /// The screen showing, if it is one of the foot's.
  place: string | null;
  onPlace: (place: Place | null) => void;
  /// Whether a server is chosen, which three of the screens need.
  serverReady: boolean;
  searchKeys: Keys;
  tickets: Count;
  pulls: Count;
  /// The servers paired, the one chosen, and choosing another.
  servers: { name: string; address: string }[];
  server: string | null;
  onServer: (name: string) => void;
  /// Whether the chosen server answered when last asked; null until it has.
  reached: boolean | null;
  /// Who is signed in to hura cloud, if anybody.
  account: string | null;
  children: ReactNode;
}) {
  const go = (to: Place) => () => onPlace(place === to ? null : to);
  return (
    <aside
      data-tw
      className="sidebar flex h-full min-w-0 shrink-0 flex-col bg-sidebar text-sidebar-foreground"
      style={{ width }}
      aria-label="Sidebar"
    >
      <div
        data-tauri-drag-region="deep"
        className="flex h-(--topbar) shrink-0 items-center gap-3 pr-3 pl-3 in-[.mac:not(.fullscreen)]:pl-[86px]"
      >
        <Button
          variant="ghost"
          size="icon-sm"
          className="text-sidebar-muted-foreground"
          title="Hide the Sidebar"
          aria-label="Hide the sidebar"
          onClick={onCollapse}
        >
          <SidebarHide />
        </Button>
        <button
          className={cn(
            "flex h-7 min-w-0 items-center gap-1.5 rounded-md px-1.5 font-display text-[15px] font-semibold hover:bg-sidebar-row-hover",
            aboutOn && "bg-sidebar-row-active",
          )}
          title="About hura"
          onClick={onAbout}
        >
          hura
          {version && <span className="text-xs font-normal text-sidebar-muted-foreground tabular-nums">{version}</span>}
        </button>
        <span className="ml-auto flex items-center">{update}</span>
      </div>

      <div className="flex shrink-0 items-center gap-1 px-2 pb-2">
        <label className="flex h-8 min-w-0 flex-1 cursor-text items-center gap-2 rounded-md px-2 py-1.5 text-sm font-medium text-sidebar-muted-foreground focus-within:bg-sidebar-row-hover focus-within:text-sidebar-foreground focus-within:ring-1 focus-within:ring-ring/70 focus-within:ring-inset hover:bg-sidebar-row-hover hover:text-sidebar-foreground">
          <Find className="size-4 shrink-0" />
          <input
            className="h-full min-w-0 flex-1 rounded-none border-0 bg-transparent p-0 text-sm font-medium text-sidebar-foreground outline-none placeholder:text-sidebar-muted-foreground"
            placeholder="Search"
            aria-label="Search worktrees"
            spellCheck={false}
            value={query}
            onChange={(e) => onQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && query) {
                e.preventDefault();
                onQuery("");
              }
            }}
          />
          {query && (
            <button
              className="flex size-4 shrink-0 items-center justify-center rounded-sm hover:text-sidebar-foreground"
              title="Clear"
              aria-label="Clear the search"
              onClick={() => onQuery("")}
            >
              <Close className="size-3" />
            </button>
          )}
        </label>
        <Button
          variant="ghost"
          size="icon-sm"
          className="text-sidebar-muted-foreground"
          disabled={newProject.disabled}
          title="New Project"
          aria-label="New project"
          onClick={newProject.onClick}
        >
          <NewProject />
        </Button>
      </div>

      {/* Starting work is what the window is for, so it is the sidebar's one
          filled button: the primary, cream on the green, as the page's is. */}
      <div className="shrink-0 px-2 pb-2">
        <Button
          className="w-full justify-start"
          disabled={newSession.disabled}
          title={newSession.project ? `New Worktree in ${newSession.project}` : "New Chat"}
          onClick={newSession.onClick}
        >
          <NewSession />
          {newSession.project ? "New Worktree" : "New Chat"}
        </Button>
      </div>

      {children}

      <div className="flex shrink-0 items-center gap-1 border-t border-sidebar-border px-2 py-2">
        <Where
          servers={servers}
          server={server}
          reached={reached}
          account={account}
          items={[
            ...servers.map(
              (sv): MenuItem => ({ label: sv.name, hint: sv.address, checked: sv.name === server, run: () => onServer(sv.name) }),
            ),
            { label: "Pair a Server…", icon: Servers, run: go("servers") },
            "separator",
            { label: "Search Conversations", icon: Find, hint: searchKeys.label || undefined, run: go("search") },
            { label: "Usage", icon: UsageGlyph, disabled: !serverReady, run: go("usage") },
            { label: "Integrations", icon: Integrations, disabled: !serverReady, run: go("integrations") },
            { label: "Settings", icon: Settings, disabled: !serverReady, run: go("settings") },
            "separator",
            { label: account ? "Account" : "Sign In to hura cloud…", icon: Account, hint: account ?? undefined, run: go("account") },
          ]}
          on={place !== null && place !== "search"}
        />
        <Toggle icon={Tracker} label="Tickets" {...tickets} />
        <Toggle icon={PullRequest} label="Pull Requests" {...pulls} />
      </div>
    </aside>
  );
}

export type Count = {
  count: number;
  /// Whether the tickets sidebar is open on this view.
  on: boolean;
  /// Of them, how many wait on you, which the count says instead, in amber.
  hot?: number;
  /// A tracker could not be read.
  warned?: boolean;
  keys?: Keys;
  onClick: () => void;
};

/// Where you are, at the foot's start: who you are as your initials, the
/// server by name, and whether it answers, as a dot in the states' colours.
/// A click opens the menu of the servers and of everything that is not a
/// worktree.
function Where({
  servers,
  server,
  reached,
  account,
  items,
  on,
}: {
  servers: { name: string }[];
  server: string | null;
  reached: boolean | null;
  account: string | null;
  items: MenuItem[];
  on: boolean;
}) {
  const menu = useButtonMenu();
  const said = !server
    ? servers.length
      ? "No server chosen"
      : "No server paired"
    : reached === null
      ? "Connecting…"
      : reached
        ? "Connected"
        : "Not reachable";
  const tone = !server || reached === null ? "bg-sidebar-muted-foreground/50" : reached ? "bg-success" : "bg-error";
  return (
    <button
      className={cn(
        "flex h-11 min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-[10px] px-1.5 text-left hover:bg-sidebar-row-hover aria-expanded:bg-sidebar-row-hover",
        on && "bg-sidebar-row-active",
      )}
      title={[account ? `Signed in as ${account}` : "Not signed in to hura cloud", server && `${server}: ${said.toLowerCase()}`]
        .filter(Boolean)
        .join("\n")}
      aria-haspopup="menu"
      onClick={menu(
        // Who you are is the Account row's hint, at the menu's foot.
        () => [...(servers.length ? [{ heading: "Servers" } as MenuItem] : []), ...items],
        { up: true },
      )}
    >
      <Avatar name={account?.split("@")[0] ?? "?"} className="size-7! text-[10.5px]!" />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[13px] font-semibold">{server ?? "hura"}</span>
        <span className="flex items-center gap-1.5 text-[11.5px] text-sidebar-muted-foreground">
          <span className={cn("size-1.5 shrink-0 rounded-full", tone)} />
          <span className="truncate">{said}</span>
        </span>
      </span>
      <Chevron open={false} className="size-3.5 shrink-0 -rotate-90 text-sidebar-muted-foreground" />
    </button>
  );
}

/// One of the inbox's two toggles: its mark, lit while its view is open, and
/// its count in the corner: in amber, of those waiting on you, when some do;
/// else grey, of all of them.
function Toggle({
  icon: Mark,
  label,
  count,
  hot = 0,
  on,
  warned,
  keys,
  onClick,
}: Count & { icon: ComponentType<{ className?: string; "aria-hidden"?: boolean }>; label: string }) {
  const shown = hot > 0 ? hot : count;
  const said = hot > 0 ? `${label}: ${hot} waiting on you, ${count} in all` : `${label}: ${count}`;
  return (
    <Button
      variant="ghost"
      size="icon"
      className={cn(
        "relative size-9! text-sidebar-muted-foreground/80 hover:text-sidebar-foreground",
        on && "bg-sidebar-row-active text-sidebar-foreground",
      )}
      title={keys?.label ? `${said} (${keys.label})` : said}
      aria-label={said}
      aria-keyshortcuts={keys?.aria}
      aria-current={on ? "page" : undefined}
      onClick={onClick}
    >
      <Mark />
      {shown > 0 && (
        <span
          className={cn(
            "pointer-events-none absolute -top-0.5 -right-0.5 h-4 min-w-4 rounded-full px-1 text-center text-[10px] leading-4 font-bold tabular-nums ring-2 ring-sidebar",
            hot > 0 ? "bg-warning text-[#1b1200]" : "bg-sidebar-row-active text-sidebar-muted-foreground",
          )}
        >
          {shown}
        </span>
      )}
      {warned && (
        <span
          className="pointer-events-none absolute right-1 bottom-1 size-1.5 rounded-full bg-warning"
          title="A tracker could not be read"
        />
      )}
    </Button>
  );
}
