#!/usr/bin/env -S node --disable-warning=UNDICI-EHPA
// hura-agent: Claude Code driven through the Agent SDK, from inside the sandbox.
//
// A chat session's agent is not a terminal. This process owns it instead: one
// or more conversations, each a `query()` from @anthropic-ai/claude-agent-sdk
// in streaming input mode, each running the image's own /usr/local/bin/claude.
// So the process that reaches api.anthropic.com is still inside the sandbox's
// policy, the version is still the image's, and the credential is still the
// one the runtime's proxy swaps in. Running the SDK on the host would have put the
// agent outside the sandbox, which is the one thing hura exists to prevent.
//
// It lives under tmux for the reason the terminal agent does: it survives the
// connection that started it, and `hurad attach` can still look at what it
// printed. Clients reach it on a loopback port, through the same
// `hurad relay` a preview travels over.
//
// What it keeps, it keeps on disk under /sandbox/.hura/chat: which
// conversations exist, the Claude session id behind each, and every message
// each one produced. A window that opens later replays the transcript, and a
// restarted host resumes each conversation by its id.
//
// It also writes the two files the status poll reads, status.json and
// usage.json, in the shapes `hura-status` and the status line write for a
// terminal agent. So the list, the notification and the spend strip work the
// same for both kinds of session, and this side knows exactly when it is
// waiting, where a terminal has to be read off the screen.
//
//   hura-agent serve [--port N] [--cwd DIR] [--task-file FILE] [--task-files FILE] [--model M]
//   hura-agent list               names, one JSON array
//   hura-agent new                opens a conversation, prints its name
//   hura-agent close NAME         ends one; `agent` cannot be closed
//   hura-agent send NAME          stdin, as one message from you
//
// A message can carry files: a screenshot dropped on the window's composer, a
// photo from the phone. Each is written under /sandbox/.hura/uploads, outside
// the working copy so nothing sent is committed by accident, and the message
// tells the agent where. A picture the API takes goes to the model as well, as
// an image block, which is what Claude Code does with one pasted into its
// terminal; the agent sees it without spending a tool call on reading it.
//
// A message that starts with `!` is a command for the sandbox's shell, as in
// Claude Code's terminal: run here in the working copy, kept in the transcript
// with what it printed, and handed to Claude with the next message without a
// turn of its own. The window could run it in a shell tab instead; doing it
// here is what puts the output in front of the model.
//
// Each message you send is kept as you wrote it, and once Claude Code takes it
// into a turn a `read` entry says so. Claude Code acknowledges a message on
// stdout when it starts the turn that carries it, not when it reads it from
// stdin (asked for with --replay-user-messages), so a message queued behind a
// running turn stays unread until that turn is over: which is what a receipt
// is for. A skill typed as a command that runs as a subagent is echoed only
// when it is done, so its receipt is the subagent starting: `forkReceipt`.
//
// Nothing here is a security boundary, and nothing could be: the agent runs as
// the same user and can reach this port, just as a terminal agent can type into
// its own tmux pane. The sandbox policy is the boundary.

import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";

/// Where clients find this process. Fixed rather than chosen, because the
/// server dials it without asking, and kept in step with `chat::PORT`.
export const PORT = 47681;
/// The port this host is reached on: [`PORT`] in a sandbox, and its own on a
/// server where several worktree sessions' hosts share one loopback.
const LISTEN = Number(process.env.HURA_AGENT_PORT || PORT);
/// The conversation the seeder starts with the task. The one tab a chat
/// session always has, which is why it cannot be closed.
export const AGENT = "agent";
/// The conversation that reviews the session's own work, when it is asked to.
export const REVIEWER = "review";

const HURA = process.env.HURA_DIR ?? "/sandbox/.hura";
const CLAUDE = process.env.HURA_CLAUDE ?? "/usr/local/bin/claude";
const STATUS_HEARTBEAT_MS = 30_000;

/// SDK messages that describe a moment rather than the conversation: kept out
/// of the transcript and sent to whoever is watching. A replay of a long
/// session would otherwise be mostly token deltas and timers.
const LIVE = new Set(["stream_event", "tool_progress", "rate_limit_event", "prompt_suggestion", "command_lifecycle"]);
const LIVE_SYSTEM = new Set([
  "session_state_changed",
  "status",
  "hook_started",
  "hook_progress",
  "hook_response",
  "task_progress",
  "thinking_tokens",
  "background_tasks_changed",
  "commands_changed",
]);

/// The most a replay frame carries, about. A client takes a frame as one
/// WebSocket message and caps those (the phone at 64 MiB), and a session that
/// screenshots a lot outgrows that: the transcript is mostly images.
const REPLAY_BYTES = 4 << 20;

/// The transcript after `since`, as replay frames of about `limit` bytes each.
/// Each says the seq of its own last entry rather than the transcript's, so a
/// connection that drops between them asks again from there. The last carries
/// `seq`, and there is always one, even with nothing to replay.
export function replayFrames(entries, since, seq, limit = REPLAY_BYTES) {
  const frames = [];
  let chunk = [];
  let size = 0;
  for (const e of entries) {
    if (e.seq <= since) continue;
    const n = JSON.stringify(e).length;
    if (chunk.length && size + n > limit) {
      frames.push({ t: "replay", seq: chunk.at(-1).seq, entries: chunk });
      chunk = [];
      size = 0;
    }
    chunk.push(e);
    size += n;
  }
  frames.push({ t: "replay", seq, entries: chunk });
  return frames;
}

/// The most a message's files may come to, decoded. A client sends them inline
/// in one WebSocket message, and hurad takes frames of up to 16 MiB; base64 is
/// four thirds of this.
export const UPLOAD_BYTES = 10 << 20;
/// Pictures the API takes as an image block, and the most it takes of one,
/// measured as base64. A larger one is still saved, for the agent to `Read`:
/// Claude Code scales a picture down when it reads one.
const PICTURE_TYPES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);
const PICTURE_BASE64 = 5 << 20;

/// A file's name, reduced to something that can only name a file in the
/// directory it is written to: the last component, with nothing that walks out
/// of it or hides it.
export function uploadName(name) {
  const base = String(name ?? "")
    .split(/[\\/]/)
    .pop()
    .replace(/[\u0000-\u001f]/g, "")
    .replace(/^\.+/, "")
    .trim();
  return base.slice(0, 200) || "file";
}

/// What a message with files is: where each was saved, which of them go to the
/// model as pictures, and the SDK content that says both. `files` is what a
/// client sent, `{name, mime, data}` with the data in base64; `dir` is where
/// this message's files go. Writes nothing: the caller does, with `bytes`.
export function attach(text, files, dir) {
  const taken = new Set();
  let total = 0;
  const saved = files.map((f) => {
    const bytes = Buffer.from(String(f.data ?? ""), "base64");
    total += bytes.length;
    let name = uploadName(f.name);
    // Two files dropped with one name are two files.
    for (let n = 2; taken.has(name); n++) {
      const ext = path.extname(uploadName(f.name));
      name = `${path.basename(uploadName(f.name), ext)}-${n}${ext}`;
    }
    taken.add(name);
    const mime = String(f.mime || "application/octet-stream");
    const data = bytes.toString("base64");
    const picture = PICTURE_TYPES.has(mime) && data.length <= PICTURE_BASE64;
    return { name, path: path.join(dir, name), mime, size: bytes.length, bytes, data: picture ? data : null };
  });
  if (total > UPLOAD_BYTES) {
    throw new Error(`the files come to ${Math.ceil(total / (1 << 20))} MiB; a message takes ${UPLOAD_BYTES >> 20} MiB`);
  }
  const listed = saved.map((f) => `- ${f.path} (${f.mime}, ${size(f.size)})`).join("\n");
  const said = [text, `Files sent with this message, saved at:\n${listed}`].filter(Boolean).join("\n\n");
  const content = [
    ...saved
      .filter((f) => f.data)
      .map((f) => ({ type: "image", source: { type: "base64", media_type: f.mime, data: f.data } })),
    { type: "text", text: said },
  ];
  return { saved, content };
}

