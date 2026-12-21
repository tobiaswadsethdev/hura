// A transcript's items, drawn.
//
// Text is markdown. Thinking is the model's own summary of its reasoning,
// folded away because it is there to be looked at when something went wrong
// rather than read every time. A tool call is one card: what it was asked to
// do in its header, and what came back underneath, open when the answer is
// the point (an edit's diff, a plan, the todo list) and closed when it is a
// file the agent read for its own benefit. A `!` command you ran is a card
// too, open, since its output is why it was run. The steps between two things
// Claude said are one row that says what they came to, shut until opened --
// see `group` in transcript.ts.
//
// A row a search led to is marked, and brought into view once it is drawn:
// see `Found`.

import { createContext, Fragment, memo, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";

import { useContextMenu } from "../ContextMenu";
import { baseName, Downloader, downloadItems, pathsIn } from "../Download";
import { Fold, lessMotion, scrollParent, slide } from "../Fold";
import type { ChatFile } from "../gen/ChatFile";
import {
  Agent,
  Attach,
  Chosen,
  Close,
  Delivered,
  Download,
  Edit,
  Ports,
  Read,
  Thought,
  ToolEdit,
  ToolFindings,
  ToolOther,
  ToolRead,
  ToolRun,
  ToolSearch,
  ToolTodo,
  Twisty,
  Working,
} from "../icons";
import { AgentMark, agentOf } from "../agents";
import { Markdown } from "../Markdown";
import { leadingCommand } from "./commands";
import { farFromFoot } from "./smooth";
import { since, Ticking, useNow } from "./elapsed";
import { type Item, type Located, type ToolCall, type ToolResult, TYPED_SKILL } from "./transcript";
import { ChatImage, sentPicture } from "./pictures";

/// Where the working copy is in the sandbox. Paths under it are shown relative
/// to it, which is how the file tree and the git pane show them.
const REPO = "/sandbox/repo/";

export function relative(path: unknown): string {
  const p = typeof path === "string" ? path : "";
  return p.startsWith(REPO) ? p.slice(REPO.length) : p;
}

const str = (v: unknown): string => (typeof v === "string" ? v : v === undefined ? "" : JSON.stringify(v));

/// A tool call in a few words: what kind of thing, and what it was done to.
/// What a tool call did, as its row says it: a verb, then what it did it to.
/// `title` is the row's tooltip, when that is not the subject again. `prose`
/// is a subject that is words rather than a path or a command, set as the
/// verb is. `task` is the task a TaskUpdate was about, which it names only by
/// its id.
export function describe(
  name: string,
  input: Record<string, unknown>,
  task?: string,
): { verb: string; subject: string; title?: string; prose?: boolean } {
  switch (name) {
    case "Bash": {
      // Claude Code's description of a command is a sentence with its own
      // verb ("Run the search tests"), so it is the whole label, and "Run"
      // before it said it twice. The command is the tooltip, and the body.
      const description = str(input.description);
      return description
        ? { verb: description, subject: "", title: str(input.command) }
        : { verb: "Run", subject: str(input.command) };
    }
    case "Read":
      return { verb: "Read", subject: relative(input.file_path) };
    case "Edit":
    case "MultiEdit":
      return { verb: "Edit", subject: relative(input.file_path) };
    case "Write":
      return { verb: "Write", subject: relative(input.file_path) };
    case "NotebookEdit":
      return { verb: "Edit", subject: relative(input.notebook_path) };
    case "Grep":
      return { verb: "Search", subject: `${str(input.pattern)}${input.path ? ` in ${relative(input.path)}` : ""}` };
    case "Glob":
      return { verb: "Find", subject: str(input.pattern) };
    case "WebFetch":
      return { verb: "Fetch", subject: str(input.url) };
    case "WebSearch":
      return { verb: "Search the web", subject: str(input.query) };
    case "TodoWrite":
      return { verb: "Plan", subject: "" };
    case "TaskCreate":
      return { verb: "Add task", subject: str(input.subject), prose: true };
    case "TaskUpdate":
      return {
        verb:
          input.status === "in_progress"
            ? "Start"
            : input.status === "completed"
              ? "Finish"
              : input.status === "deleted"
                ? "Drop"
                : "Update task",
        subject: str(input.subject) || task || `#${str(input.taskId)}`,
        prose: true,
      };
    case "Task":
    case "Agent":
      return { verb: str(input.subagent_type) || "Agent", subject: str(input.description) };
    case "ExitPlanMode":
      return { verb: "Plan", subject: "ready for review" };
    case "AskUserQuestion":
      return { verb: "Asked", subject: "" };
    case "Skill":
      return { verb: "Skill", subject: str(input.skill) };
    case "ReportFindings": {
      const n = findingsOf(input).length;
      return { verb: "Review", subject: n === 0 ? "no findings" : n === 1 ? "1 finding" : `${n} findings` };
    }
  }
  if (name.startsWith("mcp__")) {
    const [, server, tool] = name.split("__");
    return { verb: server ?? name, subject: tool ?? "" };
  }
  return { verb: name, subject: "" };
}

/// Lines added and removed between two texts, with the unchanged ones between
/// them, by longest common subsequence. Quadratic, which is why a large edit
/// falls back to all of one then all of the other: an agent's edit is a
/// handful of lines, and one that is not reads as a rewrite anyway.
type Line = { sign: " " | "-" | "+"; text: string };
export function diffLines(before: string, after: string): Line[] {
  // A text ending in a newline is that many lines, not one more empty one.
  const lines = (text: string) => (text === "" ? [] : text.replace(/\n$/, "").split("\n"));
  const a = lines(before);
  const b = lines(after);
  if (a.length * b.length > 90_000) {
    return [...a.map((text) => ({ sign: "-" as const, text })), ...b.map((text) => ({ sign: "+" as const, text }))];
  }
  const lcs: number[][] = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      lcs[i][j] = a[i] === b[j] ? lcs[i + 1][j + 1] + 1 : Math.max(lcs[i + 1][j], lcs[i][j + 1]);
    }
  }
  const out: Line[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      out.push({ sign: " ", text: a[i] });
      i++;
      j++;
    } else if (lcs[i + 1][j] >= lcs[i][j + 1]) {
      out.push({ sign: "-", text: a[i++] });
    } else {
      out.push({ sign: "+", text: b[j++] });
    }
  }
  while (i < a.length) out.push({ sign: "-", text: a[i++] });
  while (j < b.length) out.push({ sign: "+", text: b[j++] });
  return out;
}

