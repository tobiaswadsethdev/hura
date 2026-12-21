// A conversation's transcript, as things to draw.
//
// The host keeps what happened as it happened: SDK messages whole, your own
// messages as you wrote them, and how each permission request was answered.
// That is the right thing to keep and the wrong thing to draw, because one
// tool call is spread over three of those entries: the assistant message that
// makes it, the user message carrying its result, and the answer to the
// request in between. This folds them back into one item each, with a
// subagent's work inside the call that started it.
//
// Pure, and rebuilt whole from the entries. A transcript is hundreds of
// entries rather than millions, and an incremental fold would be a second
// definition of the same thing to keep correct.

import type { ChatEntry } from "../gen/ChatEntry";
import type { ChatFile } from "../gen/ChatFile";
import type {
  AssistantMessage,
  Block,
  ResultMessage,
  SdkMessage,
  SystemMessage,
  UserMessage,
} from "../sdk";
import { type ChatPicture, resultPictures } from "./pictures";

/// `stopped` is a call that never finished because you interrupted the turn,
/// which Claude Code reports as an error and which is not one.
export type ToolResult = { text: string; isError: boolean; stopped: boolean; images: ChatPicture[] };

/// What Claude Code puts in a tool result it cut short at an interrupt.
const INTERRUPTED = /^(The user doesn't want to proceed with this tool use|\[Request interrupted)/;

export type ToolCall = {
  id: string;
  name: string;
  input: Record<string, unknown>;
  /// When Claude made the call, which is when it started: epoch milliseconds
  /// from the sandbox's clock.
  at: number;
  /// `null` while it is running.
  result: ToolResult | null;
  /// What a subagent did inside this call, when the call started one.
  children: Item[];
  /// For a TaskCreate or TaskUpdate call, the task list as it stood once it
  /// was made, and whether it is the last such call: see `taskLists`.
  /// `subject` is the task the call was about, which an update names only by
  /// its id.
  tasks?: { list: Task[]; latest: boolean; subject: string };
  /// How a permission request for it was answered, when there was one.
  answer: {
    allow: boolean;
    always: boolean;
    message: string | null;
    answers: { [question in string]?: string } | null;
  } | null;
};

/// One task of the list Claude Code keeps with TaskCreate and TaskUpdate, which
/// took over from TodoWrite's: TodoWrite sent the whole list each time, these
/// send a task at a time.
export type Task = { id: string; subject: string; activeForm: string; status: string };

/// Each TaskCreate and TaskUpdate call with the list as it stood after it, so
/// its card can show the plan as TodoWrite's did. A task's id is in what
/// TaskCreate answered ("Task #3 created successfully"); a call that failed,
/// or has no answer yet, changes nothing.
export function taskLists(calls: Iterable<ToolCall>): void {
  const tasks = new Map<string, Task>();
  let last: ToolCall | null = null;
  const str = (v: unknown) => (typeof v === "string" ? v : "");
  for (const call of calls) {
    if (call.name !== "TaskCreate" && call.name !== "TaskUpdate") continue;
    const subject = str(call.input.subject) || tasks.get(String(call.input.taskId ?? ""))?.subject || "";
    const ok = call.result !== null && !call.result.isError;
    if (call.name === "TaskCreate" && ok) {
      const id = /#(\w+)/.exec(call.result!.text)?.[1];
      if (id) {
        tasks.set(id, {
          id,
          subject: str(call.input.subject),
          activeForm: str(call.input.activeForm),
          status: "pending",
        });
      }
    } else if (call.name === "TaskUpdate" && ok) {
      const id = String(call.input.taskId ?? "");
      const task = tasks.get(id);
      if (task) {
        if (call.input.status === "deleted") tasks.delete(id);
        else {
          tasks.set(id, {
            ...task,
            subject: str(call.input.subject) || task.subject,
            activeForm: str(call.input.activeForm) || task.activeForm,
            status: str(call.input.status) || task.status,
          });
        }
      }
    }
    call.tasks = { list: [...tasks.values()], latest: false, subject };
    last = call;
  }
  if (last?.tasks) last.tasks.latest = true;
}

export type Item =
  /// `at` is when it was sent and `read` when Claude Code took it into a turn,
  /// both epoch milliseconds from the sandbox's clock; `read` is null until
  /// then.
  | { kind: "prompt"; key: string; seq: number; text: string; files: ChatFile[]; at: number; read: number | null }
  /// A `!` command you ran in the sandbox. `output` is null while it runs;
  /// `code` is null when it did not exit by itself.
  | {
      kind: "shell";
      key: string;
      command: string;
      at: number;
      output: string | null;
      code: number | null;
      stopped: boolean;
      truncated: boolean;
    }
  | { kind: "text"; key: string; text: string }
  | { kind: "thinking"; key: string; text: string }
  | { kind: "tool"; key: string; call: ToolCall }
  | { kind: "note"; key: string; text: string; tone: "dim" | "bad" }
  /// `ms` is how long the turn took by Claude Code's own count. `stopped` when
  /// it ended because you stopped it.
  | { kind: "turn"; key: string; ok: boolean; stopped: boolean; text: string; at: number; ms: number | null }
  | { kind: "divider"; key: string; text: string }
  /// The first thing said on a day, so a time is never read as the wrong one.
  | { kind: "day"; key: string; at: number }
  /// A run of a turn's steps between two things Claude said, folded into one
  /// row: see `group`. `live` while it is what the turn is doing now. `from`
  /// is when the turn began (its prompt taken in, or sent), epoch
  /// milliseconds, for "Working for" while it runs; null when the transcript
  /// does not say.
  | { kind: "steps"; key: string; items: Item[]; live: boolean; from: number | null };

/// The same calendar day, where this window is.
export function sameDay(a: number, b: number): boolean {
  return new Date(a).toDateString() === new Date(b).toDateString();
}

/// The text in a tool result, however it was sent. An image is left out:
/// it is drawn, by `resultPictures`. A `tool_reference`, which is how
/// ToolSearch answers, is the name of the tool it loaded.
function resultText(content: Extract<Block, { type: "tool_result" }>["content"]): string {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .filter((part) => part.type !== "image")
    .map((part) => {
      switch (part.type) {
        case "text":
          return part.text ?? "";
        case "tool_reference":
          return part.tool_name ?? "";
        default:
          return `[${part.type}]`;
      }
    })
    .join("\n");
}

function seconds(ms: number | undefined): string {
  if (ms === undefined) return "";
  return ms < 60_000 ? `${Math.round(ms / 1000)}s` : `${Math.floor(ms / 60_000)}m ${Math.round((ms % 60_000) / 1000)}s`;
}

/// Why an assistant message carries an error, in words.
const ERRORS: Record<string, string> = {
  authentication_failed: "Claude Code is not logged in: this session has no Claude credential attached",
  rate_limit: "Rate limited",
  overloaded: "The API is overloaded",
  billing_error: "A billing error",
  max_output_tokens: "The reply hit its length limit",
  model_not_found: "The model was not found",
};

/// A subagent the conversation started, from the task events Claude Code
/// keeps in the transcript. What it did is its call's `children`, which is
/// where its messages are folded, so following one is reading those.
export type Agent = {
  /// The task's id, which a resumed agent keeps.
  id: string;
  /// The call that started it, or null while that call has not arrived.
  call: ToolCall | null;
  description: string;
  /// `general-purpose`, `Explore` or a custom agent's name.
  type: string | null;
  /// Started in the background, so it outlives the turn that started it.
  background: boolean;
  status: "running" | "completed" | "failed" | "stopped";
  started: number;
  ended: number | null;
  prompt: string;
  usage: { total_tokens: number; tool_uses: number; duration_ms: number } | null;
};

/// A command the agent left running in the background: a Bash call with
/// `run_in_background`, which returns at once while the command goes on, and
/// which Claude Code follows as a `local_bash` task. Its output goes to a file
/// in the sandbox, which is where the panel reads it from.
export type Command = {
  /// The call's id, or the task's when no call came through.
  id: string;
  /// What Claude Code calls it: the id `BashOutput` and `KillShell` name.
  taskId: string | null;
  command: string;
  /// What the agent said it was for, when it said.
  description: string;
  status: Agent["status"];
  started: number;
  ended: number | null;
  /// Its output file in the sandbox, when the transcript says where.
  output: string | null;
  /// What Claude Code said about it when it ended.
  summary: string | null;
};

/// The transcript as things to draw, your messages Claude has not read yet,
/// which are drawn after everything else, the reply being written too, and
/// the subagents and background commands, oldest first.
export type Built = { items: Item[]; queued: Item[]; agents: Agent[]; commands: Command[] };

/// What Claude Code names the parent of a typed skill's messages, before the
/// skill's name: they have no tool call to name.
export const TYPED_SKILL = "forked-command-";

/// The skill a task runs, when it is a forked one (`context: fork`), or null.
///
/// Claude Code marks a forked skill's task `skip_transcript` and `ambient`,
/// as it does housekeeping, and names it after the command: `/code-review`.
/// It is no housekeeping here. Started by the Skill tool, it is that call's
/// whole work; typed as a command, it is the turn's, with nothing else to show
/// for minutes. So it is drawn, and the name is what tells it apart.
export function forkedSkill(m: SystemMessage): string | null {
  if (m.task_type !== "local_agent" || !(m.skip_transcript || m.ambient)) return null;
  const description = typeof m.description === "string" ? m.description : "";
  const name = description.startsWith("/") ? description.slice(1).split(/\s/)[0] : "";
  return name || null;
}

/// A task's status in the words of one of four: `killed` is a stop, and
/// `pending` and `paused` are still going.
function status(s: unknown): Agent["status"] {
  switch (s) {
    case "completed":
      return "completed";
    case "failed":
      return "failed";
    case "stopped":
    case "killed":
      return "stopped";
  }
  return "running";
}

/// A message is placed where Claude read it rather than where it was sent: one
/// sent mid-turn arrives in the transcript after that turn, beside the reply to
/// it, and until then waits at the bottom. Only a message the host promised a
/// receipt for waits; one kept before the host gave them stays where it was
/// sent. So does one older than the last message read, which was dropped
/// rather than read: a host restarted with it queued never delivered it.
///
/// Nor does one sent while no turn is running and none is waiting before it:
/// it starts the next turn, so nothing can come between it and its reply, and
/// waiting for its receipt -- which comes only once Claude Code has taken it
/// in, seconds later if it is starting -- drew it under the turn's "Working"
/// line until then, and moved it above when it came.
export function build(entries: ChatEntry[]): Built {
  const items: Item[] = [];
  const calls = new Map<string, ToolCall>();
  // Claude Code's "[Request interrupted by user]", seen since the last turn
  // ended: not drawn, since it is Claude Code's bracketed plumbing, but the
  // turn's line then says it was stopped.
  let interrupted = false;
  const read = new Set<string>();
  let lastRead = 0;
  for (const e of entries) {
    if (e.ev.kind === "read") {
      read.add(e.ev.uuid);
      lastRead = e.seq;
    }
  }
  /// Waiting for their receipt, to be placed where it comes.
  const held = new Map<string, Extract<Item, { kind: "prompt" }>>();
  /// A turn is under way: from a message being placed until its result.
  let turning = false;
  const agents = new Map<string, Agent & { callId: string | null }>();
  // Claude Code's own account of the background commands, by task id: when
  // each started, and how it ended. It follows every Bash call as a task now,
  // the ones it waits on too; only those sent to the background count. An
  // older one, without `is_backgrounded`, followed only those.
  const shellTasks = new Map<
    string,
    {
      callId: string | null;
      description: string;
      started: number;
      status: Agent["status"];
      ended: number | null;
      output: string | null;
      summary: string | null;
      backgrounded: boolean;
    }
  >();

  /// Where a message's items go: inside the call that started its subagent,
  /// or the transcript itself.
  const into = (parent: string | null): Item[] =>
    (parent !== null && calls.get(parent)?.children) || items;
  /// Your messages, so their receipts can be filled in as they arrive.
  const prompts = new Map<string, Extract<Item, { kind: "prompt" }>>();
  /// Your `!` commands, so each one's end can be filled in when it comes.
  const shells = new Map<string, Extract<Item, { kind: "shell" }>>();
  /// The cards made for skills you typed, by the id their messages carry.
  const forks = new Set<string>();
  let day: number | null = null;

  for (const entry of entries) {
    const ev = entry.ev;
    const key = String(entry.seq);
    switch (ev.kind) {
      case "prompt": {
        const prompt = {
          kind: "prompt" as const,
          key,
          seq: entry.seq,
          text: ev.text,
          files: ev.files,
          at: entry.at,
          read: null,
        };
        prompts.set(ev.uuid, prompt);
        const waits = read.has(ev.uuid) || (ev.receipt && entry.seq > lastRead);
        if (waits && (turning || held.size > 0)) held.set(ev.uuid, prompt);
        else {
          place(prompt, entry.at);
          turning = true;
        }
        break;
      }
      case "read": {
        const prompt = prompts.get(ev.uuid);
        if (!prompt) break;
        prompt.read = entry.at;
        if (held.delete(ev.uuid)) {
          place(prompt, entry.at);
          turning = true;
        }
        break;
      }
      case "answer": {
        const call = calls.get(ev.id);
        const answer = { allow: ev.allow, always: ev.always, message: ev.message, answers: ev.answers };
        if (call) call.answer = answer;
        else if (!ev.allow) {
          items.push({ kind: "note", key, tone: "dim", text: `Declined ${ev.tool}${ev.message ? `: ${ev.message}` : ""}` });
        }
        break;
      }
      case "error":
        items.push({ kind: "note", key, tone: "bad", text: ev.message });
        break;
      case "shell": {
        const shell = {
          kind: "shell" as const,
          key,
          command: ev.command,
          at: entry.at,
          output: null,
          code: null,
          stopped: false,
          truncated: false,
        };
        shells.set(ev.uuid, shell);
        place(shell, entry.at);
        break;
      }
      case "exited": {
        const shell = shells.get(ev.uuid);
        if (!shell) break;
        shell.output = ev.output;
        shell.code = ev.code;
        shell.stopped = ev.stopped;
        shell.truncated = ev.truncated;
        break;
      }
      case "sdk":
        message(ev.msg as SdkMessage, key, entry.at, entry.seq);
        break;
    }
  }
  taskLists(calls.values());
  return {
    items,
    queued: [...held.values()],
    agents: [...agents.values()].map(({ callId, ...a }) => ({ ...a, call: (callId && calls.get(callId)) || null })),
    commands: backgroundCommands(),
  };

  /// The commands left running in the background: each Bash call that asked
  /// for it or was sent there while it ran, with what its result and the task
  /// events say about how it went, and any background `local_bash` task no
  /// call came through for.
  function backgroundCommands(): Command[] {
    const out: Command[] = [];
    const seen = new Set<string>();
    const all = [...calls.values()];
    const killed = new Set(
      all
        .filter((c) => (c.name === "KillShell" || c.name === "KillBash") && c.result && !c.result.isError)
        .map((c) => String(c.input.shell_id ?? c.input.bash_id ?? "")),
    );
    for (const call of all) {
      if (call.name !== "Bash") continue;
      const said = call.result?.text ?? "";
      const named = /\bID:\s*([\w-]+)/.exec(said)?.[1] ?? null;
      const task = [...shellTasks.entries()].find(([id, t]) => t.callId === call.id || id === named);
      // One it waited on until it was sent to the background later.
      if (call.input.run_in_background !== true && !task?.[1].backgrounded) continue;
      const taskId = task?.[0] ?? named;
      if (taskId) seen.add(taskId);
      const t = task?.[1];
      const failed = call.result?.isError && !named;
      out.push({
        id: call.id,
        taskId,
        command: typeof call.input.command === "string" ? call.input.command : "",
        description:
          (typeof call.input.description === "string" && call.input.description) || t?.description || "",
        status: failed ? "failed" : taskId && killed.has(taskId) ? "stopped" : (t?.status ?? "running"),
        started: call.at,
        ended: t?.ended ?? null,
        output: t?.output ?? /written to:?\s*(\S+)/i.exec(said)?.[1]?.replace(/[.,;]$/, "") ?? null,
        summary: t?.summary ?? null,
      });
    }
    for (const [id, t] of shellTasks) {
      if (seen.has(id) || !t.backgrounded) continue;
      out.push({
        id,
        taskId: id,
        command: "",
        description: t.description,
        status: killed.has(id) ? "stopped" : t.status,
        started: t.started,
        ended: t.ended,
        output: t.output,
        summary: t.summary,
      });
    }
    return out;
  }

  /// A message into the transcript at `at`, the first of its day under a line
  /// naming the day.
  function place(prompt: Item, at: number) {
    if (day === null || !sameDay(day, at)) items.push({ kind: "day", key: `${prompt.key}.day`, at });
    day = at;
    items.push(prompt);
  }

  function message(msg: SdkMessage, key: string, at: number, seq: number) {
    switch (msg.type) {
      case "assistant": {
        const m = msg as AssistantMessage;
        const list = into(m.parent_tool_use_id);
        // Claude Code reporting a failure in a message of its own, like "Not
        // logged in". Its words, in the colour of a failure, once.
        if (m.error) {
          const said = (m.message?.content ?? [])
            .map((b) => (b.type === "text" && "text" in b ? b.text : ""))
            .join("\n")
            .trim();
          list.push({ kind: "note", key, tone: "bad", text: ERRORS[m.error] ?? (said || m.error) });
          break;
        }
        (m.message?.content ?? []).forEach((block, i) => {
          const k = `${key}.${i}`;
          if (block.type === "text" && "text" in block && block.text.trim()) {
            list.push({ kind: "text", key: k, text: block.text });
          } else if (block.type === "thinking" && "thinking" in block && block.thinking.trim()) {
            list.push({ kind: "thinking", key: k, text: block.thinking });
          } else if (block.type === "tool_use" && "id" in block) {
            const call: ToolCall = {
              id: block.id,
              name: block.name,
              input: block.input ?? {},
              at,
              result: null,
              children: [],
              answer: null,
            };
            calls.set(block.id, call);
            list.push({ kind: "tool", key: k, call });
          }
        });
        break;
      }
      case "user": {
        const m = msg as UserMessage;
        const content = m.message?.content;
        if (typeof content === "string") {
          note(m, content, key);
          break;
        }
        (content ?? []).forEach((block, i) => {
          if (block.type === "tool_result" && "tool_use_id" in block) {
            const call = calls.get(block.tool_use_id);
            if (call) {
              const text = resultText(block.content);
              const isError = Boolean(block.is_error);
              call.result = {
                text,
                isError,
                stopped: isError && INTERRUPTED.test(text),
                // What `Read` answers with for a picture, and a screenshot
                // from a browser tool.
                images: resultPictures(block.content, seq),
              };
            }
          } else if (block.type === "text" && "text" in block) {
            note(m, block.text, `${key}.${i}`);
          }
        });
        break;
      }
      case "result": {
        turning = false;
        const r = msg as ResultMessage;
        const facts = seconds(r.duration_ms);
        const ms = typeof r.duration_ms === "number" ? r.duration_ms : null;
        const cut = interrupted;
        interrupted = false;
        if (r.subtype === "success" && !r.is_error && !cut) {
          items.push({ kind: "turn", key, ok: true, stopped: false, text: facts, at, ms });
        } else if (r.subtype === "error_during_execution" || cut) {
          // What an interrupt ends with. Stopping a turn is not a failure of it.
          items.push({ kind: "turn", key, ok: true, stopped: true, text: ["stopped", facts].filter(Boolean).join(" · "), at, ms });
        } else {
          const why = r.subtype.replace(/^error_/, "").replaceAll("_", " ");
          items.push({ kind: "turn", key, ok: false, stopped: false, text: [why, facts].filter(Boolean).join(" · "), at, ms });
        }
        break;
      }
      case "system":
        system(msg as SystemMessage, key, at);
        break;
      case "conversation_reset":
        items.push({ kind: "divider", key, text: "Conversation cleared" });
        break;
    }
  }

  /// A card for a skill you typed as a command, which runs with no tool call
  /// of its own. Its messages name `forked-command-<skill>` as their parent
  /// instead, so that is this card's id, and they fold into it as an agent's
  /// fold into its call. Claude Code holds them back until the skill is done;
  /// until then the card, and the agent's chip, say it is running.
  function typed(skill: string, key: string, at: number): string {
    const id = `${TYPED_SKILL}${skill}`;
    const call: ToolCall = { id, name: "Skill", input: { skill }, at, result: null, children: [], answer: null };
    calls.set(id, call);
    forks.add(id);
    items.push({ kind: "tool", key, call });
    return id;
  }

  /// Text in a user message that is not yours: a synthetic note from Claude
  /// Code, like an interrupt, or a skill's content. Yours is a prompt entry.
  function note(m: UserMessage, text: string, key: string) {
    const t = text.trim();
    if (!t) return;
    if (m.parent_tool_use_id !== null) return;
    if (INTERRUPTED.test(t)) {
      interrupted = true;
      return;
    }
    items.push({ kind: "note", key, tone: "dim", text: t.length > 400 ? `${t.slice(0, 400)}…` : t });
  }

  function system(m: SystemMessage, key: string, at: number) {
    const text = (field: string) => (typeof m[field] === "string" ? (m[field] as string) : "");
    switch (m.subtype) {
      // Subagents only: a background shell's output is a file in the sandbox,
      // not a conversation, and an ambient task is housekeeping. Except a
      // forked skill, which is the whole of the work while it runs.
      case "task_started": {
        if (m.task_type === "local_bash") {
          shellTasks.set(text("task_id"), {
            callId: text("tool_use_id") || null,
            description: text("description"),
            started: at,
            status: "running",
            ended: null,
            output: text("output_file") || null,
            summary: null,
            backgrounded: m.is_backgrounded !== false,
          });
          break;
        }
        if (m.task_type !== "local_agent") break;
        const fork = forkedSkill(m);
        if ((m.skip_transcript || m.ambient) && !fork) break;
        const id = text("task_id");
        const had = agents.get(id);
        const callId = had?.callId ?? (text("tool_use_id") || (fork && typed(fork, key, at)) || null);
        agents.set(id, {
          id,
          // A resumed agent's messages stay under the call that first started it.
          callId,
          call: null,
          description: text("description") || had?.description || "Agent",
          type: text("subagent_type") || null,
          background: Boolean(m.is_backgrounded),
          status: "running",
          started: had?.started ?? at,
          ended: null,
          prompt: had?.prompt || text("prompt"),
          usage: had?.usage ?? null,
        });
        break;
      }
      case "task_updated": {
        const agent = agents.get(text("task_id"));
        const patch = (m.patch ?? {}) as {
          status?: string;
          end_time?: number;
          description?: string;
          is_backgrounded?: boolean;
        };
        const shell = shellTasks.get(text("task_id"));
        if (shell) {
          if (patch.status) shell.status = status(patch.status);
          if (patch.end_time) shell.ended = patch.end_time;
          if (patch.description) shell.description = patch.description;
          if (patch.is_backgrounded) shell.backgrounded = true;
        }
        if (!agent) break;
        if (patch.status) agent.status = status(patch.status);
        if (patch.end_time) agent.ended = patch.end_time;
        if (patch.description) agent.description = patch.description;
        break;
      }
      case "task_notification": {
        const shell = shellTasks.get(text("task_id"));
        if (shell) {
          shell.status = status(m.status);
          shell.ended ??= at;
          shell.summary = text("summary") || shell.summary;
          shell.output = text("output_file") || shell.output;
        }
        const agent = agents.get(text("task_id"));
        if (!agent) break;
        agent.status = status(m.status);
        agent.ended ??= at;
        if (m.usage) agent.usage = m.usage as Agent["usage"];
        // The card of a skill you typed has no tool result to end it: this
        // is the end of it.
        const call = agent.callId && forks.has(agent.callId) ? calls.get(agent.callId) : undefined;
        if (call && !call.result) {
          call.result = {
            text: "",
            isError: agent.status !== "completed",
            stopped: agent.status === "stopped",
            images: [],
          };
        }
        break;
      }
      case "compact_boundary":
        items.push({ kind: "divider", key, text: "Context compacted" });
        break;
      case "api_retry":
        items.push({
          kind: "note",
          key,
          tone: "dim",
          text: `Retrying${m.error_status ? ` after ${m.error_status}` : ""} (attempt ${m.attempt} of ${m.max_retries})`,
        });
        break;
      case "informational":
      case "local_command_output":
        if (text("content")) items.push({ kind: "note", key, tone: "dim", text: text("content") });
        break;
      case "notification":
        if (text("text")) items.push({ kind: "note", key, tone: "dim", text: text("text") });
        break;
      case "permission_denied":
        items.push({
          kind: "note",
          key,
          tone: "dim",
          text: `${text("tool_name")} was not allowed${text("message") ? `: ${text("message")}` : ""}`,
        });
        break;
    }
  }
}

/// When the turn in progress started: the first thing after the last turn
/// ended that is part of a turn, which is your message going in, or the main
/// thread's first message when nothing of yours started it. Not a `!` command
/// run between turns, and not a background agent's work, which goes on after
/// the turn that started it has ended. `null` when nothing has: a turn whose
/// entries have not arrived yet.
///
/// Only the conversation's state says whether a turn is in progress; this
/// says since when, should it be.
export function turnStart(entries: ChatEntry[]): number | null {
  let start: number | null = null;
  for (let i = entries.length - 1; i >= 0; i--) {
    const ev = entries[i].ev;
    if (ev.kind === "sdk" && (ev.msg as SdkMessage).type === "result") break;
    // The host's own failure ends the conversation, and the turn with it.
    if (ev.kind === "error") break;
    if (ev.kind === "prompt" || ev.kind === "read" || (ev.kind === "sdk" && mainThread(ev.msg as SdkMessage))) {
      start = entries[i].at;
    }
  }
  return start;
}

function mainThread(m: SdkMessage): boolean {
  return (m.type === "assistant" || m.type === "user") && (m as AssistantMessage | UserMessage).parent_tool_use_id === null;
}

/// How many content blocks of one assistant message have arrived whole, so the
/// live copy of that message can stop drawing them.
export function arrived(entries: ChatEntry[], messageId: string): number {
  let n = 0;
  for (let i = entries.length - 1; i >= 0 && i >= entries.length - 50; i--) {
    const ev = entries[i].ev;
    if (ev.kind !== "sdk") continue;
    const m = ev.msg as AssistantMessage;
    if (m.type === "assistant" && m.parent_tool_use_id === null && m.message?.id === messageId) {
      n += m.message.content?.length ?? 0;
    }
  }
  return n;
}

/// Calls that are said to you rather than done on the way: a plan, a question,
/// and a review's findings, which the agent goes on to talk about by number.
const ADDRESSED = new Set(["ExitPlanMode", "AskUserQuestion", "ReportFindings"]);

/// Whether an item is one of a turn's steps, to be folded with the others:
/// what the agent did and thought on the way. Not what it said, which is read
/// rather than opened; not what you said or ran, not a failure, and not a plan,
/// a question or findings, which are waiting on you or are said to you.
function isStep(item: Item): boolean {
  switch (item.kind) {
    case "thinking":
      return true;
    case "tool":
      return !ADDRESSED.has(item.call.name);
    case "note":
      return item.tone === "dim";
  }
  return false;
}

/// The transcript with each run of steps between two things Claude said
/// folded into one `steps` item, so a turn reads as its messages, each with
/// a row for the work that led to it -- rather than one row for the whole
/// turn that keeps everything said on the way out of sight.
///
/// A run of one is left as it is, since a row to open a single card is a
/// click for nothing. `working` is whether the conversation is mid-turn,
/// which makes a run live while nothing has come after it.
export function group(items: Item[], working: boolean): Item[] {
  const out: Item[] = [];
  let run: Item[] = [];
  // When the turn the run belongs to began: the last prompt's.
  let from: number | null = null;
  const flush = () => {
    if (run.length > 1) out.push({ kind: "steps", key: `${run[0].key}.steps`, items: run, live: false, from });
    else out.push(...run);
    run = [];
  };
  for (const item of items) {
    if (isStep(item)) run.push(item);
    else {
      flush();
      if (item.kind === "prompt") from = item.read ?? item.at;
      out.push(item);
    }
  }
  flush();
  // Live only if it is the last thing there is: once Claude has said
  // something after it, or the turn has ended, it is done.
  const last = out.at(-1);
  if (working && last?.kind === "steps") out[out.length - 1] = { ...last, live: true };
  return out;
}

/// Where an entry is drawn: the row to mark, and the folded turn it is in,
/// which has to be opened for the row to be seen. `null` before anything is.
///
/// An item's key starts with its entry's seq, so the entry a search found is
/// the first row whose key does. One a subagent made is inside the call that
/// started it, which is the row marked; and an entry that draws nothing -- an
/// answer folded into its call -- falls back to the last row before it.
export type Located = { key: string; steps: string | null };

export function locate(items: Item[], seq: number): Located | null {
  const of = (item: Item) => Number(item.key.split(".")[0]);
  const holds = (list: Item[]): boolean =>
    list.some(
      (i) =>
        of(i) === seq ||
        (i.kind === "tool" && holds(i.call.children)) ||
        (i.kind === "steps" && holds(i.items)),
    );
  const found: { exact: Located | null; near: Located | null; at: number } = { exact: null, near: null, at: -1 };
  const walk = (list: Item[], steps: string | null) => {
    for (const item of list) {
      if (found.exact) return;
      if (item.kind === "steps") {
        walk(item.items, item.key);
        continue;
      }
      if (item.kind === "day") continue;
      const at = of(item);
      if (at === seq || (item.kind === "tool" && holds(item.call.children))) {
        found.exact = { key: item.key, steps };
        return;
      }
      if (at < seq && at > found.at) {
        found.near = { key: item.key, steps };
        found.at = at;
      }
    }
  };
  walk(items, null);
  return found.exact ?? found.near;
}

/// `next`, with every part of it that equals the same part of `prev` swapped
/// for `prev`'s: the transcript is built again from the start at every entry,
/// so without this nothing in it is ever the same object twice, and every row
/// of a long conversation drew itself again for each step -- enough work, while
/// a turn ran, to leave the log blank under a scroll until it caught up.
/// Lists of items are matched by key, since grouping shifts what is where.
export function settle<T>(prev: T, next: T): T {
  if (Object.is(prev, next)) return prev;
  if (typeof prev !== "object" || typeof next !== "object" || prev === null || next === null) return next;
  if (Array.isArray(prev) !== Array.isArray(next)) return next;
  let same = true;
  if (Array.isArray(next)) {
    const was = prev as unknown[];
    const byKey = new Map<string, unknown>();
    for (const v of was) if (keyOf(v) !== undefined) byKey.set(keyOf(v)!, v);
    const out = next.map((v, i) => {
      const k = keyOf(v);
      const s = settle(k !== undefined ? byKey.get(k) : was[i], v);
      if (s !== was[i]) same = false;
      return s;
    });
    return (same && out.length === was.length ? prev : out) as T;
  }
  const was = prev as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(next)) {
    out[k] = settle(was[k], v);
    if (out[k] !== was[k]) same = false;
  }
  return (same && Object.keys(was).length === Object.keys(out).length ? prev : out) as T;
}

function keyOf(v: unknown): string | undefined {
  const k = typeof v === "object" && v !== null ? (v as { key?: unknown }).key : undefined;
  return typeof k === "string" ? k : undefined;
}
