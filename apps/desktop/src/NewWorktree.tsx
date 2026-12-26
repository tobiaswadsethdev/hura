// Starting a worktree: what this one is for, as T3 Code starts a thread. A
// draft in the workspace rather than a dialog: the project asked in the
// headline, the task in a composer, and sending it the start. What differs
// between one worktree and the next is a handful of choices with defaults good
// enough to send on sight, in the composer's controls and the strip under it.
//
// Nothing here decides anything `hura new` decides differently. The name is
// derived by the server when this leaves it blank, the policy list and the
// ticked toolchains and credentials arrive from the server, and the skills and
// MCP servers are shown rather than offered, because they are one decision made
// in the config file.

import { useEffect, useRef, useState } from "react";

import { AgentMark, agentOf } from "./agents";
import { api, messageOf } from "./api";
import { AttachedFiles } from "./chat/Attached";
import { type Attached, read, size, UPLOAD_BYTES } from "./chat/files";
import { useFitHeight } from "./chat/fit";
import { type MenuItem, useButtonMenu } from "./ContextMenu";
import { Waiting } from "./Empty";
import {
  Account,
  Agent,
  Branch,
  Busy,
  Disclosure,
  Edit,
  Integrations,
  Model,
  Plus,
  Policy,
  Publish,
  PullRequest as PullMark,
  Queued,
  Recurring,
  Sandbox,
  Scheduled,
  Secret,
  Send,
  Servers as ServerGlyph,
  Skill,
  Start,
  Toolchain,
  Tracker,
  Unsandboxed,
} from "./icons";
import type { Interface } from "./gen/Interface";
import type { NewOptions } from "./gen/NewOptions";
import type { Picked } from "./gen/Picked";
import type { Project } from "./gen/Project";
import type { QueueView } from "./gen/QueueView";
import type { PullOrigin } from "./gen/PullOrigin";
import type { PullRequest } from "./gen/PullRequest";
import type { Task } from "./gen/Task";
import { pullName } from "./inboxNotify";
import type { PullStart } from "./Pull";
import { Pill } from "./Pill";
import { CADENCES, type Cadence, otherClock, repeatOf } from "./repeats";

/// The credential kinds an agent's sign-in can be, the config file's and the
/// signed-in accounts alike: a Claude token for Claude Code; a ChatGPT login
/// or an OpenAI API key for Codex. As `session::agent_provider_types` says.
const AGENT_KINDS: Record<string, string[]> = {
  claude: ["claude-code-oauth"],
  codex: ["codex-chatgpt", "openai-api-key"],
};

/// An agent's credential as the Account menu names it: a signed-in account by
/// its own name (`work` for `claude:work` or `codex:work`), a config file's by
/// its table's.
function accountName(credential: string): string {
  const colon = credential.indexOf(":");
  return colon > 0 ? credential.slice(colon + 1) : credential;
}

/// `providers` with `agent`'s default account ticked, when none of its
/// credentials is: the server would give it anyway, and the form should say so.
function withAccount(providers: string[], agent: string, options: NewOptions): string[] {
  const mine = options.providers.filter((p) => (AGENT_KINDS[agent] ?? []).includes(p.kind));
  if (mine.some((p) => providers.includes(p.name))) return providers;
  const fallback = mine.find((p) => p.default);
  return fallback ? [...providers, fallback.name] : providers;
}

/// What a draft is in when it is in no project: a chat, with no repository
/// behind it, whose sandbox starts in an empty directory.
export const CHAT = "chat" as const;

/// A new worktree, as T3 Code starts a thread: no dialog, but the workspace
/// itself, empty, with what to build asked over a composer, and sending it
/// the start. Where it runs and the rest sit in a strip at the composer's
/// foot; what the sandbox is given is under it, each kind only when there
/// are any.
export function NewWorktreeDraft({
  server,
  servers,
  onServer,
  projects,
  project,
  onProject,
  from,
  fromPull,
  prompt,
  onClose,
  onCreated,
  onQueued,
  canRepeat,
}: {
  server: string;
  /// Every paired server, by name, and taking the draft to another: T3 Code's
  /// machine picker on the strip, offered when there is more than one.
  servers: string[];
  onServer: (server: string) => void;
  /// Every project, for the headline's picker.
  projects: Project[];
  /// `null` for a chat with no project.
  project: Project | null;
  onProject: (project: Project | null) => void;
  /// Whether the server can start one again and again: one whose queue says
  /// its clock (`utc_offset`). See `repeats.ts`.
  canRepeat: boolean;
  // The ticket this is being started from, when it came from the tickets
  // screen. What it fills in (the task, the name, the branch) is the
  // server's answer, derived in `hura_core::tracker`.
  from?: Task | null;
  /// Or the pull request, and whether it is to be worked on or reviewed.
  fromPull?: { pull: PullRequest; mode: PullStart } | null;
  /// Or what to ask, typed in the command palette.
  prompt?: string;
  /// Leave the draft: Escape in an empty box.
  onClose: () => void;
  onCreated: (name: string) => void;
  /// Started later instead: the queue as the server now has it.
  onQueued: (queue: QueueView) => void;
}) {
  const [options, setOptions] = useState<NewOptions | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    api
      .newOptions(server)
      .then((o) => live && setOptions(o))
      .catch((e) => live && setError(messageOf(e)));
    return () => {
      live = false;
    };
  }, [server]);

  return (
    <div className="draft-page">
      {/* Keyed by the project, so another one is a fresh draft with its own
          checkout's answers rather than the last one's. */}
      <Form
        key={project?.name ?? CHAT}
        server={server}
        servers={servers}
        onServer={onServer}
        projects={projects}
        project={project}
        onProject={onProject}
        from={from ?? null}
        fromPull={fromPull ?? null}
        prompt={prompt ?? ""}
        options={options}
        loadError={error}
        onClose={onClose}
        onCreated={onCreated}
        onQueued={onQueued}
        canRepeat={canRepeat}
      />
    </div>
  );
}

