// hura-codex's translation, and one conversation through it against a stand-in
// for `codex app-server`: `node --test hurad/images/hura-base/hura-codex.test.mjs`.

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  approvalPolicy,
  askAnswers,
  askInput,
  changeCall,
  contextUsage,
  decision,
  diffSides,
  itemCalls,
  itemResults,
  lastTurnAt,
  parseReview,
  planCall,
  query,
  rateLimitEvent,
  reviewTarget,
  turnResult,
  userInput,
  withQuestions,
} from "./hura-codex.mjs";
import { Inbox, permissionResult, rateLimits, silent } from "./hura-agent.mjs";

test("each permission mode is an approval policy", () => {
  assert.equal(approvalPolicy("default"), "untrusted");
  assert.equal(approvalPolicy("plan"), "untrusted");
  assert.equal(approvalPolicy("auto"), "on-request");
  assert.equal(approvalPolicy("acceptEdits"), "on-request");
  assert.equal(approvalPolicy(null), "on-request");
  assert.equal(approvalPolicy("bypassPermissions"), "never");
});

test("a unified diff becomes the two sides of an edit", () => {
  const diff = "--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n@@ -9 +9,2 @@\n nine\n+ten\n";
  assert.deepEqual(diffSides(diff), {
    old_string: "one\ntwo\nthree\n\nnine",
    new_string: "one\nTWO\nthree\n\nnine\nten",
  });
});

test("a patch's files are writes, edits and deletions", () => {
  assert.deepEqual(changeCall({ path: "/r/new.txt", kind: { type: "add" }, diff: "@@ -0,0 +1,2 @@\n+a\n+b\n" }), {
    name: "Write",
    input: { file_path: "/r/new.txt", content: "a\nb" },
  });
  assert.equal(changeCall({ path: "/r/gone", kind: { type: "delete" }, diff: "" }).name, "Delete");
  const moved = changeCall({ path: "/r/a", kind: { type: "update", move_path: "/r/b" }, diff: "@@\n-x\n+y\n" });
  assert.equal(moved.name, "Edit");
  assert.equal(moved.input.move_to, "/r/b");
});

test("items are the tool calls the window knows", () => {
  assert.deepEqual(itemCalls({ type: "commandExecution", id: "c1", command: "ls", cwd: "/r" }), [
    { id: "c1", name: "Bash", input: { command: "ls", cwd: "/r" } },
  ]);
  const patch = itemCalls({
    type: "fileChange",
    id: "p1",
    changes: [
      { path: "a", kind: { type: "update", move_path: null }, diff: "" },
      { path: "b", kind: { type: "add" }, diff: "" },
    ],
  });
  assert.deepEqual(
    patch.map((c) => [c.id, c.name]),
    [
      ["p1", "Edit"],
      ["p1#1", "Write"],
    ],
  );
  assert.equal(itemCalls({ type: "mcpToolCall", id: "m", server: "gh", tool: "issue", arguments: { n: 1 } })[0].name, "mcp__gh__issue");
  assert.deepEqual(itemCalls({ type: "agentMessage", id: "a", text: "hi" }), []);
});

test("a command's result says how it ended", () => {
  assert.deepEqual(itemResults({ type: "commandExecution", id: "c", aggregatedOutput: "ok\n", exitCode: 0, status: "completed" }), [
    { id: "c", text: "ok\n", isError: false },
  ]);
  const failed = itemResults({ type: "commandExecution", id: "c", aggregatedOutput: "no", exitCode: 2, status: "failed" })[0];
  assert.equal(failed.isError, true);
  assert.equal(failed.text, "no\nExit code 2");
  const declined = itemResults({ type: "commandExecution", id: "c", aggregatedOutput: null, exitCode: null, status: "declined" })[0];
  assert.deepEqual(declined, { id: "c", text: "The user declined this.", isError: true });
});

test("a plan is a checklist", () => {
  const call = planCall("p", [
    { step: "Read", status: "completed" },
    { step: "Write", status: "inProgress" },
    { step: "Test", status: "pending" },
  ]);
  assert.equal(call.name, "TodoWrite");
  assert.deepEqual(
    call.input.todos.map((t) => t.status),
    ["completed", "in_progress", "pending"],
  );
});