function size(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1 << 20) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1 << 20)).toFixed(1)} MB`;
}

/// Claude Code's slash commands in the protocol's shape (`SlashCommand` in
/// hura-core): from `supportedCommands()` or `commands_changed`, which
/// describe each, or the bare names an `init` message has. Rows can share a
/// name, and then the one Claude Code marks as its own is the one `/name`
/// runs, so that is the one kept. A name starting `__` is Claude Code's own
/// plumbing (`__remote-workflow`), not something to type.
/// Which Claude session a conversation's `query()` runs: its own, resumed once
/// it has one on disk; a new one under its own id the first time; or, for a
/// fork, the parent's (up to `at`) carried on under its own id.
export function sessionOptions(record) {
  if (record.resumable) return { resume: record.session };
  if (record.fork) {
    return {
      resume: record.fork.session,
      forkSession: true,
      sessionId: record.session,
      ...(record.fork.at && { resumeSessionAt: record.fork.at }),
    };
  }
  return { sessionId: record.session };
}

export function slashCommands(list) {
  if (!Array.isArray(list)) return [];
  const byName = new Map();
  for (const c of list) {
    const name = typeof c === "string" ? c : c?.name;
    if (typeof name !== "string" || !name.trim() || name.startsWith("__")) continue;
    const had = byName.get(name);
    if (had && !(c?.builtin && !had.builtin)) continue;
    byName.set(name, {
      name,
      description: typeof c?.description === "string" ? c.description : "",
      argument_hint: typeof c?.argumentHint === "string" ? c.argumentHint : "",
      aliases: Array.isArray(c?.aliases) ? c.aliases.filter((a) => typeof a === "string" && a) : [],
      builtin: Boolean(c?.builtin),
    });
  }
  return [...byName.values()].map(({ builtin: _, ...c }) => c);
}

/// The names an `init` message lists, each with what is already known about
/// it: `init` names the commands and says nothing else, and arrives after
/// `supportedCommands()` has described them.
export function namedCommands(names, known) {
  const described = new Map(known.map((c) => [c.name, c]));
  return slashCommands(names).map((c) => described.get(c.name) ?? c);
}

/// The end of a "turn" that was only a `!` command's output going in: Claude
/// Code reports one for a message that asked for no reply, with nothing in
/// it. Kept, it would draw as a turn that never happened.
export function silent(msg, quiet) {
  if (msg.type !== "result" || msg.num_turns) return false;
  const uuids = msg.user_message_uuids ?? (msg.user_message_uuid ? [msg.user_message_uuid] : []);
  return uuids.length > 0 && uuids.every((u) => quiet.has(u));
}

/// The most of a `!` command's output that is kept: about what Claude Code
/// keeps of a Bash call's, and as much as is worth putting before the model.
export const SHELL_OUTPUT = 30_000;
/// How long a `!` command may run, which is Claude Code's longest for a Bash
/// call. Something meant to run for good belongs in a shell tab.
const SHELL_TIME_MS = 10 * 60_000;

/// Output as text rather than as a terminal draws it: colour and cursor codes
/// taken out, and a line rewritten in place (a progress bar) as it ended.
export function plain(text) {
  return text
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/\x1b[@-Z\\-_]/g, "")
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => line.split("\r").findLast((part) => part !== "") ?? "")
    .join("\n");
}

/// A command's output as it arrives, keeping its start and its end once it
/// is longer than both: the end is where a command says how it went, and the
/// middle of a long build log is what nobody reads.
export class Output {
  #head = "";
  #tail = "";
  #left = 0;

  constructor(limit = SHELL_OUTPUT) {
    this.headRoom = Math.floor(limit / 3);
    this.tailRoom = limit - this.headRoom;
  }

  add(chunk) {
    let text = String(chunk);
    if (this.#head.length < this.headRoom) {
      const room = this.headRoom - this.#head.length;
      this.#head += text.slice(0, room);
      text = text.slice(room);
    }
    if (!text) return;
    this.#tail += text;
    if (this.#tail.length > this.tailRoom) {
      this.#left += this.#tail.length - this.tailRoom;
      this.#tail = this.#tail.slice(-this.tailRoom);
    }
  }

  get truncated() {
    return this.#left > 0;
  }

  text() {
    const gap = this.#left ? `\n[${this.#left} characters left out]\n` : "";
    return plain(this.#head + gap + this.#tail);
  }
}

/// What Claude is told about a `!` command, in the tags Claude Code's own
/// terminal uses for one, so it reads as the same thing. The output went to
/// one stream, as a terminal shows it; how it ended goes where errors do.
export function shellContext(command, output, code, stopped) {
  const ended = stopped ? "Stopped before it finished." : code === null ? "Did not finish." : code ? `Exit code ${code}` : "";
  return `<bash-input>${command}</bash-input>\n<bash-stdout>${output}</bash-stdout><bash-stderr>${ended}</bash-stderr>`;
}

/// The message of yours that a user message from Claude Code acknowledges, by
/// its uuid, or null for any other: a tool result, a note Claude Code adds, or
/// an acknowledgement already recorded.
export function receipt(msg, sent, read) {
  if (msg.type !== "user" || !msg.isReplay || !msg.uuid) return null;
  if (!sent.has(msg.uuid) || read.has(msg.uuid)) return null;
  return msg.uuid;
}

/// The message of yours that a forked skill's start acknowledges, by its
/// uuid, or null. `sent` maps each uuid to what you wrote.
///
/// A skill typed as a command (`/code-review`) that runs as a subagent
/// (`context: fork`) is not a turn: Claude Code echoes the message only once
/// the skill is done, minutes later, and until then a window shows it waiting
/// as if nothing had taken it. Its task starts at once, though, with no tool
/// call behind it and named after the command. The oldest unread message
/// that starts with that command is the one it took.
export function forkReceipt(msg, sent, read) {
  if (msg.type !== "system" || msg.subtype !== "task_started" || msg.task_type !== "local_agent") return null;
  if (msg.tool_use_id || !(msg.skip_transcript || msg.ambient)) return null;
  const command = typeof msg.description === "string" ? msg.description.split(/\s/)[0] : "";
  if (command.length < 2 || !command.startsWith("/")) return null;
  for (const [uuid, text] of sent) {
    if (!read.has(uuid) && text.trimStart().split(/\s/)[0] === command) return uuid;
  }
  return null;
}

/// Whether a message belongs in the transcript.
export function kept(msg) {
  if (LIVE.has(msg.type)) return false;
  if (msg.type === "system" && LIVE_SYSTEM.has(msg.subtype)) return false;
  return true;
}

/// A message as the transcript keeps it: without `tool_use_result`, which is a
/// tool's result again, as Claude Code structured it for itself. Nothing draws
/// it, and both clients' history files already drop it. A screenshot is in it
/// a second time, as `file.base64`, so in a session that takes a lot of them
/// it was over 40% of the transcript, sent again every time a phone opened it
/// over a relayed link.
export function lean(msg) {
  if (!msg || typeof msg !== "object" || !("tool_use_result" in msg)) return msg;
  const { tool_use_result: _, ...rest } = msg;
  return rest;
}

/// An entry read back from the transcript file, kept the way `lean` keeps one
/// now: a transcript written before it still has the copy in it.
export function leanEntry(entry) {
  if (entry?.ev?.kind !== "sdk") return entry;
  const msg = lean(entry.ev.msg);
  return msg === entry.ev.msg ? entry : { ...entry, ev: { ...entry.ev, msg } };
}

/// An entry with each of its pictures put through `f(picture, index)`, which
/// answers with what goes in the picture's place. The pictures are a file sent
/// with your message that went to the model as one, and an image block
/// anywhere in an SDK message: a screenshot a tool answered with, most often.
/// `index` counts them in the order this finds them, which is the same every
/// time for the same entry, so it is what a client asks for one by.
///
/// The entry itself is not changed. What has no picture in it comes back as
/// the same object, so a replay copies only the entries that have one.
function mapPictures(entry, f) {
  let index = 0;
  const walk = (v) => {
    if (Array.isArray(v)) {
      let out = null;
      v.forEach((x, i) => {
        const y = walk(x);
        if (y !== x) (out ??= v.slice())[i] = y;
      });
      return out ?? v;
    }
    if (!v || typeof v !== "object") return v;
    const source = v.source;
    if (v.type === "image" && source?.type === "base64" && typeof source.data === "string") {
      return { ...v, source: f({ mime: source.media_type, data: source.data }, index++, source) };
    }
    let out = null;
    for (const [k, x] of Object.entries(v)) {
      const y = walk(x);
      if (y !== x) (out ??= { ...v })[k] = y;
    }
    return out ?? v;
  };
  const ev = entry?.ev;
  if (ev?.kind === "sdk") {
    const msg = walk(ev.msg);
    return msg === ev.msg ? entry : { ...entry, ev: { ...ev, msg } };
  }
  if (ev?.kind === "prompt" && Array.isArray(ev.files) && ev.files.some((file) => typeof file.data === "string")) {
    const files = ev.files.map((file) => {
      if (typeof file.data !== "string") return file;
      const { data, ...rest } = file;
      return { ...rest, ...f({ mime: file.mime, data }, index++, null) };
    });
    return { ...entry, ev: { ...ev, files } };
  }
  return entry;
}

/// An entry as a client that fetches pictures is sent it: each picture's bytes
/// left out, and in their place the number to ask for them by. An image
/// block's source becomes `{type: "held", media_type, index}`, and a sent
/// file's `data` becomes `held: index`.
///
/// A session that screenshots a lot is mostly pictures, and a conversation
/// opens with its earlier turns folded shut, their pictures unseen. Sending
/// them anyway was most of what a phone waited for before it drew anything.
export function withoutPictures(entry) {
  return mapPictures(entry, (picture, index, source) =>
    source ? { type: "held", media_type: source.media_type, index } : { held: index },
  );
}

/// The `index`th picture in an entry, as `{mime, data}`, or null.
export function pictureIn(entry, index) {
  let found = null;
  mapPictures(entry, (picture, i, source) => {
    if (i === index) found = picture;
    return source ?? {};
  });
  return found;
}

/// The input side of a streaming `query()`: a queue the SDK reads from for as
/// long as the conversation lasts.
export class Inbox {
  #items = [];
  #waiting = null;
  #closed = false;

  push(item) {
    if (this.#closed) return;
    if (this.#waiting) {
      const wake = this.#waiting;
      this.#waiting = null;
      wake({ value: item, done: false });
    } else {
      this.#items.push(item);
    }
  }

  close() {
    this.#closed = true;
    if (this.#waiting) {
      this.#waiting({ value: undefined, done: true });
      this.#waiting = null;
    }
  }

  [Symbol.asyncIterator]() {
    return {
      next: () => {
        if (this.#items.length) return Promise.resolve({ value: this.#items.shift(), done: false });
        if (this.#closed) return Promise.resolve({ value: undefined, done: true });
        return new Promise((wake) => (this.#waiting = wake));
      },
      return: () => {
        this.close();
        return Promise.resolve({ value: undefined, done: true });
      },
    };
  }
}

/// One line saying what a request asks, for a notification that can answer
/// it: Allow on a lock screen is only an answer if the screen says what is
/// being allowed. Claude Code's own sentence when it has one, otherwise the
/// tool and the thing it would act on. The two tools that ask rather than act
/// are said as what they ask: a question in its own words, a plan as one.
export function describeAsk(request) {
  const input = request.input ?? {};
  const target = [input.command, input.file_path, input.url, input.path, input.pattern].find(
    (v) => typeof v === "string" && v.trim(),
  );
  const line = askLine(request.tool, input) ?? (request.title?.trim() || (target ? `${request.tool}: ${target.trim()}` : request.tool));
  // Short enough for a notification body, and one line of it.
  const flat = line.replace(/\s+/g, " ");
  return flat.length > 300 ? flat.slice(0, 299) + "…" : flat;
}

/// What a question or a plan asks, or null for a tool that acts.
function askLine(tool, input) {
  if (tool === "ExitPlanMode") return "Claude has a plan for you to review";
  if (tool !== "AskUserQuestion") return null;
  const questions = Array.isArray(input.questions) ? input.questions : [];
  const first = questions[0]?.question;
  if (typeof first !== "string" || !first.trim()) return "Claude has a question for you";
  const more = questions.length - 1;
  return more > 0 ? `${first.trim()} (+${more} more)` : first.trim();
}

/// The conversation holding the request `id`, among them all.
///
/// A request id is the tool call's own, so it names one request in one
/// conversation; an answer from outside the window -- a notification on a
/// phone -- knows the id and not which conversation it came from.
export function holding(conversations, id) {
  for (const c of conversations) if (c.pending.has(id)) return c;
  return null;
}

/// What the answer to a permission request becomes, for the SDK.
///
/// Two tools are questions rather than permissions, and answering them is
/// allowing them with something added: AskUserQuestion carries the choices
/// back in its input, and approving a plan may switch the mode it leaves for.
export function permissionResult(tool, input, suggestions, decision) {
  if (!decision.allow) {
    return {
      behavior: "deny",
      message: decision.message?.trim() || "The user declined this.",
    };
  }
  if (tool === "AskUserQuestion") {
    return { behavior: "allow", updatedInput: { ...input, answers: decision.answers ?? {} } };
  }
  const result = { behavior: "allow", updatedInput: input };
  if (tool === "ExitPlanMode" && decision.mode) {
    result.updatedPermissions = [{ type: "setMode", mode: decision.mode, destination: "session" }];
  } else if (decision.always && suggestions?.length) {
    result.updatedPermissions = suggestions;
  }
  return result;
}

/// The session's state across every conversation, as `hura-status` writes it.
///
/// Waiting wins, because a conversation waiting on you is the thing the list
/// exists to say; then working; then idle. A wait also names the request it
/// is waiting on, which is what lets a notification on a phone answer that
/// request and no other: see `hura-agent answer`.
export function sessionStatus(conversations, now = Date.now()) {
  let running = null;
  for (const c of conversations) {
    const ask = c.pending.values().next().value;
    if (ask) {
      return {
        state: "waiting",
        at: Math.floor(now / 1000),
        detail: ask.request.tool,
        ask: ask.request.id,
        prompt: describeAsk(ask.request),
      };
    }
    if (c.activity === "running" && !running) running = c;
  }
  if (running) {
    return { state: "running", at: Math.floor(now / 1000), detail: running.tool ?? "" };
  }
  return { state: "idle", at: Math.floor(now / 1000), detail: "" };
}

/// What has been spent, in the shape the status line hands `hura-usage`, so
/// `usage::parse` reads a chat session without knowing it is one.
///
/// Cost and lines add up across conversations. The model and the context are
/// the most recently active one's, since a strip can only show one of each.
/// The rate-limit windows are the account's, so whichever reported last.
export function usagePayload(conversations, limits) {
  const recent = [...conversations].sort((a, b) => b.activeAt - a.activeAt)[0];
  const sum = (key) => conversations.reduce((n, c) => n + (c.spend[key] ?? 0), 0);
  const payload = {
    cost: {
      total_cost_usd: sum("cost"),
      total_duration_ms: sum("duration"),
      total_lines_added: sum("added"),
      total_lines_removed: sum("removed"),
    },
  };
  if (recent?.model) payload.model = { id: recent.model, display_name: recent.modelName ?? recent.model };
  if (recent?.version) payload.version = recent.version;
  if (recent?.context) {
    payload.context_window = {
      used_percentage: recent.context.percentage,
      context_window_size: recent.context.max,
    };
  }
  const windows = {};
  for (const [key, w] of Object.entries(limits)) {
    windows[key] = { used_percentage: w.used, ...(w.resetsAt ? { resets_at: w.resetsAt } : {}) };
  }
  if (Object.keys(windows).length) payload.rate_limits = windows;
  return payload;
}

/// The windows `usage::parse` knows, by the status line's names for them.
const WINDOWS = new Set(["five_hour", "seven_day"]);

/// Rate-limit windows from one SDK message, keyed the way the status line
/// keys them. Two sources: the plan's own usage rows, which some assistant
/// messages carry, and the events the API's headers produce.
export function rateLimits(msg) {
  const found = {};
  const rows = msg.type === "assistant" ? msg.usage_report?.rate_limits?.limits : null;
  if (Array.isArray(rows)) {
    for (const row of rows) {
      const key = { session: "five_hour", weekly_all: "seven_day" }[row.kind];
      if (!key || typeof row.percent !== "number") continue;
      const at = row.resets_at ? Date.parse(row.resets_at) : NaN;
      found[key] = { used: row.percent, resetsAt: Number.isNaN(at) ? null : Math.floor(at / 1000) };
    }
  }
  if (msg.type === "rate_limit_event") {
    const info = msg.rate_limit_info ?? {};
    // Every window at once, which is what Claude Code 2.1.289 sends: the
    // event's own `utilization` is absent and the windows are under
    // `unifiedWindows`, which the SDK's types do not mention. Read first, so
    // the documented field below wins when a later version sends both.
    for (const [key, w] of Object.entries(info.unifiedWindows ?? {})) {
      if (WINDOWS.has(key) && typeof w?.utilization === "number") {
        found[key] = { used: w.utilization * 100, resetsAt: w.resetsAt ?? null };
      }
    }
    if (WINDOWS.has(info.rateLimitType) && typeof info.utilization === "number") {
      // A fraction on the wire; the status line speaks in percent.
      found[info.rateLimitType] = { used: info.utilization * 100, resetsAt: info.resetsAt ?? null };
    }
  }
  return found;
}

/// The next free name, numbered like a shell: `chat-1`, `chat-2`.
export function nextName(taken) {
  for (let n = 1; ; n++) {
    const name = `chat-${n}`;
    if (!taken.includes(name)) return name;
  }
}

function log(...parts) {
  const at = new Date().toISOString().slice(11, 19);
  console.log(at, ...parts);
}

/// Write and rename, so a reader polling the file never sees half of it.
///
/// On Windows a rename over a file another process has open, a poll reading
/// it, is refused for the moment that read takes, so it is tried again for
/// a little while. Unix never refuses one.
function writeAtomically(file, text) {
  const tmp = `${file}.${process.pid}`;
  fs.writeFileSync(tmp, text);
  for (let attempt = 0; ; attempt++) {
    try {
      fs.renameSync(tmp, file);
      return;
    } catch (e) {
      if (attempt >= 20 || !["EPERM", "EACCES", "EBUSY"].includes(e.code)) throw e;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
    }
  }
}

/// Exported for the tests, which run `!` commands through one without an SDK.
// ------------------------------------------------------------------ review
//
// A session started to review a pull request has a `review.json` beside its
// transcript, written when the session was made. Its agent is then given the
// review tools: an MCP server this same file runs (`hura-agent review-mcp`),
// over stdio, whose every call is a request to this host. What the agent
// calls them with is a draft: a comment on lines of the diff, or on the pull
// request as a whole, kept in `review/drafts.json` until somebody publishes
// it. A client reads them, changes them and asks about them through the
// host too, so the host is the one writer of that file.
//
// Not the SDK's in-process MCP server: that needs zod for its schemas, which
// the image leaves out with the rest of the SDK's peer dependencies.

/// How bad a finding is, worst first. What a draft says when nothing does is
/// the mildest that still asks something of the author.
export const SEVERITIES = ["blocking", "risk", "nit", "question"];
/// A draft's life: kept, thrown away (and restorable), or on the forge.
export const DRAFT_STATES = ["draft", "dismissed", "published"];
/// The verdict a summary suggests, in GitHub's words; Azure DevOps' vote is
/// chosen from it when the review is published.
export const VERDICTS = ["approve", "comment", "request-changes"];

/// How far a review's agent goes before it is stopped: turns, and dollars
/// spent. Counted from the start of a `query()`, so a review stopped by one
/// goes on, with as much again, when it is next sent a message. Its
/// `review.json` may say otherwise (`limits`).
export const REVIEW_LIMITS = { turns: 60, budget: 2 };

/// A loop of rounds unless it is told otherwise: how many rounds, how many
/// dollars for all of them, and the severity a draft has to have to keep it
/// going. A loop is never longer nor dearer than the caps, whatever it asks.
export const LOOP_DEFAULTS = { rounds: 3, budget: 5, severity: "risk" };
export const LOOP_CAPS = { rounds: 10, budget: 50 };

/// The result subtypes that are a limit reached, and what the review calls
/// each.
const LIMIT_STOPS = { error_max_turns: "turns", error_max_budget_usd: "budget" };

/// A review's limits: what its `review.json` says, where that is a number
/// above nothing, and the defaults for the rest.
export function reviewLimits(pull) {
  const out = { ...REVIEW_LIMITS };
  for (const key of Object.keys(out)) {
    const n = Number(pull?.limits?.[key]);
    if (Number.isFinite(n) && n > 0) out[key] = key === "turns" ? Math.ceil(n) : n;
  }
  return out;
}

/// What the agent is told, beside Claude Code's own prompt, when its session
/// is a review. Kept short: the task says what to review, this says how the
/// findings are handed over.
export const REVIEW_PROMPT = `You are reviewing a pull request in this working copy. Hand every finding over with the hura-review tools rather than only writing it in your reply: propose_comment for each one, on the lines it is about (the path relative to the repository's root, and the line numbers as they are in the pull request's version of the file; leave path out for a finding about the whole change), and summarize once at the end with the overall verdict. Give each the severity it deserves: blocking for what is wrong, risk for what may go wrong, nit for what is smaller, question for what you could not tell. Write each comment as it should read on the pull request, to its author. When you are asked about a draft, answer with reply_on_draft, and change it with update_draft when the answer changes it. Do not commit, push, or comment on the pull request yourself: the drafts are published by the person you are working with.`;

/// What the reviewer of a session's own work is told, beside Claude Code's own
/// prompt. Each round's message says what to review; this says how, and what
/// it may not do.
export const LOCAL_REVIEW_PROMPT = `You are reviewing work done in this working copy, by the person you are working with and their agent, before it goes anywhere: there is no pull request. Each round names two commits to compare. The later one is a snapshot of the working copy as it was when the round began, made for you: what is in it may be committed or not, and untracked files are in it too, so say a file is in the working copy rather than that it was committed. Read the change with git (\`git diff\`, \`git show <commit>:<path>\`, \`git log\`) at those commits rather than from the files, which may have moved on while you read. You cannot change anything: editing tools are not yours, and the only commands you can run are git commands that read, one to a call, without \`;\`, \`&&\` or redirection (a pipe into head, tail, grep or wc is fine). Hand every finding over with the hura-review tools rather than only writing it in your reply: propose_comment for each one, on the lines it is about (the path relative to the repository's root, and the line numbers as they are at the round's last commit; leave path out for a finding about the whole change), and summarize once at the end with the overall verdict. Give each the severity it deserves: blocking for what is wrong, risk for what may go wrong, nit for what is smaller, question for what you could not tell. Say what matters, not everything you noticed: each draft is read by a person and may be handed to an agent to fix. When you are asked about a draft, answer with reply_on_draft, and change it with update_draft when the answer changes it.`;

/// What a round asks of the reviewer: the change, and what is already known
/// about it.
export function roundMessage({ n, from, snap, first, open = [], dismissed = [] }) {
  const range = `\`git diff ${from}..${snap}\``;
  const what = first
    ? `Review this branch's work: everything from \`${from}\`, where it left its base, to \`${snap}\`, its working copy as it is now: ${range}.`
    : `This is round ${n}. Since your last round the work has moved on to \`${snap}\`: review what changed, ${range}, and nothing else. Your drafts still open are below; for each, with list_drafts and update_draft: if what changed fixed it, update_draft it with resolved true; if its lines moved, give it the lines they are on now; if it still holds where it is, update_draft it with the same line, so it is marked as read at \`${snap}\`.`;
  const said = (list) => list.map((d) => `- ${d.id} (${draftPlace(d)}, ${d.severity}): ${d.body.split("\n")[0]}`).join("\n");
  return [
    what,
    open.length ? `Open:\n${said(open)}` : "",
    dismissed.length
      ? `Thrown away by the person you are working with, so not to be raised again in any form:\n${said(dismissed)}`
      : "",
    "File what you find with propose_comment and end with summarize.",
  ]
    .filter(Boolean)
    .join("\n\n");
}

/// A model a reviewer is asked to run on: an alias or a model id, or `null`
/// for the session's own. Anything else is refused rather than handed to
/// Claude Code on its command line.
export function reviewModel(model) {
  if (model === undefined || model === null || model === "") return null;
  const m = String(model);
  if (!/^[A-Za-z0-9][A-Za-z0-9._\-\[\]]{0,63}$/.test(m)) throw new Error(`\`${m}\` is not a model`);
  return m;
}

/// The tools a reviewer of a session's own work is not given.
export const REVIEWER_DENIED = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// What a reviewer may run: git reading something, and the filters a reading
/// is piped through.
const READING_GIT = new Set(["diff", "show", "log", "blame", "grep", "ls-files", "ls-tree", "cat-file", "rev-parse", "merge-base", "status", "shortlog"]);
const FILTERS = new Set(["head", "tail", "wc", "sort", "uniq", "grep", "cut", "nl"]);

/// Why a reviewer may not run a command, or `null` when it may: a pipeline of
/// one git command that reads, then filters. No other commands, no
/// redirection, no substitution, and none of git's options that write a file
/// or start a program.
export function readOnlyCommand(command) {
  const text = String(command ?? "").trim();
  if (!text) return "nothing to run";
  if (/[;&<>`\n]|\$\(/.test(text)) return "only a git command that reads, without redirection or chaining";
  const stages = text.split("|").map((s) => s.trim().split(/\s+/));
  const [first, ...rest] = stages;
  if (first[0] !== "git" || !READING_GIT.has(first[1])) {
    return `\`${first.slice(0, 2).join(" ")}\` is not a git command that reads`;
  }
  if (first.some((a) => /^--(output|ext-diff|open-files-in-pager)\b|^-O/.test(a))) {
    return "that option writes a file or starts a program";
  }
  for (const stage of rest) {
    if (!FILTERS.has(stage[0])) return `\`${stage[0]}\` is not one of the filters a reading may go through`;
  }
  return null;
}

/// The hook that holds a reviewer to reading, whatever mode its conversation
/// is in: `canUseTool` is not asked about what a mode allows already.
export function reviewerGuard() {
  const deny = (reason) => ({
    hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: reason },
  });
  return async (input) => {
    if (REVIEWER_DENIED.includes(input.tool_name)) return deny("A reviewer reads; it does not change anything.");
    if (input.tool_name === "Bash") {
      const why = readOnlyCommand(input.tool_input?.command);
      if (why) return deny(`A reviewer runs git commands that read and nothing else: ${why}.`);
    }
    return {};
  };
}

/// What a reviewer of the session's own work is let do without asking: read
/// the working copy, and run the git commands its guard allows. Anything
/// else is asked about as it would be anywhere, or refused by the guard.
export function reviewerReads(tool, input, opts = {}) {
  if (["Read", "Grep", "Glob"].includes(tool)) return !opts.blockedPath;
  if (tool === "Bash") return readOnlyCommand(input?.command) === null;
  return false;
}

/// What a draft is about, for telling whether a new one says what a
/// dismissed one did: the lines it quotes, without their whitespace, or for
/// one on the whole change what it says. Not its severity, nor its words on
/// lines: the same objection to the same lines, put another way, is the
/// same objection.
export function fingerprint(d) {
  const squash = (t) => String(t ?? "").replace(/\s+/g, "").toLowerCase();
  if (d.path && d.excerpt) return `${d.path}\n${squash(d.excerpt)}`;
  if (d.path) return `${d.path}:${d.line}-${d.end_line ?? d.line}`;
  return `\n${squash(d.body)}`;
}

/// The message that hands kept drafts to the session's agent to fix: each
/// at its lines, with the lines as the reviewer read them, in the form your
/// own comments on the diff go in.
export function fixMessage(drafts) {
  const sorted = [...drafts].sort((a, b) => (a.path ?? "").localeCompare(b.path ?? "") || (a.line ?? 0) - (b.line ?? 0));
  const n = sorted.length;
  let out = `Here ${n === 1 ? "is" : "are"} ${n} review comment${n === 1 ? "" : "s"} on your work, from a reviewer and kept by me. Fix what they say, or tell me why one is wrong rather than working around it:\n`;
  let file;
  for (const d of sorted) {
    if (d.path !== file) {
      out += `\n${d.path ?? "On the whole change"}\n`;
      file = d.path;
    }
    if (d.path) {
      const lines = d.end_line ? `lines ${d.line}-${d.end_line}` : `line ${d.line}`;
      const first = (d.excerpt ?? "").split("\n")[0].trim();
      out += `  ${lines}${first ? `: ${first}` : ""} (${d.severity})\n`;
    } else {
      out += `  (${d.severity})\n`;
    }
    for (const line of d.body.trim().split("\n")) out += `    ${line}\n`;
  }
  return out;
}

/// Where a draft is, as the agent is told.
function draftPlace(d) {
  return d.path ? `${d.path}:${d.line}${d.end_line ? `-${d.end_line}` : ""}` : "the whole change";
}

/// The working copy as a commit, without touching it, its index or the
/// stash: `HEAD` when nothing has changed, otherwise a commit on it of
/// every file as it is now, untracked ones too (what `git stash create`
/// leaves out). Answers with the commit and its tree.
export function snapshot(cwd) {
  const git = (args, env) => execFileSync("git", args, { cwd, encoding: "utf8", env: { ...process.env, ...env } }).trim();
  const head = git(["rev-parse", "HEAD"]);
  const index = path.join(os.tmpdir(), `hura-review-index-${randomUUID()}`);
  try {
    const env = { GIT_INDEX_FILE: index };
    git(["read-tree", "HEAD"], env);
    git(["add", "-A"], env);
    const tree = git(["write-tree"], env);
    if (tree === git(["rev-parse", "HEAD^{tree}"])) return { snap: head, tree };
    const who = { GIT_AUTHOR_NAME: "hura", GIT_AUTHOR_EMAIL: "hura@localhost", GIT_COMMITTER_NAME: "hura", GIT_COMMITTER_EMAIL: "hura@localhost" };
    const snap = git(["commit-tree", tree, "-p", "HEAD", "-m", "hura: the working copy, for a review"], who);
    return { snap, tree };
  } finally {
    fs.rmSync(index, { force: true });
  }
}

/// Where a branch left its base: the merge base with the first of these that
/// exists. `base` is the session's base branch, when it has one.
export function forkPoint(cwd, snap, base) {
  const tries = [...(base ? [`origin/${base}`, base] : []), "origin/HEAD", "origin/main", "origin/master"];
  for (const ref of tries) {
    try {
      return execFileSync("git", ["merge-base", ref, snap], { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
    } catch {
      // Not there; the next.
    }
  }
  throw new Error("could not tell where this branch left its base");
}

/// The tools, as MCP lists them.
export const REVIEW_TOOLS = [
  {
    name: "propose_comment",
    description:
      "File one review finding as a draft comment. With path and line it is on those lines of the diff; without, it is about the whole pull request. Answers with the draft's id.",
    inputSchema: {
      type: "object",
      properties: {
        path: { type: "string", description: "The file, relative to the repository's root." },
        line: { type: "integer", minimum: 1, description: "The (first) line, in the pull request's version of the file." },
        end_line: { type: "integer", minimum: 1, description: "The last line, for a comment on several." },
        side: {
          type: "string",
          enum: ["new", "old"],
          description: "new (the default) for lines the pull request has, old for lines it removed.",
        },
        severity: { type: "string", enum: SEVERITIES },
        body: { type: "string", description: "The comment, in Markdown, as it should read on the pull request." },
      },
      required: ["severity", "body"],
    },
  },
  {
    name: "update_draft",
    description: "Change a draft: its text, its severity, the lines it is on, or whether the work has fixed it. Only what is given changes.",
    inputSchema: {
      type: "object",
      properties: {
        id: { type: "string" },
        body: { type: "string" },
        severity: { type: "string", enum: SEVERITIES },
        resolved: { type: "boolean", description: "True once the work has fixed what it says; false if it was not fixed after all." },
        path: { type: "string" },
        line: { type: "integer", minimum: 1 },
        end_line: { type: "integer", minimum: 1 },
        side: { type: "string", enum: ["new", "old"] },
      },
      required: ["id"],
    },
  },
  {
    name: "reply_on_draft",
    description: "Answer a question asked about a draft, on the draft itself.",
    inputSchema: {
      type: "object",
      properties: { id: { type: "string" }, text: { type: "string" } },
      required: ["id", "text"],
    },
  },
  {
    name: "list_drafts",
    description: "The drafts as they stand now, with any edits and questions from the person you are working with.",
    inputSchema: { type: "object", properties: {} },
  },
  {
    name: "summarize",
    description: "The review's overall comment and the verdict you suggest. Called again, it replaces the last.",
    inputSchema: {
      type: "object",
      properties: {
        body: { type: "string", description: "The review's overall comment, in Markdown." },
        verdict: { type: "string", enum: VERDICTS },
      },
      required: ["body", "verdict"],
    },
  },
];

/// A path the agent named, as one inside the repository, or why not.
export function reviewPath(p) {
  if (typeof p !== "string") return { error: "path must be a string" };
  const clean = p.trim().replace(/^\.\//, "").replace(/\\/g, "/");
  if (!clean || clean.startsWith("/") || clean.split("/").some((part) => part === ".." || part === "")) {
    return { error: `\`${p}\` is not a path inside the repository` };
  }
  return { path: clean };
}

/// The drafts of one review, and what can be done to them. Pure apart from
/// the clock and the file it is kept in, so the rules are testable; where a
/// draft's lines come from is handed in (`lines`), being git's business.
export class Review {
  constructor(dir, { now = () => Date.now(), lines = () => null } = {}) {
    this.dir = dir;
    this.file = path.join(dir, "review", "drafts.json");
    this.now = now;
    this.lines = lines;
    this.target = path.join(dir, "review.json");
    const target = readJson(this.target);
    /// A pull request's review, or one of the session's own work: one or the
    /// other.
    this.pull = target && !target.local ? target : null;
    this.local = target?.local ?? null;
    this.limits = reviewLimits(target);
    const kept = readJson(this.file) ?? {};
    this.drafts = Array.isArray(kept.drafts) ? kept.drafts : [];
    this.summary = kept.summary ?? null;
    /// Dollars its agent has spent on it, all told.
    this.spent = Number(kept.spent) || 0;
    /// The limit its agent last ran into, `{reason, turns, at}`, until it
    /// next finishes a turn without one.
    this.ended = kept.ended ?? null;
    /// A review of the session's own work, round by round: `{n, from, snap,
    /// tree, started, cost, turns, ended}`, `ended` null while it runs.
    this.rounds = Array.isArray(kept.rounds) ? kept.rounds : [];
    /// The loop of rounds, the last one started: `{rounds, budget, severity,
    /// auto, from, spentFrom, started, waiting, stopped}`. `from` is how many
    /// rounds there were before it, `spentFrom` what had been spent; `waiting`
    /// is who the next round waits on, `you` or `agent`; `stopped` why it
    /// ended, null while it goes on.
    this.loop = kept.loop ?? null;
    this.next = this.drafts.reduce((n, d) => Math.max(n, Number(String(d.id).slice(1)) || 0), 0) + 1;
  }

  /// Whether this session is a review at all.
  get on() {
    return this.pull !== null || this.local !== null;
  }

  /// Whether a conversation is the review's: every one of a pull request's
  /// review session, and only the reviewer of the session's own work.
  for(record) {
    return this.pull !== null || (this.local !== null && record?.reviewer === true);
  }

  /// Made a review of the session's own work, if it was not one already.
  beLocal(base) {
    if (this.pull) throw new Error("this session reviews a pull request");
    if (this.local) return;
    this.local = { base: base ?? null };
    writeAtomically(this.target, JSON.stringify({ local: this.local }) + "\n");
  }

  /// The round under way, if one is.
  get running() {
    const last = this.rounds.at(-1);
    return last && !last.ended ? last : null;
  }

  /// A round starts, at `snap`, on what changed since `from`.
  begin({ from, snap, tree, model = null }) {
    if (this.running) throw new Error(`round ${this.running.n} is still going`);
    const round = { n: this.rounds.length + 1, from, snap, tree, model, started: this.now(), cost: 0, turns: null, ended: null };
    this.rounds.push(round);
    this.#save();
    return round;
  }

  /// The round under way stopped without finishing: its query failed, or the
  /// host that ran it is gone. What it filed is kept.
  interrupt() {
    const round = this.running;
    if (!round) return;
    round.ended = "interrupted";
    if (this.looping) this.loop.stopped = "interrupted";
    this.#save();
  }

  /// A loop of rounds begins, held to its rounds and its budget from now.
  startLoop({ rounds, budget, severity, auto, model } = {}) {
    if (this.looping) throw new Error("a loop is going already");
    const count = (n, fallback, cap) => {
      const v = Number(n);
      return Number.isFinite(v) && v > 0 ? Math.min(v, cap) : fallback;
    };
    this.loop = {
      rounds: Math.ceil(count(rounds, LOOP_DEFAULTS.rounds, LOOP_CAPS.rounds)),
      budget: count(budget, LOOP_DEFAULTS.budget, LOOP_CAPS.budget),
      severity: SEVERITIES.includes(severity) ? severity : LOOP_DEFAULTS.severity,
      auto: auto === true,
      model: reviewModel(model),
      from: this.rounds.length,
      spentFrom: this.spent,
      started: this.now(),
      waiting: null,
      stopped: null,
      work: 0,
    };
    this.#save();
    return this.loop;
  }

  /// The loop going on, if one is.
  get looping() {
    return this.loop && !this.loop.stopped ? this.loop : null;
  }

  /// Kept with what it came to: the rounds after it, and what is spent
  /// after, are not the loop's.
  stopLoop(reason) {
    const loop = this.looping;
    if (!loop) return;
    loop.stopped = reason;
    loop.waiting = null;
    loop.done = this.rounds.length - loop.from;
    loop.spent = this.spent - loop.spentFrom + (loop.work ?? 0);
    this.#save();
  }

  waitOn(who) {
    if (!this.looping) return;
    this.loop.waiting = who;
    this.#save();
  }

  /// What the loop has left to spend, the reviewer's rounds and the agent's
  /// fixing together; no end without one.
  get remaining() {
    const loop = this.looping;
    return loop ? loop.budget - (this.spent - loop.spentFrom) - (loop.work ?? 0) : Infinity;
  }

  /// What the session's agent spent on what the loop handed it.
  chargeWork(cost) {
    const loop = this.looping;
    if (!loop || !(cost > 0)) return;
    loop.work = (loop.work ?? 0) + cost;
    this.#save();
  }

  /// The drafts kept and not fixed, at `severity` or worse.
  open(severity = "question") {
    const worst = SEVERITIES.indexOf(severity);
    return this.drafts.filter((d) => d.state === "draft" && !d.resolved && SEVERITIES.indexOf(d.severity) <= worst);
  }

  /// A round of the loop has ended: whether the loop does too, and why, or
  /// who the next round waits on. The one place the loop is judged, so each
  /// way it can end is here to read:
  ///
  /// - `interrupted`: the round did not finish.
  /// - `cut`: the round ran into its own limits, so it did not finish either.
  /// - `clean`: nothing is left open at the loop's severity.
  /// - `repeating`: the round filed nothing but what was thrown away before.
  /// - `rounds`, `budget`: as many as it was allowed, as much as it had.
  judge() {
    const loop = this.looping;
    const round = this.rounds.at(-1);
    if (!loop || !round || !round.ended) return null;
    const stop = (reason) => (this.stopLoop(reason), { stop: reason });
    if (round.ended === "interrupted") return stop("interrupted");
    if (this.remaining <= 0) return stop("budget");
    if (round.ended !== "done") return stop("cut");
    if (!this.open(loop.severity).length) return stop("clean");
    const filed = this.drafts.filter((d) => d.round === round.n).length;
    if (filed === 0 && (round.refused ?? 0) > 0) return stop("repeating");
    if (this.rounds.length - loop.from >= loop.rounds) return stop("rounds");
    const who = loop.auto ? "agent" : "you";
    this.waitOn(who);
    return { wait: who };
  }

  /// The commit a draft's lines are read at: the round's, in a review of
  /// the session's own work.
  get at() {
    return this.rounds.at(-1)?.snap ?? "HEAD";
  }

  view() {
    return {
      pull: this.pull,
      drafts: this.drafts,
      summary: this.summary,
      local: this.local,
      limits: this.limits,
      spent: this.spent,
      ended: this.ended,
      rounds: this.rounds,
      loop: this.loop,
    };
  }

  #save() {
    fs.mkdirSync(path.dirname(this.file), { recursive: true });
    const kept = { drafts: this.drafts, summary: this.summary, spent: this.spent, ended: this.ended, rounds: this.rounds, loop: this.loop };
    writeAtomically(this.file, JSON.stringify(kept, null, 1) + "\n");
  }

  /// A turn of its agent's ended: what it cost beyond what was counted, and
  /// whether a limit is what ended it. Answers with the limit, if so.
  /// A round under way ends with the turn, how ever it ended.
  account({ cost = 0, subtype, turns = null }) {
    const reason = LIMIT_STOPS[subtype] ?? null;
    const spent = Math.max(0, Number(cost) || 0);
    this.spent += spent;
    this.ended = reason ? { reason, turns, at: this.now() } : null;
    const round = this.running;
    if (round) Object.assign(round, { cost: round.cost + spent, turns, ended: reason ?? "done" });
    // A round stopped under it: what its last turn cost arrives after.
    const last = this.rounds.at(-1);
    if (!round && last?.ended === "interrupted") {
      last.cost += spent;
      // And on the loop it was the last round of, stopped with it.
      const loop = this.loop;
      if (loop?.stopped && loop.done != null && this.rounds.length === loop.from + loop.done) loop.spent += spent;
    }
    this.#save();
    return reason;
  }

  #find(id) {
    const d = this.drafts.find((d) => d.id === String(id));
    if (!d) throw new Error(`there is no draft ${id}`);
    return d;
  }

  /// Where a draft is, checked: a path and lines together, or neither.
  #place(input, base = {}) {
    const out = {
      path: base.path ?? null,
      line: base.line ?? null,
      end_line: base.end_line ?? null,
      side: base.side ?? "new",
    };
    if (input.path !== undefined && input.path !== null) {
      const p = reviewPath(input.path);
      if (p.error) throw new Error(p.error);
      out.path = p.path;
    }
    for (const key of ["line", "end_line"]) {
      if (input[key] === undefined || input[key] === null) continue;
      const n = Number(input[key]);
      if (!Number.isInteger(n) || n < 1) throw new Error(`${key} must be a line number`);
      out[key] = n;
    }
    if (input.side !== undefined) {
      if (!["new", "old"].includes(input.side)) throw new Error("side is new or old");
      out.side = input.side;
    }
    if (out.path && out.line === null) throw new Error("a comment on a file needs the line it is on");
    if (!out.path && out.line !== null) throw new Error("a line needs the path of its file");
    if (out.end_line !== null && (out.line === null || out.end_line < out.line)) {
      throw new Error("end_line comes after line");
    }
    if (out.end_line === out.line) out.end_line = null;
    return out;
  }

  #severity(s, fallback) {
    if (s === undefined || s === null) return fallback;
    if (!SEVERITIES.includes(s)) throw new Error(`severity is one of ${SEVERITIES.join(", ")}`);
    return s;
  }

  /// A new draft, the agent's or yours.
  add(input, origin) {
    const body = String(input.body ?? "").trim();
    if (!body) throw new Error("a draft needs something to say");
    const place = this.#place(input);
    const at = this.now();
    const anchor = place.path ? this.lines({ ...place, at: this.at }) : null;
    if (origin === "agent") {
      const mark = fingerprint({ ...place, body, excerpt: anchor?.excerpt ?? null });
      const thrown = this.drafts.find((d) => d.state === "dismissed" && fingerprint(d) === mark);
      if (thrown) {
        if (this.running) {
          this.running.refused = (this.running.refused ?? 0) + 1;
          this.#save();
        }
        throw new Error(`${thrown.id} said this about these lines, and it was thrown away: do not raise it again`);
      }
    }
    const d = {
      id: `d${this.next++}`,
      origin,
      ...place,
      severity: this.#severity(input.severity, "question"),
      body,
      state: "draft",
      edited: false,
      excerpt: anchor?.excerpt ?? null,
      head: anchor?.head ?? null,
      round: this.rounds.at(-1)?.n ?? null,
      handed: null,
      resolved: null,
      thread: [],
      created: at,
      updated: at,
      published: null,
    };
    this.drafts.push(d);
    this.#save();
    return d;
  }

  /// A change to a draft. The agent's changes keep it the agent's; yours
  /// mark it edited, which the agent is told when it lists them.
  update(id, patch, by) {
    const d = this.#find(id);
    if (d.state === "published") throw new Error(`${d.id} is on the pull request already`);
    const moved = ["path", "line", "end_line", "side"].some((k) => patch[k] !== undefined);
    if (moved) {
      Object.assign(d, this.#place(patch, d));
      const anchor = d.path ? this.lines({ ...d, at: this.at }) : null;
      d.excerpt = anchor?.excerpt ?? null;
      d.head = anchor?.head ?? null;
    }
    if (patch.body !== undefined) {
      const body = String(patch.body).trim();
      if (!body) throw new Error("a draft needs something to say");
      d.body = body;
    }
    d.severity = this.#severity(patch.severity, d.severity);
    if (patch.resolved !== undefined) d.resolved = patch.resolved ? this.now() : null;
    if (patch.state !== undefined) {
      if (by !== "you") throw new Error("only you dismiss or restore a draft");
      if (!["draft", "dismissed"].includes(patch.state)) throw new Error("a draft is kept or dismissed");
      d.state = patch.state;
    }
    if (by === "you" && (patch.body !== undefined || patch.severity !== undefined || moved)) d.edited = true;
    d.updated = this.now();
    this.#save();
    return d;
  }

  /// A line on a draft's thread: your question, or the agent's answer.
  reply(id, text, by) {
    const d = this.#find(id);
    const said = String(text ?? "").trim();
    if (!said) throw new Error("say something");
    d.thread.push({ by, text: said, at: this.now() });
    d.updated = this.now();
    this.#save();
    return d;
  }

  summarize(input) {
    const body = String(input.body ?? "").trim();
    if (!body) throw new Error("a summary needs something to say");
    if (!VERDICTS.includes(input.verdict)) throw new Error(`verdict is one of ${VERDICTS.join(", ")}`);
    this.summary = { body, verdict: input.verdict, at: this.now() };
    this.#save();
    return this.summary;
  }

  /// The drafts kept, not yet fixed and not yet handed over, for the
  /// session's agent to fix. Marked as handed over by `handed`, once the
  /// message has gone.
  ///
  /// One handed over before the last round began, and still open after it,
  /// goes again: the round looked, and the work had not fixed it.
  toHandOver(severity = "question") {
    const since = this.rounds.at(-1)?.started ?? -Infinity;
    const list = this.open(severity).filter((d) => !d.handed || d.handed < since);
    if (!list.length) throw new Error("there is nothing kept to hand over");
    return list;
  }

  handed(list) {
    const at = this.now();
    for (const d of list) d.handed = at;
    this.#save();
  }

  /// What the forge made of a published draft, so it is not posted twice.
  published(id, ref) {
    const d = this.#find(id);
    d.state = "published";
    d.published = ref ?? {};
    d.updated = this.now();
    this.#save();
    return d;
  }

  /// One of the agent's tool calls, answered in words for it to read.
  tool(name, args = {}) {
    switch (name) {
      case "propose_comment": {
        const d = this.add(args, "agent");
        return `Filed ${d.id}${d.path ? ` on ${d.path}:${d.line}${d.end_line ? `-${d.end_line}` : ""}` : ` on the whole ${this.local ? "change" : "pull request"}`}.`;
      }
      case "update_draft": {
        const { id, ...patch } = args;
        delete patch.state;
        const d = this.update(id, patch, "agent");
        return `Updated ${d.id}.`;
      }
      case "reply_on_draft":
        this.reply(args.id, args.text, "agent");
        return `Answered on ${args.id}.`;
      case "list_drafts":
        return JSON.stringify(this.drafts.map(agentView), null, 1);
      case "summarize":
        this.summarize(args);
        return "Summary kept.";
      default:
        throw new Error(`no tool called ${name}`);
    }
  }
}

/// A draft as the agent reads it back: what it says and what happened to it.
function agentView(d) {
  return {
    id: d.id,
    by: d.origin,
    where: d.path ? `${d.path}:${d.line}${d.end_line ? `-${d.end_line}` : ""}` : d.round != null ? "the whole change" : "the whole pull request",
    severity: d.severity,
    body: d.body,
    state: d.state,
    ...(d.round != null && { handed_over_to_be_fixed: Boolean(d.handed), resolved: Boolean(d.resolved) }),
    edited_by_you: d.edited,
    thread: d.thread.map((t) => `${t.by}: ${t.text}`),
  };
}

/// What a review stopped by one of its limits says in its conversation.
export function limitMessage(reason, { turns, budget }) {
  const at = reason === "turns" ? `after ${turns} turns` : `at its $${budget.toFixed(2)} budget`;
  return `The review stopped ${at}. The drafts it filed are kept; send a message to go on.`;
}

/// The message that asks the agent about one draft.
export function askMessage(d, question) {
  const where = d.path ? `${d.path}:${d.line}${d.end_line ? `-${d.end_line}` : ""}` : "the whole pull request";
  return `About review draft ${d.id} (${where}, ${d.severity}):\n\n> ${d.body.split("\n").join("\n> ")}\n\n${question.trim()}\n\nAnswer with reply_on_draft on ${d.id}, and update_draft if the answer changes it.`;
}

/// The message that asks the agent to look again once the pull request has
/// moved on from the commit its drafts were written at.
export function recheckMessage(from, to) {
  const since = from ? `\`${from}\`` : "the commit your drafts were written at";
  return `The pull request has moved on: it is at \`${to}\` now, and your review was written at ${since}. Bring this working copy up to it (\`git fetch origin\` and \`git merge --ff-only @{upstream}\`; it has no commits of its own), then read what changed${from ? ` (\`git diff ${from}..HEAD\`)` : ""}. For each of your drafts, with list_drafts: if its lines moved, update_draft it with the lines they are on now; if what it says no longer holds, say so in it with update_draft; if it is still right where it is, update_draft it with the same line, so it is marked as read at the new commit. File anything new the changes bring with propose_comment, and summarize again.`;
}

/// The lines a draft is on, and the commit they were read at: so it can be
/// found again when the pull request moves.
export function gitLines(cwd) {
  return ({ path: file, line, end_line, side, at = "HEAD" }) => {
    if (side === "old") return null;
    try {
      const head = execFileSync("git", ["rev-parse", at], { cwd, encoding: "utf8" }).trim();
      const text = execFileSync("git", ["show", `${head}:${file}`], { cwd, encoding: "utf8", maxBuffer: 32 << 20 });
      const all = text.split("\n");
      const excerpt = all.slice(line - 1, end_line ?? line).join("\n");
      return { head, excerpt: excerpt || null };
    } catch {
      return null;
    }
  };
}

function readJson(file) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return null;
  }
}

/// The review tools as an MCP server on stdio, for Claude Code to start: each
/// call is handed to the host, which keeps the drafts.
async function reviewMcp(port = LISTEN) {
  const send = (msg) => process.stdout.write(JSON.stringify(msg) + "\n");
  const lines = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  for await (const line of lines) {
    if (!line.trim()) continue;
    let msg;
    try {
      msg = JSON.parse(line);
    } catch {
      continue;
    }
    const reply = (result) => send({ jsonrpc: "2.0", id: msg.id, result });
    const fail = (code, message) => send({ jsonrpc: "2.0", id: msg.id, error: { code, message } });
    switch (msg.method) {
      case "initialize":
        reply({
          protocolVersion: msg.params?.protocolVersion ?? "2025-06-18",
          capabilities: { tools: {} },
          serverInfo: { name: "hura-review", version: "1" },
        });
        break;
      case "tools/list":
        reply({ tools: REVIEW_TOOLS });
        break;
      case "tools/call":
        try {
          const answer = await request({ op: "review-tool", tool: msg.params?.name, args: msg.params?.arguments ?? {} }, port);
          reply({ content: [{ type: "text", text: answer.text }] });
        } catch (e) {
          reply({ content: [{ type: "text", text: String(e.message ?? e) }], isError: true });
        }
        break;
      case "ping":
        reply({});
        break;
      default:
        // A notification has no id and wants no answer.
        if (msg.id !== undefined) fail(-32601, `no method ${msg.method}`);
    }
  }
}

/// The MCP server's name, which is the prefix of its tools' names.
export const REVIEW_SERVER = "hura-review";

/// What a review session's `query()` is given beside the rest: the tools,
/// and the prompt that says how to use them.
export function reviewOptions(host, file = fileURLToPath(import.meta.url), reviewer = false) {
  const limits = host.review?.limits ?? REVIEW_LIMITS;
  const own = reviewer && {
    systemPrompt: { type: "preset", preset: "claude_code", append: LOCAL_REVIEW_PROMPT },
    disallowedTools: REVIEWER_DENIED,
    // Blocking on a failure: a guard that could not answer is no guard.
    hooks: { PreToolUse: [{ hooks: [reviewerGuard()], onFailure: "block" }] },
  };
  return {
    maxTurns: limits.turns,
    // No more than the loop has left, so a round cannot take it past its
    // budget.
    maxBudgetUsd: Math.max(0.01, Math.min(limits.budget, host.review?.remaining ?? Infinity)),
    mcpServers: {
      [REVIEW_SERVER]: {
        type: "stdio",
        command: process.execPath,
        args: [file, "review-mcp"],
        env: { HURA_AGENT_PORT: String(host.port), HURA_DIR: host.hura },
      },
    },
    systemPrompt: { type: "preset", preset: "claude_code", append: REVIEW_PROMPT },
    ...own,
  };
}

export class Host {
  constructor({ dir, cwd }) {
    this.dir = path.join(dir, "chat");
    this.hura = dir;
    this.cwd = cwd;
    /// Files sent with messages, a directory per conversation and in it one
    /// per message. Made now, because Claude Code is told it may read here.
    this.uploads = path.join(dir, "uploads");
    /** @type {Map<string, Conversation>} */
    this.conversations = new Map();
    this.limits = {};
    fs.mkdirSync(this.dir, { recursive: true });
    fs.mkdirSync(this.uploads, { recursive: true });
    /// The slash commands Claude Code last described, in any conversation.
    /// They are the working copy's and the image's, so the same in every
    /// conversation; kept on disk, so one not yet started, or a host just
    /// restarted, can offer them before Claude Code has said a word.
    /// `terminal` names those that only work in Claude Code's terminal,
    /// which `init` lists among the rest; a chat does not offer them.
    ({ commands: this.commands, terminal: this.terminal } = this.#readCommands());
    /// Whether this host has never run here before: what decides that the
    /// agent's conversation is to be started, rather than its absence, which
    /// is also what closing it leaves.
    this.fresh = !fs.existsSync(this.#registry());
    /// The pull request this session reviews, and the drafts so far: off
    /// unless the session was made to review one.
    this.review = new Review(dir, { lines: gitLines(cwd) });
    // A round can only be under way in a host that is running it.
    this.review.interrupt();
    /// The port the review tools reach this host on; set by `serve`.
    this.port = LISTEN;
    for (const record of this.#readRegistry()) {
      this.conversations.set(record.name, new Conversation(this, record));
    }
  }

  #registry() {
    return path.join(this.dir, "conversations.json");
  }

  #readCommands() {
    try {
      const kept = JSON.parse(fs.readFileSync(path.join(this.dir, "commands.json"), "utf8"));
      const terminal = new Set((Array.isArray(kept.terminal) ? kept.terminal : []).filter((n) => typeof n === "string"));
      return { commands: slashCommands(kept.commands), terminal };
    } catch {
      return { commands: [], terminal: new Set() };
    }
  }

  /// The commands one conversation has just heard of, for the rest: each one
  /// Claude Code is not running for has nothing better to offer. Answers
  /// them as a chat offers them, without the terminal's own.
  learnCommands(heard, terminal = this.terminal) {
    this.terminal = terminal;
    const commands = heard.filter((c) => !terminal.has(c.name));
    if (JSON.stringify(commands) === JSON.stringify(this.commands)) return this.commands;
    this.commands = commands;
    try {
      const kept = { commands, terminal: [...terminal] };
      writeAtomically(path.join(this.dir, "commands.json"), JSON.stringify(kept) + "\n");
    } catch (e) {
      log(`could not keep the commands: ${e.message}`);
    }
    for (const c of this.conversations.values()) {
      if (c.query || c.commands === commands) continue;
      c.commands = commands;
      c.broadcast({ t: "state", state: c.snapshot() });
    }
    return commands;
  }

  #readRegistry() {
    try {
      const list = JSON.parse(fs.readFileSync(this.#registry(), "utf8"));
      return Array.isArray(list) ? list.filter((r) => typeof r?.name === "string") : [];
    } catch {
      return [];
    }
  }

  saveRegistry() {
    const records = [...this.conversations.values()].map((c) => c.record);
    writeAtomically(this.#registry(), JSON.stringify(records, null, 2) + "\n");
  }

  names() {
    return [...this.conversations.keys()];
  }

  /// Open a conversation. With `fork`, it starts from another one's Claude
  /// session rather than from nothing: everything said there is its context,
  /// and that conversation goes on untouched. With `at` as well, only up to
  /// that assistant message, which is how an earlier message is edited: a new
  /// conversation from just before it.
  open(name = nextName(this.names()), fork = null, more = {}) {
    let c = this.conversations.get(name);
    if (c) return c;
    const parent = fork?.conv ? this.conversations.get(fork.conv) : null;
    const from = parent?.record.resumable ? { session: parent.record.session, at: fork.at || null } : null;
    c = new Conversation(this, {
      name,
      session: randomUUID(),
      resumable: false,
      created: Date.now(),
      ...more,
      ...(from && { fork: from }),
    });
    this.conversations.set(name, c);
    this.saveRegistry();
    log(`opened ${name}`);
    return c;
  }

  close(name) {
    const c = this.conversations.get(name);
    if (!c) throw new Error(`no conversation named ${name}`);
    c.end();
    this.conversations.delete(name);
    this.saveRegistry();
    fs.rmSync(c.file, { force: true });
    // Its files with it: the next conversation to take the name is a new one.
    fs.rmSync(path.join(this.uploads, name), { recursive: true, force: true });
    this.report();
    log(`closed ${name}`);
  }

  /// Who the work is being done by: the agent's conversation while it is
  /// there, else whichever other than the reviewer was in use last.
  worker() {
    const agent = this.conversations.get(AGENT);
    if (agent) return agent;
    const recent = [...this.conversations.values()]
      .filter((c) => !c.record.reviewer)
      .sort((a, b) => b.activeAt - a.activeAt)[0];
    return recent ?? this.open();
  }

  /// The drafts kept, to the session's agent to fix, as one message; marked
  /// as handed over once it has gone, so a failed send hands nothing over.
  async handOver(severity = "question") {
    if (!this.review.local) throw new Error("only a review of the session's own work hands drafts to its agent");
    const list = this.review.toHandOver(severity);
    await this.worker().send(fixMessage(list));
    this.review.handed(list);
    // A loop waiting on you goes on once the agent has done with these.
    this.review.waitOn("agent");
    return list;
  }

  /// A loop of rounds: the first now, the next each time the session's
  /// agent has done with what it was handed, until `Review.judge` says it
  /// is over. A loop that cannot start its first round is not left going.
  ///
  /// When nothing has changed since a round that finished, the loop starts
  /// from that round's drafts instead: judged, and handed over or waiting on
  /// you, as if it had just ended. One round and then "until clean" is the
  /// natural order, and a second look at the same code would only cost.
  async startLoop(options = {}) {
    this.review.beLocal(options.base ?? null);
    const last = this.review.rounds.at(-1);
    const same = last?.ended === "done" && !this.review.running && snapshot(this.cwd).tree === last.tree;
    this.review.startLoop(options);
    if (same) {
      await this.afterRound();
      return null;
    }
    try {
      return await this.startRound({ base: options.base ?? null, model: options.model ?? null });
    } catch (e) {
      this.review.stopLoop(/nothing has changed|nothing on it/.test(e.message) ? "unchanged" : "interrupted");
      throw e;
    }
  }

  /// Stop the loop, and the round under way if there is one; what it filed
  /// is kept.
  async stopLoop() {
    this.review.stopLoop("stopped");
    if (!this.review.running) return;
    this.review.interrupt();
    // Its turn stopped, and its Claude Code let go of, so nothing is left
    // running; what the turn cost still arrives, and is counted.
    const reviewer = this.conversations.get(REVIEWER);
    await reviewer?.interrupt();
    reviewer?.letGo();
  }

  /// A round has ended: the loop judged, and the drafts handed over when it
  /// goes on by itself.
  async afterRound() {
    const next = this.review.judge();
    if (next?.stop) log(`review loop: ${next.stop}`);
    if (next?.wait !== "agent") return;
    try {
      await this.handOver(this.review.loop.severity);
    } catch (e) {
      log(`review loop: could not hand over: ${e.message}`);
      this.review.stopLoop("interrupted");
    }
  }

  /// A turn of a conversation ended with nothing queued behind it: when it
  /// is the worker's, and a loop waits on it, the next round.
  async workDone(c) {
    if (c.record.reviewer || c !== this.worker() || this.review.looping?.waiting !== "agent") return;
    this.review.waitOn(null);
    try {
      await this.startRound({ base: this.review.local?.base ?? null, model: this.review.loop.model });
    } catch (e) {
      log(`review loop: ${e.message}`);
      this.review.stopLoop(/nothing has changed/.test(e.message) ? "unchanged" : "interrupted");
    }
  }

  /// Who a question about a draft is for: in a review of the session's own
  /// work its reviewer, and in a pull request's whoever is addressed.
  reviewer() {
    if (!this.review.local) return this.addressee();
    return this.conversations.get(REVIEWER) ?? this.open(REVIEWER, null, { reviewer: true });
  }

  /// A round of reviewing the session's own work: the working copy as a
  /// commit, kept under a ref so git does not collect it, and the reviewer
  /// started afresh on what changed since the last round, or since the
  /// branch left its base. Refused while a round is under way, and when
  /// nothing has changed since the last.
  ///
  /// The reviewer runs on `model` when one is asked for, and otherwise on
  /// what the session's agent is running on now, at its effort: the session's
  /// choice is the one you made for this work.
  async startRound({ base = null, model = null } = {}) {
    const chosen = reviewModel(model);
    const review = this.review;
    review.beLocal(base);
    if (review.running) throw new Error(`round ${review.running.n} is still going`);
    const c = this.reviewer();
    if (c.query && c.activity !== "idle") throw new Error("the reviewer is still at something; wait for it, or stop it");
    const { snap, tree } = snapshot(this.cwd);
    // From the last round that finished: one cut short or interrupted did not
    // read all of what changed, and the next must, or it is never read.
    const last = review.rounds.findLast((r) => r.ended === "done");
    if (last?.tree === tree) throw new Error(`nothing has changed since round ${last.n}`);
    const from = last?.snap ?? forkPoint(this.cwd, snap, review.local.base);
    if (!last && from === snap) throw new Error("this branch has nothing on it to review");
    execFileSync("git", ["update-ref", `refs/hura/review/${snap}`, snap], { cwd: this.cwd });
    const agent = this.conversations.get(AGENT);
    const runs = { model: chosen ?? agent?.model ?? agent?.record.model ?? null, effort: chosen ? null : (agent?.effort ?? null) };
    const round = review.begin({ from, snap, tree, model: runs.model });
    const said = (state) => review.drafts.filter((d) => d.state === state && !d.resolved);
    try {
      c.restart();
      c.model = c.record.model = runs.model;
      c.effort = c.record.effort = runs.effort;
      this.saveRegistry();
      await c.send(roundMessage({ n: round.n, from, snap, first: !last, open: last ? said("draft") : [], dismissed: said("dismissed") }));
    } catch (e) {
      review.interrupt();
      throw e;
    }
    return round;
  }

  /// Who something said to no conversation in particular is for: the agent's
  /// while it is there, then whichever was most recently in use, and a new one
  /// when every conversation has been closed.
  addressee() {
    const agent = this.conversations.get(AGENT);
    if (agent) return agent;
    const recent = [...this.conversations.values()].sort((a, b) => b.activeAt - a.activeAt)[0];
    return recent ?? this.open();
  }

  /// Something changed that the poll reads. Both files are small and written
  /// whole; the poll is every couple of seconds, so there is no point being
  /// cleverer than that.
  report() {
    const list = [...this.conversations.values()];
    try {
      writeAtomically(path.join(this.hura, "status.json"), JSON.stringify(sessionStatus(list)) + "\n");
      writeAtomically(
        path.join(this.hura, "usage.json"),
        JSON.stringify(usagePayload(list, this.limits)) + "\n",
      );
    } catch (e) {
      log(`could not write the status: ${e.message}`);
    }
  }
}

class Conversation {
  constructor(host, record) {
    this.host = host;
    /// `{name, session, resumable, created}`. `session` is the Claude session
    /// id, chosen here so it is known before the first message rather than
    /// learned from it; `resumable` once Claude Code has written a transcript
    /// to resume from.
    this.record = record;
    this.file = path.join(host.dir, `${record.name}.jsonl`);
    this.entries = this.#load();
    this.seq = this.entries.at(-1)?.seq ?? 0;
    /** @type {Set<Client>} */
    this.watchers = new Set();
    this.query = null;
    this.starting = null;
    this.inbox = null;
    /** @type {Map<string, {request: object, resolve: Function, input: object, suggestions?: object[]}>} */
    this.pending = new Map();
    /// Your messages, uuid to what you wrote.
    this.sent = new Map();
    /// Those of `sent` that Claude Code has taken into a turn.
    this.read = new Set();
    this.activity = "idle";
    this.tool = null;
    this.status = null;
    // Chosen in the window, and kept with the conversation: Claude Code
    // starts a resumed session in the settings' mode, which would quietly
    // undo a choice made before the host restarted.
    this.mode = record.mode ?? null;
    this.model = record.model ?? null;
    this.effort = record.effort ?? null;
    this.modelName = null;
    this.version = null;
    this.models = [];
    /// `SlashCommand`s. The host's until Claude Code says for itself.
    this.commands = host.commands;
    /// The `!` commands running, by uuid: `{child, stopped}`.
    this.shells = new Map();
    /// Messages pushed to Claude Code that are not prompts of yours: a `!`
    /// command's output. Its echo is not a note to draw.
    this.quiet = new Set();
    /// Those of `quiet` Claude Code has not yet said it took in.
    this.taking = new Set();
    this.context = null;
    this.spend = {};
    this.activeAt = record.created ?? 0;
    this.#endOrphans();
  }

  get name() {
    return this.record.name;
  }

  #load() {
    let text;
    try {
      text = fs.readFileSync(this.file, "utf8");
    } catch {
      return [];
    }
    const entries = [];
    for (const line of text.split("\n")) {
      if (!line) continue;
      try {
        entries.push(leanEntry(JSON.parse(line)));
      } catch {
        // A line cut short by a crash mid-write. The rest is still worth having.
      }
    }
    return entries;
  }

  /// A `!` command that was running when the host stopped never said how it
  /// ended, and a window would show it running for ever. It is said now.
  #endOrphans() {
    const ended = new Set(this.entries.filter((e) => e.ev.kind === "exited").map((e) => e.ev.uuid));
    for (const e of this.entries.filter((e) => e.ev.kind === "shell" && !ended.has(e.ev.uuid))) {
      this.append({
        kind: "exited",
        uuid: e.ev.uuid,
        output: "The chat host restarted before this finished.",
        code: null,
        stopped: false,
        truncated: false,
      });
    }
  }

  append(ev) {
    const entry = { seq: ++this.seq, at: Date.now(), ev };
    this.entries.push(entry);
    try {
      fs.appendFileSync(this.file, JSON.stringify(entry) + "\n");
    } catch (e) {
      log(`${this.name}: could not keep an entry: ${e.message}`);
    }
    this.broadcast({ t: "entry", entry });
  }

  broadcast(frame) {
    for (const w of this.watchers) w.send(frame);
  }

  snapshot() {
    return {
      activity: this.pending.size ? "waiting" : this.shells.size ? "running" : this.activity,
      pending: [...this.pending.values()].map((p) => p.request),
      mode: this.mode,
      model: this.model,
      effort: this.effort,
      models: this.models,
      commands: this.commands.map((c) => c.name),
      slash_commands: this.commands,
      status: this.status,
      cost_usd: this.spend.cost ?? null,
      context_percentage: this.context?.percentage ?? null,
      context_size: this.context?.max ?? null,
      started: this.query !== null,
      files: true,
      receipts: true,
      shell: true,
    };
  }

  changed() {
    this.broadcast({ t: "state", state: this.snapshot() });
    this.host.report();
  }

  /// `fetchPictures`: the client asks for a picture when it draws it, so the
  /// replay leaves the bytes out. What arrives after the replay is whole
  /// either way: an entry as it happens is the one being watched.
  attach(client, since, fetchPictures = false) {
    this.watchers.add(client);
    const entries = fetchPictures ? this.entries.map(withoutPictures) : this.entries;
    for (const frame of replayFrames(entries, since, this.seq)) client.send(frame);
    client.send({ t: "state", state: this.snapshot() });
  }

  /// The answer to a client asking for a picture the replay left out.
  picture(seq, index) {
    const entry = this.#entry(seq);
    return { t: "picture", seq, index, picture: entry ? pictureIn(entry, index) : null };
  }

  /// The entry `seq`, by bisection: they are kept in the order they were
  /// numbered.
  #entry(seq) {
    let lo = 0;
    let hi = this.entries.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const at = this.entries[mid].seq;
      if (at === seq) return this.entries[mid];
      if (at < seq) lo = mid + 1;
      else hi = mid - 1;
    }
    return null;
  }

  async start() {
    const { query } = await import("@anthropic-ai/claude-agent-sdk");
    this.inbox = new Inbox();
    const options = {
      cwd: this.host.cwd,
      pathToClaudeCodeExecutable: CLAUDE,
      // Everything the terminal agent reads: the image's settings, the
      // skills and MCP servers the seeder installed, the repository's
      // CLAUDE.md. Said rather than left to the default, which has moved.
      settingSources: ["user", "project", "local"],
      // Where files sent with a message are saved, readable without a
      // permission prompt: they were handed to the agent to read. The whole
      // directory rather than this conversation's, since a message can point
      // at a file sent in another.
      additionalDirectories: [this.host.uploads],
      systemPrompt: { type: "preset", preset: "claude_code" },
      includePartialMessages: true,
      // A summary of the reasoning, where the default sends empty blocks and
      // a long silence reads as a hang.
      thinking: { type: "adaptive", display: "summarized" },
      canUseTool: (tool, input, opts) => this.#ask(tool, input, opts),
      // HURA_CHAT tells `hura-status` that this process reports the state,
      // so the hooks in settings.json do not write over it. The other asks
      // Claude Code to say when a turn starts, waits and ends, which it
      // otherwise keeps to itself.
      env: {
        ...process.env,
        HURA_CHAT: "1",
        CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS: "1",
        CLAUDE_AGENT_SDK_CLIENT_APP: "hura",
      },
      stderr: (text) => log(`${this.name}: ${text.trimEnd()}`),
      // A subagent's whole conversation, not only its tool calls, so a window
      // can show what it said and thought; and a line on what each one is
      // doing, for the list of them.
      forwardSubagentText: true,
      agentProgressSummaries: true,
      // An acknowledgement of each message as its turn starts, which is the
      // read receipt.
      extraArgs: { "replay-user-messages": null },
    };
    if (this.host.review.for(this.record)) {
      Object.assign(options, reviewOptions(this.host, undefined, this.record.reviewer === true));
    }
    if (this.mode) options.permissionMode = this.mode;
    if (this.model) options.model = this.model;
    if (this.effort) options.effort = this.effort;
    Object.assign(options, sessionOptions(this.record));

    const q = query({ prompt: this.inbox, options });
    this.query = q;
    /// What this query had cost when its review last counted it: results
    /// carry the query's running total.
    this.charged = 0;
    log(`${this.name}: started${this.record.resumable ? " (resumed)" : ""}`);
    this.changed();
    q.supportedModels()
      .then((models) => {
        this.models = models.map((m) => ({
          value: m.value,
          display_name: m.displayName,
          description: m.description,
          resolved: m.resolvedModel ?? null,
          efforts: m.supportsEffort === false ? [] : (m.supportedEffortLevels ?? []),
        }));
        this.changed();
      })
      .catch(() => {});
    q.supportedCommands()
      .then((commands) => this.#commands(slashCommands(commands)))
      .catch(() => {});
    this.#pump(q);
  }

  /// A review's turn ended: its cost counted, and a limit reached said and
  /// held to. The query is ended, since one fed messages would otherwise
  /// take the next with nothing left; the next message starts another, with
  /// the limits again.
  #reviewed(msg) {
    const total = Number(msg.total_cost_usd) || 0;
    const round = this.host.review.running;
    const reason = this.host.review.account({
      cost: total - this.charged,
      subtype: msg.subtype,
      turns: msg.num_turns ?? null,
    });
    this.charged = total;
    if (reason) {
      const { turns, budget } = this.host.review.limits;
      this.append({ kind: "error", message: limitMessage(reason, { turns, budget }) });
    }
    // A round is a query of its own, so the next has its limits whole.
    if (reason || round) this.letGo();
    if (round && this.record.reviewer) void this.host.afterRound();
  }

  /// A turn of the work ended: what it cost goes on a loop that is waiting on
  /// it, which pays for the fixing as well as for the reviewing.
  #worked(msg) {
    const total = Number(msg.total_cost_usd) || 0;
    const loop = this.host.review.looping;
    if (loop?.waiting === "agent" && this === this.host.worker()) this.host.review.chargeWork(total - this.charged);
    this.charged = total;
  }

  /// End the query and forget it. By the end of its input, rather than
  /// `query.close()`: its turn is over, and Claude Code leaves on its own
  /// without an error to report. Let go of at once, so a message sent while
  /// it leaves starts the next query rather than going into this one's
  /// closed inbox.
  letGo() {
    const inbox = this.inbox;
    this.query = null;
    this.inbox = null;
    inbox?.close();
  }

  /// Start again from nothing: the next message begins a new Claude session.
  /// The transcript here goes on, so what was said before is still to read.
  restart() {
    this.letGo();
    this.record.session = randomUUID();
    this.record.resumable = false;
    delete this.record.fork;
    this.host.saveRegistry();
  }

  #commands(heard, terminal) {
    if (!heard.length) return;
    this.commands = this.host.learnCommands(heard, terminal);
    this.changed();
  }

  async #pump(q) {
    try {
      for await (const msg of q) this.#receive(msg);
    } catch (e) {
      log(`${this.name}: ${e.stack ?? e}`);
      // One let go of (`letGo`) is meant to end: Claude Code leaves with a
      // failing status after a limit, and saying so would be a second error
      // under the one that said why.
      if (this.query === q) this.append({ kind: "error", message: String(e.message ?? e) });
    } finally {
      if (this.query === q) {
        // A round whose query died before its result; one let go of after
        // its result is over already, and the next may be under way.
        if (this.record.reviewer) this.host.review.interrupt();
        this.query = null;
        this.inbox = null;
        this.activity = "idle";
        this.tool = null;
        for (const p of this.pending.values()) p.resolve({ behavior: "deny", message: "The conversation ended." });
        this.pending.clear();
        this.changed();
        log(`${this.name}: ended`);
      }
    }
  }

  #receive(msg) {
    this.activeAt = Date.now();
    const limits = rateLimits(msg);
    if (Object.keys(limits).length) {
      Object.assign(this.host.limits, limits);
      this.host.report();
    }
    if (msg.type === "rate_limit_event") log(`rate limit: ${JSON.stringify(msg.rate_limit_info)}`);

    if (silent(msg, this.quiet)) {
      // Not a turn: a `!` command's output going in. Nothing was spent and
      // nothing is drawn, and the activity is what it was. Claude Code has
      // written the session down, though, so it can be resumed.
      for (const u of msg.user_message_uuids ?? [msg.user_message_uuid]) this.taking.delete(u);
      this.#resumable();
      this.changed();
      return;
    }
    if (msg.type === "result") for (const u of msg.user_message_uuids ?? []) this.taking.delete(u);

    switch (msg.type) {
      case "stream_event":
        // The main thread's text as it is written. A subagent's would be
        // interleaved with it, and its result arrives whole anyway.
        if (msg.parent_tool_use_id === null) this.broadcast({ t: "partial", ev: msg });
        break;
      case "tool_progress":
        this.broadcast({ t: "progress", ev: msg });
        break;
      case "system": {
        // Before the task itself, so a window places your message above it.
        const uuid = forkReceipt(msg, this.sent, this.read);
        if (uuid) this.#read(uuid);
        this.#system(msg);
        break;
      }
      case "assistant": {
        if (msg.context_usage) {
          this.context = { percentage: msg.context_usage.percentage, max: msg.context_usage.raw_max_tokens };
        }
        const report = msg.usage_report?.session;
        if (report) {
          this.spend = {
            ...this.spend,
            cost: report.total_cost_usd,
            duration: report.total_duration_ms,
            added: report.total_lines_added,
            removed: report.total_lines_removed,
          };
        }
        // `<synthetic>` is Claude Code speaking for itself, as when it is not
        // logged in, and not a model anyone chose.
        const model = msg.message?.model;
        if (model && model !== "<synthetic>") this.model ??= model;
        if (msg.parent_tool_use_id === null) {
          const use = msg.message?.content?.findLast?.((b) => b.type === "tool_use");
          if (use) this.tool = use.name;
        }
        this.#resumable();
        break;
      }
      case "result":
        this.spend = { ...this.spend, cost: msg.total_cost_usd, duration: msg.duration_ms };
        if (this.host.review.for(this.record)) this.#reviewed(msg);
        this.tool = null;
        // The end of a turn, unless another message is queued behind it. The
        // state events say so as well; this is for a Claude Code that does
        // not send them.
        if (!this.record.reviewer) this.#worked(msg);
        if (!(msg.queued_turn_count > 0)) {
          this.activity = "idle";
          if (!this.record.reviewer) void this.host.workDone(this);
        }
        this.#resumable();
        this.#measure();
        break;
      case "user": {
        // Your own message, echoed back as Claude Code starts on it. It is in
        // the transcript already, as you wrote it; what is new is that it has
        // been read.
        const uuid = receipt(msg, this.sent, this.read);
        if (uuid) this.#read(uuid);
        if (msg.isReplay || (msg.uuid && (this.sent.has(msg.uuid) || this.quiet.has(msg.uuid)))) return;
        break;
      }
    }

    if (kept(msg)) this.append({ kind: "sdk", msg: lean(msg) });
    if (msg.type === "result" || msg.type === "assistant") this.changed();
  }

  /// A message of yours taken into a turn: its receipt.
  #read(uuid) {
    this.read.add(uuid);
    this.append({ kind: "read", uuid });
  }

  /// How full the context is, asked once a turn ends: assistant messages carry
  /// it only sometimes, and this is the number that says a conversation is
  /// about to compact.
  #measure() {
    this.query
      ?.getContextUsage()
      .then((u) => {
        this.context = { percentage: u.percentage, max: u.rawMaxTokens ?? u.maxTokens };
        this.changed();
      })
      .catch(() => {});
  }

  /// Claude Code has answered, so it has written a transcript, and a restart
  /// can resume this conversation instead of starting it again.
  #resumable() {
    if (this.record.resumable) return;
    this.record.resumable = true;
    this.host.saveRegistry();
  }

  #system(msg) {
    switch (msg.subtype) {
      case "task_progress":
        // A moment, like a tool's progress: kept nowhere, sent to whoever is
        // watching.
        this.broadcast({ t: "task", ev: msg });
        break;
      case "init":
        // What Claude Code says it is running is the truth about the session;
        // a mode or model asked for is passed to it on start, so the two
        // agree unless Claude Code refused one.
        this.model = msg.model;
        this.mode = msg.permissionMode;
        // The effort it runs at, after the model's own limits: only a newer
        // Claude Code says, and a choice stands until it does.
        if (msg.effort !== undefined) this.effort = msg.effort;
        this.version = msg.claude_code_version;
        this.#commands(
          namedCommands(msg.slash_commands, this.commands),
          Array.isArray(msg.terminal_slash_commands) ? new Set(msg.terminal_slash_commands) : undefined,
        );
        this.changed();
        break;
      case "commands_changed":
        // Skills found as the agent works in a directory that has some: the
        // whole list again, to replace the one held.
        this.#commands(slashCommands(msg.commands));
        break;
      case "session_state_changed":
        // Claude Code says it is running while it takes in a `!` command's
        // output, with no reply to come. A conversation idle before is still
        // idle: the session list, and a phone told "Claude finished", would
        // otherwise see a turn that never happened.
        if (msg.state === "running" && this.activity === "idle" && this.taking.size) break;
        this.activity = msg.state === "requires_action" ? "waiting" : msg.state;
        if (msg.state === "idle") this.tool = null;
        this.changed();
        break;
      case "status":
        this.status = msg.status ?? null;
        if (msg.permissionMode) this.mode = msg.permissionMode;
        this.changed();
        break;
    }
  }

  #ask(tool, input, opts) {
    // The review tools write nothing but drafts, which is what they are for.
    if (tool.startsWith(`mcp__${REVIEW_SERVER}__`)) return Promise.resolve({ behavior: "allow", updatedInput: input });
    // Nor does a reviewer's reading, which is all it can do: asking you about
    // every `git diff` would be a review you sit through.
    if (this.record.reviewer && reviewerReads(tool, input, opts)) return Promise.resolve({ behavior: "allow", updatedInput: input });
    return new Promise((resolve) => {
      const id = opts.toolUseID ?? randomUUID();
      const request = {
        id,
        tool,
        input,
        title: opts.title ?? null,
        description: opts.description ?? null,
        display_name: opts.displayName ?? null,
        reason: opts.decisionReason ?? null,
        blocked_path: opts.blockedPath ?? null,
        can_remember: Boolean(opts.suggestions?.length) && !opts.suppressAlwaysAllowRule,
        default_to_no: Boolean(opts.defaultToNo),
        agent: opts.agentID ?? null,
      };
      this.pending.set(id, { request, resolve, input, suggestions: opts.suggestions });
      // An interrupt cancels the call, and the question with it.
      opts.signal?.addEventListener(
        "abort",
        () => {
          if (this.pending.delete(id)) {
            resolve({ behavior: "deny", message: "Cancelled." });
            this.changed();
          }
        },
        { once: true },
      );
      log(`${this.name}: waiting on ${tool}`);
      this.changed();
    });
  }

  answer(id, decision) {
    const p = this.pending.get(id);
    if (!p) throw new Error("that question has already been answered");
    this.pending.delete(id);
    // Answered, so working again until Claude Code says otherwise; it does
    // not always say so before the tool has run.
    if (!this.pending.size && this.activity === "waiting") this.activity = "running";
    const tool = p.request.tool;
    p.resolve(permissionResult(tool, p.input, p.suggestions, decision));
    this.append({
      kind: "answer",
      id,
      tool,
      allow: Boolean(decision.allow),
      always: Boolean(decision.always),
      message: decision.message ?? null,
      answers: decision.answers ?? null,
    });
    this.changed();
  }

  async send(text, files = []) {
    const uuid = randomUUID();
    let content = text;
    let saved = [];
    if (files.length) {
      const dir = path.join(this.host.uploads, this.name, uuid);
      const message = attach(text, files, dir);
      fs.mkdirSync(dir, { recursive: true });
      for (const f of message.saved) fs.writeFileSync(f.path, f.bytes);
      content = message.content;
      saved = message.saved.map(({ bytes: _, ...f }) => f);
    } else if (!text) {
      throw new Error("nothing to send");
    }
    this.sent.set(uuid, text);
    this.append({ kind: "prompt", text, uuid, files: saved, receipt: true });
    await this.#running();
    this.inbox.push({
      type: "user",
      message: { role: "user", content },
      parent_tool_use_id: null,
      // Typed by a person, which an SDK host has to say: a message with no
      // origin is treated as unattributed.
      origin: { kind: "human" },
      uuid,
    });
    this.activity = "running";
    this.changed();
  }

  /// Claude Code, started if it is not running. Shared, so a second message
  /// sent while the first is still starting the conversation waits for that
  /// start rather than making another.
  async #running() {
    if (!this.query) await (this.starting ??= this.start().finally(() => (this.starting = null)));
  }

  /// A `!` command: run in the working copy, kept with what it printed, and
  /// then put before Claude without a turn of its own, to be read with the
  /// next message. Answers once it has started; its end is an entry.
  async shell(command) {
    const text = String(command ?? "").trim();
    if (!text) throw new Error("nothing to run");
    const uuid = randomUUID();
    const output = new Output();
    // `HURA_BASH` on a Windows server, where the `bash` on the `PATH` is
    // WSL's and Git Bash is the one meant. There the shell first writes down
    // its own pid as Git Bash numbers it, which is what stopping it needs: see
    // `#stop`.
    const windows = process.platform === "win32";
    const pidFile = windows ? path.join(os.tmpdir(), `hura-shell-${uuid}.pid`) : null;
    const argv = windows ? ["-c", 'echo $$ > "$HURA_SHELL_PID"; eval "$1"', "bash", text] : ["-c", text];
    const child = spawn(process.env.HURA_BASH || "bash", argv, {
      cwd: this.host.cwd,
      // A pager or a prompt for a password would wait on a terminal that is
      // not there; with no input, either gives up at once.
      env: {
        ...process.env,
        PAGER: "cat",
        GIT_PAGER: "cat",
        GIT_TERMINAL_PROMPT: "0",
        ...(pidFile ? { HURA_SHELL_PID: pidFile } : {}),
      },
      stdio: ["ignore", "pipe", "pipe"],
      // Its own process group, so stopping it stops what it started too. Not
      // on Windows, where it would also be given a console window of its own;
      // there `taskkill /T` stops the tree.
      detached: process.platform !== "win32",
      windowsHide: true,
    });
    const run = { child, stopped: false, late: false, pidFile };
    this.shells.set(uuid, run);
    this.append({ kind: "shell", uuid, command: text });
    this.changed();
    log(`${this.name}: running ${JSON.stringify(text)}`);
    child.stdout.setEncoding("utf8").on("data", (d) => output.add(d));
    child.stderr.setEncoding("utf8").on("data", (d) => output.add(d));
    const limit = setTimeout(() => {
      run.late = true;
      this.#stop(run);
    }, SHELL_TIME_MS);
    const ended = new Promise((resolve) => {
      child.on("error", (e) => {
        output.add(`${e.message}\n`);
        resolve(null);
      });
      child.on("close", (code) => resolve(code));
    });
    void ended.then(async (code) => {
      clearTimeout(limit);
      this.shells.delete(uuid);
      if (pidFile) fs.rm(pidFile, { force: true }, () => {});
      if (run.late) output.add(`\n[stopped after ${SHELL_TIME_MS / 60_000} minutes]`);
      const said = output.text();
      const exit = run.stopped || run.late ? null : code;
      this.append({ kind: "exited", uuid, output: said, code: exit, stopped: run.stopped, truncated: output.truncated });
      this.changed();
      try {
        await this.#running();
        const id = randomUUID();
        this.quiet.add(id);
        this.taking.add(id);
        this.inbox.push({
          type: "user",
          message: { role: "user", content: shellContext(text, said, exit, run.stopped) },
          parent_tool_use_id: null,
          origin: { kind: "human" },
          shouldQuery: false,
          uuid: id,
        });
      } catch (e) {
        log(`${this.name}: could not hand a command's output to Claude: ${e.message ?? e}`);
      }
    });
  }

  #stop(run) {
    if (run.child.exitCode !== null || run.child.signalCode !== null) return;
    run.stopped ||= !run.late;
    if (process.platform === "win32") {
      // Git Bash starts what a command runs so that Windows does not count it
      // as the command's: `taskkill /T` ends the shell and leaves a `sleep &`
      // running and holding its output, so the command never ends. Measured.
      // Git Bash's own `kill` reaches its process group, by the pid the shell
      // writes down as it starts, waited for when the stop comes first;
      // `taskkill` is for a shell that never got that far.
      const bash = process.env.HURA_BASH || "bash";
      const attempt = (tries) => {
        if (run.child.exitCode !== null || run.child.signalCode !== null) return;
        let pid = "";
        try {
          pid = fs.readFileSync(run.pidFile, "utf8").trim();
        } catch {
          // Not written yet.
        }
        let stop;
        if (/^\d+$/.test(pid)) {
          const group = `-- -${pid}`;
          stop = spawn(bash, ["-c", `kill -TERM ${group} 2>/dev/null; sleep 3; kill -KILL ${group} 2>/dev/null; true`], {
            stdio: "ignore",
            windowsHide: true,
          });
        } else if (tries < 40) {
          setTimeout(() => attempt(tries + 1), 50);
          return;
        } else {
          stop = spawn("taskkill", ["/T", "/F", "/PID", String(run.child.pid)], { stdio: "ignore", windowsHide: true });
        }
        stop.on("error", () => {});
      };
      attempt(0);
      return;
    }
    const group = (signal) => {
      try {
        process.kill(-run.child.pid, signal);
      } catch {
        // Gone already.
      }
    };
    group("SIGTERM");
    setTimeout(() => group("SIGKILL"), 3_000).unref();
  }

  async interrupt() {
    for (const run of this.shells.values()) this.#stop(run);
    await this.query?.interrupt();
  }

  async setMode(mode) {
    this.mode = mode;
    this.record.mode = mode;
    this.host.saveRegistry();
    if (this.query) await this.query.setPermissionMode(mode);
    this.changed();
  }

  async setModel(model) {
    this.model = model ?? null;
    this.record.model = this.model;
    this.host.saveRegistry();
    if (this.query) await this.query.setModel(model ?? undefined);
    this.changed();
  }

  /// `null` goes back to the model's default effort, which is what
  /// `applyFlagSettings` does with a cleared `effortLevel`.
  async setEffort(effort) {
    this.effort = effort ?? null;
    this.record.effort = this.effort;
    this.host.saveRegistry();
    if (this.query) await this.query.applyFlagSettings({ effortLevel: this.effort });
    this.changed();
  }

  end() {
    for (const run of this.shells.values()) this.#stop(run);
    for (const w of this.watchers) w.end();
    this.inbox?.close();
    this.query?.close();
  }
}

/// One connection from a client. Its first line says what it is: a watcher of
/// one conversation, which may then send it commands, or a single request.
class Client {
  constructor(host, socket) {
    this.host = host;
    this.socket = socket;
    this.conversation = null;
    socket.setNoDelay(true);
    socket.on("error", () => {});
    socket.on("close", () => this.conversation?.watchers.delete(this));
    const lines = readline.createInterface({ input: socket, crlfDelay: Infinity });
    // A client that goes away mid-line is the socket's business, handled above.
    lines.on("error", () => {});
    lines.on("line", (line) => {
      this.#line(line).catch((e) => this.send({ t: "error", message: String(e.message ?? e) }));
    });
  }

  send(frame) {
    if (!this.socket.destroyed) this.socket.write(JSON.stringify(frame) + "\n");
  }

  end() {
    this.socket.end();
  }

  async #line(line) {
    if (!line.trim()) return;
    const req = JSON.parse(line);
    const c = this.conversation;
    switch (req.op) {
      case "attach": {
        const target = this.host.conversations.get(req.conv);
        if (!target) throw new Error(`no conversation named ${req.conv}`);
        this.conversation = target;
        target.attach(this, Number(req.since) || 0, req.fetch_pictures === true);
        return;
      }
      case "list":
        return this.#reply({ names: this.host.names() });
      case "new":
        return this.#reply({
          name: this.host.open(undefined, req.fork ? { conv: String(req.fork), at: req.at ? String(req.at) : null } : null).name,
        });
      case "close":
        this.host.close(req.conv);
        return this.#reply({});
      case "tell": {
        const target = req.conv == null ? this.host.addressee() : this.host.conversations.get(req.conv);
        if (!target) throw new Error(`no conversation named ${req.conv}`);
        await target.send(String(req.text ?? ""));
        return this.#reply({});
      }
      // The review: the agent's tool calls, and a client's reading and
      // changing of the drafts. Without attaching, like `tell`.
      case "review-tool": {
        if (!this.host.review.on) throw new Error("this session is not reviewing a pull request");
        return this.#reply({ text: this.host.review.tool(String(req.tool), req.args ?? {}) });
      }
      case "review":
        return this.#reply({ review: this.host.review.view() });
      case "review-add": {
        if (!this.host.review.on) throw new Error("this session is not reviewing a pull request");
        return this.#reply({ draft: this.host.review.add(req.draft ?? {}, "you") });
      }
      case "review-edit":
        return this.#reply({ draft: this.host.review.update(String(req.id), req.patch ?? {}, "you") });
      case "review-published":
        return this.#reply({ draft: this.host.review.published(String(req.id), req.ref ?? null) });
      // A question about one draft: on its thread, and to the agent as a
      // message that says which draft and how to answer.
      // The pull request moved on: the agent is asked to look again.
      case "review-recheck": {
        if (!this.host.review.on) throw new Error("this session is not reviewing a pull request");
        const to = String(req.to ?? "");
        if (!/^[0-9a-f]{7,64}$/.test(to)) throw new Error(`\`${to}\` is not a commit`);
        const from = /^[0-9a-f]{7,64}$/.test(String(req.from ?? "")) ? String(req.from) : null;
        await this.host.reviewer().send(recheckMessage(from, to));
        return this.#reply({ draft: null });
      }
      case "review-handover": {
        await this.host.handOver();
        return this.#reply({ draft: null });
      }
      case "review-loop": {
        const round = await this.host.startLoop({
          base: typeof req.base === "string" && req.base ? req.base : null,
          rounds: req.rounds,
          budget: req.budget,
          severity: req.severity,
          auto: req.auto === true,
          model: req.model ?? null,
        });
        return this.#reply({ draft: null, round });
      }
      case "review-stop": {
        await this.host.stopLoop();
        return this.#reply({ draft: null });
      }
      case "review-round": {
        const round = await this.host.startRound({
          base: typeof req.base === "string" && req.base ? req.base : null,
          model: req.model ?? null,
        });
        return this.#reply({ draft: null, round });
      }
      case "review-ask": {
        const text = String(req.text ?? "");
        const d = this.host.review.reply(String(req.id), text, "you");
        await this.host.reviewer().send(askMessage(d, text));
        return this.#reply({ draft: d });
      }
      // Answer a request by its id alone, without attaching: what an answer
      // from a notification is, since it knows which request and nothing
      // else. Refused once the request has been answered from anywhere.
      case "decide": {
        const id = String(req.id);
        const target = holding(this.host.conversations.values(), id);
        if (!target) throw new Error("that question has already been answered");
        target.answer(id, req.decision ?? {});
        return this.#reply({});
      }
    }
    if (!c) throw new Error("attach to a conversation first");
    switch (req.op) {
      case "send":
        return c.send(String(req.text ?? ""), Array.isArray(req.files) ? req.files : []);
      case "interrupt":
        return c.interrupt();
      case "answer":
        return c.answer(String(req.id), req.decision ?? {});
      case "mode":
        return c.setMode(String(req.mode));
      case "model":
        return c.setModel(req.model ?? null);
      case "effort":
        return c.setEffort(req.effort ?? null);
      case "shell":
        return c.shell(req.command);
      // To this client alone: it asked, and nobody else is drawing it.
      case "picture":
        return this.send(c.picture(Number(req.seq), Number(req.index)));
      default:
        throw new Error(`unknown op ${req.op}`);
    }
  }

  #reply(body) {
    this.send({ t: "done", ...body });
    this.socket.end();
  }
}