/// What kind of worktree.
function Form({
  server,
  servers,
  onServer,
  projects,
  onProject,
  project,
  from,
  fromPull,
  prompt,
  options,
  loadError,
  onClose,
  onCreated,
  onQueued,
  canRepeat,
}: {
  server: string;
  servers: string[];
  onServer: (server: string) => void;
  projects: Project[];
  onProject: (project: Project | null) => void;
  project: Project | null;
  canRepeat: boolean;
  from: Task | null;
  fromPull: { pull: PullRequest; mode: PullStart } | null;
  prompt: string;
  /// Null until the server has answered; the server's choices wait for it.
  options: NewOptions | null;
  loadError: string | null;
  onClose: () => void;
  onCreated: (name: string) => void;
  onQueued: (queue: QueueView) => void;
}) {
  // A ticket fills three fields and leaves the rest alone. The prompt carries
  // the key and the link as well as the title: the agent's first instruction is
  // the whole of what it knows about why it exists, and `PROJ-123` in it is
  // what makes its commits and its pull request say so too.
  const [task, setTask] = useState(
    from
      ? `${from.key}: ${from.title}\n\n${from.url}`
      : fromPull
        ? pullTask(fromPull.pull, fromPull.mode)
        : prompt,
  );
  // A name as a person writes one. The server makes the slug the sandbox and
  // the branch are keyed by from it, so a ticket's is its key and summary.
  const [name, setName] = useState(from ? `${from.key} ${from.title}` : "");
  // Only sent when it came from a ticket or a pull request. Left empty, the
  // server names the branch by the convention in its own config file, which is
  // the one place that decides it. A pull request's is its own branch, and its
  // base is the branch it merges into, so the diff pane measures the whole of
  // it and not only what the agent adds.
  const [branch] = useState(from?.branch ?? fromPull?.pull.branch ?? "");
  const [base, setBase] = useState(fromPull?.pull.base ?? "");
  // The server's defaults, once it has said them. Its choices are disabled
  // until then, so nothing here can have been changed before they land.
  const [policy, setPolicy] = useState("");
  const [toolchains, setToolchains] = useState<string[]>([]);
  const [providers, setProviders] = useState<string[]>([]);
  const [agentInterface, setAgentInterface] = useState<Interface>("chat");
  // Which agent: Claude Code unless you choose Codex.
  const [agent, setAgent] = useState("claude");
  // `null` is the agent's own default, which is what a session got before
  // there was a choice.
  const [model, setModel] = useState<string | null>(null);
  // Sent with the task, as a message's files are with a message.
  const [files, setFiles] = useState<Attached[]>([]);
  const [dropping, setDropping] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  // A sandbox unless this server allows otherwise and you say so.
  const [worktree, setWorktree] = useState(false);
  const [busy, setBusy] = useState(false);
  // Now, once the server's queue has room, or at a time. The time is this
  // machine's, in the form a datetime input gives it, and goes to the server
  // as an instant.
  const [when, setWhen] = useState<When>("now");
  const [at, setAt] = useState(() => localInput(Date.now() + 60 * 60 * 1000));
  // Or again and again: how often, and at what time of day on this machine's
  // clock.
  const [cadence, setCadence] = useState<Cadence>("weekdays");
  const [time, setTime] = useState("09:00");
  const [error, setError] = useState<string | null>(null);
  // The skills on *this* machine, pushed to the server on submit. Read on the
  // Rust side of the bridge: `~/.claude/skills` is here, and a webview cannot
  // see it.
  const [mine, setMine] = useState<string[]>([]);
  // What the checkout said, which outranks the config file's defaults for the
  // base and the credentials -- and may come back before or after them.
  const [picked, setPicked] = useState<Picked | null>(null);

  // The project's own defaults over the server's: see Settings, Projects.
  const own = project?.defaults ?? {};
  // No repository: an empty directory in a sandbox, so no base, no checkout
  // to read and no worktree.
  const chat = project === null;

  useEffect(() => {
    if (!options) return;
    setPolicy(own.policy ?? options.default_policy);
    // A review's drafts come from the chat host's tools, which a terminal
    // agent does not have.
    setAgentInterface(fromPull?.mode === "review" ? "chat" : (own.interface ?? options.default_interface));
    if (own.worktree != null && options.worktrees && !chat) setWorktree(own.worktree);
    // The project's are read once, with the server's: it is keyed by the
    // project, so another one is another form.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [options]);

  // The base and the credentials, from whichever of the two answers says the
  // most. The checkout's branch beats the config's default, which is only for
  // a detached HEAD; a branch never pushed is blanked, since a clone of it
  // would fail; a pull request's base is not the checkout's to decide. The
  // checkout's credentials replace the config's defaults when it names any.
  useEffect(() => {
    if (!options) return;
    if (!fromPull) {
      if (own.base) setBase(own.base);
      else if (picked && !picked.facts.base_on_remote) setBase("");
      else setBase(picked?.branch || options.default_base || "");
    }
    const start = own.providers ?? (picked && picked.providers.length > 0 ? picked.providers : options.default_providers);
    setProviders(withAccount(start, agent, options));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [options, picked, fromPull]);

  useEffect(() => {
    let live = true;
    api.mySkills().then((names) => live && setMine(names));
    return () => {
      live = false;
    };
  }, []);

  // The repository has already answered two of these questions, so the form
  // arrives with them answered rather than asking. It costs subprocesses and a
  // runtime call on the server, which is why it happens once, here, and not for
  // every row of the picker.
  useEffect(() => {
    if (!project) return;
    let live = true;
    api
      // The project stores a path; which branch that checkout is on is a fact
      // only the server can read, so it comes back with the rest.
      .inspect(server, project.path, fromPull?.pull.base ?? null)
      .then((picked: Picked) => {
        if (!live) return;
        setToolchains(own.toolchains ?? picked.facts.toolchains);
        // The base and the credentials are settled above, with the options.
        setPicked(picked);
      })
      .catch((e) => live && setError(messageOf(e)));
    return () => {
      live = false;
    };
  }, [server, project?.path, fromPull]);

  // The agent's account is one of the credentials, chosen on its own: the
  // ticked credential of the agent's, and the models that account offers.
  // Either agent's account has its own list once a chat on it has said one.
  const accountChoices = (options?.providers ?? []).filter((p) => (AGENT_KINDS[agent] ?? []).includes(p.kind));
  const account = accountChoices.find((p) => providers.includes(p.name))?.name ?? null;
  const modelsFor = (agent: string, account: string | null) =>
    (account && options?.account_models[account]) ||
    (agent === "codex" ? options?.codex_models : options?.models) ||
    [];
  const models = modelsFor(agent, account);
  const chooseAccount = (name: string) => {
    setProviders([...providers.filter((n) => !accountChoices.some((c) => c.name === n)), name]);
    // A model this account does not have would be refused when it starts.
    const offered = modelsFor(agent, name);
    if (model !== null && !offered.some((m) => m.model === model)) setModel(null);
  };
  // Another agent is another account and another list of models: the last
  // one's go, and its own default account is ticked, as the server would.
  const agents = options?.agents ?? [];
  const chooseAgent = (next: string) => {
    if (next === agent || !options) return;
    const others = options.providers.filter((p) => (AGENT_KINDS[agent] ?? []).includes(p.kind)).map((p) => p.name);
    setProviders(withAccount(providers.filter((n) => !others.includes(n)), next, options));
    setAgent(next);
    setModel(null);
  };
  // A worktree runs the server's own Codex, which it may not have, and a
  // review is Claude Code's.
  const codexRefused =
    worktree && !options?.codex_worktrees
      ? "Codex isn't installed on the server"
      : fromPull?.mode === "review"
        ? "A review runs on Claude Code"
        : null;
  useEffect(() => {
    if (codexRefused && agent === "codex") chooseAgent("claude");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [codexRefused]);

  const toggle = (list: string[], set: (v: string[]) => void, value: string) =>
    set(list.includes(value) ? list.filter((v) => v !== value) : [...list, value]);


  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      // **The skills go up before the session is asked for**, and that is what
      // keeps the pointer-not-copy property across two machines: the server's
      // library is a copy of a directory on this one, and re-pushing it here
      // means editing a skill on your laptop still reaches the next session.
      // Only when there are any -- the command refuses an empty upload rather
      // than pretending it did something.
      //
      // A failure stops the create rather than being swallowed, because the
      // server already tolerates the per-skill kind: it only fails this when
      // *nothing* landed, which means the library is unwritable or the server
      // is unreachable, and a session created on stale skills would be a quiet
      // wrong answer.
      if (mine.length > 0) await api.uploadSkills(server);

      const session = {
        project: project?.name ?? null,
        branch: branch || null,
        // A note on the session of where the work came from.
        ticket: from ? ticketOf(from) : null,
        // The same for a pull request, and what has the server check out its
        // branch rather than make one.
        pull: fromPull ? pullOrigin(fromPull.pull, fromPull.mode) : null,
        // Blank means "derive it", which is what `hura new` without `--name`
        // does -- by a model, when the server is set up for one. The rule
        // lives on the server so there is one of it. Words rather than a slug
        // are the title, with a slug made from them.
        name: name.trim() || null,
        title: null,
        // Empty for a chat, which the server makes an empty repository for.
        repo: project?.repo ?? "",
        task,
        base: chat ? null : base.trim() || null,
        policy,
        providers,
        toolchains,
        start: true,
        interface: agentInterface,
        worktree: worktree && !chat,
        model,
        // Left out for Claude Code, so a server from before the choice gets
        // the request it knows.
        agent: agent === "claude" ? undefined : agent,
        files: files.map(({ name, mime, data }) => ({ name, mime, data })),
      };
      if (when === "now") {
        onCreated(await api.create(server, session));
      } else if (when === "repeat") {
        if (cadence !== "hourly" && !/^\d{2}:\d{2}$/.test(time)) throw new Error("Pick a time of day for it");
        onQueued(await api.enqueue(server, session, null, repeatOf(cadence, time)));
      } else {
        const instant = when === "at" ? epochOf(at) : null;
        if (when === "at" && instant === null) throw new Error("Pick a time to start it at");
        onQueued(await api.enqueue(server, session, instant));
      }
    } catch (e) {
      setError(messageOf(e));
      setBusy(false);
    }
  };

  // Skills this machine pushes, beside the ones the server already has. One
  // list, because to the agent they are one list.
  const skills = [...new Set([...(options?.skills ?? []), ...mine])];

  // Only from a server that keeps them: an older one would start the session
  // without them.
  const takesFiles = options?.task_files ?? false;
  const attach = (picked: File[]) => {
    if (!picked.length || !takesFiles) return;
    const total = [...files.map((f) => f.size), ...picked.map((f) => f.size)].reduce((a, b) => a + b, 0);
    if (total > UPLOAD_BYTES) {
      setError(`A task takes ${UPLOAD_BYTES >> 20} MB of files; these come to ${size(total)}.`);
      return;
    }
    setError(null);
    Promise.all(picked.map(read)).then(
      (read) => setFiles((had) => [...had, ...read]),
      (e) => setError(messageOf(e)),
    );
  };
  // Only a drag carrying files is one to take.
  const carriesFiles = (e: React.DragEvent) => e.dataTransfer.types.includes("Files");

  const box = useRef<HTMLTextAreaElement>(null);
  // Grows with the task, as a chat's composer does with a message: a task is
  // often the longer of the two. The placeholder says the sandbox or the
  // worktree, and wraps to its own height.
  useFitHeight(box, [task, chat, worktree]);
  const ready = !busy && options !== null;
  const WhenIcon = WHEN_ICONS[when];
  const whens: { value: When; label: string; hint: string }[] = [
    { value: "now", label: "Now", hint: "As soon as it is made" },
    { value: "queue", label: "When one is free", hint: "Once fewer are running than the server's limit" },
    { value: "at", label: "At a time", hint: "Kept by the server, through a restart" },
    ...(canRepeat
      ? [{ value: "repeat" as When, label: "On a schedule", hint: "A new worktree each time it comes round" }]
      : []),
  ];
  const sendTitle =
    when === "now"
      ? "Start It (Enter)"
      : when === "queue"
        ? "Queue It (Enter)"
        : when === "at"
          ? "Schedule It (Enter)"
          : "Schedule It to Repeat (Enter)";

  return (
    <div className="draft-stage">
      <h1 className="draft-headline">
        <span>{chat ? "What should we talk about" : "What should we build in"}</span>
        <ProjectPicker
          project={project}
          projects={projects}
          onProject={onProject}
          locked={fromPull !== null}
          // A ticket's work is in its repository.
          chat={from === null && fromPull === null}
        />
        <span className="draft-q">?</span>
      </h1>

      {fromPull && (
        <p className="draft-origin">
          <PullMark />
          <a href={fromPull.pull.url} target="_blank" rel="noreferrer">
            {pullName(fromPull.pull)}
          </a>
          <span>on</span>
          <code>{fromPull.pull.branch}</code>
          <span>{fromPull.mode === "review" ? "· review only, no pushes" : "· pushes update it"}</span>
        </p>
      )}
      {from && (
        <p className="draft-origin">
          <Tracker />
          <a href={from.url} target="_blank" rel="noreferrer">
            {from.key}
          </a>
          <span>on</span>
          <code>{from.branch}</code>
        </p>
      )}

      <div className="chat-composer draft-composer">
        <div
          className={`chat-box${dropping ? " dropping" : ""}`}
          onMouseDown={(e) => e.target === e.currentTarget && box.current?.focus()}
          onDragOver={(e) => {
            if (!carriesFiles(e)) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = takesFiles ? "copy" : "none";
            setDropping(takesFiles);
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropping(false);
          }}
          onDrop={(e) => {
            if (!carriesFiles(e)) return;
            e.preventDefault();
            setDropping(false);
            attach([...e.dataTransfer.files]);
          }}
        >
          <AttachedFiles files={files} onRemove={(key) => setFiles((had) => had.filter((f) => f.key !== key))} />
          <div className="chat-field">
            <textarea
              ref={box}
              autoFocus
              rows={2}
              value={task}
              // The agent's first prompt, sent once it is ready; empty, it waits.
              placeholder={chat ? "Ask anything" : "Describe the task"}
              onChange={(e) => setTask(e.target.value)}
              // A screenshot on the clipboard is a file to send rather than
              // text to type, as in a chat's composer.
              onPaste={(e) => {
                const pasted = [...e.clipboardData.files];
                if (!takesFiles || !pasted.length || e.clipboardData.getData("text/plain")) return;
                e.preventDefault();
                attach(pasted);
              }}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing) return;
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  if (ready) void submit();
                } else if (e.key === "Escape" && !task.trim()) {
                  e.preventDefault();
                  onClose();
                }
              }}
            />
          </div>
          <div className="chat-controls">
            {/* The choices wrap among themselves; the send button stays at the
                end of the row, never on a line of its own. */}
            <div className="draft-controls">
              {takesFiles && (
                <>
                  <button
                    className="chat-plus"
                    title="Attach Files"
                    aria-label="Attach Files"
                    onClick={() => picker.current?.click()}
                  >
                    <Plus size={16} />
                  </button>
                  <input
                    ref={picker}
                    type="file"
                    multiple
                    hidden
                    onChange={(e) => {
                      attach([...(e.target.files ?? [])]);
                      // So picking the same file again is still a change.
                      e.target.value = "";
                    }}
                  />
                </>
              )}
              {/* Only from a server that runs more than one agent. */}
              {agents.length > 1 && (
                <MenuControl
                  icon={({ className }) => <AgentMark agent={agent} className={`size-3.5 ${className ?? ""}`} title={false} />}
                  label={agentOf(agent).name}
                  title="The agent this worktree runs"
                  disabled={!options}
                  items={() => [
                    { heading: "Agent" },
                    ...agents.map((id) => {
                      const kind = agentOf(id);
                      const refused = id === "codex" ? codexRefused : null;
                      return {
                        label: kind.name,
                        hint: refused ?? kind.maker ?? undefined,
                        checked: id === agent,
                        disabled: Boolean(refused),
                        run: () => chooseAgent(id),
                      };
                    }),
                  ]}
                />
              )}
              <MenuControl
                icon={Agent}
                label={agentInterface === "terminal" ? "Terminal" : "Chat"}
                title="How you talk to the agent"
                disabled={!options}
                items={() =>
                  [
                    { value: "chat", label: "Chat", hint: "Drawn by this window" },
                    { value: "terminal", label: "Terminal", hint: `${agentOf(agent).name}'s own, in tmux` },
                  ].map((o) => ({
                    label: o.label,
                    hint: o.hint,
                    checked: o.value === agentInterface,
                    run: () => setAgentInterface(o.value as Interface),
                  }))
                }
              />
              {/* Which account the agent runs on: one of its credentials, the
                  config file's or a signed-in one, at a time. */}
              {accountChoices.length > 0 && (
                <MenuControl
                  icon={Account}
                  label={account ? accountName(account) : "No account"}
                  title={`The ${agent === "codex" ? "OpenAI" : "Claude"} account the agent runs on, decided when it starts`}
                  items={() => [
                    { heading: agent === "codex" ? "OpenAI account" : "Claude account" },
                    ...accountChoices.map((p) => ({
                      label: accountName(p.name),
                      hint: p.default ? "Default" : p.name.includes(":") ? undefined : "From the config file",
                      checked: p.name === account,
                      run: () => chooseAccount(p.name),
                    })),
                  ]}
                />
              )}
              {/* Only from a server that can start one on a model: an older one
                  would drop the choice and start on the default. */}
              {options && models.length > 0 && (
                <MenuControl
                  icon={Model}
                  label={models.find((m) => m.model === model)?.label ?? "Default Model"}
                  title="The model the agent starts on. A chat can change it later."
                  items={() => [
                    {
                      label: "Default",
                      checked: model === null,
                      run: () => setModel(null),
                    },
                    ...models.map((m) => ({
                      label: m.label,
                      checked: m.model === model,
                      run: () => setModel(m.model),
                    })),
                  ]}
                />
              )}
              <MenuControl
                icon={WhenIcon}
                label={whens.find((w) => w.value === when)?.label ?? "Now"}
                title="When it starts"
                items={() =>
                  whens.map((w) => ({ label: w.label, hint: w.hint, checked: w.value === when, run: () => setWhen(w.value) }))
                }
              />
              {when === "at" && (
                <input
                  className="draft-time"
                  type="datetime-local"
                  title="Starts at, on this machine's clock"
                  value={at}
                  onChange={(e) => setAt(e.target.value)}
                />
              )}
              {when === "repeat" && (
                <>
                  <MenuControl
                    icon={Recurring}
                    label={CADENCES.find((c) => c.value === cadence)?.label ?? ""}
                    title="How often a new one starts"
                    items={() =>
                      CADENCES.map((c) => ({ label: c.label, checked: c.value === cadence, run: () => setCadence(c.value) }))
                    }
                  />
                  {cadence !== "hourly" && (
                    <input
                      className="draft-time"
                      type="time"
                      title={
                        otherClock()
                          ? "On this machine's clock; the server keeps another, and is told the same moment on its own"
                          : "At this time of day"
                      }
                      value={time}
                      onChange={(e) => setTime(e.target.value)}
                    />
                  )}
                </>
              )}
            </div>
            <button
              className="chat-round chat-send"
              title={sendTitle}
              aria-label={sendTitle}
              disabled={!ready}
              onClick={() => void submit()}
            >
              {busy ? <Busy className="turning" size={14} /> : when === "now" ? <Send size={14} strokeWidth={1.8} /> : <WhenIcon size={14} />}
            </button>
          </div>
        </div>
      </div>

      {/* Where it runs and what it is given, as one card under the box, in
          the sidebar's cards' tint: the place (sandbox or worktree, base
          branch, policy, name, server), what the checkout says or what went
          wrong, and the toolchains, credentials, skills and MCP servers. A
          worktree is given none of those: it has the server user's own. */}
      <section className="draft-setup" aria-label="Where it runs">
        <div className="draft-setup-head">
          <span className="draft-setup-title">Where it runs</span>
        {/* Where the work happens, as chips: it wraps rather than
            scrolls, and a choice there is none of is left out. */}
        <div className="draft-strip">
          {servers.length > 1 && (
            <MenuControl
              small
              icon={ServerGlyph}
              label={server}
              title="Server"
              items={() => servers.map((s) => ({ label: s, checked: s === server, run: () => onServer(s) }))}
            />
          )}
          {/* Only where the server's config allows a worktree: otherwise it
              is always a sandbox, and there is nothing to choose. */}
          {!chat && options?.worktrees && (
            <MenuControl
              small
              icon={worktree ? Unsandboxed : Sandbox}
              label={worktree ? "Worktree" : "Sandbox"}
              title={worktree ? "Runs on the server as its user: no sandbox, no policy" : "Runs in a sandbox"}
              warn={worktree}
              items={() => [
                { label: "Sandbox", hint: "Its own VM, under a policy", checked: !worktree, run: () => setWorktree(false) },
                {
                  label: "Worktree",
                  hint: "On the server, as its user, unrestricted",
                  checked: worktree,
                  run: () => setWorktree(true),
                },
              ]}
            />
          )}
          {!chat && (
            <label
              className="draft-field"
              title={fromPull ? "Merges into" : "Base branch (the remote's default when blank)"}
            >
              <Branch />
              <input
                value={base}
                // As wide as what it says, as T3 Code's branch picker is.
                style={{ width: `${Math.max(base.length, base ? 1 : "Default branch".length) + 1}ch` }}
                placeholder="Default branch"
                spellCheck={false}
                readOnly={fromPull !== null}
                onChange={(e) => setBase(e.target.value)}
              />
            </label>
          )}
          {/* A worktree has no policy: it has the server's whole network. */}
          {!worktree && (
            <MenuControl
              small
              icon={Policy}
              label={policy || "Policy"}
              title="Network policy"
              disabled={!options}
              items={() =>
                (options?.policies ?? []).map((p) => ({
                  label: p.spec,
                  hint: p.summary,
                  checked: p.spec === policy,
                  run: () => setPolicy(p.spec),
                }))
              }
            />
          )}
          <label className="draft-field" title="Name (made from the task when blank)">
            <Edit />
            <input
              value={name}
              style={{ width: `${Math.max(name.length, name ? 1 : "Automatic name".length) + 1}ch` }}
              placeholder="Automatic name"
              spellCheck={false}
              onChange={(e) => setName(e.target.value)}
            />
          </label>
        </div>
        </div>
        {(error ?? loadError) && (
          <p className="draft-status error" title={error ?? loadError ?? undefined}>
            {error ?? loadError}
          </p>
        )}
        {options && !worktree && (
          <Extras
            options={options}
            toolchains={toolchains}
            onToolchain={(t) => toggle(toolchains, setToolchains, t)}
            providers={providers}
            onProvider={(p) => toggle(providers, setProviders, p)}
            skills={skills}
            mine={mine}
          />
        )}
      </section>
      {!options && !loadError && <Waiting />}
    </div>
  );
}