test("a question goes out as AskUserQuestion and its answers come back by id", () => {
  const params = {
    questions: [{ id: "q1", header: "Lib", question: "Which one?", isOther: false, isSecret: false, options: [{ label: "A", description: "a" }] }],
  };
  assert.deepEqual(askInput(params).questions[0], {
    question: "Which one?",
    header: "Lib",
    multiSelect: false,
    options: [{ label: "A", description: "a" }],
  });
  const allowed = permissionResult("AskUserQuestion", askInput(params), [], { allow: true, answers: { "Which one?": "A" } });
  assert.deepEqual(askAnswers(params, allowed.updatedInput.answers), { q1: { answers: ["A"] } });
});

test("an answer is Codex's decision", () => {
  assert.equal(decision({ behavior: "deny", message: "no" }), "decline");
  assert.equal(decision({ behavior: "allow", updatedInput: {} }), "accept");
  const always = permissionResult("Bash", {}, [{ type: "codex", decision: "acceptForSession" }], { allow: true, always: true });
  assert.equal(decision(always), "acceptForSession");
});

test("the plan's windows reach the account strip", () => {
  const ev = rateLimitEvent({
    primary: { usedPercent: 40, windowDurationMins: 300, resetsAt: 100 },
    secondary: { usedPercent: 10, windowDurationMins: 10080, resetsAt: 200 },
  });
  assert.deepEqual(rateLimits(ev), { five_hour: { used: 40, resetsAt: 100 }, seven_day: { used: 10, resetsAt: 200 } });
  assert.equal(rateLimitEvent({ primary: null, secondary: null }), null);
});

test("the context is the last request's tokens against the window", () => {
  assert.deepEqual(contextUsage({ last: { totalTokens: 25_000 }, modelContextWindow: 200_000 }), {
    percentage: 12.5,
    rawMaxTokens: 200_000,
    maxTokens: 200_000,
  });
  assert.equal(contextUsage({ last: { totalTokens: 1 }, modelContextWindow: null }), null);
});

test("a message's pictures go to Codex as data URLs", () => {
  assert.deepEqual(userInput("hi"), [{ type: "text", text: "hi", text_elements: [] }]);
  assert.deepEqual(userInput([{ type: "image", source: { type: "base64", media_type: "image/png", data: "AAA" } }]), [
    { type: "image", url: "data:image/png;base64,AAA" },
  ]);
});

test("a turn's end is a result the window draws", () => {
  assert.equal(turnResult({ status: "completed", durationMs: 5 }, { uuid: "u", queued: 0 }).subtype, "success");
  const stopped = turnResult({ status: "interrupted" }, { uuid: "u", queued: 1, startedAt: 0, now: 10 });
  assert.equal(stopped.subtype, "error_during_execution");
  assert.equal(stopped.duration_ms, 10);
  assert.equal(stopped.queued_turn_count, 1);
  assert.equal(turnResult({ status: "failed" }, {}).subtype, "error_turn_failed");
});

test("a fork finds the turn a message was in", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-codex-"));
  const file = path.join(dir, "agent.jsonl");
  fs.writeFileSync(file, JSON.stringify({ seq: 1, ev: { kind: "sdk", msg: { type: "assistant", uuid: "m1", turn_id: "t1" } } }) + "\n");
  assert.equal(lastTurnAt(file, "m1"), "t1");
  assert.equal(lastTurnAt(file, "m2"), null);
  assert.equal(lastTurnAt(path.join(dir, "none"), "m1"), null);
});

