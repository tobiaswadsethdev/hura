// hura-codex: Codex behind the same `query()` hura-agent drives Claude Code
// through.
//
// A chat session whose agent is Codex runs `codex app-server` in here, the
// JSON-RPC server Codex's own editor extensions use, and this module turns
// what it says into the Agent SDK's messages. So a conversation's transcript,
// its read receipts, its permission requests and its spend are the same
// things for both agents, and neither the window nor the phone has to know
// which one wrote a transcript to draw it. What is translated, and how, is in
// the pure functions below, which the tests exercise without a Codex.
//
// The shapes are the SDK's, not a superset of them: a command Codex runs is a
// `Bash` call, a patch it applies is an `Edit` or a `Write` per file, its plan
// is a `TodoWrite`, and a question it asks is an `AskUserQuestion`. A thing
// Codex does that has no Claude Code twin keeps its own name and is drawn as
// any unknown tool is.
//
// What does not carry over, said rather than faked: Codex has no slash
// commands to offer, no cost in dollars, and no plan mode of the kind Claude
// Code has. Its permission modes are mapped onto its approval policies, with
// Codex's own sandbox left off: the microVM is the boundary, as it is for
// Claude Code.

import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import fs from "node:fs";
import readline from "node:readline";

const CODEX = process.env.HURA_CODEX ?? "codex";

/// The mode a conversation starts in when none was chosen: Codex asks when it
/// judges it should, which is what Claude Code's `auto` is.
export const DEFAULT_MODE = "auto";

/// The approval policy each permission mode is, for Codex. `default` asks
/// before anything that is not plainly a read; `auto` and `acceptEdits` leave
/// it to the model to ask; `bypassPermissions` never asks. Plan mode has no
/// Codex twin and asks as `default` does.
export function approvalPolicy(mode) {
  switch (mode) {
    case "default":
    case "plan":
      return "untrusted";
    case "bypassPermissions":
    case "dontAsk":
      return "never";
    default:
      return "on-request";
  }
}

/// The rate-limit windows `rateLimits` in hura-agent knows, by how long they
/// are in minutes: a ChatGPT plan's five-hour and weekly windows.
const WINDOWS = { 300: "five_hour", 10080: "seven_day" };

/// Codex's rate-limit snapshot as the SDK's `rate_limit_event`, so the account
/// strip reads it as it reads Claude's. `null` when it says nothing about the
/// two windows the strip shows.
export function rateLimitEvent(snapshot) {
  const windows = {};
  for (const w of [snapshot?.primary, snapshot?.secondary]) {
    const key = w && WINDOWS[w.windowDurationMins];
    if (!key || typeof w.usedPercent !== "number") continue;
    windows[key] = { utilization: w.usedPercent / 100, resetsAt: w.resetsAt ?? null };
  }
  if (!Object.keys(windows).length) return null;
  return { type: "rate_limit_event", rate_limit_info: { unifiedWindows: windows }, uuid: randomUUID() };
}

/// How full the context is, from Codex's token count: the last request's
/// tokens against the model's window.
export function contextUsage(usage) {
  const max = usage?.modelContextWindow;
  const used = usage?.last?.totalTokens;
  if (!max || typeof used !== "number") return null;
  return { percentage: Math.min(100, Math.round((used / max) * 1000) / 10), rawMaxTokens: max, maxTokens: max };
}

/// A message's content as Codex's input: text as text, and a picture as a
/// data URL, which is how the SDK's base64 image block travels.
export function userInput(content) {
  if (typeof content === "string") return [{ type: "text", text: content, text_elements: [] }];
  const input = [];
  for (const block of content ?? []) {
    if (block?.type === "text" && block.text) {
      input.push({ type: "text", text: block.text, text_elements: [] });
    } else if (block?.type === "image" && block.source?.type === "base64") {
      input.push({ type: "image", url: `data:${block.source.media_type};base64,${block.source.data}` });
    }
  }
  return input;
}

/// The text of a message's content, for putting before a later one.
function contentText(content) {
  if (typeof content === "string") return content;
  return (content ?? [])
    .filter((b) => b?.type === "text")
    .map((b) => b.text)
    .join("\n");
}