function serve(args) {
  const host = new Host({ dir: HURA, cwd: args.cwd ?? "/sandbox/repo" });
  const port = Number(args.port ?? LISTEN);
  host.port = port;

  // The agent's own conversation, started with the task the first time
  // through. A restart finds it in the registry and leaves it be; it resumes
  // when it is next spoken to. One that was closed stays closed.
  if (host.fresh) {
    const agent = host.open(AGENT);
    // The model the session was started on, before the first turn starts a
    // query that would take the default. Saved, so a restart keeps it.
    if (args.model) {
      agent.model = args.model;
      agent.record.model = args.model;
      host.saveRegistry();
    }
    const task = args["task-file"] ? readTask(args["task-file"]) : "";
    const files = args["task-files"] ? readTaskFiles(args["task-files"]) : [];
    if (task || files.length) agent.send(task, files).catch((e) => log(`agent: ${e.stack ?? e}`));
  }

  const server = net.createServer((socket) => new Client(host, socket));
  server.on("error", (e) => {
    log(`cannot listen on ${port}: ${e.message}`);
    process.exit(1);
  });
  server.listen(port, "127.0.0.1", () => log(`listening on 127.0.0.1:${port}`));

  host.report();
  // Kept fresh while nothing happens, because a status file that has gone
  // quiet is how the poll tells a stopped host from an idle one.
  setInterval(() => host.report(), STATUS_HEARTBEAT_MS).unref();

  const stop = () => {
    for (const c of host.conversations.values()) c.end();
    process.exit(0);
  };
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
}

