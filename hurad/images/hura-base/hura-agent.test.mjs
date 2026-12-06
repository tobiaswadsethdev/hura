// The parts of hura-agent that decide something, tested without an SDK or a
// sandbox: `node --test hurad/images/hura-base/hura-agent.test.mjs`.

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  Host,
  Inbox,
  Output,
  UPLOAD_BYTES,
  attach,
  describeAsk,
  forkReceipt,
  holding,
  kept,
  lean,
  leanEntry,
  pictureIn,
  withoutPictures,
  namedCommands,
  nextName,
  permissionResult,
  plain,
  rateLimits,
  receipt,
  replayFrames,
  sessionStatus,
  shellContext,
  silent,
  slashCommands,
  uploadName,
  usagePayload,
  sessionOptions,
  Review,
  REVIEW_SERVER,
  REVIEW_TOOLS,
  askMessage,
  reviewOptions,
  reviewPath,
  recheckMessage,
  REVIEW_LIMITS,
  reviewLimits,
  limitMessage,
  readOnlyCommand,
  reviewerReads,
  fingerprint,
  fixMessage,
  reviewModel,
  LOOP_DEFAULTS,
  LOOP_CAPS,
  reviewerGuard,
  roundMessage,
  snapshot,
  forkPoint,
  REVIEWER_DENIED,
  LOCAL_REVIEW_PROMPT,
} from "./hura-agent.mjs";
import { execFileSync } from "node:child_process";
import { spawn } from "node:child_process";
import net from "node:net";
import { fileURLToPath } from "node:url";

/// A conversation as the aggregate functions see one.
function conversation(over = {}) {
  return {
    pending: new Map(),
    activity: "idle",
    tool: null,
    spend: {},
    activeAt: 0,
    model: null,
    modelName: null,
    version: null,
    context: null,
    ...over,
  };
}

test("the transcript keeps the conversation and leaves out the moments", () => {
  assert.equal(kept({ type: "assistant" }), true);
  assert.equal(kept({ type: "user" }), true);
  assert.equal(kept({ type: "result" }), true);
  assert.equal(kept({ type: "system", subtype: "init" }), true);
  assert.equal(kept({ type: "system", subtype: "compact_boundary" }), true);
  assert.equal(kept({ type: "stream_event" }), false);
  assert.equal(kept({ type: "tool_progress" }), false);
  assert.equal(kept({ type: "rate_limit_event" }), false);
  assert.equal(kept({ type: "system", subtype: "session_state_changed" }), false);
  assert.equal(kept({ type: "system", subtype: "status" }), false);
  // Something a newer SDK sends that this has never heard of is kept: a
  // transcript with an extra line is better than one with a hole.
  assert.equal(kept({ type: "something_new" }), true);
});

test("the inbox hands over what was pushed, in order, and ends when closed", async () => {
  const inbox = new Inbox();
  inbox.push(1);
  const it = inbox[Symbol.asyncIterator]();
  assert.deepEqual(await it.next(), { value: 1, done: false });
  const waiting = it.next();
  inbox.push(2);
  assert.deepEqual(await waiting, { value: 2, done: false });
  inbox.close();
  assert.deepEqual(await it.next(), { value: undefined, done: true });
  inbox.push(3);
  assert.deepEqual(await it.next(), { value: undefined, done: true });
});

test("a denial carries the reason, or says that you declined", () => {
  assert.deepEqual(permissionResult("Bash", {}, [], { allow: false, message: "use the test script" }), {
    behavior: "deny",
    message: "use the test script",
  });
  assert.equal(permissionResult("Bash", {}, [], { allow: false }).message, "The user declined this.");
});

test("an answered question goes back in the tool's own input", () => {
  const input = { questions: [{ question: "Which?" }] };
  const r = permissionResult("AskUserQuestion", input, [], { allow: true, answers: { "Which?": "This one" } });
  assert.deepEqual(r, { behavior: "allow", updatedInput: { ...input, answers: { "Which?": "This one" } } });
});

test("allowing always hands the SDK its own suggestions, and only then", () => {
  const suggestions = [{ type: "addRules", rules: [{ toolName: "Bash" }], behavior: "allow", destination: "session" }];
  const input = { command: "ls" };
  assert.deepEqual(permissionResult("Bash", input, suggestions, { allow: true }), {
    behavior: "allow",
    updatedInput: input,
  });
  assert.deepEqual(permissionResult("Bash", input, suggestions, { allow: true, always: true }), {
    behavior: "allow",
    updatedInput: input,
    updatedPermissions: suggestions,
  });
});

test("approving a plan can choose the mode it leaves for", () => {
  const r = permissionResult("ExitPlanMode", { plan: "p" }, [], { allow: true, mode: "acceptEdits" });
  assert.deepEqual(r.updatedPermissions, [{ type: "setMode", mode: "acceptEdits", destination: "session" }]);
});

test("waiting outranks working, and working outranks idle", () => {
  const now = 1_700_000_000_000;
  const idle = conversation();
  const working = conversation({ activity: "running", tool: "Bash" });
  const asking = conversation({
    pending: new Map([["t1", { request: { id: "t1", tool: "Edit" } }]]),
  });
  assert.deepEqual(sessionStatus([idle], now), { state: "idle", at: 1_700_000_000, detail: "" });
  assert.deepEqual(sessionStatus([idle, working], now), { state: "running", at: 1_700_000_000, detail: "Bash" });
  assert.deepEqual(sessionStatus([working, asking], now), {
    state: "waiting",
    at: 1_700_000_000,
    detail: "Edit",
    ask: "t1",
    prompt: "Edit",
  });
});

test("a request is described by what it would do", () => {
  assert.equal(describeAsk({ tool: "Bash", input: { command: "npm  test\n  -- --watch" } }), "Bash: npm test -- --watch");
  assert.equal(describeAsk({ tool: "Edit", input: { file_path: "/sandbox/repo/README.md" } }), "Edit: /sandbox/repo/README.md");
  assert.equal(describeAsk({ tool: "Bash", title: "Claude wants to run make", input: { command: "make" } }), "Claude wants to run make");
  assert.equal(describeAsk({ tool: "Mystery", input: {} }), "Mystery");
  assert.equal(describeAsk({ tool: "Bash", input: { command: "x".repeat(400) } }).length, 300);
});

test("a question is described in its own words, and a plan as one", () => {
  const q = (question) => ({ question, header: "h", options: [], multiSelect: false });
  assert.equal(
    describeAsk({ tool: "AskUserQuestion", input: { questions: [q("Which  database\nshould we use?")] } }),
    "Which database should we use?",
  );
  assert.equal(
    describeAsk({ tool: "AskUserQuestion", input: { questions: [q("Which database?"), q("Which port?"), q("Why?")] } }),
    "Which database? (+2 more)",
  );
  assert.equal(describeAsk({ tool: "AskUserQuestion", input: {} }), "Claude has a question for you");
  assert.equal(describeAsk({ tool: "ExitPlanMode", input: { plan: "# Plan\n..." } }), "Claude has a plan for you to review");
});

test("a request is found by its id in whichever conversation holds it", () => {
  const first = conversation({ pending: new Map([["t1", { request: { id: "t1", tool: "Edit" } }]]) });
  const second = conversation({ pending: new Map([["t2", { request: { id: "t2", tool: "Bash" } }]]) });
  assert.equal(holding([first, second], "t2"), second);
  assert.equal(holding([first, second], "t1"), first);
  assert.equal(holding([first, second], "gone"), null);
});

test("the usage file reads like a status line payload", () => {
  const older = conversation({ activeAt: 1, model: "claude-sonnet-5-5", spend: { cost: 0.5, added: 3 } });
  const newer = conversation({
    activeAt: 2,
    model: "claude-opus-5-5",
    version: "2.1.289",
    context: { percentage: 12, max: 1_000_000 },
    spend: { cost: 0.25, removed: 1 },
  });
  const payload = usagePayload([older, newer], { five_hour: { used: 40, resetsAt: 1_788_434_400 } });
  assert.equal(payload.cost.total_cost_usd, 0.75);
  assert.equal(payload.cost.total_lines_added, 3);
  assert.equal(payload.cost.total_lines_removed, 1);
  assert.equal(payload.model.id, "claude-opus-5-5");
  assert.equal(payload.version, "2.1.289");
  assert.deepEqual(payload.context_window, { used_percentage: 12, context_window_size: 1_000_000 });
  assert.deepEqual(payload.rate_limits, { five_hour: { used_percentage: 40, resets_at: 1_788_434_400 } });
});