/// The two sides of a unified diff, as the `old_string` and `new_string` of an
/// `Edit`: what the window draws a change from. Hunks are joined with a blank
/// line, since what lies between them is not in the diff.
export function diffSides(diff) {
  const old = [];
  const now = [];
  let hunks = 0;
  for (const line of String(diff ?? "").split("\n")) {
    if (line.startsWith("@@")) {
      if (hunks++) {
        old.push("");
        now.push("");
      }
      continue;
    }
    if (line.startsWith("---") || line.startsWith("+++") || line.startsWith("\\")) continue;
    const mark = line[0];
    const text = line.slice(1);
    if (mark === " ") {
      old.push(text);
      now.push(text);
    } else if (mark === "-") {
      old.push(text);
    } else if (mark === "+") {
      now.push(text);
    }
  }
  // A diff ends in a newline, which leaves an empty last line on both sides.
  return { old_string: old.join("\n"), new_string: now.join("\n") };
}

/// One change in a Codex patch as the Claude Code tool call that makes it.
export function changeCall(change) {
  const file = change.path;
  switch (change.kind?.type) {
    case "add":
      return { name: "Write", input: { file_path: file, content: diffSides(change.diff).new_string } };
    case "delete":
      return { name: "Delete", input: { file_path: file } };
    default: {
      const sides = diffSides(change.diff);
      const moved = change.kind?.move_path;
      return { name: "Edit", input: { file_path: file, ...sides, ...(moved ? { move_to: moved } : {}) } };
    }
  }
}

/// The tool calls a Codex item is, each with the id its result will carry.
/// Empty for an item that is not a tool call.
export function itemCalls(item) {
  switch (item.type) {
    case "commandExecution":
      return [{ id: item.id, name: "Bash", input: { command: item.command, ...(item.cwd ? { cwd: item.cwd } : {}) } }];
    case "fileChange":
      return (item.changes ?? []).map((c, i) => ({ id: callId(item.id, i), ...changeCall(c) }));
    case "mcpToolCall":
      return [{ id: item.id, name: `mcp__${item.server}__${item.tool}`, input: objectOf(item.arguments) }];
    case "dynamicToolCall":
      return [{ id: item.id, name: item.namespace ? `${item.namespace}__${item.tool}` : item.tool, input: objectOf(item.arguments) }];
    case "webSearch":
      return [{ id: item.id, name: "WebSearch", input: { query: item.query ?? "" } }];
    case "imageView":
      return [{ id: item.id, name: "Read", input: { file_path: item.path } }];
    case "collabAgentToolCall":
      return [
        {
          id: item.id,
          name: "Agent",
          input: { description: firstLine(item.prompt) || item.tool, prompt: item.prompt ?? "", subagent_type: "codex" },
        },
      ];
    default:
      return [];
  }
}

/// The id of a patch's `n`th file: one patch is one item, and one call per
/// file is what the window draws.
function callId(item, n) {
  return n ? `${item}#${n}` : item;
}

function objectOf(value) {
  return value && typeof value === "object" && !Array.isArray(value) ? value : { arguments: value ?? null };
}

function firstLine(text) {
  return String(text ?? "").split("\n")[0].slice(0, 80);
}