/// The project in the headline, and the menu of the others: T3 Code's.
/// Under them, no project at all, for a chat.
function ProjectPicker({
  project,
  projects,
  onProject,
  locked,
  chat,
}: {
  project: Project | null;
  projects: Project[];
  onProject: (project: Project | null) => void;
  /// A pull request's draft is its repository's.
  locked: boolean;
  /// Whether no project is one of the choices.
  chat: boolean;
}) {
  const menu = useButtonMenu();
  const choices = projects.length + (chat ? 1 : 0);
  const choosable = !locked && choices > 1;
  return (
    <button
      className="draft-project"
      disabled={!choosable}
      title={locked ? "The pull request's repository" : choosable ? "Another Project" : undefined}
      aria-haspopup={choosable ? "menu" : undefined}
      onClick={menu(() => [
        ...projects.map((p) => ({ label: p.name, checked: p.name === project?.name, run: () => onProject(p) })),
        ...(chat
          ? [
              ...(projects.length > 0 ? ["separator" as const] : []),
              {
                label: "No Project",
                hint: "Just a chat, with no code behind it",
                checked: project === null,
                run: () => onProject(null),
              },
            ]
          : []),
      ])}
    >
      {project ? project.name : "without a project"}
      {choosable && <Disclosure aria-hidden />}
    </button>
  );
}