/// The files sent with the task, as a client sent a message's: none when
/// there is no file, which is every session started without any. Taken once:
/// the first message has them now, saved where it says.
function readTaskFiles(file) {
  try {
    const files = JSON.parse(fs.readFileSync(file, "utf8"));
    fs.rmSync(file, { force: true });
    return Array.isArray(files) ? files : [];
  } catch {
    return [];
  }
}

function readTask(file) {
  try {
    return fs.readFileSync(file, "utf8").trim();
  } catch {
    return "";
  }
}

/// A one-shot request to the running host, for the commands below `serve`.
function request(body, port = LISTEN) {
  return new Promise((resolve, reject) => {
    const socket = net.connect(port, "127.0.0.1");
    socket.on("error", (e) => reject(new Error(`hura-agent is not running: ${e.message}`)));
    // Settles nothing once a reply has: a promise is settled once.
    socket.on("close", () => reject(new Error("hura-agent closed the connection without answering")));
    socket.on("connect", () => {
      socket.write(JSON.stringify(body) + "\n");
      const lines = readline.createInterface({ input: socket });
      // The socket's errors are the socket's to report, above; readline
      // re-emits them, and an unheard one would end the process.
      lines.on("error", () => {});
      lines.once("line", (line) => {
        const reply = JSON.parse(line);
        socket.end();
        if (reply.t === "error") reject(new Error(reply.message));
        else resolve(reply);
      });
    });
  });
}