/// What a finished item's calls answered: one result per call, in the same
/// order as `itemCalls`.
export function itemResults(item) {
  switch (item.type) {
    case "commandExecution": {
      let text = item.aggregatedOutput ?? "";
      const failed = item.status === "failed" || item.status === "declined" || (item.exitCode ?? 0) !== 0;
      if (item.status === "declined") text = text || "The user declined this.";
      else if (item.exitCode) text = `${text}${text && !text.endsWith("\n") ? "\n" : ""}Exit code ${item.exitCode}`;
      return [{ id: item.id, text, isError: failed }];
    }
    case "fileChange": {
      const failed = item.status !== "completed";
      const text = item.status === "declined" ? "The user declined this." : failed ? "The patch was not applied." : "Done.";
      return (item.changes ?? []).map((_, i) => ({ id: callId(item.id, i), text, isError: failed }));
    }
    case "mcpToolCall": {
      if (item.error) return [{ id: item.id, text: item.error.message ?? "The tool failed.", isError: true }];
      const content = (item.result?.content ?? []).map((c) =>
        c?.type === "image" ? { type: "image", source: { type: "base64", media_type: c.mimeType, data: c.data } } : c,
      );
      return [{ id: item.id, content, isError: false }];
    }
    case "dynamicToolCall": {
      const content = (item.contentItems ?? []).map((c) =>
        c?.type === "inputText" ? { type: "text", text: c.text } : c?.type === "inputImage" ? { type: "text", text: c.imageUrl } : c,
      );
      return [{ id: item.id, content, isError: item.success === false }];
    }
    case "webSearch":
      return [{ id: item.id, text: "Searched.", isError: false }];
    case "imageView":
      return [{ id: item.id, text: "Viewed.", isError: false }];
    case "collabAgentToolCall": {
      const states = Object.values(item.agentsStates ?? {});
      const said = states.map((s) => s?.message).filter(Boolean).join("\n\n");
      return [{ id: item.id, text: said || "Done.", isError: item.status === "failed" }];
    }
    default:
      return [];
  }
}

/// Codex's plan as a `TodoWrite`, which the window draws as a checklist.
export function planCall(id, plan) {
  const status = { pending: "pending", inProgress: "in_progress", completed: "completed" };
  return {
    id,
    name: "TodoWrite",
    input: {
      todos: (plan ?? []).map((p) => ({ content: p.step, activeForm: p.step, status: status[p.status] ?? "pending" })),
    },
  };
}

/// The questions Codex asks as an `AskUserQuestion`'s input.
export function askInput(params) {
  return {
    questions: (params.questions ?? []).map((q) => ({
      question: q.question,
      header: q.header,
      multiSelect: false,
      options: (q.options ?? []).map((o) => ({ label: o.label, description: o.description })),
    })),
  };
}

/// The answers to those questions, as Codex takes them back: keyed by the
/// question's id where the window keys them by its text.
export function askAnswers(params, answers) {
  const out = {};
  for (const q of params.questions ?? []) {
    const said = answers?.[q.question];
    out[q.id] = { answers: typeof said === "string" && said ? said.split(", ") : [] };
  }
  return out;
}

/// How a permission result from `canUseTool` answers Codex.
export function decision(result) {
  if (result?.behavior !== "allow") return "decline";
  return result.updatedPermissions?.length ? "acceptForSession" : "accept";
}

/// The commands a Codex chat offers: `/review`, which is Codex's own review
/// mode rather than a prompt, and draws what it finds as a review's findings.
export const COMMANDS = [
  {
    name: "review",
    description: "Review the work against its base branch, or what you say after it",
    argumentHint: "[what to look at]",
  },
];

/// What `/review` asks Codex to look at: what is said after it, or, with
/// nothing, the work against the branch it started from, or the uncommitted
/// changes where that is not known. `null` for a message that is not one.
export function reviewTarget(content, base) {
  const text = contentText(content).trim();
  const m = /^\/review(?:\s+([\s\S]*))?$/.exec(text);
  if (!m) return null;
  const said = m[1]?.trim();
  if (said) return { type: "custom", instructions: said };
  return base ? { type: "baseBranch", branch: base } : { type: "uncommittedChanges" };
}

/// A finished Codex review, as text, read back into its parts: what it
/// concluded, and each finding with its priority, where it is and why.
/// Measured against Codex 0.179's:
///
///     <what it concluded>
///
///     Full review comments:      (or "Review comment:", for one)
///
///     - [P1] Include the first element ... — /repo/stats.py:3-4
///       Starting the loop at index `1` skips ...
///
/// Paths are made relative to `cwd`, as a review's findings name them.
export function parseReview(text, cwd) {
  const at = text.search(/^(?:Full review comments|Review comments?):\s*$/m);
  const explanation = (at < 0 ? text : text.slice(0, at)).trim();
  const findings = [];
  if (at >= 0) {
    let current = null;
    for (const line of text.slice(at).split("\n").slice(1)) {
      const head = /^- \[(P\d)\]\s+(.*?)\s+—\s+(.+?):(\d+)(?:-(\d+))?\s*$/.exec(line);
      if (head) {
        current = { category: head[1], summary: head[2], file: relativeTo(head[3], cwd), line: Number(head[4]), body: [] };
        findings.push(current);
      } else if (current && line.trim()) {
        current.body.push(line.trim());
      }
    }
  }
  return {
    explanation,
    findings: findings.map(({ body, ...f }) => ({ ...f, short_summary: f.summary, failure_scenario: body.join(" ") })),
  };
}