/// A choice as the composer's controls draw one: its icon and what is
/// chosen, opening a menu of the rest. `small` is the strip's size; `warn`
/// tints it, for a choice that takes the agent out of its sandbox.
function MenuControl({
  icon: Icon,
  label,
  title,
  disabled,
  items,
  small = false,
  warn = false,
}: {
  icon: React.ComponentType<{ size?: number; className?: string }>;
  label: string;
  title: string;
  disabled?: boolean;
  items: () => MenuItem[];
  small?: boolean;
  warn?: boolean;
}) {
  const menu = useButtonMenu();
  return (
    <button
      className={`${small ? "draft-chip" : "chat-control"}${warn ? " warn" : ""}`}
      title={title}
      aria-haspopup="menu"
      disabled={disabled}
      onClick={menu(items)}
    >
      <Icon size={small ? 13 : 15} />
      <span className="draft-label">{label}</span>
    </button>
  );
}

/// The toolchains and credentials to give the sandbox, and the skills and MCP
/// servers it has: a row each, and only the kinds there are any of.
function Extras({
  options,
  toolchains,
  onToolchain,
  providers,
  onProvider,
  skills,
  mine,
}: {
  options: NewOptions;
  toolchains: string[];
  onToolchain: (name: string) => void;
  providers: string[];
  onProvider: (name: string) => void;
  skills: string[];
  mine: string[];
}) {
  // Not an agent's: the Account control chooses those.
  const accountKinds = Object.values(AGENT_KINDS).flat();
  const credentials = options.providers.filter((p) => !accountKinds.includes(p.kind));
  const any =
    options.toolchains.length > 0 ||
    credentials.length > 0 ||
    options.providers_error ||
    skills.length > 0 ||
    options.mcp.length > 0;
  if (!any) return null;
  return (
    <div className="draft-setup-rows pick-rows">
      {options.toolchains.length > 0 && (
        <PickRow icon={Toolchain} label="Toolchains">
          {options.toolchains.map((t) => (
            <Pill key={t.name} on={toolchains.includes(t.name)} title={t.summary} onClick={() => onToolchain(t.name)}>
              {t.name}
            </Pill>
          ))}
        </PickRow>
      )}

      {(credentials.length > 0 || options.providers_error) && (
        <PickRow icon={Secret} label="Credentials">
          {credentials.map((p) => (
            <Pill key={p.name} on={providers.includes(p.name)} title={p.kind} onClick={() => onProvider(p.name)}>
              {p.name}
            </Pill>
          ))}
          {options.providers_error && (
            <span className="error" title={options.providers_error}>
              Couldn't list
            </span>
          )}
        </PickRow>
      )}

      {/* Named, not offered: skills and MCP servers are set in the server's
          config file. */}
      {skills.length > 0 && (
        <PickRow icon={Skill} label="Skills">
          {skills.map((s) => (
            <span key={s} className="pill held" title={mine.includes(s) ? "Pushed from this machine first" : undefined}>
              {s}
              {mine.includes(s) && <Publish className="local" />}
            </span>
          ))}
        </PickRow>
      )}

      {options.mcp.length > 0 && (
        <PickRow icon={Integrations} label="MCP" title="MCP servers, which act with the server's credentials">
          {options.mcp.map((m) => (
            <span key={m} className="pill held">
              {m}
            </span>
          ))}
        </PickRow>
      )}
    </div>
  );
}