test("rate limits come from the plan's rows or from the API's event", () => {
  const fromRows = rateLimits({
    type: "assistant",
    usage_report: {
      rate_limits: {
        limits: [
          { kind: "session", percent: 22, resets_at: "2026-10-07T18:00:00Z" },
          { kind: "weekly_all", percent: 5, resets_at: null },
          { kind: "weekly_scoped", percent: 9, resets_at: null },
        ],
      },
    },
  });
  assert.deepEqual(fromRows, {
    five_hour: { used: 22, resetsAt: Date.parse("2026-10-07T18:00:00Z") / 1000 },
    seven_day: { used: 5, resetsAt: null },
  });

  const fromEvent = rateLimits({
    type: "rate_limit_event",
    rate_limit_info: { status: "allowed", rateLimitType: "seven_day", utilization: 0.31, resetsAt: 1_788_434_400 },
  });
  assert.equal(Math.round(fromEvent.seven_day.used), 31);
  assert.equal(fromEvent.seven_day.resetsAt, 1_788_434_400);

  // What Claude Code 2.1.289 actually sends: both windows, under a key the
  // SDK's types leave out, and no `utilization` beside the type.
  const observed = rateLimits({
    type: "rate_limit_event",
    rate_limit_info: {
      status: "allowed",
      resetsAt: 1_791_393_600,
      rateLimitType: "five_hour",
      unifiedWindows: {
        five_hour: { utilization: 0.01, resetsAt: 1_791_393_600 },
        seven_day: { utilization: 0.11, resetsAt: 1_791_763_200 },
      },
    },
  });
  assert.deepEqual(observed, {
    five_hour: { used: 1, resetsAt: 1_791_393_600 },
    seven_day: { used: 11, resetsAt: 1_791_763_200 },
  });

  assert.deepEqual(rateLimits({ type: "assistant" }), {});
});

test("a new conversation takes the first free number", () => {
  assert.equal(nextName(["agent"]), "chat-1");
  assert.equal(nextName(["agent", "chat-1", "chat-3"]), "chat-2");
});

test("a long replay goes in frames a client can take, each saying where it ends", () => {
  const entry = (seq) => ({ seq, at: 0, ev: { kind: "prompt", text: "x".repeat(100) } });
  const entries = [1, 2, 3, 4, 5, 6].map(entry);
  const one = JSON.stringify(entry(1)).length;

  const frames = replayFrames(entries, 1, 6, one * 2);
  assert.deepEqual(
    frames.map((f) => [f.seq, f.entries.map((e) => e.seq)]),
    [
      [3, [2, 3]],
      [5, [4, 5]],
      [6, [6]],
    ],
  );

  // An entry bigger than a frame still goes, alone.
  assert.deepEqual(
    replayFrames(entries, 4, 6, 1).map((f) => f.entries.length),
    [1, 1],
  );

  // Nothing new is still a frame, which tells the client the seq.
  assert.deepEqual(replayFrames(entries, 6, 6), [{ t: "replay", seq: 6, entries: [] }]);
});

test("the transcript keeps a tool's result once, as the model saw it", () => {
  const picture = { type: "image", source: { type: "base64", media_type: "image/png", data: "AAAA" } };
  const msg = {
    type: "user",
    message: { content: [{ type: "tool_result", tool_use_id: "t1", content: [picture] }] },
    tool_use_result: { type: "image", file: { base64: "AAAA", type: "image/png" } },
  };
  const kept = lean(msg);
  assert.equal("tool_use_result" in kept, false);
  assert.deepEqual(kept.message, msg.message);
  // The SDK's own message is left as it was.
  assert.equal("tool_use_result" in msg, true);
  // A message without one is the same message.
  const plain = { type: "assistant", message: { content: [] } };
  assert.equal(lean(plain), plain);
  const prompt = { seq: 1, at: 0, ev: { kind: "prompt", text: "hi" } };
  assert.equal(leanEntry(prompt), prompt);
});

test("a transcript written with the copy in it is replayed without it", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-agent-test-"));
  new Host({ dir, cwd: dir }).open("agent");
  const msg = { type: "user", message: { content: [] }, tool_use_result: { file: { base64: "A".repeat(1000) } } };
  fs.appendFileSync(path.join(dir, "chat", "agent.jsonl"), JSON.stringify({ seq: 1, at: 0, ev: { kind: "sdk", msg } }) + "\n");
  const c = new Host({ dir, cwd: dir }).conversations.get("agent");
  const frames = [];
  c.attach({ send: (f) => frames.push(f), end() {} }, 0);
  const replayed = frames.find((f) => f.t === "replay").entries;
  assert.equal(replayed.length, 1);
  assert.deepEqual(replayed[0].ev.msg, { type: "user", message: { content: [] } });
});

/// A tool's answer with two screenshots in it, and a message of yours with a
/// picture and a file that is not one.
function withPictures() {
  const shot = (data) => ({ type: "image", source: { type: "base64", media_type: "image/png", data } });
  const result = {
    seq: 2,
    at: 0,
    ev: {
      kind: "sdk",
      msg: {
        type: "user",
        message: { content: [{ type: "tool_result", tool_use_id: "t1", content: [shot("AAAA"), { type: "text", text: "two" }, shot("BBBB")] }] },
      },
    },
  };
  const prompt = {
    seq: 1,
    at: 0,
    ev: {
      kind: "prompt",
      text: "look",
      uuid: "u1",
      files: [
        { name: "notes.txt", path: "/u/notes.txt", mime: "text/plain", size: 3 },
        { name: "a.jpg", path: "/u/a.jpg", mime: "image/jpeg", size: 3, data: "CCCC" },
      ],
    },
  };
  return { prompt, result };
}

test("a replay can leave a picture out and say how to ask for it", () => {
  const { prompt, result } = withPictures();
  const held = withoutPictures(result);
  const parts = held.ev.msg.message.content[0].content;
  assert.deepEqual(parts[0], { type: "image", source: { type: "held", media_type: "image/png", index: 0 } });
  assert.deepEqual(parts[1], { type: "text", text: "two" });
  assert.deepEqual(parts[2].source, { type: "held", media_type: "image/png", index: 1 });
  assert.doesNotMatch(JSON.stringify(held), /AAAA|BBBB/);
  // The transcript's own entry keeps its pictures.
  assert.equal(result.ev.msg.message.content[0].content[0].source.data, "AAAA");
  assert.deepEqual(pictureIn(result, 1), { mime: "image/png", data: "BBBB" });
  assert.equal(pictureIn(result, 2), null);

  const sent = withoutPictures(prompt).ev.files;
  assert.deepEqual(sent[0], prompt.ev.files[0], "a file that is not a picture is as it was");
  assert.deepEqual(sent[1], { name: "a.jpg", path: "/u/a.jpg", mime: "image/jpeg", size: 3, held: 0 });
  assert.deepEqual(pictureIn(prompt, 0), { mime: "image/jpeg", data: "CCCC" });

  // Nothing to leave out is the same entry, not a copy.
  const plain = { seq: 3, at: 0, ev: { kind: "sdk", msg: { type: "assistant", message: { content: [{ type: "text", text: "hi" }] } } } };
  assert.equal(withoutPictures(plain), plain);
});

