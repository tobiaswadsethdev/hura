// The project's scripts in the header over the conversation, as T3 Code puts
// its project actions there: the first script as a button that runs it, a
// menu beside it with the rest, and a dialog to add, change and remove them.
// See `scripts.ts` for where they are kept, and `App` for running one.

import { type ComponentType, useEffect, useRef, useState } from "react";

import { type MenuItem, useButtonMenu } from "../ContextMenu";
import {
  Close,
  Disclosure,
  Plus,
  ScriptBuild,
  ScriptConfigure,
  ScriptDebug,
  ScriptLint,
  ScriptRun,
  ScriptTest,
  Settings,
} from "../icons";
import { newScriptId, SCRIPT_ICONS, type Script, type ScriptIcon, useScripts } from "../scripts";
import { Button } from "../ui/button";

export const SCRIPT_GLYPHS: Record<ScriptIcon, ComponentType<{ className?: string; "aria-hidden"?: boolean }>> = {
  play: ScriptRun,
  test: ScriptTest,
  build: ScriptBuild,
  lint: ScriptLint,
  debug: ScriptDebug,
  configure: ScriptConfigure,
};

const ICON_NAMES: Record<ScriptIcon, string> = {
  play: "Run",
  test: "Test",
  build: "Build",
  lint: "Lint",
  debug: "Debug",
  configure: "Configure",
};

export function ScriptsControl({
  server,
  project,
  onRun,
}: {
  server: string;
  project: string;
  onRun: (script: Script) => void;
}) {
  const [scripts, save] = useScripts(server, project);
  const [editing, setEditing] = useState(false);
  const menu = useButtonMenu();
  const first = scripts[0];

  const items = (): MenuItem[] => [
    ...scripts.map((s) => ({ label: s.name, icon: SCRIPT_GLYPHS[s.icon], run: () => onRun(s) })),
    "separator",
    { label: "Edit Scripts…", icon: Settings, run: () => setEditing(true) },
  ];

  return (
    <>
      {first ? (
        <div className="flex shrink-0 items-center">
          <Button
            variant="outline"
            size="xs"
            className="rounded-r-none"
            title={`Run ${first.name} in a New Shell: ${first.command}`}
            onClick={() => onRun(first)}
          >
            {(() => {
              const Glyph = SCRIPT_GLYPHS[first.icon];
              return <Glyph aria-hidden />;
            })()}
            <span className="max-w-32 truncate">{first.name}</span>
          </Button>
          <Button
            variant="outline"
            size="xs"
            className="-ml-px rounded-l-none px-1"
            title="The Project's Scripts"
            aria-label="More scripts"
            aria-haspopup="menu"
            onClick={menu(items)}
          >
            <Disclosure aria-hidden />
          </Button>
        </div>
      ) : (
        <Button
          variant="ghost-muted"
          size="xs"
          className="shrink-0"
          title="Commands to Run in This Project's Worktrees, a Click Away"
          onClick={() => setEditing(true)}
        >
          <Plus aria-hidden />
          Add Script
        </Button>
      )}
      {editing && (
        <ScriptsDialog
          project={project}
          scripts={scripts}
          onSave={(next) => {
            save(next);
            setEditing(false);
          }}
          onClose={() => setEditing(false)}
        />
      )}
    </>
  );
}

function ScriptsDialog({
  project,
  scripts,
  onSave,
  onClose,
}: {
  project: string;
  scripts: Script[];
  onSave: (next: Script[]) => void;
  onClose: () => void;
}) {
  const blank = (): Script => ({ id: newScriptId(), name: "", command: "", icon: "play" });
  const [rows, setRows] = useState<Script[]>(() => (scripts.length ? scripts : [blank()]));
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => first.current?.focus(), []);
  useEffect(() => {
    // Not an Escape a menu over the dialog (the icon's) has already taken.
    const key = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && onClose();
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onClose]);
  const change = (id: string, to: Partial<Script>) => setRows((all) => all.map((r) => (r.id === id ? { ...r, ...to } : r)));
  const half = rows.some((r) => !r.name.trim() !== !r.command.trim());

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        role="dialog"
        aria-label={`Scripts for ${project}`}
        className="dialog scripts-dialog"
        onSubmit={(e) => {
          e.preventDefault();
          if (!half) onSave(rows);
        }}
      >
        <header className="dialog-head">
          <h2 className="scripts-title">Scripts</h2>
          <span className="scripts-project">{project}</span>
          <button type="button" className="quiet-icon" title="Close" aria-label="Close" onClick={onClose}>
            <Close aria-hidden />
          </button>
        </header>
        <p className="scripts-about">
          Commands you run often in this project, like starting the dev server or running the tests. Each opens a
          new terminal in the session's worktree and runs from the top of the repository.
        </p>
        {/* One card, a row a script: its icon, its name, its command. The
            first is the button at the top of the session, said on its row;
            the rest are in the menu beside that button. */}
        <ul className="scripts-list">
          {rows.map((r, i) => (
            <li key={r.id} className="scripts-row">
              <IconPicker value={r.icon} onChange={(icon) => change(r.id, { icon })} />
              <input
                ref={i === 0 ? first : undefined}
                className="scripts-name"
                placeholder="Name"
                aria-label="Name"
                value={r.name}
                onChange={(e) => change(r.id, { name: e.target.value })}
              />
              <input
                className="scripts-command"
                placeholder="Command"
                aria-label="Command"
                spellCheck={false}
                value={r.command}
                onChange={(e) => change(r.id, { command: e.target.value })}
              />
              {i === 0 && rows.length > 1 && (
                <span className="scripts-first" title="The button at the top of the session; the others are in the menu beside it">
                  One click
                </span>
              )}
              <button
                type="button"
                className="quiet-icon scripts-remove"
                title="Remove This Script"
                aria-label="Remove"
                onClick={() => setRows((all) => all.filter((x) => x.id !== r.id))}
              >
                <Close aria-hidden />
              </button>
            </li>
          ))}
          <li>
            <button type="button" className="scripts-add" onClick={() => setRows((all) => [...all, blank()])}>
              <Plus aria-hidden />
              Add a Script
            </button>
          </li>
        </ul>
        <footer className="confirm-actions">
          {half && <span className="scripts-half">Each script needs a name and a command.</span>}
          <button type="button" className="quiet" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="go" disabled={half}>
            Save
          </button>
        </footer>
      </form>
    </div>
  );
}

/// The icon a script wears, picked from T3 Code's six with a menu.
function IconPicker({ value, onChange }: { value: ScriptIcon; onChange: (icon: ScriptIcon) => void }) {
  const menu = useButtonMenu();
  const Glyph = SCRIPT_GLYPHS[value];
  return (
    <button
      type="button"
      className="scripts-icon"
      title={`Icon: ${ICON_NAMES[value]}`}
      aria-label="Icon"
      aria-haspopup="menu"
      onClick={menu(() =>
        SCRIPT_ICONS.map((icon) => ({
          label: ICON_NAMES[icon],
          icon: SCRIPT_GLYPHS[icon],
          run: () => onChange(icon),
        })),
      )}
    >
      <Glyph aria-hidden />
    </button>
  );
}
