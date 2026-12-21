// Markdown, as the agent writes it, drawn as elements.
//
// The same rule as `Doc.tsx`: no HTML on the way in, so nothing an agent
// writes can put a script in the window. react-markdown builds React elements
// from the syntax tree and ignores raw HTML unless told otherwise, which is
// why it is the renderer rather than a parser feeding `innerHTML`. Links are
// anchors only for the three schemes the window opens; anything else is its
// text. An image is drawn only when it is a file in the sandbox, read
// through the server like any other, or -- in a pull request's text -- one of
// the forge's own images, read through the tracker: the window loads nothing
// from the network on anybody's say-so.

import { createContext, isValidElement, memo, useContext, useEffect, useRef, useState } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";

import { api } from "./api";
import { copy, useButtonMenu } from "./ContextMenu";
import { Downloader, downloadItems, isPath } from "./Download";
import { Chosen, Copy } from "./icons";
import type { Picture } from "./gen/Picture";
import { Highlighted } from "./highlight";
import { Zoomable } from "./Picture";

/// Reads a path in the sandbox as an image, for the session a reply is about:
/// relative to the working copy, or absolute. Absent where there is no
/// session, and then an image is its alt text.
export type ReadPicture = (path: string) => Promise<Picture | undefined>;
export const Pictures = createContext<ReadPicture | null>(null);

/// Where the working copy is in the sandbox, so an absolute path the agent
/// writes can be read as a relative one.
const REPO = "/sandbox/repo/";

/// The sandbox path an image's source names -- relative to the working copy,
/// or absolute, since an agent renders a mockup into `/tmp` as often as into
/// the repository -- or null for one that is not a file: a URL of any scheme.
export function sandboxPath(src: string): string | null {
  if (/^[a-z][a-z0-9+.-]*:/i.test(src)) return null;
  const path = src.startsWith(REPO) ? src.slice(REPO.length) : src.replace(/^\.\//, "");
  return path && path !== "/" ? decodeURI(path) : null;
}

/// The tracker a pull request's text is from, whose images it reads them
/// through. Absent everywhere else.
const Forge = createContext<string | null>(null);

// Each image once per window: a pull request is read again on every refresh,
// and its images with it. A failure is forgotten, so the next read asks again.
const forgePictures = new Map<string, Promise<Picture>>();

function forgePicture(tracker: string, url: string): Promise<Picture> {
  const key = `${tracker}\u0000${url}`;
  let found = forgePictures.get(key);
  if (!found) {
    found = api.pullImage(tracker, url);
    found.catch(() => forgePictures.delete(key));
    forgePictures.set(key, found);
  }
  return found;
}

function Img({ src, alt }: { src?: string; alt?: string }) {
  const read = useContext(Pictures);
  const forge = useContext(Forge);
  const path = src ? sandboxPath(src) : null;
  const url = forge && src?.startsWith("https://") ? src : null;
  const [picture, setPicture] = useState<Picture | null>(null);
  useEffect(() => {
    const reading = path && read ? read(path) : url && forge ? forgePicture(forge, url) : null;
    if (!reading) return;
    let live = true;
    reading.then((p) => live && setPicture(p ?? null)).catch(() => {});
    return () => {
      live = false;
    };
  }, [read, path, forge, url]);
  if (!picture) return <>{alt ? `[${alt}]` : null}</>;
  return <Zoomable className="doc-img" src={`data:${picture.mime};base64,${picture.data}`} alt={alt ?? path ?? ""} />;
}

/// Code that is nothing but an absolute path, in a conversation:
/// a menu that downloads it, since that is how an agent says where it put
/// something -- `/tmp/report.md` -- and the place someone looks for it.
function Code({ className, children }: { className?: string; children?: React.ReactNode }) {
  const fetch = useContext(Downloader);
  const menu = useButtonMenu();
  const text = typeof children === "string" ? children.trim() : "";
  const path = fetch && !className && isPath(text) ? text : null;
  if (!path) return <code className={className}>{children}</code>;
  return (
    <button
      className="doc-path"
      title="Download or copy this path"
      onClick={menu(() => [
        ...downloadItems([path], fetch),
        { label: "Copy Path", icon: Copy, run: () => copy(path) },
      ])}
    >
      <code>{children}</code>
    </button>
  );
}

/// A block of code, with a button in its corner that copies it whole: what
/// the agent shows in one is usually something to paste somewhere. Coloured
/// when its fence names a language, as ```ts does.
function CodeBlock({ children }: { children?: React.ReactNode }) {
  const pre = useRef<HTMLPreElement>(null);
  // The fence's `<code>`, as Markdown parsed it: its tag as a class, and the
  // lines as one string.
  const code = isValidElement<{ className?: string; children?: React.ReactNode }>(children) ? children.props : null;
  const language = /(?:^|\s)language-(\S+)/.exec(code?.className ?? "")?.[1] ?? null;
  const text = typeof code?.children === "string" ? code.children.replace(/\n$/, "") : null;
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <div className="doc-code-box">
      <pre ref={pre} className="doc-code">
        {language && text !== null ? (
          <code className={code?.className}>
            <Highlighted text={text} language={language} />
          </code>
        ) : (
          children
        )}
      </pre>
      <button
        className="doc-code-copy"
        title={copied ? "Copied" : "Copy"}
        aria-label={copied ? "Copied" : "Copy the code"}
        onClick={() => {
          // The lines as written: colouring spells a tab as spaces.
          copy(text ?? (pre.current?.textContent ?? "").replace(/\n$/, ""));
          setCopied(true);
        }}
      >
        {copied ? <Chosen /> : <Copy />}
      </button>
    </div>
  );
}

const OPENABLE = /^(https?:|mailto:)/i;

const components: Components = {
  a: ({ href, children }) =>
    href && OPENABLE.test(href) ? (
      <a href={href} target="_blank" rel="noreferrer">
        {children}
      </a>
    ) : (
      <>{children}</>
    ),
  // A heading in a reply is a section of a message, not of the window, so
  // they are all drawn two ranks down, as `Doc` draws a tracker's.
  h1: ({ children }) => <h3>{children}</h3>,
  h2: ({ children }) => <h4>{children}</h4>,
  h3: ({ children }) => <h5>{children}</h5>,
  pre: ({ children }) => <CodeBlock>{children}</CodeBlock>,
  code: ({ className, children }) => <Code className={className}>{children}</Code>,
  table: ({ children }) => (
    <div className="doc-table">
      <table>{children}</table>
    </div>
  ),
  img: ({ src, alt }) => <Img src={typeof src === "string" ? src : undefined} alt={alt} />,
  // A task list's box, ticked or not, as `Doc` draws one: shown, not a
  // control, and not greyed out as the disabled one GFM writes would be.
  input: ({ type, checked }) =>
    type === "checkbox" ? <input type="checkbox" checked={!!checked} readOnly tabIndex={-1} /> : null,
};

/// `forge`: the tracker a pull request's text is from, for its images.
export const Markdown = memo(function Markdown({ text, forge = null }: { text: string; forge?: string | null }) {
  return (
    <Forge.Provider value={forge}>
      <div className="doc">
        <ReactMarkdown remarkPlugins={[remarkGfm]} components={components} skipHtml>
          {text}
        </ReactMarkdown>
      </div>
    </Forge.Provider>
  );
});