test("a client that fetches pictures is replayed without them, and asks for one", () => {
  const { dir, c } = hostWithWatcher();
  const { prompt, result } = withPictures();
  c.append(prompt.ev);
  c.append(result.ev);
  const whole = [];
  c.attach({ send: (f) => whole.push(f), end() {} }, 0);
  assert.match(JSON.stringify(whole), /BBBB/, "one that does not say is sent them, as before");
  const lean = [];
  c.attach({ send: (f) => lean.push(f), end() {} }, 0, true);
  assert.doesNotMatch(JSON.stringify(lean.filter((f) => f.t === "replay")), /AAAA|BBBB|CCCC/);
  assert.deepEqual(c.picture(2, 1), { t: "picture", seq: 2, index: 1, picture: { mime: "image/png", data: "BBBB" } });
  assert.deepEqual(c.picture(1, 0).picture, { mime: "image/jpeg", data: "CCCC" });
  assert.equal(c.picture(9, 0).picture, null);
  // And after a restart, read back from the file, the same number is the same picture.
  const again = new Host({ dir, cwd: dir }).conversations.get("agent");
  assert.deepEqual(again.picture(2, 0).picture, { mime: "image/png", data: "AAAA" });
});

test("a sent file's name can only name a file in its own directory", () => {
  assert.equal(uploadName("../../etc/passwd"), "passwd");
  assert.equal(uploadName("C:\\Users\\me\\shot.png"), "shot.png");
  assert.equal(uploadName(".bashrc"), "bashrc");
  assert.equal(uploadName("a\nb.txt"), "ab.txt");
  assert.equal(uploadName(".."), "file");
  assert.equal(uploadName(undefined), "file");
});

test("a picture goes to the model and every file is named by where it was saved", () => {
  const png = Buffer.from("not really a png").toString("base64");
  const { saved, content } = attach(
    "what is wrong here?",
    [
      { name: "shot.png", mime: "image/png", data: png },
      { name: "shot.png", mime: "text/csv", data: Buffer.from("a,b").toString("base64") },
      { name: "icon.svg", mime: "image/svg+xml", data: Buffer.from("<svg/>").toString("base64") },
    ],
    "/sandbox/.hura/uploads/agent/u1",
  );
  // Joined the way the platform joins them: `\` on Windows, where Claude
  // Code reads a Windows path.
  const at = (name) => path.join("/sandbox/.hura/uploads/agent/u1", name);
  assert.deepEqual(
    saved.map((f) => f.path),
    [at("shot.png"), at("shot-2.png"), at("icon.svg")],
  );
  assert.equal(saved[1].bytes.toString(), "a,b");
  assert.equal(saved[0].data, png, "a picture the API takes is kept to draw");
  assert.equal(saved[2].data, null, "one it does not is a path");
  assert.equal(content.length, 2);
  assert.deepEqual(content[0], { type: "image", source: { type: "base64", media_type: "image/png", data: png } });
  assert.match(content[1].text, /^what is wrong here\?\n\nFiles sent with this message/);
  assert.ok(content[1].text.includes(`- ${at("shot-2.png")} (text/csv, 3 B)`), content[1].text);
});

test("files without words are still a message, and too many bytes are refused", () => {
  const { content } = attach("", [{ name: "a.txt", mime: "text/plain", data: "aGk=" }], "/u");
  assert.match(content.at(-1).text, /^Files sent with this message/);
  const big = Buffer.alloc(UPLOAD_BYTES + 1).toString("base64");
  assert.throws(() => attach("", [{ name: "big.bin", mime: "", data: big }], "/u"), /a message takes 10 MiB/);
});

test("a picture too large for an image block is only saved", () => {
  const big = Buffer.alloc(4 << 20).toString("base64");
  const { saved, content } = attach("", [{ name: "huge.png", mime: "image/png", data: big }], "/u");
  assert.equal(saved[0].data, null);
  assert.equal(content.length, 1);
});

test("a message is read when Claude Code acknowledges it, once", () => {
  const sent = new Map([["u1", "hi"]]);
  const read = new Set();
  const ack = { type: "user", isReplay: true, uuid: "u1", message: { role: "user", content: "hi" } };
  assert.equal(receipt(ack, sent, read), "u1");
  read.add("u1");
  assert.equal(receipt(ack, sent, read), null, "already read");
  assert.equal(receipt({ ...ack, uuid: "other" }, sent, read), null, "not one of ours");
  assert.equal(
    receipt({ ...ack, isReplay: undefined, uuid: "u2" }, new Map([["u2", "hi"]]), read),
    null,
    "not an acknowledgement",
  );
  assert.equal(receipt({ type: "assistant", isReplay: true, uuid: "u1" }, sent, new Set()), null);
});

test("a skill typed as a command is read when its subagent starts", () => {
  // As Claude Code 2.1.322 starts `/code-review xhigh`, typed: at once, where
  // the echo of the message comes only when the review is done.
  const started = {
    type: "system",
    subtype: "task_started",
    task_id: "ae6b318a1fae7c4e9",
    description: "/code-review",
    subagent_type: "general-purpose",
    is_backgrounded: false,
    task_type: "local_agent",
    prompt: "You are reviewing for recall",
    skip_transcript: true,
    ambient: true,
  };
  const sent = new Map([
    ["old", "/code-review high"],
    ["u1", "  /code-review xhigh"],
    ["u2", "/code-review"],
  ]);
  const read = new Set(["old"]);
  assert.equal(forkReceipt(started, sent, read), "u1", "the oldest unread one");
  read.add("u1");
  assert.equal(forkReceipt(started, sent, read), "u2");
  assert.equal(forkReceipt(started, new Map([["u3", "/code-reviewer"]]), new Set()), null, "another command");
  assert.equal(forkReceipt(started, new Map([["u3", "run /code-review"]]), new Set()), null, "not a command");
  // Started by the Skill tool, inside a turn whose message was read already.
  const unread = new Map([["u4", "/code-review"]]);
  assert.equal(forkReceipt({ ...started, tool_use_id: "toolu_1" }, unread, new Set()), null);
  // An Agent call's subagent, and a task that is no subagent.
  assert.equal(forkReceipt({ ...started, skip_transcript: undefined, ambient: undefined }, unread, new Set()), null);
  assert.equal(forkReceipt({ ...started, task_type: "local_bash" }, unread, new Set()), null);
  assert.equal(forkReceipt({ ...started, description: "/" }, new Map([["u5", "/"]]), new Set()), null);
  assert.equal(forkReceipt({ ...started, subtype: "task_notification" }, unread, new Set()), null);
});

test("slash commands are described once each, Claude Code's own winning a shared name", () => {
  const described = slashCommands([
    { name: "review", description: "Review a pull request", argumentHint: "<pr>", aliases: ["rv"] },
    { name: "compact", description: "a plugin's compact" },
    { name: "compact", description: "Compact the conversation", argumentHint: "", builtin: true },
    { name: "" },
    null,
  ]);
  assert.deepEqual(described, [
    { name: "review", description: "Review a pull request", argument_hint: "<pr>", aliases: ["rv"] },
    { name: "compact", description: "Compact the conversation", argument_hint: "", aliases: [] },
  ]);
  assert.deepEqual(slashCommands(["clear", "clear", 3, "__remote-workflow"]), [
    { name: "clear", description: "", argument_hint: "", aliases: [] },
  ]);
  assert.deepEqual(slashCommands(undefined), []);
});

test("init's bare names keep what was already known about each", () => {
  const known = slashCommands([{ name: "review", description: "Review a pull request", argumentHint: "<pr>" }]);
  assert.deepEqual(namedCommands(["review", "deploy"], known), [
    { name: "review", description: "Review a pull request", argument_hint: "<pr>", aliases: [] },
    { name: "deploy", description: "", argument_hint: "", aliases: [] },
  ]);
});

test("output is text: no colour codes, and a rewritten line as it ended", () => {
  assert.equal(plain("\x1b[31mred\x1b[0m and \x1b]0;title\x07plain"), "red and plain");
  assert.equal(plain("10%\r50%\r100%\r\ndone\r\n"), "100%\ndone\n");
});

test("long output keeps its start and its end", () => {
  const out = new Output(30);
  out.add("a".repeat(10));
  out.add("b".repeat(50));
  out.add("c".repeat(20));
  assert.ok(out.truncated);
  assert.equal(out.text(), `${"a".repeat(10)}\n[50 characters left out]\n${"c".repeat(20)}`);
  const short = new Output(30);
  short.add("ok\n");
  assert.equal(short.text(), "ok\n");
  assert.ok(!short.truncated);
});