export function Diff({ lines }: { lines: Line[] }) {
  return (
    <pre className="chat-diff">
      {/* As wide as the widest line, so every line's colour runs as far as
          the box scrolls and not only as far as it is wide. */}
      <div className="chat-diff-lines">
        {lines.map((l, i) => (
          <div key={i} className={l.sign === "+" ? "add" : l.sign === "-" ? "del" : undefined}>
            <span className="sign">{l.sign}</span>
            {l.text || " "}
          </div>
        ))}
      </div>
    </pre>
  );
}

/// Output that can be long: the end of it, which is where a command says how
/// it went, with the rest a click away.
function Output({ text, error }: { text: string; error?: boolean }) {
  const [all, setAll] = useState(false);
  const lines = text.replace(/\n+$/, "").split("\n");
  const LIMIT = 30;
  const shown = all || lines.length <= LIMIT ? lines : lines.slice(-LIMIT);
  if (!text.trim()) return <p className="chat-quiet">No output</p>;
  return (
    <>
      {shown.length < lines.length && (
        <button className="chat-more" onClick={() => setAll(true)}>
          {lines.length - shown.length} earlier lines
        </button>
      )}
      <pre className={`chat-output${error ? " bad" : ""}`}>{shown.join("\n")}</pre>
    </>
  );
}

type Todo = { content?: string; status?: string; activeForm?: string };

function Todos({ todos }: { todos: Todo[] }) {
  return (
    <ul className="chat-todos">
      {todos.map((t, i) => (
        <li key={i} className={t.status ?? "pending"}>
          <span className="box" aria-hidden>
            {t.status === "completed" ? <Chosen /> : t.status === "in_progress" ? <Working /> : null}
          </span>
          <span>{t.status === "in_progress" ? (t.activeForm ?? t.content) : t.content}</span>
        </li>
      ))}
    </ul>
  );
}

/// One finding from a code review's ReportFindings call. Only `file`,
/// `summary` and `failure_scenario` are always there.
type Finding = {
  file?: string;
  line?: number;
  summary?: string;
  short_summary?: string;
  failure_scenario?: string;
  category?: string;
  verdict?: string;
  outcome?: string;
};

function findingsOf(input: Record<string, unknown>): Finding[] {
  return Array.isArray(input.findings) ? (input.findings as Finding[]) : [];
}

/// A tag's words as a person would write them: `no_change_needed` and
/// `CONFIRMED` are the tool's spelling, not the reader's.
const tagWords = (tag: string) => tag.replace(/[_-]+/g, " ").toLowerCase();

/// A review's findings, numbered as the agent goes on to talk about them:
/// where, what is wrong, and how it goes wrong, with what kind of thing it is,
/// whether it was checked and, after a fix, what became of it.
function Findings({ findings }: { findings: Finding[] }) {
  if (findings.length === 0) return <p className="chat-quiet">No findings</p>;
  return (
    <ol className="chat-findings">
      {findings.map((f, i) => {
        const tags = [f.category, f.verdict, f.outcome].filter((t): t is string => typeof t === "string" && t !== "");
        return (
          <li key={i}>
            <div className="head">
              {f.file && (
                <span className="where" title={f.file}>
                  {relative(f.file)}
                  {typeof f.line === "number" && `:${f.line}`}
                </span>
              )}
              {tags.map((t) => (
                <span key={t} className={`tag${t === "fixed" ? " ok" : ""}`}>
                  {tagWords(t)}
                </span>
              ))}
            </div>
            <Markdown text={str(f.summary ?? f.short_summary)} />
            {f.failure_scenario && (
              <div className="scenario">
                <Markdown text={f.failure_scenario} />
              </div>
            )}
          </li>
        );
      })}
    </ol>
  );
}

type Question = { question?: string; header?: string };

function editsOf(input: Record<string, unknown>): Record<string, unknown>[] {
  return Array.isArray(input.edits) ? (input.edits as Record<string, unknown>[]) : [];
}

/// The choices out of Claude Code's own sentence about them, for a transcript
/// kept before the answers were: `"Which one?"="This one"`, once a question.
function said(call: ToolCall): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of call.result?.text.matchAll(/"([^"]+)"="([^"]*)"/g) ?? []) out[m[1]] = m[2];
  return out;
}

/// Opens the subagent a call started beside the conversation, from inside
/// its card. Unset where there is nowhere to open one.
export const OpenAgent = createContext<((callId: string) => void) | null>(null);