type When = "now" | "queue" | "at" | "repeat";

/// The mark for when it starts, on the chooser and on the button.
const WHEN_ICONS: Record<When, React.ComponentType<{ size?: number; className?: string }>> = {
  now: Start,
  queue: Queued,
  at: Scheduled,
  repeat: Recurring,
};

/// A time as a `datetime-local` input holds it: this machine's clock, to the
/// minute.
export function localInput(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/// What a `datetime-local` input says, as seconds since the epoch; null for a
/// blank or half-typed one.
export function epochOf(input: string): number | null {
  const ms = new Date(input).getTime();
  return input && Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
}

/// One line of choices: its icon and a word for what they are.
function PickRow({
  icon: Icon,
  label,
  title,
  children,
}: {
  icon: React.ComponentType;
  label: string;
  title?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="pick-row">
      <span className="pick-mark" title={title ?? label}>
        <Icon />
        <span>{label}</span>
      </span>
      <div className="pills">{children}</div>
    </div>
  );
}

/// The agent's first instruction for a session started from a pull request.
///
/// Both say which branch this is and what it merges into, because the agent
/// has no other way to know it is on somebody's pull request rather than a
/// branch of its own. Work leaves the instruction to you, under the link.
/// Review is the instruction: read it, run what covers it, report, and touch
/// nothing that reaches the pull request, since what is said there is yours to
/// decide.
function pullTask(pull: PullRequest, mode: PullStart): string {
  const where =
    `This worktree is on the pull request's own branch, \`${pull.branch}\`, ` +
    `which merges into \`${pull.base}\`.`;
  if (mode !== "work") {
    return (
      `Review ${pullName(pull)}: ${pull.title}\n${pull.url}\n\n${where} ` +
      `Read what it changes with \`git diff origin/${pull.base}...HEAD\` and its commits with ` +
      `\`git log origin/${pull.base}..HEAD\`, run the tests that cover it, and file what you ` +
      `find as review drafts with the hura-review tools: what is wrong, what is risky, and ` +
      `anything smaller, each on its file and lines, then a summary with your verdict. Do not ` +
      `commit, push, or comment on the pull request.`
    );
  }
  return `${pullName(pull)}: ${pull.title}\n${pull.url}\n\n${where} Pushing updates the pull request.\n\n`;
}

/// Start a review of a pull request without the form, or leaving what you
/// are doing: a chat session on its branch with the project's defaults, the
/// server's where the project has none, as the form would arrive filled in.
/// Answers with the session's name.
export async function reviewInBackground(server: string, project: Project, pull: PullRequest): Promise<string> {
  const [options, picked, mine] = await Promise.all([
    api.newOptions(server),
    api.inspect(server, project.path, pull.base),
    api.mySkills(),
  ]);
  const own = project.defaults ?? {};
  const start = own.providers ?? (picked.providers.length > 0 ? picked.providers : options.default_providers);
  // The skills go up first, for the reason the form's submit gives.
  if (mine.length > 0) await api.uploadSkills(server);
  return api.create(server, {
    project: project.name,
    branch: pull.branch,
    ticket: null,
    pull: pullOrigin(pull, "background"),
    name: `Review ${pullName(pull)} ${pull.title}`,
    title: null,
    repo: project.repo,
    task: pullTask(pull, "background"),
    base: pull.base,
    policy: own.policy ?? options.default_policy,
    // With the default Claude account when none of Claude's is given: a
    // review runs on Claude Code.
    providers: withAccount(start, "claude", options),
    toolchains: own.toolchains ?? picked.facts.toolchains,
    start: true,
    interface: "chat",
    worktree: Boolean(own.worktree && options.worktrees),
    model: null,
    files: [],
  });
}

/// The pull request, as the session records it.
function pullOrigin(pull: PullRequest, mode: PullStart): PullOrigin {
  return {
    tracker: pull.tracker,
    kind: pull.kind,
    id: pull.id,
    key: pull.key,
    url: pull.url,
    repo: pull.repo,
    // A review's agent is given the tools that file drafts.
    ...(mode !== "work" ? { review: true } : {}),
  };
}

/// The ticket, as the session records it.
///
/// Hand-built from the task rather than sent whole: a `Task` carries the row's
/// presentation -- its status, its suggested name -- and a session needs only
/// what a write-back is addressed with.
function ticketOf(task: Task) {
  return {
    tracker: task.tracker,
    kind: task.kind,
    id: task.id,
    key: task.key,
    url: task.url,
    repo: task.repo,
  };
}