/// A stand-in `codex app-server`: a thread, a turn that runs a command it
/// asks about first, and an answer.
const FAKE = String.raw`#!/usr/bin/env node
const readline = require("node:readline");
const say = (m) => process.stdout.write(JSON.stringify(m) + "\n");
const T = "thread-1";
let asked = 0;
readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.method === "initialize") return say({ id: m.id, result: { userAgent: "hura/9.8.7 (Linux)" } });
  if (m.method === "thread/start") return say({ id: m.id, result: { thread: { id: T }, model: "gpt-x", reasoningEffort: "medium" } });
  if (m.method === "account/rateLimits/read") return say({ id: m.id, result: { rateLimits: { primary: { usedPercent: 5, windowDurationMins: 300, resetsAt: 1 } } } });
  if (m.method === "model/list") return say({ id: m.id, result: { data: [{ model: "gpt-x", displayName: "GPT-X", description: "d", hidden: false, supportedReasoningEfforts: [{ reasoningEffort: "low" }] }] } });
  if (m.method === "turn/start") {
    say({ id: m.id, result: { turn: { id: "turn-1", status: "inProgress" } } });
    say({ method: "turn/started", params: { threadId: T, turn: { id: "turn-1" } } });
    say({ method: "item/started", params: { threadId: T, item: { type: "commandExecution", id: "c1", command: "ls", cwd: "/r" } } });
    say({ id: 900 + ++asked, method: "item/commandExecution/requestApproval", params: { threadId: T, turnId: "turn-1", itemId: "c1", command: "ls" } });
    return;
  }
  if (m.id > 900 && m.result) {
    const ok = m.result.decision === "accept";
    say({ method: "item/completed", params: { threadId: T, item: { type: "commandExecution", id: "c1", command: "ls", aggregatedOutput: ok ? "a\n" : null, exitCode: ok ? 0 : null, status: ok ? "completed" : "declined" } } });
    say({ method: "item/started", params: { threadId: T, item: { type: "agentMessage", id: "a1", text: "" } } });
    say({ method: "item/agentMessage/delta", params: { threadId: T, itemId: "a1", delta: "Done" } });
    say({ method: "item/completed", params: { threadId: T, item: { type: "agentMessage", id: "a1", text: "Done" } } });
    say({ method: "thread/tokenUsage/updated", params: { threadId: T, tokenUsage: { last: { totalTokens: 10 }, modelContextWindow: 100 } } });
    say({ method: "turn/completed", params: { threadId: T, turn: { id: "turn-1", status: "completed", durationMs: 7 } } });
  }
});
`;

test("one conversation with Codex, as the SDK's messages", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hura-codex-"));
  const codex = path.join(dir, "codex");
  fs.writeFileSync(codex, FAKE, { mode: 0o755 });

  const inbox = new Inbox();
  let session = null;
  const asked = [];
  const q = query({
    prompt: inbox,
    options: {
      cwd: dir,
      pathToCodexExecutable: codex,
      onSession: (id) => (session = id),
      canUseTool: async (tool, input, opts) => {
        asked.push({ tool, input, id: opts.toolUseID });
        return permissionResult(tool, input, opts.suggestions, { allow: true });
      },
    },
  });
  inbox.push({ type: "user", message: { role: "user", content: "list" }, uuid: "u1" });
  // The output of a `!` command: no turn, and in with the next message.
  const quiet = new Set(["q1"]);

  const seen = [];
  let models = null;
  for await (const msg of q) {
    seen.push(msg);
    if (msg.type === "result" && msg.num_turns) {
      inbox.push({ type: "user", message: { role: "user", content: "out" }, uuid: "q1", shouldQuery: false });
    }
    if (msg.type === "result" && silent(msg, quiet)) {
      models = await q.supportedModels();
      break;
    }
  }
  assert.deepEqual(models, [
    { value: "gpt-x", displayName: "GPT-X", description: "d", resolvedModel: "gpt-x", supportsEffort: true, supportedEffortLevels: ["low"] },
  ]);

  assert.equal(session, "thread-1");
  const init = seen.find((m) => m.type === "system" && m.subtype === "init");
  assert.equal(init.model, "gpt-x");
  assert.equal(init.codex_version, "9.8.7");
  assert.deepEqual(asked, [{ tool: "Bash", input: { command: "ls", cwd: "/r" }, id: "c1" }]);

  const receipt = seen.find((m) => m.type === "user" && m.isReplay);
  assert.equal(receipt.uuid, "u1");
  const use = seen.find((m) => m.type === "assistant" && m.message.content[0]?.type === "tool_use");
  assert.equal(use.message.content[0].name, "Bash");
  assert.equal(use.turn_id, "turn-1");
  const result = seen.find((m) => m.type === "user" && m.message.content[0]?.type === "tool_result");
  assert.deepEqual(result.message.content[0], { type: "tool_result", tool_use_id: "c1", content: "a\n", is_error: false });
  const text = seen.find((m) => m.type === "assistant" && m.message.content[0]?.type === "text");
  assert.equal(text.message.content[0].text, "Done");
  assert.equal(text.message.id, "a1", "the streamed reply and the whole one are the same message");
  const end = seen.find((m) => m.type === "result" && m.num_turns);
  assert.equal(end.subtype, "success");
  assert.deepEqual(end.user_message_uuids, ["u1"]);
  assert.equal(end.duration_ms, 7);
  assert.ok(seen.some((m) => m.type === "rate_limit_event"));
  assert.ok(seen.some((m) => m.type === "stream_event" && m.event.delta?.text === "Done"));

});