test("Claude reads a ! command in Claude Code's own tags", () => {
  assert.equal(
    shellContext("ls", "a\nb\n", 0, false),
    "<bash-input>ls</bash-input>\n<bash-stdout>a\nb\n</bash-stdout><bash-stderr></bash-stderr>",
  );
  assert.match(shellContext("false", "", 1, false), /<bash-stderr>Exit code 1<\/bash-stderr>/);
  assert.match(shellContext("sleep 9", "", null, true), /Stopped before it finished/);
});

test("a running ! command is not Claude working, so no phone is told Claude finished", () => {
  const busy = conversation({ shells: new Map([["s", {}]]) });
  assert.equal(sessionStatus([conversation(), busy]).state, "idle");
});

/// A host in a directory of its own, with a watcher on its agent's
/// conversation that collects the frames it is sent.
function hostWithWatcher() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-agent-test-"));
  const host = new Host({ dir, cwd: dir });
  const c = host.open("agent");
  const frames = [];
  c.attach({ send: (f) => frames.push(f), end() {} }, 0);
  return { dir, host, c, frames };
}

/// The entry of `kind` once the conversation has one.
async function entryOf(c, kind) {
  for (let i = 0; i < 200; i++) {
    const e = c.entries.find((x) => x.ev.kind === kind);
    if (e) return e;
    await new Promise((r) => setTimeout(r, 25));
  }
  throw new Error(`no ${kind} entry`);
}

test("a ! command runs in the working copy and is kept with what it printed", async () => {
  const { dir, c, frames } = hostWithWatcher();
  await c.shell("  pwd; echo out; echo err >&2; exit 3  ");
  const started = c.entries.find((e) => e.ev.kind === "shell");
  assert.equal(started.ev.command, "pwd; echo out; echo err >&2; exit 3");
  assert.equal(frames.findLast((f) => f.t === "state").state.activity, "running");
  const exited = await entryOf(c, "exited");
  assert.equal(exited.ev.uuid, started.ev.uuid);
  assert.equal(exited.ev.code, 3);
  assert.equal(exited.ev.stopped, false);
  // Git Bash, on Windows, says where it is in its own spelling, `/c/...`.
  const here = process.platform === "win32" ? `/${path.basename(dir)}` : `^${fs.realpathSync(dir)}`;
  // stdout and stderr are two pipes, so where `err` lands among the rest is
  // a race (Windows has put it first); what is said on stdout is in order.
  assert.match(exited.ev.output.replace("err\n", ""), new RegExp(`${here}\nout\n`));
  assert.match(exited.ev.output, /err/);
  assert.equal(frames.findLast((f) => f.t === "state").state.activity, "idle");
  assert.equal(c.snapshot().shell, true);
  await assert.rejects(c.shell("   "), /nothing to run/);
});

test("stopping the turn stops a ! command and everything it started", async () => {
  const { c } = hostWithWatcher();
  await c.shell("sleep 30 & sleep 30; echo never");
  await c.interrupt();
  const exited = await entryOf(c, "exited");
  assert.equal(exited.ev.code, null);
  assert.equal(exited.ev.stopped, true);
  assert.doesNotMatch(exited.ev.output, /never/);
});

test("a ! command the host never saw end is ended when it starts again", () => {
  const { dir, c } = hostWithWatcher();
  c.append({ kind: "shell", uuid: "s1", command: "sleep 99" });
  const again = new Host({ dir, cwd: dir }).conversations.get("agent");
  const exited = again.entries.find((e) => e.ev.kind === "exited");
  assert.equal(exited.ev.uuid, "s1");
  assert.equal(exited.ev.code, null);
  assert.equal(new Host({ dir, cwd: dir }).conversations.get("agent").entries.filter((e) => e.ev.kind === "exited").length, 1);
});

test("the agent's conversation closes like any other, and stays closed after a restart", () => {
  const { dir, host } = hostWithWatcher();
  assert.equal(host.fresh, true);
  host.close("agent");
  assert.deepEqual(host.names(), []);
  const again = new Host({ dir, cwd: dir });
  assert.equal(again.fresh, false, "a restart is not a first start, so the task is not given again");
  assert.deepEqual(again.names(), []);
});

test("what is said to no one in particular goes to the agent, else the latest, else a new one", () => {
  const { host, c } = hostWithWatcher();
  const one = host.open("chat-1");
  const two = host.open("chat-2");
  assert.equal(host.addressee(), c);
  host.close("agent");
  one.activeAt = 2;
  two.activeAt = 1;
  assert.equal(host.addressee(), one);
  host.close("chat-1");
  host.close("chat-2");
  assert.equal(host.addressee().name, "chat-1");
  assert.deepEqual(host.names(), ["chat-1"]);
});

test("commands one conversation learns are offered by the others, and after a restart", () => {
  const { dir, host, c, frames } = hostWithWatcher();
  const other = host.open("chat-1");
  const commands = slashCommands([{ name: "review", description: "Review a pull request" }, { name: "doctor" }]);
  host.learnCommands(commands, new Set(["doctor"]));
  const offered = commands.slice(0, 1);
  assert.deepEqual(other.snapshot().slash_commands, offered, "not the terminal's own");
  assert.deepEqual(c.snapshot().commands, ["review"]);
  assert.deepEqual(frames.findLast((f) => f.t === "state").state.slash_commands, offered);
  const again = new Host({ dir, cwd: dir });
  assert.deepEqual(again.conversations.get("chat-1").snapshot().slash_commands, offered);
  // A restarted host still knows which are the terminal's, before init says.
  assert.deepEqual(again.learnCommands(commands), offered);
});

test("the empty turn after a ! command's output goes in is not kept", () => {
  const quiet = new Set(["q1"]);
  const result = { type: "result", subtype: "success", num_turns: 0, user_message_uuids: ["q1"] };
  assert.ok(silent(result, quiet));
  assert.ok(!silent({ ...result, user_message_uuids: ["q1", "p1"] }, quiet), "merged with a prompt of yours");
  assert.ok(!silent({ ...result, num_turns: 1 }, quiet));
  assert.ok(!silent({ type: "result", num_turns: 0 }, quiet));
  assert.ok(silent({ type: "result", num_turns: 0, user_message_uuid: "q1" }, quiet));
});

test("a fork carries on the parent's session under its own id, cut where asked", () => {
  assert.deepEqual(sessionOptions({ session: "a", resumable: false }), { sessionId: "a" });
  assert.deepEqual(sessionOptions({ session: "a", resumable: true }), { resume: "a" });
  assert.deepEqual(sessionOptions({ session: "b", resumable: false, fork: { session: "a", at: null } }), {
    resume: "a",
    forkSession: true,
    sessionId: "b",
  });
  assert.deepEqual(sessionOptions({ session: "b", resumable: false, fork: { session: "a", at: "m1" } }), {
    resume: "a",
    forkSession: true,
    sessionId: "b",
    resumeSessionAt: "m1",
  });
  // Once it has run, it is its own session, resumed as any other.
  assert.deepEqual(sessionOptions({ session: "b", resumable: true, fork: { session: "a", at: "m1" } }), { resume: "b" });
});

// ------------------------------------------------------------------ review

/// A session made to review a pull request: its `review.json`, and a clock.
function reviewing(lines = () => ({ head: "abc1234", excerpt: "let x = 1;" })) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-review-"));
  fs.writeFileSync(path.join(dir, "review.json"), JSON.stringify({ key: "!7", url: "https://x/pull/7" }));
  let t = 1000;
  return { dir, review: new Review(dir, { now: () => t++, lines }) };
}

test("a session not made to review has no review", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-review-"));
  assert.equal(new Review(dir).on, false);
});

test("the agent files drafts on lines and on the whole, and they are kept", () => {
  const { dir, review } = reviewing();
  assert.equal(review.on, true);
  assert.equal(
    review.tool("propose_comment", { path: "./src/a.rs", line: 4, end_line: 6, severity: "blocking", body: " Off by one. " }),
    "Filed d1 on src/a.rs:4-6.",
  );
  assert.equal(review.tool("propose_comment", { severity: "nit", body: "No tests for the retry." }), "Filed d2 on the whole pull request.");
  const [a, b] = review.drafts;
  assert.deepEqual(
    { path: a.path, line: a.line, end_line: a.end_line, side: a.side, body: a.body, origin: a.origin, head: a.head, excerpt: a.excerpt },
    { path: "src/a.rs", line: 4, end_line: 6, side: "new", body: "Off by one.", origin: "agent", head: "abc1234", excerpt: "let x = 1;" },
  );
  assert.equal(b.path, null);
  assert.equal(b.excerpt, null, "no lines to quote");

  const again = new Review(dir);
  assert.deepEqual(again.drafts, review.drafts);
  assert.equal(again.add({ body: "Mine." }, "you").id, "d3", "numbering carries on");
});

