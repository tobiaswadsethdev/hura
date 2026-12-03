// Groups of related worktrees within a project: a feature split across
// several, or a batch of tickets worked together. Named, foldable, and only a
// way of arranging the sidebar.
//
// Kept on the server, so every window and the phone arrange the list the same
// way: a project's groups on the project, in the order they were made, and
// each worktree's group on its session's record, by the group's id. Whether a
// group is folded is not kept there -- that is how much of the list this
// window has room for -- and stays in `Tree.tsx`. A change is drawn here at
// once and sent, and the server's answer, or the next refresh after a
// refusal, settles it.
//
// A worktree whose group has gone, or that has gone itself, is simply not in
// one: nothing has to be tidied for the sidebar to be right.

import { type Dispatch, type SetStateAction, useCallback, useMemo, useRef } from "react";

import { api, messageOf } from "./api";
import type { GroupChange } from "./gen/GroupChange";
import type { Group } from "./gen/Group";
import type { Project } from "./gen/Project";
import type { Session } from "./gen/Session";

export type WorktreeGroup = Group;

/// A group id: made here rather than by the server, so worktrees can be put
/// in a group before the answer saying it exists has come back.
export function newGroupId(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

/// A project's groups with a change made to them, as the server makes it.
/// Only to draw the change before the answer comes, which replaces it.
function applied(groups: Group[], change: GroupChange): Group[] {
  switch (change.do) {
    case "create":
      return groups.some((g) => g.id === change.id)
        ? groups
        : [...groups, { id: change.id, name: change.name.trim() || "New group" }];
    case "rename":
      return groups.map((g) => (g.id === change.id && change.name.trim() ? { ...g, name: change.name } : g));
    case "remove":
      return groups.filter((g) => g.id !== change.id);
  }
}

/// The groups of a server's worktrees, read from the projects and sessions
/// the window already refreshes, and changing them. The setters are those
/// lists', so a change is drawn before the round trip; a refusal is said with
/// `onError` and left to the next refresh to undo, as `useTriage` leaves one.
export function useGroups(
  server: string | null,
  projects: Project[],
  setProjects: Dispatch<SetStateAction<Project[]>>,
  sessions: Session[],
  setSessions: Dispatch<SetStateAction<Session[]>>,
  onError: (message: string) => void,
) {
  // One request after another, so a group is made on the server before the
  // worktrees put in it are, and a rename typed straight after creating one
  // does not overtake it.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const send = useCallback(
    <T>(ask: () => Promise<T>, then: (answer: T) => void) => {
      queue.current = queue.current
        .then(ask)
        .then(then)
        .catch((e) => onError(messageOf(e)));
    },
    [onError],
  );

  const byProject = useMemo(() => new Map(projects.map((p) => [p.name, p.groups ?? []])), [projects]);
  const bySession = useMemo(() => new Map(sessions.map((s) => [s.name, s.group ?? null])), [sessions]);

  const groupsOf = (project: string): WorktreeGroup[] => byProject.get(project) ?? [];
  /// The group a worktree is in, when it is in one of its project's.
  const groupOf = (session: string, project: string | null | undefined): string | null => {
    const id = bySession.get(session);
    return id && project && groupsOf(project).some((g) => g.id === id) ? id : null;
  };

  const changeGroups = useCallback(
    (project: string, change: GroupChange) => {
      if (!server) return;
      setProjects((all) => all.map((p) => (p.name === project ? { ...p, groups: applied(p.groups ?? [], change) } : p)));
      send(() => api.group(server, project, change), setProjects);
    },
    [server, setProjects, send],
  );
  const setGroup = useCallback(
    (names: string[], id: string | null) => {
      if (!server || names.length === 0) return;
      setSessions((all) => all.map((s) => (names.includes(s.name) ? { ...s, group: id } : s)));
      send(() => api.setGroup(server, names, id), setSessions);
    },
    [server, setSessions, send],
  );

  const create = useCallback(
    (project: string, name: string, sessions: string[] = []): string => {
      const id = newGroupId();
      changeGroups(project, { do: "create", id, name });
      setGroup(sessions, id);
      return id;
    },
    [changeGroups, setGroup],
  );
  const rename = useCallback(
    (project: string, id: string, name: string) => changeGroups(project, { do: "rename", id, name }),
    [changeGroups],
  );
  /// The group goes; its worktrees stay, back among the project's own. Their
  /// records still name it, which counts for nothing once it has gone.
  const remove = useCallback(
    (project: string, id: string) => changeGroups(project, { do: "remove", id }),
    [changeGroups],
  );
  const assign = useCallback((session: string, id: string | null) => setGroup([session], id), [setGroup]);

  return { groupsOf, groupOf, create, rename, remove, assign };
}

export type Groups = ReturnType<typeof useGroups>;
