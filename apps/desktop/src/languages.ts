// Which of Monaco's languages a file, or a fence's tag, is in, for the files
// and diffs and the code blocks in a reply, a ticket or a pull request.
//
// Monaco's `basic-languages` knows some eighty, each with the extensions and
// file names it claims, and loads a grammar only when it is first used, so
// asking it costs nothing up front. Two a reader meets every day are not
// there, and are here:
//
// - JSON. Monaco colours it only through its JSON language service, a worker
//   and a validator, which a viewer has no use for (see the top of
//   `panes/File.tsx`). So it is a small grammar here, giving the tokens that
//   service gives (`string.key.json`, `string.value.json`, `number.json`,
//   `keyword.json`), which Monaco's themes already colour.
// - A diff or a patch, which a chat shows often, and which Monaco has no
//   grammar for at all. Its colours are the window's theme's (`panes/File.tsx`).

import * as monaco from "monaco-editor/editor/editor.api";
import "monaco-editor/basic-languages/monaco.contribution";

monaco.languages.register({
  id: "json",
  extensions: [".json", ".jsonc", ".json5", ".jsonl", ".ndjson", ".har", ".code-workspace", ".webmanifest"],
  filenames: [".babelrc", ".eslintrc", ".prettierrc", "package.resolved", "flake.lock", "composer.lock"],
  aliases: ["JSON", "json", "jsonc", "json5", "jsonl"],
  mimetypes: ["application/json"],
});
// A string before a colon is a key; JSONC's comments are read too, since
// `tsconfig.json` and an editor's settings have them.
monaco.languages.setMonarchTokensProvider("json", {
  tokenPostfix: ".json",
  tokenizer: {
    root: [
      [/\s+/, "white"],
      [/\/\/.*$/, "comment.line"],
      [/\/\*/, "comment.block", "@comment"],
      [/"(?:[^"\\]|\\.)*"(?=\s*:)/, "string.key"],
      [/"(?:[^"\\]|\\.)*"?/, "string.value"],
      [/-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/, "number"],
      [/\b(?:true|false|null)\b/, "keyword"],
      [/[{}]/, "delimiter.bracket"],
      [/[[\]]/, "delimiter.array"],
      [/:/, "delimiter.colon"],
      [/,/, "delimiter.comma"],
    ],
    comment: [
      [/[^*]+/, "comment.block"],
      [/\*\//, "comment.block", "@pop"],
      [/\*/, "comment.block"],
    ],
  },
});
monaco.languages.setLanguageConfiguration("json", {
  comments: { lineComment: "//", blockComment: ["/*", "*/"] },
  brackets: [
    ["{", "}"],
    ["[", "]"],
  ],
});

monaco.languages.register({
  id: "diff",
  extensions: [".diff", ".patch", ".rej"],
  aliases: ["Diff", "diff", "patch", "udiff"],
});
// The file headers first: `--- a/x` and `+++ b/x` would otherwise read as a
// line taken out and one put in.
monaco.languages.setMonarchTokensProvider("diff", {
  tokenPostfix: ".diff",
  tokenizer: {
    root: [
      [/^(?:diff |index |--- |\+\+\+ |new file mode|deleted file mode|old mode|new mode|similarity index|dissimilarity index|rename from|rename to|copy from|copy to|Binary files).*$/, "meta"],
      [/^@@.*$/, "keyword"],
      [/^\+.*$/, "inserted"],
      [/^-.*$/, "deleted"],
      [/^\\.*$/, "comment"],
      [/.+$/, ""],
    ],
  },
});