/// Edit one of your earlier messages: what the prompt's "Edit from here" calls,
/// with its key and its words. Unset where there is no going back from
/// (a side chat).
export const EditPrompt = createContext<((key: string, text: string) => void) | null>(null);

/// Whether a Skill call ran its skill as a subagent: one typed as a command,
/// or one whose subagent's messages have started to arrive.
function forkedCall(call: ToolCall): boolean {
  return call.children.length > 0 || call.id.startsWith(TYPED_SKILL);
}

/// What a subagent did, inside the call that started it, and what it reported.
function Subagent({
  call,
  result,
  follow,
}: {
  call: ToolCall;
  result: ToolResult | null;
  follow: ((callId: string) => void) | null;
}) {
  return (
    <>
      {follow && (
        <button className="chat-follow" onClick={() => follow(call.id)}>
          Follow this agent beside the conversation
        </button>
      )}
      {call.children.length > 0 && (
        <div className="chat-nested">
          <Items items={call.children} />
        </div>
      )}
      {result?.text.trim() && (result.isError ? <Output text={result.text} error /> : <Markdown text={result.text} />)}
    </>
  );
}

function ToolBody({ call }: { call: ToolCall }) {
  const openAgent = useContext(OpenAgent);
  const { input } = call;
  // An interrupted call has nothing worth reading in its result: Claude
  // Code's sentence about the user not wanting to proceed, which the card's
  // own "stopped" already says.
  const result = call.result?.stopped ? null : call.result;
  const failed = result?.isError ? <Output text={result.text} error /> : null;
  switch (call.name) {
    case "Bash":
      return (
        <>
          <pre className="chat-command">{str(input.command)}</pre>
          {result && <Output text={result.text} error={result.isError} />}
          {/* Left running: its output goes on being written after this card
              has said all it will, so the way to it is the panel. */}
          {input.run_in_background === true && openAgent && (
            <button className="chat-follow" onClick={() => openAgent(call.id)}>
              Follow its output beside the conversation
            </button>
          )}
        </>
      );
    case "Edit":
      return (
        <>
          <Diff lines={diffLines(str(input.old_string), str(input.new_string))} />
          {failed}
        </>
      );
    // Each edit's own diff, in the order they were made.
    case "MultiEdit":
      return (
        <>
          {editsOf(input).map((e, i) => (
            <Diff key={i} lines={diffLines(str(e.old_string), str(e.new_string))} />
          ))}
          {failed}
        </>
      );
    case "Write":
      return (
        <>
          <Diff lines={diffLines("", str(input.content))} />
          {failed}
        </>
      );
    case "TodoWrite":
      return <Todos todos={Array.isArray(input.todos) ? (input.todos as Todo[]) : []} />;
    // The whole list as this call left it, rather than the one task it sent.
    case "TaskCreate":
    case "TaskUpdate":
      return (
        <>
          {call.tasks && (
            <Todos todos={call.tasks.list.map((t) => ({ content: t.subject, activeForm: t.activeForm, status: t.status }))} />
          )}
          {failed}
        </>
      );
    case "ExitPlanMode":
      return <Markdown text={str(input.plan)} />;
    case "ReportFindings":
      return (
        <>
          <Findings findings={findingsOf(input)} />
          {failed}
        </>
      );
    case "AskUserQuestion": {
      const questions = Array.isArray(input.questions) ? (input.questions as Question[]) : [];
      const answers = call.answer?.answers ?? (input.answers as Record<string, string> | undefined) ?? said(call);
      return (
        <dl className="chat-answers">
          {questions.map((q, i) => (
            <div key={i}>
              <dt>{q.question}</dt>
              <dd>{answers[q.question ?? ""] ?? (call.answer && !call.answer.allow ? "Not answered" : "…")}</dd>
            </div>
          ))}
        </dl>
      );
    }
    // A background subagent's report to the agent that started it.
    case "SubagentHandback":
      return <Markdown text={str(input.message)} />;
    case "Task":
    case "Agent":
      return <Subagent call={call} result={result} follow={openAgent} />;
    // A forked skill runs as a subagent and is drawn as one. An inline skill
    // has nothing inside it: its input and Claude Code's line about it, as
    // any other call.
    case "Skill":
      if (forkedCall(call)) return <Subagent call={call} result={result} follow={openAgent} />;
      break;
  }
  return (
    <>
      {Object.keys(input).length > 0 && <pre className="chat-input">{JSON.stringify(input, null, 2)}</pre>}
      {result && <Output text={result.text} error={result.isError} />}
    </>
  );
}

/// Whether a call's card starts open: when what it did is the thing to read.
///
/// An edit, a question and a plan only once they are done. Before that they
/// are waiting on you, and the card asking you shows the same thing. A call
/// that failed stays shut: its header says so, and an agent that tries a few
/// things on its way to one that works would otherwise leave a column of
/// error output behind it.
function opensItself(call: ToolCall): boolean {
  if (call.result?.images.length) return true;
  switch (call.name) {
    case "TodoWrite":
    case "SubagentHandback":
    case "ReportFindings":
      return true;
    // The plan where it now stands, once: the latest of these, not every
    // step on the way to it.
    case "TaskCreate":
    case "TaskUpdate":
      return call.tasks?.latest === true;
    case "ExitPlanMode":
    case "AskUserQuestion":
      return call.result !== null;
    case "Edit":
    case "MultiEdit": {
      const edits = call.name === "Edit" ? [call.input] : editsOf(call.input);
      const lines = edits.reduce(
        (n, e) => n + str(e.old_string).split("\n").length + str(e.new_string).split("\n").length,
        0,
      );
      return call.result !== null && !call.result.isError && lines <= 40;
    }
    case "Task":
    case "Agent":
      return call.result === null;
    case "Skill":
      return call.result === null && forkedCall(call);
  }
  return false;
}