function relativeTo(file, cwd) {
  const root = cwd?.replace(/\/+$/, "");
  return root && file.startsWith(`${root}/`) ? file.slice(root.length + 1) : file;
}

/// A message's questions, which Codex asks without waiting for an answer, as
/// lines under it: they are answered by the next message, like any other.
export function withQuestions(text, questions) {
  if (!questions?.length) return text;
  const asked = questions.map((q) => {
    const options = q.options?.length ? ` (${q.options.join(" / ")})` : "";
    return `- **${q.title}**${options}`;
  });
  return [text?.trim(), asked.join("\n")].filter(Boolean).join("\n\n");
}

/// The `result` that ends a turn.
export function turnResult(turn, { uuid, text, queued, startedAt, now = Date.now() }) {
  const status = turn?.status;
  const subtype =
    status === "completed" ? "success" : status === "interrupted" ? "error_during_execution" : "error_turn_failed";
  return {
    type: "result",
    subtype,
    is_error: subtype !== "success",
    duration_ms: turn?.durationMs ?? (startedAt != null ? now - startedAt : null),
    num_turns: 1,
    result: text ?? "",
    user_message_uuids: uuid ? [uuid] : [],
    queued_turn_count: queued,
    uuid: randomUUID(),
  };
}

/// One `codex app-server`, speaking JSON-RPC over its stdio.
class Rpc {
  constructor(child, onNotify, onRequest) {
    this.child = child;
    this.next = 0;
    this.waiting = new Map();
    const lines = readline.createInterface({ input: child.stdout, crlfDelay: Infinity });
    lines.on("line", (line) => {
      let m;
      try {
        m = JSON.parse(line);
      } catch {
        return;
      }
      if (m.method && m.id !== undefined) onRequest(m);
      else if (m.method) onNotify(m);
      else if (this.waiting.has(m.id)) {
        const { resolve, reject } = this.waiting.get(m.id);
        this.waiting.delete(m.id);
        if (m.error) reject(new Error(m.error.message ?? JSON.stringify(m.error)));
        else resolve(m.result);
      }
    });
    child.on("exit", () => {
      for (const { reject } of this.waiting.values()) reject(new Error("Codex stopped."));
      this.waiting.clear();
    });
  }

  call(method, params) {
    return new Promise((resolve, reject) => {
      const id = ++this.next;
      this.waiting.set(id, { resolve, reject });
      this.#write({ id, method, params });
    });
  }

  notify(method, params) {
    this.#write(params === undefined ? { method } : { method, params });
  }

  reply(id, result) {
    this.#write({ id, result });
  }

  fail(id, message) {
    this.#write({ id, error: { code: -32601, message } });
  }

  #write(message) {
    if (this.child.stdin.writable) this.child.stdin.write(JSON.stringify(message) + "\n");
  }
}

/// A queue of messages for the conversation to read, ended once.
class Outbox {
  #items = [];
  #waiting = null;
  #ended = false;
  #error = null;