test("a draft's place is checked", () => {
  const { review } = reviewing();
  const refused = (input) => assert.throws(() => review.add({ body: "x", ...input }, "agent"));
  refused({ path: "../etc/passwd", line: 1 });
  refused({ path: "/abs", line: 1 });
  refused({ path: "a.rs" });
  refused({ line: 3 });
  refused({ path: "a.rs", line: 5, end_line: 4 });
  refused({ path: "a.rs", line: 0 });
  refused({ path: "a.rs", line: 1, side: "left" });
  refused({ path: "a.rs", line: 1, severity: "terrible" });
  assert.throws(() => review.add({ body: "  " }, "agent"), /something to say/);
  assert.equal(review.add({ path: "a.rs", line: 2, end_line: 2, body: "x" }, "agent").end_line, null, "one line is one line");
  assert.equal(review.drafts.length, 1);
  assert.deepEqual(reviewPath("a\\b.rs"), { path: "a/b.rs" });
});

test("your edits mark a draft edited, and only you dismiss one", () => {
  const { review } = reviewing();
  review.tool("propose_comment", { path: "a.rs", line: 1, severity: "risk", body: "Hmm." });
  review.tool("update_draft", { id: "d1", body: "Clearer.", state: "dismissed" });
  assert.equal(review.drafts[0].body, "Clearer.");
  assert.equal(review.drafts[0].state, "draft", "the agent cannot dismiss");
  assert.equal(review.drafts[0].edited, false, "the agent's own change");
  assert.throws(() => review.update("d1", { state: "dismissed" }, "agent"), /only you/);

  review.update("d1", { severity: "nit" }, "you");
  assert.equal(review.drafts[0].edited, true);
  review.update("d1", { state: "dismissed" }, "you");
  assert.equal(review.drafts[0].state, "dismissed");
  review.update("d1", { state: "draft" }, "you");
  review.published("d1", { id: "c-9" });
  assert.throws(() => review.update("d1", { body: "late" }, "you"), /on the pull request already/);
});

test("a question goes on the draft, and the message says how to answer", () => {
  const { review } = reviewing();
  review.tool("propose_comment", { path: "src/a.rs", line: 4, severity: "blocking", body: "Off by one.\nSee the loop." });
  const d = review.reply("d1", "Are you sure? The range is inclusive.", "you");
  assert.equal(
    askMessage(d, "Are you sure? The range is inclusive."),
    "About review draft d1 (src/a.rs:4, blocking):\n\n> Off by one.\n> See the loop.\n\nAre you sure? The range is inclusive.\n\nAnswer with reply_on_draft on d1, and update_draft if the answer changes it.",
  );
  review.tool("reply_on_draft", { id: "d1", text: "You are right, withdrawn." });
  assert.deepEqual(review.drafts[0].thread.map((t) => t.by), ["you", "agent"]);
  const listed = JSON.parse(review.tool("list_drafts"));
  assert.deepEqual(listed[0].thread, ["you: Are you sure? The range is inclusive.", "agent: You are right, withdrawn."]);
});

test("the summary keeps one verdict", () => {
  const { review } = reviewing();
  assert.throws(() => review.tool("summarize", { body: "ok", verdict: "lgtm" }), /verdict/);
  review.tool("summarize", { body: "Looks fine.", verdict: "comment" });
  review.tool("summarize", { body: "Two problems.", verdict: "request-changes" });
  assert.equal(review.view().summary.verdict, "request-changes");
  assert.equal(review.view().pull.key, "!7");
});

test("a review session's agent is given the tools and told how to use them", () => {
  const options = reviewOptions({ port: 47999, hura: "/sandbox/.hura" }, "/h/hura-agent.mjs");
  const server = options.mcpServers[REVIEW_SERVER];
  assert.deepEqual(server.args, ["/h/hura-agent.mjs", "review-mcp"]);
  assert.equal(server.env.HURA_AGENT_PORT, "47999");
  assert.match(options.systemPrompt.append, /propose_comment/);
  assert.equal(options.systemPrompt.preset, "claude_code");
});

test("a review's agent is held to its limits, the defaults unless its review.json says", () => {
  assert.deepEqual(reviewLimits(null), REVIEW_LIMITS);
  assert.deepEqual(reviewLimits({ limits: { turns: 12.5, budget: 0.5 } }), { turns: 13, budget: 0.5 });
  assert.deepEqual(reviewLimits({ limits: { turns: 0, budget: "lots" } }), REVIEW_LIMITS, "nonsense is the default");

  const options = reviewOptions({ port: 1, hura: "/h", review: { limits: { turns: 7, budget: 0.25 } } }, "/h/a.mjs");
  assert.equal(options.maxTurns, 7);
  assert.equal(options.maxBudgetUsd, 0.25);
  assert.equal(reviewOptions({ port: 1, hura: "/h" }, "/h/a.mjs").maxTurns, REVIEW_LIMITS.turns);
});

test("a review counts what its agent spent and says which limit stopped it", () => {
  const { dir, review } = reviewing();
  assert.equal(review.account({ cost: 0.4, subtype: "success", turns: 9 }), null);
  assert.equal(review.account({ cost: 0.3, subtype: "error_max_turns", turns: 60 }), "turns");
  assert.deepEqual(review.view().ended, { reason: "turns", turns: 60, at: 1000 });
  assert.ok(Math.abs(review.view().spent - 0.7) < 1e-9);

  const again = new Review(dir);
  assert.equal(again.ended.reason, "turns", "kept");
  assert.equal(again.account({ cost: 0.1, subtype: "error_max_budget_usd" }), "budget");
  assert.equal(again.account({ cost: -5, subtype: "success" }), null, "a turn that finishes clears it");
  assert.equal(again.ended, null);
  assert.ok(Math.abs(again.spent - 0.8) < 1e-9, "never less");
});

test("a review stopped by a limit says which, and how to go on", () => {
  assert.equal(
    limitMessage("turns", { turns: 60, budget: 2 }),
    "The review stopped after 60 turns. The drafts it filed are kept; send a message to go on.",
  );
  assert.match(limitMessage("budget", { turns: 60, budget: 2 }), /at its \$2\.00 budget/);
});

// ------------------------------------------------------------------ own work

test("a reviewer runs git that reads, through filters, and nothing else", () => {
  for (const ok of ["git diff a..b", "git show b:src/a.rs | head -50", "git log --oneline a..b | wc -l", "git grep -n retry b"]) {
    assert.equal(readOnlyCommand(ok), null, ok);
  }
  for (const no of [
    "rm -rf src",
    "git commit -m x",
    "git -c core.pager=sh log",
    "git diff a..b > out.txt",
    "git diff --output=x a..b",
    "git diff --ext-diff",
    "git grep -Ovim x",
    "git log; rm x",
    "git log && touch x",
    "git show $(rm x)",
    "git show `rm x`",
    "git diff | sh",
    "git log | xargs rm",
    "",
  ]) {
    assert.notEqual(readOnlyCommand(no), null, no);
  }
});

test("the reviewer's guard refuses editing and any other command, whatever the mode", async () => {
  const guard = reviewerGuard();
  const decision = async (tool_name, tool_input) => (await guard({ tool_name, tool_input })).hookSpecificOutput?.permissionDecision;
  assert.equal(await decision("Edit", { file_path: "a" }), "deny");
  assert.equal(await decision("Write", { file_path: "a" }), "deny");
  assert.equal(await decision("Bash", { command: "npm install" }), "deny");
  assert.equal(await decision("Bash", { command: "git diff a..b" }), undefined);
  assert.equal(await decision("Read", { file_path: "a" }), undefined);
});