/// The files a tool call names, by absolute path: what it wrote, and what its
/// answer says it saved -- a browser tool's screenshot, most often, which
/// lands in `/tmp` and is named nowhere else.
export function filesOf(call: ToolCall): string[] {
  const named = [call.input.file_path, call.input.notebook_path, call.input.filename].filter(
    (p): p is string => typeof p === "string" && p.startsWith("/"),
  );
  return [...new Set([...named, ...pathsIn(call.result?.text ?? "")])];
}

/// Calls whose files are the point of them, offered under the answer as well
/// as in the menu. A file read, edited or searched is the agent's own working;
/// it can still be had from the menu, but a row of them would be noise.
const KEEPS = new Set(["Read", "Edit", "MultiEdit", "Grep", "Glob"]);

/// The kind of thing a tool call did, as a glyph at the head of its row.
function ToolIcon({ name }: { name: string }) {
  if (name === "Read") return <ToolRead />;
  if (["Edit", "MultiEdit", "Write", "NotebookEdit"].includes(name)) return <ToolEdit />;
  if (name === "Bash" || name === "BashOutput" || name === "KillShell") return <ToolRun />;
  if (name === "Grep" || name === "Glob") return <ToolSearch />;
  if (name === "WebFetch" || name === "WebSearch") return <Ports />;
  if (name === "Task" || name === "Agent") return <Agent />;
  if (name === "TodoWrite" || name === "TaskCreate" || name === "TaskUpdate") return <ToolTodo />;
  if (name === "ReportFindings") return <ToolFindings />;
  return <ToolOther />;
}

export const ToolCard = memo(function ToolCard({ call }: { call: ToolCall }) {
  const fetch = useContext(Downloader);
  const menu = useContextMenu();
  const files = fetch && call.result && !call.result.isError ? filesOf(call) : [];
  const [open, setOpen] = useState<boolean | null>(null);
  const shown = open ?? opensItself(call);
  const { verb, subject, title, prose } = describe(call.name, call.input, call.tasks?.subject);
  const state =
    call.answer && !call.answer.allow
      ? "declined"
      : call.result === null
        ? "running"
        : call.result.stopped
          ? "stopped"
          : call.result.isError
            ? "failed"
            : "done";
  const ticking = useContext(Ticking) && state === "running";
  const now = useNow(ticking);
  return (
    <div className={`chat-tool ${state}`}>
      <button
        className="chat-tool-head"
        aria-expanded={shown}
        onClick={() => setOpen(!shown)}
        {...menu(() => downloadItems(files, fetch))}
      >
        <span className="tool-icon" aria-hidden>
          <ToolIcon name={call.name} />
        </span>
        {/* One group, so the two faces share a baseline: centring them as
            separate boxes sets the sans verb and the mono subject at
            different heights, because their metrics differ. */}
        <span className="what" title={title ?? (subject || undefined)}>
          <span className="verb">{verb}</span>
          {subject && <span className={`subject${prose ? " prose" : ""}`}>{subject}</span>}
        </span>
        <span className="mark" aria-label={state}>
          {state === "running" && (
            <>
              {/* Not for the moment most calls take, when it would only flicker.
                  No spinner: the label shines while it runs, as T3 Code's do. */}
              {ticking && now - call.at >= 5000 && <span className="elapsed">{since(now - call.at)}</span>}
            </>
          )}
          {state === "failed" && <Close />}
          {(state === "declined" || state === "stopped") && <span className="declined">{state}</span>}
        </span>
        <Twisty open={shown} />
      </button>
      <Fold open={shown}>
        <div className="chat-tool-body">
          <ToolBody call={call} />
          {call.result?.images.map((p, i) => <ChatImage key={i} className="chat-image" picture={p} />)}
          {fetch && files.length > 0 && !KEEPS.has(call.name) && (
            <div className="chat-downloads">
              {files.map((f) => (
                <button key={f} className="chat-file" title={`Download ${f}`} onClick={() => fetch(f)}>
                  <Download aria-hidden />
                  {baseName(f)}
                </button>
              ))}
            </div>
          )}
          {call.answer && !call.answer.allow && call.answer.message && (
            <p className="chat-quiet">You said: {call.answer.message}</p>
          )}
        </div>
      </Fold>
    </div>
  );
});

/// A `!` command you ran, and what it printed. Open, unlike a tool call: you
/// ran it to see this.
const ShellCard = memo(function ShellCard({ item }: { item: Extract<Item, { kind: "shell" }> }) {
  const [open, setOpen] = useState(true);
  const state =
    item.output === null ? "running" : item.stopped ? "stopped" : item.code === 0 ? "done" : "failed";
  return (
    <div className={`chat-tool chat-shell ${state}`}>
      <button className="chat-tool-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="tool-icon" aria-hidden>
          <ToolRun />
        </span>
        <span className="what">
          <span className="verb">You ran</span>
          <span className="subject" title={item.command}>
            {item.command}
          </span>
        </span>
        <span className="mark" aria-label={state}>
          {state === "stopped" && <span className="declined">stopped</span>}
          {state === "failed" && (
            <span className="exit">{item.code === null ? "did not finish" : `exit ${item.code}`}</span>
          )}
        </span>
        <Twisty open={open} />
      </button>
      <Fold open={open && item.output !== null}>
        <div className="chat-tool-body">
          <Output text={item.output ?? ""} />
        </div>
      </Fold>
    </div>
  );
});