  push(msg) {
    if (this.#ended) return;
    if (this.#waiting) {
      const wake = this.#waiting;
      this.#waiting = null;
      wake.resolve({ value: msg, done: false });
    } else {
      this.#items.push(msg);
    }
  }

  end(error = null) {
    if (this.#ended) return;
    this.#ended = true;
    this.#error = error;
    if (this.#waiting) {
      const wake = this.#waiting;
      this.#waiting = null;
      if (error) wake.reject(error);
      else wake.resolve({ value: undefined, done: true });
    }
  }

  next() {
    if (this.#items.length) return Promise.resolve({ value: this.#items.shift(), done: false });
    if (this.#ended) return this.#error ? Promise.reject(this.#error) : Promise.resolve({ value: undefined, done: true });
    return new Promise((resolve, reject) => (this.#waiting = { resolve, reject }));
  }
}

/// A conversation with Codex, shaped as the SDK's `Query`: the messages as an
/// async iterator, and the controls hura-agent calls.
///
/// `options` is the one hura-agent builds for the SDK; what Codex can use of
/// it is used. `resume` is a Codex thread id, and so is `fork.session`; a new
/// thread's id is only known once Codex has made it, and is said through
/// `onSession`, so the conversation's record can name it for next time.
export function query({ prompt, options = {} }) {
  return new CodexQuery(prompt, options);
}

class CodexQuery {
  constructor(prompt, options) {
    this.options = options;
    this.prompt = prompt;
    this.out = new Outbox();
    this.mode = options.permissionMode ?? DEFAULT_MODE;
    this.model = options.model ?? null;
    this.effort = options.effort ?? null;
    this.thread = null;
    /// The turn running: `{id, uuid, startedAt, text}`.
    this.turn = null;
    /// Messages waiting for the turn before them to end.
    this.queue = [];
    /// What a `!` command printed, waiting to go in with the next message.
    this.context = [];
    this.calls = new Map();
    this.context_usage = null;
    this.asks = new Map();
    this.closed = false;
    this.ready = this.#start().catch((e) => {
      this.out.end(e);
      this.#kill();
    });
  }

  [Symbol.asyncIterator]() {
    return { next: () => this.out.next(), return: () => (this.close(), Promise.resolve({ value: undefined, done: true })) };
  }

  async #start() {
    const o = this.options;
    const child = spawn(o.pathToCodexExecutable ?? CODEX, ["app-server"], {
      cwd: o.cwd,
      env: o.env ?? process.env,
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.child = child;
    child.stderr.setEncoding("utf8").on("data", (d) => o.stderr?.(d));
    child.on("error", (e) => this.out.end(e));
    child.on("exit", (code, signal) => {
      if (!this.closed) this.out.end(new Error(`Codex stopped (${signal ?? `exit ${code}`}).`));
      else this.out.end();
    });
    this.rpc = new Rpc(
      child,
      (m) => this.#notified(m),
      (m) => this.#asked(m),
    );
    const hello = await this.rpc.call("initialize", {
      clientInfo: { name: "hura", title: "hura", version: "1" },
      capabilities: null,
    });
    this.rpc.notify("initialized");
    this.version = /\/(\d+\.\d+\.\d+)/.exec(hello?.userAgent ?? "")?.[1] ?? null;

    const settings = {
      cwd: o.cwd,
      approvalPolicy: approvalPolicy(this.mode),
      sandbox: "danger-full-access",
      ...(this.model ? { model: this.model } : {}),
    };
    let started;
    if (o.resume && o.forkSession) {
      const lastTurnId = o.resumeSessionAt ? lastTurnAt(o.forkTranscript, o.resumeSessionAt) : null;
      started = await this.rpc.call("thread/fork", { threadId: o.resume, ...(lastTurnId ? { lastTurnId } : {}), ...settings, excludeTurns: true });
      o.onSession?.(started.thread.id);
    } else if (o.resume) {
      started = await this.rpc.call("thread/resume", { threadId: o.resume, ...settings, excludeTurns: true });
    } else {
      started = await this.rpc.call("thread/start", settings);
      o.onSession?.(started.thread.id);
    }
    this.thread = started.thread.id;
    this.model = started.model ?? this.model;
    this.effort ??= started.reasoningEffort ?? null;
    this.out.push({
      type: "system",
      subtype: "init",
      session_id: this.thread,
      model: this.model,
      permissionMode: this.mode,
      effort: this.effort,
      codex_version: this.version,
      slash_commands: [],
      uuid: randomUUID(),
    });
    this.rpc
      .call("account/rateLimits/read", {})
      .then((r) => this.#limits(r?.rateLimits))
      .catch(() => {});
    void this.#read();
  }

  /// The conversation's messages, as they come: each one a turn, or queued
  /// behind the one running.
  async #read() {
    try {
      for await (const msg of this.prompt) {
        if (msg.shouldQuery === false) {
          // A `!` command's output: no turn of its own, but read with the next
          // message. Said to have been taken in, as Claude Code says it.
          this.context.push(contentText(msg.message?.content));
          this.out.push({ type: "result", subtype: "success", is_error: false, num_turns: 0, user_message_uuids: [msg.uuid], uuid: randomUUID() });
          continue;
        }
        this.queue.push(msg);
        if (!this.turn) await this.#begin();
      }
    } catch (e) {
      this.out.end(e);
    }
    // The conversation is over once its input ends and the turn running has.
    this.inputDone = true;
    if (!this.turn) this.close();
  }

  async #begin() {
    const msg = this.queue.shift();
    if (!msg) return;
    const input = userInput(msg.message?.content);
    if (this.context.length) {
      input.unshift({ type: "text", text: this.context.join("\n\n"), text_elements: [] });
      this.context = [];
    }
    this.turn = { id: null, uuid: msg.uuid, startedAt: Date.now(), text: "", msg };
    const review = reviewTarget(msg.message?.content, this.options.reviewBase);
    try {
      if (review) {
        // Codex's review mode, on this thread, as `/review` in its terminal.
        const r = await this.rpc.call("review/start", { threadId: this.thread, target: review });
        if (this.turn) this.turn.id ??= r?.turn?.id ?? null;
        return;
      }
      const r = await this.rpc.call("turn/start", {
        threadId: this.thread,
        input,
        clientUserMessageId: msg.uuid,
        approvalPolicy: approvalPolicy(this.mode),
        ...(this.model ? { model: this.model } : {}),
        ...(this.effort ? { effort: this.effort } : {}),
      });
      if (this.turn) this.turn.id ??= r?.turn?.id ?? null;
    } catch (e) {
      this.out.push({ type: "assistant", error: "unknown", message: { content: [{ type: "text", text: String(e.message ?? e) }] }, parent_tool_use_id: null, uuid: randomUUID() });
      this.#ended({ status: "failed" });
    }
  }

  #ended(turn) {
    const t = this.turn;
    this.turn = null;
    for (const a of this.asks.values()) a.abort.abort();
    this.asks.clear();
    this.out.push(turnResult(turn, { uuid: t?.uuid, text: t?.text, queued: this.queue.length, startedAt: t?.startedAt }));
    if (this.queue.length) void this.#begin();
    else {
      this.#state("idle");
      if (this.inputDone) this.close();
    }
  }

  #state(state) {
    this.out.push({ type: "system", subtype: "session_state_changed", state, uuid: randomUUID() });
  }

  #assistant(content, extra = {}) {
    this.out.push({
      type: "assistant",
      message: { id: extra.id ?? randomUUID(), role: "assistant", model: this.model, content },
      parent_tool_use_id: null,
      ...(this.context_usage ? { context_usage: { percentage: this.context_usage.percentage, raw_max_tokens: this.context_usage.rawMaxTokens } } : {}),
      uuid: randomUUID(),
      turn_id: this.turn?.id ?? null,
    });
  }

  #results(results) {
    if (!results.length) return;
    this.out.push({
      type: "user",
      message: {
        role: "user",
        content: results.map((r) => ({
          type: "tool_result",
          tool_use_id: r.id,
          content: r.content ?? r.text ?? "",
          is_error: r.isError,
        })),
      },
      parent_tool_use_id: null,
      uuid: randomUUID(),
    });
  }