function readStdin() {
  return new Promise((resolve) => {
    let text = "";
    process.stdin.setEncoding("utf8");
    process.stdin.on("data", (chunk) => (text += chunk));
    process.stdin.on("end", () => resolve(text));
  });
}

function parseArgs(argv) {
  const args = { _: [] };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--")) args[a.slice(2)] = argv[++i];
    else args._.push(a);
  }
  return args;
}

async function main(argv) {
  const args = parseArgs(argv);
  const [command, name] = args._;
  switch (command) {
    case "serve":
      return serve(args);
    case "list":
      console.log(JSON.stringify((await request({ op: "list" })).names));
      return;
    // `hura-agent new [--fork NAME [--at UUID]]`: see `Host.open`.
    case "new":
      console.log((await request({ op: "new", ...(args.fork && { fork: args.fork, at: args.at }) })).name);
      return;
    case "close":
      await request({ op: "close", conv: name });
      return;
    case "send": {
      const text = (await readStdin()).trim();
      if (!text) throw new Error("nothing to send");
      await request({ op: "tell", conv: name, text });
      return;
    }
    // The review tools, for Claude Code to start; see `reviewMcp`.
    case "review-mcp":
      return reviewMcp();
    // `hura-agent review [OP]`, with the request's other fields as JSON on
    // stdin: `review` reads the drafts, `review edit` with `{"id", "patch"}`
    // changes one, and so on for add, ask and published.
    case "review": {
      const op = name ? `review-${name}` : "review";
      if (!["review", "review-add", "review-edit", "review-ask", "review-recheck", "review-published", "review-round", "review-handover", "review-loop", "review-stop"].includes(op)) {
        throw new Error("usage: hura-agent review [add|edit|ask|recheck|published|round|handover|loop|stop]");
      }
      const body = op === "review" ? {} : JSON.parse((await readStdin()).trim() || "{}");
      const reply = await request({ ...body, op });
      console.log(JSON.stringify(reply.review ?? reply.draft));
      return;
    }
    // `hura-agent answer ID`, with the decision as JSON on stdin:
    // `{"allow": true}`. On stdin for the reason `send` takes its text there.
    case "answer": {
      if (!name) throw new Error("usage: hura-agent answer ID");
      const decision = JSON.parse((await readStdin()).trim() || "{}");
      await request({ op: "decide", id: name, decision });
      return;
    }
    default:
      throw new Error("usage: hura-agent serve|list|new|close NAME|send [NAME]|answer ID|review [OP]|review-mcp");
  }
}

// Run when executed, not when a test imports the helpers above. Compared as
// real paths, because /usr/local/bin/hura-agent is a link to this file.
const invoked = process.argv[1] && fs.realpathSync(process.argv[1]) === fileURLToPath(import.meta.url);
if (invoked) {
  main(process.argv.slice(2)).catch((e) => {
    console.error(`hura-agent: ${e.message ?? e}`);
    process.exit(1);
  });
}