/// What was sent with a message: a picture the model saw as itself, and any
/// other file as the path the agent was given. `seq` is the message's entry,
/// which a picture the replay held back is asked for by.
/// The files sent with a message, over its words: the pictures in a row of
/// their own, then the rest as a row of names, each in the order attached. A
/// name beside a picture sat at its top corner as if left there.
function SentFiles({ files, seq, from }: { files: ChatFile[]; seq: number; from?: Launch }) {
  const group = useRef<HTMLDivElement>(null);
  const pictures = files.flatMap((f) => {
    const picture = sentPicture(f, seq);
    return picture ? [{ f, picture }] : [];
  });
  const named = files.filter((f) => !sentPicture(f, seq));
  // From where they were waiting in the composer, growing from the size the
  // first of them was drawn there.
  useLayoutEffect(() => {
    const el = group.current;
    const first = el?.querySelector("li");
    if (!el || !first || !from) return;
    const width = first.getBoundingClientRect().width;
    const grow = from.width && width ? Math.min(1, Math.max(0.2, from.width / width)) : 1;
    rise(el, from, () => first.getBoundingClientRect(), { grow });
    // Once, as they are sent.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return (
    <div className="chat-sent" ref={group}>
      {pictures.length > 0 && (
        <ul>
          {pictures.map(({ f, picture }) => (
            <li key={f.path} title={f.path}>
              <ChatImage picture={picture} alt={f.name} />
            </li>
          ))}
        </ul>
      )}
      {named.length > 0 && (
        <ul>
          {named.map((f) => (
            <li key={f.path} title={f.path}>
              <span className="chat-file">
                <Attach />
                {f.name}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/// A row of the work log like a tool call's: its glyph in the same slot, so
/// the rows line up, and what it thought under it once opened.
function Thinking({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="chat-tool chat-thought">
      <button className="chat-tool-head" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="tool-icon" aria-hidden>
          <Thought />
        </span>
        <span className="what">
          <span className="verb">Thinking</span>
        </span>
        <Twisty open={open} />
      </button>
      <Fold open={open}>
        <div className="chat-tool-body">
          <p className="chat-thought-text">{text}</p>
        </div>
      </Fold>
    </div>
  );
}

/// What a turn's steps came to, in a few words: "Read 3 files, ran 2
/// commands". Kinds of work in the order they were first done.
export function summarize(items: Item[]): string {
  const counts = new Map<string, number>();
  const add = (what: string) => counts.set(what, (counts.get(what) ?? 0) + 1);
  for (const item of items) {
    if (item.kind === "thinking") add("thought");
    else if (item.kind === "text") add("message");
    else if (item.kind === "tool") {
      const name = item.call.name;
      if (name === "Read") add("read");
      else if (["Edit", "MultiEdit", "Write", "NotebookEdit"].includes(name)) add("edit");
      else if (name === "Bash") add("command");
      else if (name === "Grep" || name === "Glob") add("search");
      else if (name === "WebFetch" || name === "WebSearch") add("web");
      else if (name === "Task" || name === "Agent") add("agent");
      else if (name === "TodoWrite" || name === "TaskCreate" || name === "TaskUpdate") add("todo");
      else add("tool");
    }
  }
  const n = (k: number, one: string, many: string) => (k === 1 ? one : `${k} ${many}`);
  const words: Record<string, (k: number) => string> = {
    read: (k) => `read ${n(k, "a file", "files")}`,
    edit: (k) => `edited ${n(k, "a file", "files")}`,
    command: (k) => `ran ${n(k, "a command", "commands")}`,
    search: (k) => `searched ${k === 1 ? "once" : `${k} times`}`,
    web: (k) => `looked up ${n(k, "a page", "pages")}`,
    agent: (k) => `started ${n(k, "an agent", "agents")}`,
    todo: () => "updated the plan",
    tool: (k) => `used ${n(k, "a tool", "tools")}`,
  };
  const parts = [...counts.keys()].filter((k) => words[k]).map((k) => words[k](counts.get(k) ?? 0));
  // Thinking and messages on their way only say so when nothing else does.
  if (parts.length === 0) parts.push(counts.has("thought") ? "thought" : "worked");
  const said = parts.join(", ");
  return said.charAt(0).toUpperCase() + said.slice(1);
}

/// A run of a turn's steps, as one row, shut until it is clicked, after which
/// it stays as it was put. While the turn runs, what it is doing now is under it, as
/// T3 Code's live row: the step under way, and what the agent thought or said
/// on the way to it. A long turn used to be open on every step it took, a
/// wall of rows that then snapped shut when it ended.
const StepsCard = memo(function StepsCard({ item }: { item: Extract<Item, { kind: "steps" }> }) {
  const [open, setOpen] = useState<boolean | null>(null);
  const found = useContext(Found);
  // Opened for the row a search led to, each time it leads there.
  const holds = found?.steps === item.key;
  useEffect(() => {
    if (holds) setOpen(true);
  }, [holds, found?.nonce]);
  const shown = open ?? false;
  const calls = item.items.flatMap((i) => (i.kind === "tool" ? [i.call] : []));
  const running = calls.some((c) => c.result === null && !(c.answer && !c.answer.allow));
  const failed = calls.filter((c) => c.result?.isError && !c.result.stopped).length;
  // What the work came to; while it is under way, T3 Code's "Working for"
  // and how long the turn has taken so far, with what it came to one hover
  // away. How long the turn took, and whether you stopped it, is the line at
  // its end: a turn can be several of these.
  const ticking = useContext(Ticking) && item.live;
  const now = useNow(ticking);
  const said = summarize(item.items);
  const label = item.live && item.from !== null ? `Working for ${since(now - item.from)}` : said;
  return (
    <div className={`chat-steps${running ? " running" : ""}${shown ? " open" : ""}`}>
      <button className="chat-steps-head" aria-expanded={shown} title={said} onClick={() => setOpen(!shown)}>
        <span className="what">{label}</span>
        <Twisty open={shown} />
        <span className="mark">
          {failed > 0 && <span className="failed">{failed} failed</span>}
        </span>
      </button>
      {item.live && !shown && <Latest items={item.items} />}
      <Fold open={shown}>
        <div className="chat-steps-body">
          <Items items={item.items} />
        </div>
      </Fold>
    </div>
  );
});

type Thinking = Extract<Item, { kind: "thinking" }>;
const isThinking = (item: Item | undefined): item is Thinking => item?.kind === "thinking";

/// What a turn under way is doing, under its folded steps: the step it is on,
/// as its own row, and what the agent thought just before it, cut to four
/// lines. Only the thought, while that is the latest thing. What it said is
/// not in the fold: it is drawn after it.
function Latest({ items }: { items: Item[] }) {
  const last = items.at(-1);
  const before = items.at(-2);
  const words = isThinking(last) ? last : isThinking(before) ? before : null;
  const step = last && !isThinking(last) ? last : null;
  const text = words ? plain(words.text) : "";
  if (!text && !step) return null;
  return (
    <div className="chat-steps-latest">
      {text && (
        <p className="chat-steps-said">
          <span className="tool-icon" aria-hidden>
            <Thought />
          </span>
          <span className="words">{text}</span>
        </p>
      )}
      {/* Keyed by the step, so the next one is a card of its own rather than
          this one's open or shut state handed on. */}
      {step && <ItemView key={step.key} item={step} />}
    </div>
  );
}

/// Markdown as one run of plain words, for a preview a few lines long: its
/// fences, headings, quotes, list marks, bold and code ticks taken off, and
/// its lines run together. Underscores are left, since they are in names.
function plain(text: string): string {
  return text
    .replace(/```[^\n]*\n?/g, "")
    .replace(/^\s*(#{1,6}\s+|>\s?|[-*+]\s+|\d+\.\s+)/gm, "")
    .replace(/\*\*|`/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/// Lets go of the bottom of the conversation, which it otherwise keeps to
/// while it is there. Unset where nothing is kept to the bottom.
export const Unpin = createContext<(() => void) | null>(null);

/// The row a search led to, from `locate`, and which time it led there: a
/// second click on the same result scrolls to it again.
export const Found = createContext<(Located & { nonce: number }) | null>(null);

/// The row a search led to, marked, and scrolled to the middle once drawn --
/// and again a moment later, when a turn opening above it or a picture filling
/// in has moved it. Not again as entries arrive: someone reading what they
/// searched for is not to be taken anywhere by the agent's next message.
function FoundRow({ nonce, children }: { nonce: number; children: React.ReactNode }) {
  const row = useRef<HTMLDivElement>(null);
  const unpin = useContext(Unpin);
  useEffect(() => {
    unpin?.();
    const go = () => row.current?.scrollIntoView({ block: "center" });
    go();
    const again = setTimeout(go, 350);
    return () => clearTimeout(again);
  }, [nonce, unpin]);
  return (
    <div className="chat-found" ref={row}>
      {children}
    </div>
  );
}

/// How many lines of a long message show until the rest is asked for, and how
/// many more it has to have before it counts as long: folding away a single
/// line saves no more room than the button to unfold it takes. The iPhone
/// app's `PromptBubble` cuts at the same numbers.
const SHOWN_LINES = 5;
const LONG_LINES = SHOWN_LINES + 2;

/// Space kept above a message that "show less" has brought back into view.
const ABOVE = 12;

/// Something you said. A long one shows its first lines, fading out, with the
/// rest a click away: a pasted log or a page of instructions would otherwise
/// fill the window and push the conversation around it out of sight.
///
/// Long is measured, not counted, since how many lines some text takes
/// depends on how wide the pane is; and measured again when the pane is
/// resized.
/// What you wrote, with a slash command it starts with set apart, as it was
/// while you typed it.
function PromptWords({ text }: { text: string }) {
  const lead = leadingCommand(text);
  if (!lead) return <>{text}</>;
  return (
    <>
      <span className="chat-slash">{lead.command}</span>
      {lead.rest}
    </>
  );
}

/// Where a part of a message being sent was in the composer, for it to rise
/// from: its text's first character, or its first file's top left corner and
/// width.
export type Launch = { left: number; top: number; width?: number };

/// Sent from the composer, as a messaging app sends one: a message's words
/// and files lift out of the box to the foot of the conversation, which
/// glides up to make room for them as they come. `el` is moved so that the
/// point `start` (in the window, where it is now) starts at `from`, and, given
/// `grow`, from `grow` times its size there. Measured where it is now, since
/// the move is relative and ends in its place however far the conversation
/// has scrolled meanwhile; unless the conversation is about to jump to its
/// foot from far above, which it is taken to first.
function rise(
  el: HTMLElement,
  from: Launch,
  start: (el: HTMLElement) => { left: number; top: number },
  { grow = 1, keyframes }: { grow?: number; keyframes?: [Keyframe, Keyframe] } = {},
) {
  if (lessMotion()) return;
  const scroller = scrollParent(el);
  if (scroller && farFromFoot(scroller)) scroller.scrollTop = scroller.scrollHeight;
  const box = el.getBoundingClientRect();
  const at = start(el);
  const dx = from.left - at.left;
  const dy = from.top - at.top;
  for (const a of el.getAnimations()) a.cancel();
  el.animate(
    [
      {
        transform: `translate(${dx}px, ${dy}px) scale(${grow})`,
        transformOrigin: `${at.left - box.left}px ${at.top - box.top}px`,
        ...keyframes?.[0],
      },
      { transform: "none", transformOrigin: `${at.left - box.left}px ${at.top - box.top}px`, ...keyframes?.[1] },
    ],
    // Quick off the mark and settling gently, as a spring does.
    { duration: 460, easing: "cubic-bezier(0.2, 0.9, 0.3, 1)" },
  );
}

function Prompt({ text, from }: { text: string; from?: Launch }) {
  const unpin = useContext(Unpin);
  const bubble = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);

  // The words from where they were typed, the bubble filling in round them.
  useLayoutEffect(() => {
    const el = bubble.current;
    if (!el || !from) return;
    rise(
      el,
      from,
      (el) => {
        const box = el.getBoundingClientRect();
        const pad = parseFloat(getComputedStyle(el).paddingLeft) || 0;
        return { left: box.left + pad, top: box.top + pad };
      },
      {
        keyframes: [{ backgroundColor: "transparent" }, { backgroundColor: getComputedStyle(el).backgroundColor }],
      },
    );
    // Once, as it is sent: `from` does not change after.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  /// The height it is cut to, while it is long enough to be.
  const [cut, setCut] = useState<number | null>(null);
  const [all, setAll] = useState(false);
  /// Where it was when it was last opened or closed, for the move to start
  /// from.
  const before = useRef<{ height: number; scroller: HTMLElement | null; scrollTop: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const el = body.current;
    if (!el) return;
    const measure = () => {
      const style = getComputedStyle(el);
      const line = parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.3;
      // In lines, with half of one to spare: `scrollHeight` is a whole number
      // of pixels, so seven lines of 19.5 measure 137, which is over 136.5.
      setCut(el.scrollHeight / line > LONG_LINES + 0.5 ? Math.round(line * SHOWN_LINES) : null);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [text]);

  const toggle = () => {
    const el = body.current;
    const box = bubble.current;
    if (!el || !box) return;
    const scroller = scrollParent(box);
    before.current = {
      height: el.getBoundingClientRect().height,
      scroller,
      scrollTop: scroller?.scrollTop ?? 0,
      top: box.getBoundingClientRect().top - (scroller?.getBoundingClientRect().top ?? 0),
    };
    // Opened to be read from where it was cut, so the conversation stops
    // following its bottom: kept there, the message would grow upwards and
    // show its end instead.
    if (!all) unpin?.();
    setAll(!all);
  };

  useLayoutEffect(() => {
    const el = body.current;
    const was = before.current;
    before.current = null;
    if (!el || !was) return;
    for (const a of el.getAnimations()) a.cancel();
    // Closing, the height it ends at is the cut, and is not measured: laying
    // the message out at that height before the move has started shrinks the
    // conversation under the scroll position, which the browser then pulls
    // back, and the window jumps for a frame.
    const to = all || cut === null ? el.getBoundingClientRect().height : cut;
    const moving = slide(el, "maxHeight", was.height, to);
    // Closing, the button you pressed sits at the bottom of a message that may
    // have started well above the window. Kept under the pointer while the
    // message shrinks towards it, by scrolling up as much as it shrinks; but
    // no further than it takes to bring the top of the message into view.
    const shrink = was.height - to;
    const { scroller } = was;
    if (all || shrink <= 0 || !scroller) return;
    const back = Math.min(shrink, Math.max(0, ABOVE - was.top));
    if (back === 0) return;
    if (!moving) {
      scroller.scrollTop = was.scrollTop - back;
      return;
    }
    // On each change of its size rather than each animation frame: an
    // observer is told after layout and before paint, so the scroll moves in
    // the frame the message shrank in, where a frame callback can see the
    // size of the one before.
    const follow = new ResizeObserver(() => {
      const gone = was.height - el.getBoundingClientRect().height;
      scroller.scrollTop = was.scrollTop - back * Math.min(1, gone / shrink);
    });
    follow.observe(el);
    const stop = () => follow.disconnect();
    moving.addEventListener("finish", () => {
      stop();
      scroller.scrollTop = was.scrollTop - back;
    });
    moving.addEventListener("cancel", stop);
    return stop;
  }, [all]);

  const long = cut !== null;
  return (
    <div className={`chat-prompt${long ? " long" : ""}`} ref={bubble}>
      <div
        className={`chat-prompt-text${long && !all ? " cut" : ""}`}
        ref={body}
        style={long && !all ? { maxHeight: cut } : undefined}
      >
        <PromptWords text={text} />
      </div>
      {long && (
        <button className="chat-prompt-more" aria-expanded={all} onClick={toggle}>
          {all ? "Show less" : "Show more"}
        </button>
      )}
    </div>
  );
}

/// A message on its way: drawn as soon as it is sent, rising from the
/// composer, until the host has it and the transcript draws it in its place.
/// Its time and no tick, since it is not in the sandbox yet.
export function Sending({
  text,
  files,
  at,
  from,
  filesFrom,
}: {
  text: string;
  /// As the host will keep them, so nothing changes when its copy takes over:
  /// see `sentAs` in `chat/files.ts`.
  files: ChatFile[];
  at: number;
  from?: Launch;
  filesFrom?: Launch;
}) {
  return (
    <>
      {files.length > 0 && <SentFiles files={files} seq={0} from={filesFrom} />}
      {text && <Prompt text={text} from={from} />}
      <div className="chat-prompt-foot chat-sending-foot">
        <p className="chat-receipt" title="Sending">
          {clock(at)}
        </p>
      </div>
    </>
  );
}

/// Whether receipts are drawn, and if so whether a turn is running: a message
/// not yet read while one is, is waiting for it to end.
export type Receipts = "off" | "idle" | "working";

/// A time of day, as this window's locale says one.
function clock(at: number): string {
  return new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/// A day, relative to today while that is shorter.
function dayName(at: number): string {
  const d = new Date(at);
  const today = new Date();
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today";
  if (d.toDateString() === yesterday.toDateString()) return "Yesterday";
  return d.toLocaleDateString([], {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: d.getFullYear() === today.getFullYear() ? undefined : "numeric",
  });
}

/// When a message was sent, and what has become of it: in the sandbox, waiting
/// behind the turn in progress, or read. One tick for sent and two for read,
/// as a messaging app has them; waiting behind a turn is the one tick too,
/// said in words only on hover -- "queued" beside a tick that already means
/// "not read yet" was the same fact twice.
function Receipt({ at, read, receipts }: { at: number; read: number | null; receipts: Receipts }) {
  const full = new Date(at).toLocaleString();
  if (receipts === "off") {
    return (
      <p className="chat-receipt" title={`Sent ${full}`}>
        {clock(at)}
      </p>
    );
  }
  if (read !== null) {
    return (
      <p className="chat-receipt" title={`Sent ${full}, read ${new Date(read).toLocaleString()}`}>
        {clock(at)}
        <Read aria-label="Read" />
      </p>
    );
  }
  const queued = receipts === "working";
  return (
    <p className="chat-receipt" title={queued ? `Sent ${full}; Claude takes it when this turn is done` : `Sent ${full}`}>
      {clock(at)}
      <Delivered aria-label={queued ? "Queued" : "Sent"} />
    </p>
  );
}

export const ItemView = memo(function ItemView({ item, receipts = "off" }: { item: Item; receipts?: Receipts }) {
  const edit = useContext(EditPrompt);
  switch (item.kind) {
    case "prompt":
      return (
        <>
          {item.files.length > 0 && <SentFiles files={item.files} seq={item.seq} />}
          {item.text && <Prompt text={item.text} />}
          {/* T3 Code's actions on a message, shown on hover beside its time. */}
          <div className="chat-prompt-foot">
            {edit && item.text && (
              <button
                className="chat-prompt-edit"
                title="Say Something Else Here: a New Conversation from Just Before This Message"
                onClick={() => edit(item.key, item.text)}
              >
                <Edit aria-hidden />
                Edit from here
              </button>
            )}
            <Receipt at={item.at} read={item.read} receipts={receipts} />
          </div>
        </>
      );
    case "day":
      return <p className="chat-divider">{dayName(item.at)}</p>;
    case "text":
      return <Markdown text={item.text} />;
    case "thinking":
      return <Thinking text={item.text} />;
    case "tool":
      return <ToolCard call={item.call} />;
    case "shell":
      return <ShellCard item={item} />;
    case "note":
      return <p className={`chat-note ${item.tone}`}>{item.text}</p>;
    case "turn":
      return (
        <p className={`chat-turn${item.ok ? "" : " bad"}`} title={new Date(item.at).toLocaleString()}>
          {[clock(item.at), item.text].filter(Boolean).join(" · ")}
        </p>
      );
    case "divider":
      return <p className="chat-divider">{item.text}</p>;
    case "steps":
      return <StepsCard item={item} />;
  }
});

/// Who answers, over the first thing they do after each of your messages:
/// the agent's mark and its name, as a thread names its speakers
/// (docs/design/chat.html, "A · One card").
function TurnHead({ agent }: { agent: string }) {
  return (
    <p className="chat-turn-head">
      <AgentMark agent={agent} title={false} className="chat-turn-mark" />
      <span>{agentOf(agent).name}</span>
    </p>
  );
}

/// What the agent does on a turn, as against what you said and the turn's
/// own end: the things a turn's head goes over.
const ANSWERS: ReadonlySet<Item["kind"]> = new Set(["steps", "text", "thinking", "tool", "note"]);

export function Items({ items, receipts, agent }: { items: Item[]; receipts?: Receipts; agent?: string }) {
  const found = useContext(Found);
  // The conversation's own list, given its agent, heads each turn; a fold's
  // or a subagent's, inside one, does not.
  let heading = agent !== undefined;
  return (
    <>
      {items.map((item) => {
        if (item.kind === "prompt") heading = agent !== undefined;
        const head = heading && ANSWERS.has(item.kind) && agent !== undefined;
        if (head) heading = false;
        const view = (
          <ItemView key={item.key} item={item} receipts={item.kind === "prompt" ? receipts : undefined} />
        );
        if (head) {
          return (
            <Fragment key={item.key}>
              <TurnHead agent={agent} />
              {found?.key === item.key ? <FoundRow nonce={found.nonce}>{view}</FoundRow> : view}
            </Fragment>
          );
        }
        return found?.key === item.key ? (
          <FoundRow key={item.key} nonce={found.nonce}>
            {view}
          </FoundRow>
        ) : (
          view
        );
      })}
    </>
  );
}
