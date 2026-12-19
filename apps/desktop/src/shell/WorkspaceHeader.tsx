// The header over the conversation, as T3 Code draws it (its `ChatHeader` and
// `PanelLayoutControls`): where you are as a breadcrumb, the project and then
// the worktree, and on the right the toggles for what stands right of it, in
// the order it stands: the panel beside the conversation, then the tickets
// column at the window's edge. One place for both, rather than a fold button
// in each of two right-hand columns that looked alike. With the sidebar
// collapsed, the toggle that brings it back sits at its left.
//
// The top bar's height, the sidebar's head beside it, and the window's drag
// region: the title bar is these two, side by side, and the panel's tabs when
// it is open. Where the page draws the window's buttons (Windows and Linux),
// the header reaching the window's right edge keeps clear of them.

import type { ReactNode } from "react";

import { InboxToggle, PanelToggle, SidebarToggle } from "../icons";
import { cn } from "../lib/cn";
import { Button } from "../ui/button";
import { Toggle } from "../ui/toggle";

type Keys = { label: string; aria: string };

export function WorkspaceHeader({
  sidebarOpen,
  onSidebar,
  project,
  onProject,
  title,
  titleHint,
  panel,
  inbox,
  atEdge,
  children,
}: {
  sidebarOpen: boolean;
  onSidebar: () => void;
  /// The project the worktree is in, and starting another worktree there.
  project: string | null;
  onProject: (() => void) | null;
  title: string | null;
  /// What the title stands for, when it is not the name: the slug.
  titleHint?: string;
  /// The panel's toggle, when there is a worktree for it to be about.
  panel: { open: boolean; keys: Keys; onToggle: () => void } | null;
  /// The tickets column's, whatever is selected: it is not about the worktree.
  inbox: { open: boolean; keys: Keys; onToggle: () => void };
  /// Whether nothing stands to its right, so the window's buttons are over
  /// its end. With the panel open, they are over the panel's tabs instead.
  atEdge: boolean;
  /// Anything else that belongs in the header, at its right.
  children?: ReactNode;
}) {
  return (
    <header
      data-tw
      // `deep`: the breadcrumb's words move the window too, as a title bar's
      // title does; only its buttons do not.
      data-tauri-drag-region="deep"
      className={cn(
        "flex h-(--topbar) shrink-0 items-center gap-3 bg-background px-3 sm:px-5",
        !sidebarOpen && "in-[.mac:not(.fullscreen)]:pl-[86px]",
        atEdge && "in-[.frameless]:pr-[calc(var(--window-controls)+0.75rem)]!",
      )}
    >
      {!sidebarOpen && (
        <Button
          variant="ghost"
          size="icon-sm"
          className="-ml-2 text-muted-foreground"
          title="Show the Sidebar"
          aria-label="Show the sidebar"
          onClick={onSidebar}
        >
          <SidebarToggle />
        </Button>
      )}
      <ol className="flex min-w-0 flex-1 items-center gap-3 text-sm font-medium" aria-label="Where you are">
        {project && (
          <>
            <li className="min-w-0 shrink">
              {onProject ? (
                <button
                  className="block max-w-full truncate text-muted-foreground hover:text-foreground"
                  title={`New Worktree in ${project}`}
                  onClick={onProject}
                >
                  {project}
                </button>
              ) : (
                <span className="block truncate text-muted-foreground">{project}</span>
              )}
            </li>
            <li aria-hidden className="text-icon-muted">
              /
            </li>
          </>
        )}
        {title && (
          <li className="min-w-0 truncate text-foreground" title={titleHint} aria-current="page">
            {title}
          </li>
        )}
      </ol>
      {children}
      <span className="-mr-2 flex shrink-0 items-center gap-0.5">
        {panel && (
          <Toggle
            size="sm"
            variant="ghost"
            pressed={panel.open}
            onPressedChange={panel.onToggle}
            title={`${panel.open ? "Hide" : "Show"} the Panel${panel.keys.label ? ` (${panel.keys.label})` : ""}`}
            aria-label="Panel"
            aria-keyshortcuts={panel.keys.aria || undefined}
          >
            <PanelToggle />
          </Toggle>
        )}
        <Toggle
          size="sm"
          variant="ghost"
          pressed={inbox.open}
          onPressedChange={inbox.onToggle}
          title={`${inbox.open ? "Hide" : "Show"} Tickets and Pull Requests${inbox.keys.label ? ` (${inbox.keys.label})` : ""}`}
          aria-label="Tickets and pull requests"
          aria-keyshortcuts={inbox.keys.aria || undefined}
        >
          <InboxToggle />
        </Toggle>
      </span>
    </header>
  );
}