  #stream(event) {
    this.out.push({ type: "stream_event", event, parent_tool_use_id: null, uuid: randomUUID() });
  }

  #limits(snapshot) {
    const ev = rateLimitEvent(snapshot);
    if (ev) this.out.push(ev);
  }

  #notified({ method, params }) {
    if (params?.threadId && this.thread && params.threadId !== this.thread) return;
    switch (method) {
      case "turn/started":
        if (this.turn) {
          this.turn.id = params.turn.id;
          // The read receipt: Codex has taken the message into a turn.
          const m = this.turn.msg;
          this.out.push({ type: "user", isReplay: true, uuid: m.uuid, message: m.message, parent_tool_use_id: null });
        }
        this.#state("running");
        break;
      case "turn/completed":
        if (this.turn) {
          if (params.turn?.error?.message && params.turn.status === "failed") {
            this.out.push({
              type: "assistant",
              error: "unknown",
              message: { content: [{ type: "text", text: params.turn.error.message }] },
              parent_tool_use_id: null,
              uuid: randomUUID(),
            });
          }
          this.#ended(params.turn);
        }
        break;
      case "item/started": {
        const item = params.item;
        if (item.type === "agentMessage") {
          this.#stream({ type: "message_start", message: { id: item.id } });
          this.#stream({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } });
        } else if (item.type === "reasoning") {
          this.#stream({ type: "message_start", message: { id: item.id } });
          this.#stream({ type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } });
        }
        const calls = itemCalls(item);
        // A web search and a picture viewed say what they were only once done.
        if (calls.length && item.type !== "webSearch") {
          for (const c of calls) this.calls.set(c.id, c);
          this.#assistant(calls.map((c) => ({ type: "tool_use", id: c.id, name: c.name, input: c.input })), { id: item.id });
        }
        break;
      }
      case "item/agentMessage/delta":
        this.#stream({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: params.delta } });
        break;
      case "item/reasoning/summaryTextDelta":
        this.#stream({ type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: params.delta } });
        break;
      case "item/completed": {
        const item = params.item;
        if (item.type === "agentMessage") {
          // After a review Codex says the whole of it again; the findings are
          // drawn already, so only what it concluded is said.
          let text = item.text;
          if (this.reviewed && text?.trim() === this.reviewed.text) {
            text = this.reviewed.explanation;
            this.reviewed = null;
          }
          text = withQuestions(text, item.questions);
          if (this.turn) this.turn.text = text;
          if (text?.trim()) this.#assistant([{ type: "text", text }], { id: item.id });
        } else if (item.type === "exitedReviewMode") {
          // A review's findings, as the ReportFindings call a Claude Code
          // review makes, so they are drawn as its are: numbered, each with
          // where it is and why.
          const { explanation, findings } = parseReview(item.review ?? "", this.options.cwd);
          this.reviewed = { text: (item.review ?? "").trim(), explanation };
          const id = item.id;
          this.#assistant([{ type: "tool_use", id, name: "ReportFindings", input: { findings } }], { id });
          this.#results([{ id, text: explanation || "Reviewed.", isError: false }]);
        } else if (item.type === "reasoning") {
          const said = (item.summary?.length ? item.summary : item.content ?? []).join("\n\n");
          if (said.trim()) this.#assistant([{ type: "thinking", thinking: said, signature: "" }], { id: item.id });
        } else if (item.type === "plan" && item.text?.trim()) {
          this.#assistant([{ type: "text", text: item.text }], { id: item.id });
        } else if (item.type === "contextCompaction") {
          this.out.push({ type: "system", subtype: "compact_boundary", uuid: randomUUID() });
        } else {
          const calls = itemCalls(item);
          const unseen = calls.filter((c) => !this.calls.has(c.id));
          if (unseen.length) this.#assistant(unseen.map((c) => ({ type: "tool_use", id: c.id, name: c.name, input: c.input })), { id: item.id });
          for (const c of calls) this.calls.delete(c.id);
          this.#results(itemResults(item));
        }
        break;
      }
      case "turn/plan/updated": {
        const call = planCall(`plan-${randomUUID()}`, params.plan);
        this.#assistant([{ type: "tool_use", id: call.id, name: call.name, input: call.input }]);
        this.#results([{ id: call.id, text: "Plan updated.", isError: false }]);
        break;
      }
      case "thread/tokenUsage/updated":
        this.context_usage = contextUsage(params.tokenUsage) ?? this.context_usage;
        break;
      case "account/rateLimits/updated":
        this.#limits(params.rateLimits);
        break;
      case "error":
        if (params.willRetry) this.options.stderr?.(`retrying: ${params.error?.message ?? ""}`);
        break;
      case "serverRequest/resolved": {
        // Answered some other way, or no longer wanted.
        const ask = this.asks.get(String(params.requestId));
        if (ask) {
          this.asks.delete(String(params.requestId));
          ask.abort.abort();
        }
        break;
      }
    }
  }

  /// A request from Codex: a permission or a question, put to whoever is
  /// watching through `canUseTool`, as Claude Code's are.
  async #asked({ id, method, params }) {
    const ask = this.options.canUseTool;
    const abort = new AbortController();
    this.asks.set(String(id), { abort });
    const put = (tool, input, opts = {}) =>
      ask(tool, input, { toolUseID: opts.id ?? params.itemId ?? String(id), signal: abort.signal, ...opts });
    try {
      switch (method) {
        case "item/commandExecution/requestApproval": {
          const call = this.calls.get(params.itemId);
          const input = { ...(call?.input ?? {}), command: params.command ?? call?.input?.command ?? "" };
          const r = await put("Bash", input, {
            id: params.approvalId ?? params.itemId,
            title: params.reason ?? undefined,
            decisionReason: params.reason ?? undefined,
            suggestions: [{ type: "codex", decision: "acceptForSession" }],
          });
          this.#state("running");
          return this.rpc.reply(id, { decision: decision(r) });
        }
        case "item/fileChange/requestApproval": {
          const call = this.calls.get(params.itemId) ?? { name: "Edit", input: {} };
          const r = await put(call.name, call.input, {
            title: params.reason ?? undefined,
            suggestions: [{ type: "codex", decision: "acceptForSession" }],
          });
          this.#state("running");
          return this.rpc.reply(id, { decision: decision(r) });
        }
        case "item/tool/requestUserInput": {
          const r = await put("AskUserQuestion", askInput(params));
          this.#state("running");
          const answers = r?.behavior === "allow" ? askAnswers(params, r.updatedInput?.answers) : {};
          return this.rpc.reply(id, { answers });
        }
        case "applyPatchApproval":
        case "execCommandApproval":
          return this.rpc.reply(id, { decision: "denied" });
        case "mcpServer/elicitation/request":
          return this.rpc.reply(id, { action: "decline", content: null });
        default:
          return this.rpc.fail(id, `hura does not answer ${method}`);
      }
    } catch (e) {
      this.rpc.fail(id, String(e.message ?? e));
    } finally {
      this.asks.delete(String(id));
    }
  }

  async interrupt() {
    await this.ready;
    if (this.turn?.id) await this.rpc.call("turn/interrupt", { threadId: this.thread, turnId: this.turn.id });
  }

  async setPermissionMode(mode) {
    this.mode = mode;
    this.out.push({ type: "system", subtype: "status", status: null, permissionMode: mode, uuid: randomUUID() });
  }

  async setModel(model) {
    this.model = model ?? null;
  }

  async applyFlagSettings(settings) {
    if ("effortLevel" in (settings ?? {})) this.effort = settings.effortLevel ?? null;
  }

  async supportedModels() {
    await this.ready;
    const r = await this.rpc.call("model/list", {});
    return (r?.data ?? [])
      .filter((m) => !m.hidden)
      .map((m) => ({
        value: m.model,
        displayName: m.displayName,
        description: m.description,
        resolvedModel: m.model,
        supportsEffort: (m.supportedReasoningEfforts ?? []).length > 0,
        supportedEffortLevels: (m.supportedReasoningEfforts ?? []).map((e) => e.reasoningEffort),
      }));
  }

  async supportedCommands() {
    return COMMANDS;
  }

  async getContextUsage() {
    if (!this.context_usage) throw new Error("not measured yet");
    return this.context_usage;
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    for (const a of this.asks.values()) a.abort.abort();
    this.#kill();
    this.out.end();
  }

  #kill() {
    try {
      this.child?.stdin.end();
      this.child?.kill();
    } catch {
      // Gone already.
    }
  }
}

/// The Codex turn an assistant message of a transcript belongs to, by the
/// message's uuid: what a fork "from here" carries over up to. Each assistant
/// message this module writes names its turn.
export function lastTurnAt(file, uuid) {
  if (!file) return null;
  let text;
  try {
    text = fs.readFileSync(file, "utf8");
  } catch {
    return null;
  }
  for (const line of text.split("\n")) {
    if (!line.includes(uuid)) continue;
    try {
      const msg = JSON.parse(line)?.ev?.msg;
      if (msg?.uuid === uuid && msg.turn_id) return msg.turn_id;
    } catch {
      // A line cut short.
    }
  }
  return null;
}