/// Codex 0.179's review of a change to stats.py, as `exitedReviewMode` said it.
const REVIEW = `The rewritten average function produces incorrect results by skipping the first element. The new percent function has no apparent correctness issues.

Full review comments:

- [P1] Include the first element when calculating the average — /tmp/codex-review/repo/stats.py:3-4
  Starting the loop at index \`1\` skips the first element while still dividing by the full length.
  Restore \`sum(xs)\`.

- [P2] Preserve support for non-indexable collections in average — /tmp/codex-review/repo/stats.py:4-4
  The original implementation accepted sized iterables such as sets.`;

test("a Codex review is read back into its findings", () => {
  const { explanation, findings } = parseReview(REVIEW, "/tmp/codex-review/repo");
  assert.match(explanation, /^The rewritten average function/);
  assert.ok(!explanation.includes("Full review comments"));
  assert.deepEqual(findings[0], {
    category: "P1",
    summary: "Include the first element when calculating the average",
    short_summary: "Include the first element when calculating the average",
    file: "stats.py",
    line: 3,
    failure_scenario: "Starting the loop at index `1` skips the first element while still dividing by the full length. Restore `sum(xs)`.",
  });
  assert.equal(findings[1].category, "P2");
  assert.equal(findings[1].line, 4);
  // One finding is "Review comment:", measured in a sandbox.
  const one = parseReview(
    "The average omits the first element.\n\nReview comment:\n\n- [P1] Include the first element when calculating the average — /sandbox/repo/stats.py:3-3\n  Starting the range at `1` skips `xs[0]`.",
    "/sandbox/repo",
  );
  assert.equal(one.explanation, "The average omits the first element.");
  assert.deepEqual(
    one.findings.map((f) => [f.file, f.line, f.category]),
    [["stats.py", 3, "P1"]],
  );
  // A review that found nothing has no list.
  assert.deepEqual(parseReview("Looks correct.", "/r"), { explanation: "Looks correct.", findings: [] });
});

test("/review is Codex's review mode, of the branch or of what is said", () => {
  assert.deepEqual(reviewTarget("/review", "main"), { type: "baseBranch", branch: "main" });
  assert.deepEqual(reviewTarget("/review", null), { type: "uncommittedChanges" });
  assert.deepEqual(reviewTarget("/review  the error handling ", "main"), { type: "custom", instructions: "the error handling" });
  assert.equal(reviewTarget("please /review this", "main"), null);
  assert.equal(reviewTarget("/reviewer", "main"), null);
});

test("a message's questions are said under it", () => {
  assert.equal(withQuestions("Done.", null), "Done.");
  assert.equal(
    withQuestions("Done.", [{ title: "Push it?", options: ["Yes", "No"] }, { title: "Anything else?", options: null }]),
    "Done.\n\n- **Push it?** (Yes / No)\n- **Anything else?**",
  );
});