test("a reviewer reads without being asked, and is asked about anything else", () => {
  assert.equal(reviewerReads("Read", { file_path: "src/a.rs" }), true);
  assert.equal(reviewerReads("Read", { file_path: "/etc/x" }, { blockedPath: "/etc/x" }), false);
  assert.equal(reviewerReads("Bash", { command: "git log --oneline" }), true);
  assert.equal(reviewerReads("Bash", { command: "curl example.com" }), false);
  assert.equal(reviewerReads("WebFetch", { url: "https://x" }), false);
});

test("only the reviewer of the session's own work is held to reading", () => {
  const host = { port: 1, hura: "/h", review: { limits: REVIEW_LIMITS } };
  const reviewer = reviewOptions(host, "/h/a.mjs", true);
  assert.deepEqual(reviewer.disallowedTools, REVIEWER_DENIED);
  assert.equal(reviewer.systemPrompt.append, LOCAL_REVIEW_PROMPT);
  assert.equal(reviewer.hooks.PreToolUse[0].onFailure, "block");
  assert.equal(reviewer.maxTurns, REVIEW_LIMITS.turns);
  const pull = reviewOptions(host, "/h/a.mjs");
  assert.equal(pull.hooks, undefined);
  assert.equal(pull.disallowedTools, undefined);
});

/// A repository with a base on `origin/main` and a branch with work on it.
function repository() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-own-"));
  const git = (...args) => execFileSync("git", args, { cwd: dir, encoding: "utf8" }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.email", "t@t");
  git("config", "user.name", "t");
  fs.writeFileSync(path.join(dir, "a.txt"), "one\n");
  git("add", "-A");
  git("commit", "-qm", "base");
  git("update-ref", "refs/remotes/origin/main", "HEAD");
  git("switch", "-qc", "work");
  fs.writeFileSync(path.join(dir, "a.txt"), "one\ntwo\n");
  git("commit", "-qam", "work");
  return { dir, git };
}

test("a snapshot is the working copy as a commit, untracked files too, and touches nothing", () => {
  const { dir, git } = repository();
  const clean = snapshot(dir);
  assert.equal(clean.snap, git("rev-parse", "HEAD"), "nothing changed: HEAD itself");

  fs.writeFileSync(path.join(dir, "a.txt"), "one\ntwo\nthree\n");
  fs.writeFileSync(path.join(dir, "new.txt"), "new\n");
  const status = git("status", "--porcelain");
  const { snap, tree } = snapshot(dir);
  assert.notEqual(snap, clean.snap);
  assert.notEqual(tree, clean.tree);
  assert.equal(git("rev-parse", `${snap}^`), git("rev-parse", "HEAD"), "on HEAD");
  assert.equal(git("show", `${snap}:new.txt`), "new");
  assert.equal(git("show", `${snap}:a.txt`), "one\ntwo\nthree");
  assert.equal(git("status", "--porcelain"), status, "the index and the files as they were");
  assert.equal(git("stash", "list"), "", "the stash untouched");
  assert.equal(snapshot(dir).tree, tree, "the same working copy, the same tree");

  assert.equal(forkPoint(dir, snap, "main"), git("rev-parse", "main"));
  assert.equal(forkPoint(dir, snap, null), git("rev-parse", "main"), "origin/main when there is no base");
});

test("rounds start, count their cost, end with their turn, and are kept", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-review-"));
  let t = 1;
  const review = new Review(dir, { now: () => t++, lines: ({ at }) => ({ head: at, excerpt: "x" }) });
  assert.equal(review.on, false);
  review.beLocal("main");
  assert.equal(review.on, true);
  assert.equal(review.for({ reviewer: true }), true);
  assert.equal(review.for({ name: "agent" }), false, "the session's agent does not review");

  const r1 = review.begin({ from: "base1", snap: "snap1", tree: "t1" });
  assert.throws(() => review.begin({ from: "snap1", snap: "snap2", tree: "t2" }), /round 1 is still going/);
  const d = review.add({ path: "a.txt", line: 2, body: "Why two?", severity: "risk" }, "agent");
  assert.equal(d.head, "snap1", "read at the round's commit");
  assert.equal(d.round, 1);
  assert.equal(review.tool("propose_comment", { body: "Tests?" }), "Filed d2 on the whole change.");
  review.account({ cost: 0.3, subtype: "success", turns: 12 });
  assert.equal(review.running, null);
  assert.deepEqual([r1.ended, r1.cost, r1.turns], ["done", 0.3, 12]);

  review.begin({ from: "snap1", snap: "snap2", tree: "t2" });
  review.interrupt();
  review.account({ cost: 0.16, subtype: "error_during_execution" });
  assert.deepEqual([review.rounds[1].ended, review.rounds[1].cost], ["interrupted", 0.16], "its cost, arriving after");
  const again = new Review(dir);
  assert.deepEqual(again.local, { base: "main" });
  assert.deepEqual(again.rounds.map((r) => r.ended), ["done", "interrupted"]);
  assert.throws(() => {
    const pr = fs.mkdtempSync(path.join(os.tmpdir(), "hura-review-"));
    fs.writeFileSync(path.join(pr, "review.json"), JSON.stringify({ key: "!7" }));
    new Review(pr).beLocal(null);
  }, /reviews a pull request/);
});

test("a round snapshots the working copy and starts the reviewer afresh on what changed", async () => {
  const { dir: cwd, git } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  host.review.beLocal("main");
  const reviewer = host.reviewer();
  assert.equal(reviewer.record.reviewer, true);
  assert.equal(host.review.for(host.open("agent").record), false);
  const told = [];
  reviewer.send = async (text) => void told.push(text);
  const first = reviewer.record.session;

  const r1 = await host.startRound();
  assert.equal(r1.from, git("rev-parse", "main"), "from where the branch left its base");
  assert.equal(r1.snap, git("rev-parse", "HEAD"));
  assert.equal(git("rev-parse", `refs/hura/review/${r1.snap}`), r1.snap, "kept from git's collecting");
  assert.notEqual(reviewer.record.session, first, "a Claude session of its own");
  assert.match(told[0], new RegExp(`git diff ${r1.from}\\.\\.${r1.snap}`));
  await assert.rejects(host.startRound(), /round 1 is still going/);

  host.review.account({ cost: 0.2, subtype: "success", turns: 3 });
  await assert.rejects(host.startRound(), /nothing has changed since round 1/);

  fs.writeFileSync(path.join(cwd, "b.txt"), "b\n");
  const r2 = await host.startRound();
  assert.equal(r2.from, r1.snap, "on what changed since the last round");
  assert.equal(git("show", `${r2.snap}:b.txt`), "b");
  assert.match(told[1], /round 2/);
  assert.equal(git("status", "--porcelain"), "?? b.txt", "the working copy as it was");
});

test("what was thrown away is refused when the reviewer raises it again, in other words or another severity", () => {
  const { review } = reviewing(() => ({ head: "abc", excerpt: "let  x = 1;" }));
  review.add({ path: "a.rs", line: 4, body: "Off by one.", severity: "blocking" }, "agent");
  review.add({ body: "No tests.", severity: "nit" }, "agent");
  review.update("d1", { state: "dismissed" }, "you");
  review.update("d2", { state: "dismissed" }, "you");
  assert.throws(
    () => review.tool("propose_comment", { path: "a.rs", line: 4, body: "This loop stops one short.", severity: "risk" }),
    /d1 said this about these lines, and it was thrown away/,
  );
  assert.throws(() => review.tool("propose_comment", { body: "no  tests." }), /d2 said this/);
  assert.equal(review.tool("propose_comment", { body: "Tests for the retry, though?" }), "Filed d3 on the whole pull request.");
  assert.equal(review.add({ path: "a.rs", line: 4, body: "Mine." }, "you").id, "d4", "yours are yours to make");
  assert.equal(fingerprint({ path: "a", excerpt: "x =\t1" }), fingerprint({ path: "a", excerpt: " x=1 " }));
});