/// Tags people write on a fence, and extensions and file names, that are a
/// language Monaco has under another name, or that it has no grammar for and
/// another reads well enough: TOML and a lock file read as an INI file does.
const TAGS: Record<string, string> = {
  toml: "ini",
  dotenv: "ini",
  env: "ini",
  zsh: "shell",
  fish: "shell",
  console: "shell",
  shellsession: "shell",
  sh: "shell",
  ps: "powershell",
  pwsh: "powershell",
  golang: "go",
  objc: "objective-c",
  "objective-c++": "objective-c",
  vue: "html",
  svelte: "html",
  astro: "html",
  terraform: "hcl",
};
const EXTENSIONS: Record<string, string> = {
  toml: "ini",
  lock: "ini",
  cfg: "ini",
  conf: "ini",
  env: "ini",
  zsh: "shell",
  fish: "shell",
  ksh: "shell",
  mm: "objective-c",
  vue: "html",
  svelte: "html",
  astro: "html",
  plist: "xml",
  storyboard: "xml",
  xib: "xml",
  resx: "xml",
  nuspec: "xml",
  fsproj: "xml",
  vbproj: "xml",
  vcxproj: "xml",
  slnx: "xml",
  gradle: "java",
};
const NAMES: Record<string, string> = {
  containerfile: "dockerfile",
  gemfile: "ruby",
  rakefile: "ruby",
  podfile: "ruby",
  fastfile: "ruby",
  brewfile: "ruby",
  vagrantfile: "ruby",
  ".bashrc": "shell",
  ".bash_profile": "shell",
  ".zshrc": "shell",
  ".zprofile": "shell",
  ".profile": "shell",
  ".npmrc": "ini",
  ".env": "ini",
  ".gitmodules": "ini",
  pipfile: "ini",
};

type Tables = { tags: Map<string, string>; extensions: Map<string, string>; names: Map<string, string> };
let tables: Tables | null = null;

/// Monaco's languages by every name they answer to, read once: everything is
/// registered by the time a pane or a block asks.
function read(): Tables {
  if (tables) return tables;
  const t: Tables = { tags: new Map(), extensions: new Map(), names: new Map() };
  const put = (map: Map<string, string>, key: string, id: string) => {
    const k = key.toLowerCase();
    if (k && !map.has(k)) map.set(k, id);
  };
  for (const l of monaco.languages.getLanguages()) {
    put(t.tags, l.id, l.id);
    for (const a of l.aliases ?? []) put(t.tags, a, l.id);
    for (const e of l.extensions ?? []) {
      put(t.extensions, e.replace(/^\./, ""), l.id);
      put(t.tags, e.replace(/^\./, ""), l.id);
    }
    for (const n of l.filenames ?? []) put(t.names, n, l.id);
  }
  for (const [k, id] of Object.entries(TAGS)) t.tags.set(k, id);
  for (const [k, id] of Object.entries(EXTENSIONS)) put(t.extensions, k, id);
  for (const [k, id] of Object.entries(NAMES)) put(t.names, k, id);
  tables = t;
  return t;
}

/// A fence's tag, `ts` or `TypeScript` or `rs`, as one of Monaco's languages:
/// by its id, any of its aliases, or a file extension it claims. Null for no
/// tag, and for one there are no colours for.
export function languageNamed(tag: string | null | undefined): string | null {
  const name = tag?.trim().toLowerCase();
  if (!name) return null;
  const id = read().tags.get(name) ?? null;
  return id === "plaintext" ? null : id;
}

/// Monaco's id for a file's language: by its whole name (`Dockerfile`), then
/// by its extensions, the longest first (`page.html.liquid`), and
/// `plaintext`, uncoloured, for anything else.
export function languageOf(path: string): string {
  const { names, extensions } = read();
  const base = (path.split(/[\\/]/).pop() ?? "").toLowerCase();
  const named = names.get(base) ?? (base.startsWith(".env.") ? "ini" : undefined);
  if (named) return named;
  const parts = base.split(".");
  // `.gitignore` is a name, not an extension: the part before the first dot
  // is never one.
  for (let i = 1; i < parts.length; i++) {
    const id = extensions.get(parts.slice(i).join("."));
    if (id) return id;
  }
  return "plaintext";
}