test("kept drafts go to the agent once, and the reviewer says when the work has fixed one", () => {
  const { review } = reviewing();
  review.add({ path: "b.rs", line: 9, body: "Leaks the handle.", severity: "blocking" }, "agent");
  review.add({ path: "a.rs", line: 2, end_line: 3, body: "Name it.", severity: "nit" }, "agent");
  review.add({ body: "Wrong idea.", severity: "risk" }, "agent");
  review.update("d3", { state: "dismissed" }, "you");
  const list = review.toHandOver();
  assert.deepEqual(list.map((d) => d.id), ["d1", "d2"]);
  const said = fixMessage(list);
  assert.match(said, /^Here are 2 review comments on your work/);
  assert.ok(said.indexOf("a.rs") < said.indexOf("b.rs"), "by file");
  assert.match(said, /  lines 2-3: let x = 1; \(nit\)\n    Name it\./);
  review.handed(list);
  assert.throws(() => review.toHandOver(), /nothing kept to hand over/);

  review.tool("update_draft", { id: "d1", resolved: true });
  assert.ok(review.drafts[0].resolved);
  review.tool("update_draft", { id: "d1", resolved: false });
  assert.equal(review.drafts[0].resolved, null);
});

test("handing over goes to the session's agent, not to its reviewer, and only once it has gone", async () => {
  const { dir: cwd } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  await assert.rejects(host.handOver(), /only a review of the session's own work/);
  host.review.beLocal(null);
  const reviewer = host.reviewer();
  reviewer.send = async () => assert.fail("not to the reviewer");
  const agent = host.open("agent");
  host.review.add({ body: "Fix it.", severity: "risk" }, "agent");
  agent.send = async () => {
    throw new Error("the sandbox is gone");
  };
  await assert.rejects(host.handOver(), /the sandbox is gone/);
  assert.equal(host.review.drafts[0].handed, null, "not handed over");
  const told = [];
  agent.send = async (text) => void told.push(text);
  await host.handOver();
  assert.match(told[0], /Fix it\./);
  assert.ok(host.review.drafts[0].handed);
});

/// A review of the session's own work, for judging a loop: rounds are begun
/// and ended by hand.
function looping(options) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-loop-"));
  let t = 1;
  const review = new Review(dir, { now: () => t++, lines: () => ({ head: "h", excerpt: `line ${t}` }) });
  review.beLocal(null);
  review.startLoop(options);
  let n = 0;
  const round = (filed = [], { cost = 0.5, subtype = "success" } = {}) => {
    review.begin({ from: `s${n}`, snap: `s${++n}`, tree: `t${n}` });
    for (const f of filed) review.add({ path: "a", line: f.line ?? 1, severity: f.severity ?? "risk", body: f.body ?? "x" }, "agent");
    review.account({ cost, subtype, turns: 5 });
    return review.judge();
  };
  return { review, round };
}

test("a loop is held to its caps, whatever it asks for", () => {
  const { review } = looping({ rounds: 99, budget: 1e6, severity: "bogus", auto: "yes" });
  assert.deepEqual(
    [review.loop.rounds, review.loop.budget, review.loop.severity, review.loop.auto],
    [LOOP_CAPS.rounds, LOOP_CAPS.budget, LOOP_DEFAULTS.severity, false],
  );
  assert.throws(() => review.startLoop({}), /a loop is going already/);
});

test("a loop ends clean when nothing at its severity is left open", () => {
  const { review, round } = looping({ severity: "risk" });
  assert.deepEqual(round([{ severity: "nit" }, { severity: "question", line: 2 }]), { stop: "clean" }, "nits do not keep it going");
  assert.equal(review.loop.stopped, "clean");
  assert.deepEqual([review.loop.done, review.loop.spent], [1, 0.5], "what it came to");
  review.begin({ from: "s1", snap: "s9", tree: "t9" });
  review.account({ cost: 1, subtype: "success" });
  assert.deepEqual([review.loop.done, review.loop.spent], [1, 0.5], "a round after it is not the loop's");
  assert.equal(review.judge(), null, "judged once");
});

test("a loop waits on you, or on the agent when it goes by itself", () => {
  assert.deepEqual(looping({}).round([{ severity: "blocking" }]), { wait: "you" });
  const { review, round } = looping({ auto: true });
  assert.deepEqual(round([{ severity: "risk" }]), { wait: "agent" });
  assert.equal(review.loop.waiting, "agent");
});

test("a loop ends after its rounds, at its budget, and when a round is cut or interrupted", () => {
  const counted = looping({ rounds: 2 });
  assert.ok(counted.round([{ line: 1 }]).wait);
  assert.deepEqual(counted.round([{ line: 2 }]), { stop: "rounds" });

  const dear = looping({ budget: 1 });
  assert.ok(dear.round([{ line: 1 }], { cost: 0.6 }).wait);
  assert.ok(Math.abs(dear.review.remaining - 0.4) < 1e-9);
  assert.deepEqual(dear.round([{ line: 2 }], { cost: 0.4 }), { stop: "budget" });

  assert.deepEqual(looping({}).round([{ line: 1 }], { subtype: "error_max_turns" }), { stop: "cut" });

  const { review } = looping({});
  review.begin({ from: "a", snap: "b", tree: "c" });
  review.interrupt();
  assert.equal(review.loop.stopped, "interrupted");
});

test("a loop ends when a round only raises what was thrown away", () => {
  const { review, round } = looping({ rounds: 5 });
  assert.ok(round([{ line: 1, body: "Bad." }, { line: 2, severity: "blocking" }]).wait);
  review.update("d1", { state: "dismissed" }, "you");
  review.begin({ from: "s2", snap: "s3", tree: "t3" });
  review.lines = () => ({ head: "h", excerpt: review.drafts[0].excerpt });
  assert.throws(() => review.tool("propose_comment", { path: "a", line: 1, body: "Still bad.", severity: "risk" }));
  review.account({ cost: 0.1, subtype: "success" });
  assert.deepEqual(review.judge(), { stop: "repeating" });
});

test("a round's budget is no more than the loop has left, the agent's fixing counted too", () => {
  const { review, round } = looping({ budget: 2.5 });
  round([{ line: 1 }], { cost: 1.5 });
  review.chargeWork(0.5);
  assert.equal(reviewOptions({ port: 1, hura: "/h", review }, "/h/a.mjs").maxBudgetUsd, 0.5);
  review.chargeWork(0.5);
  assert.deepEqual(round([{ line: 2 }], { cost: 0.01 }), { stop: "budget" }, "spent on fixing");
});

test("what a round found still open is handed over again; what is with the agent since is not", () => {
  const { review, round } = looping({ rounds: 5 });
  round([{ line: 1 }]);
  review.handed(review.toHandOver());
  assert.throws(() => review.toHandOver(), /nothing kept/);
  round([]);
  assert.deepEqual(review.toHandOver().map((d) => d.id), ["d1"], "the round looked, and it was not fixed");
});

test("a loop that goes by itself: round, hand over, the agent's turn, round, until clean", async () => {
  const { dir: cwd } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  const agent = host.open("agent");
  const handed = [];
  agent.send = async (text) => void handed.push(text);
  host.review.beLocal("main");
  const reviewer = host.reviewer();
  const asked = [];
  reviewer.send = async (text) => void asked.push(text);

  await host.startLoop({ auto: true, rounds: 3 });
  host.review.add({ path: "a.txt", line: 2, body: "Two is wrong.", severity: "blocking" }, "agent");
  host.review.account({ cost: 0.3, subtype: "success" });
  await host.afterRound();
  assert.match(handed[0], /Two is wrong\./);
  assert.equal(host.review.loop.waiting, "agent");

  await host.workDone(reviewer);
  assert.equal(asked.length, 1, "the reviewer's own turn is not the work");
  fs.writeFileSync(path.join(cwd, "a.txt"), "one\n2\n");
  await host.workDone(agent);
  assert.equal(asked.length, 2);
  assert.match(asked[1], /round 2/);
  assert.equal(host.review.loop.waiting, null);

  host.review.tool("update_draft", { id: "d1", resolved: true });
  host.review.account({ cost: 0.2, subtype: "success" });
  await host.afterRound();
  assert.equal(host.review.loop.stopped, "clean");
  assert.equal(handed.length, 1);
});

test("a loop started after a round, on the same code, begins with that round's drafts", async () => {
  const { dir: cwd } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  const agent = host.open("agent");
  const handed = [];
  agent.send = async (text) => void handed.push(text);
  host.review.beLocal(null);
  const asked = [];
  host.reviewer().send = async (text) => void asked.push(text);

  await host.startRound();
  host.review.add({ path: "a.txt", line: 2, body: "Wrong.", severity: "blocking" }, "agent");
  host.review.account({ cost: 0.2, subtype: "success" });
  assert.equal(await host.startLoop({ auto: true }), null, "no round");
  assert.equal(asked.length, 1, "the reviewer not asked again");
  assert.match(handed[0], /Wrong\./);
  assert.equal(host.review.loop.waiting, "agent");
  assert.equal(host.review.loop.stopped, null);
});

test("a loop ends when the agent's turn changed nothing, and when you stop it", async () => {
  const { dir: cwd } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  const agent = host.open("agent");
  agent.send = async () => {};
  host.review.beLocal(null);
  host.reviewer().send = async () => {};

  await host.startLoop({ auto: true });
  host.review.add({ body: "Hm.", severity: "risk" }, "agent");
  host.review.account({ cost: 0.1, subtype: "success" });
  await host.afterRound();
  await host.workDone(agent);
  assert.equal(host.review.loop.stopped, "unchanged");

  assert.equal(await host.startLoop({}), null, "on the same code, from the last round's drafts");
  assert.equal(host.review.loop.waiting, "you");
  await host.stopLoop();
  fs.writeFileSync(path.join(cwd, "c.txt"), "c\n");
  await host.startLoop({});
  assert.ok(host.review.running);
  await host.stopLoop();
  assert.equal(host.review.loop.stopped, "stopped");
  assert.equal(host.review.rounds.at(-1).ended, "interrupted");
  const before = host.review.loop.spent;
  host.review.account({ cost: 0.25, subtype: "error_during_execution" });
  assert.equal(host.review.loop.spent, before + 0.25, "the stopped round's last turn, arriving after, is the loop's");
  assert.equal(host.review.rounds.at(-1).cost, 0.25);
});

test("the reviewer runs on the session's model and effort unless another is chosen", async () => {
  const { dir: cwd } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  const agent = host.open("agent");
  agent.model = "claude-sonnet-5-5";
  agent.effort = "high";
  agent.send = async () => {};
  host.review.beLocal(null);
  const reviewer = host.reviewer();
  reviewer.send = async () => {};

  const r1 = await host.startRound();
  assert.deepEqual([reviewer.model, reviewer.effort, r1.model], ["claude-sonnet-5-5", "high", "claude-sonnet-5-5"]);
  assert.equal(host.conversations.get("review").record.model, "claude-sonnet-5-5", "kept, for a restarted host");
  host.review.account({ cost: 0.1, subtype: "success" });

  fs.writeFileSync(path.join(cwd, "d.txt"), "d\n");
  const r2 = await host.startRound({ model: "haiku" });
  assert.deepEqual([reviewer.model, reviewer.effort, r2.model], ["haiku", null, "haiku"], "a chosen model at its own default effort");
  host.review.account({ cost: 0.1, subtype: "success" });

  fs.writeFileSync(path.join(cwd, "e.txt"), "e\n");
  await host.startLoop({ model: "opus", auto: true });
  assert.equal(host.review.loop.model, "opus");
  assert.equal(reviewer.model, "opus");

  assert.equal(reviewModel(""), null);
  assert.equal(reviewModel("claude-opus-5-5[1m]"), "claude-opus-5-5[1m]");
  assert.throws(() => reviewModel("opus; rm -rf /"), /not a model/);
  await assert.rejects(host.startRound({ model: "--dangerously" }), /not a model/);
});

test("a round after one cut short reviews from the last that finished", async () => {
  const { dir: cwd, git } = repository();
  const host = new Host({ dir: fs.mkdtempSync(path.join(os.tmpdir(), "hura-host-")), cwd });
  host.review.beLocal("main");
  const asked = [];
  host.reviewer().send = async (text) => void asked.push(text);

  const r1 = await host.startRound();
  host.review.account({ cost: 0.1, subtype: "success" });
  fs.writeFileSync(path.join(cwd, "median.txt"), "bug\n");
  await host.startRound();
  host.review.account({ cost: 0.1, subtype: "error_max_turns" });
  const r3 = await host.startRound();
  assert.equal(r3.from, r1.snap, "round 2 never read median.txt; round 3 does");
  host.review.account({ cost: 0.1, subtype: "success" });
  await assert.rejects(host.startRound(), /nothing has changed since round 3/);

  fs.writeFileSync(path.join(cwd, "more.txt"), "x\n");
  await host.startRound();
  await host.stopLoop();
  const r5 = await host.startRound();
  assert.equal(r5.from, r3.snap, "nor did the interrupted round 4");
  assert.equal(git("rev-parse", "HEAD"), r1.snap);
});

test("a round says what to review, what is open, and what is not to come back", () => {
  const first = roundMessage({ n: 1, from: "aaa", snap: "bbb", first: true });
  assert.match(first, /git diff aaa\.\.bbb/);
  assert.doesNotMatch(first, /Open:/);
  const later = roundMessage({
    n: 2,
    from: "bbb",
    snap: "ccc",
    first: false,
    open: [{ id: "d1", path: "a.txt", line: 2, end_line: null, severity: "risk", body: "Why two?\nMore." }],
    dismissed: [{ id: "d2", path: null, severity: "nit", body: "Tests?" }],
  });
  assert.match(later, /round 2/);
  assert.match(later, /resolved true/);
  assert.match(later, /git diff bbb\.\.ccc/);
  assert.match(later, /- d1 \(a\.txt:2, risk\): Why two\?$/m);
  assert.match(later, /not to be raised again[^]*- d2 \(the whole change, nit\): Tests\?/);
});

/// The MCP server as Claude Code runs it, against a stand-in host that
/// answers every tool call by echoing what it was asked.
test("the review tools speak MCP on stdio and hand each call to the host", async () => {
  const asked = [];
  const host = net.createServer((socket) => {
    socket.once("data", (chunk) => {
      const req = JSON.parse(chunk.toString().trim());
      asked.push(req);
      socket.end(JSON.stringify({ t: "done", text: `did ${req.tool}` }) + "\n");
    });
  });
  await new Promise((r) => host.listen(0, "127.0.0.1", r));
  const port = host.address().port;
  const file = fileURLToPath(new URL("./hura-agent.mjs", import.meta.url));
  const child = spawn(process.execPath, [file, "review-mcp"], { env: { ...process.env, HURA_AGENT_PORT: String(port) } });
  const answers = [];
  let buffer = "";
  const got = new Promise((resolve) => {
    child.stdout.on("data", (chunk) => {
      buffer += chunk;
      let at;
      while ((at = buffer.indexOf("\n")) >= 0) {
        answers.push(JSON.parse(buffer.slice(0, at)));
        buffer = buffer.slice(at + 1);
        if (answers.length === 3) resolve();
      }
    });
  });
  const say = (msg) => child.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...msg }) + "\n");
  say({ id: 1, method: "initialize", params: { protocolVersion: "2025-06-18" } });
  say({ method: "notifications/initialized" });
  say({ id: 2, method: "tools/list" });
  say({ id: 3, method: "tools/call", params: { name: "propose_comment", arguments: { severity: "nit", body: "x" } } });
  await got;
  child.kill();
  host.close();
  assert.equal(answers[0].result.serverInfo.name, "hura-review");
  assert.deepEqual(answers[1].result.tools.map((t) => t.name), REVIEW_TOOLS.map((t) => t.name));
  assert.deepEqual(answers[2].result.content, [{ type: "text", text: "did propose_comment" }]);
  assert.deepEqual(asked, [{ op: "review-tool", tool: "propose_comment", args: { severity: "nit", body: "x" } }]);
});

test("when the pull request moves, the agent is asked to bring its drafts along", () => {
  const said = recheckMessage("abc1234", "def5678");
  assert.match(said, /at `def5678` now/);
  assert.match(said, /git diff abc1234\.\.HEAD/);
  assert.match(said, /update_draft it with the same line/);
  assert.doesNotMatch(recheckMessage(null, "def5678"), /git diff/);
});
