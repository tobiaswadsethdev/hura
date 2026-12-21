#!/usr/bin/env python3
"""Render docs/*.md into the docs section of gethura.app, site/docs/.

The site has no build step, so the pages this writes are committed next to the
rest of it, and `--check` (the `site:docs` moon task) fails when they are not
what docs/ would make now. Run it with no arguments after changing a doc.

The Markdown is the part of GitHub's the docs use: headings, paragraphs,
bullet and numbered lists (nested blocks inside an item too), fenced code,
tables, rules, links, pictures, code spans, bold and italic. Something outside that comes
out as text, so look at the page after writing something new. Heading ids are
GitHub's, so a link to `install.md#linux` lands in the same place here as on
GitHub. A link to a doc becomes a link to its page; a link to anything else in
the repository goes to it on GitHub.

Standard library only: python3 scripts/build-docs.py [--check]
"""

import argparse
import html
import json
import posixpath
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
OUT = ROOT / "site" / "docs"
REPO = "https://github.com/tobiaswadsethdev/hura"

# The sidebar, in order: (group, [(doc, label)]). `index` is the overview this
# script writes from docs/README.md's table; every other entry is docs/<doc>.md.
# A doc that is not here fails the build, so a new one cannot be forgotten.
NAV = [
    ("Getting started", [
        ("index", "Overview"),
        ("install", "Installing hura"),
        ("server", "The server"),
        ("configuration", "Configuration"),
    ]),
    ("Using hura", [
        ("desktop", "The desktop app"),
        ("ios", "The iPhone app"),
        ("shortcuts", "Keyboard shortcuts"),
        ("tickets", "Tickets and pull requests"),
        ("account", "Your hura cloud account"),
        ("notifications", "Notifications on a phone"),
        ("codex", "Codex"),
        ("worktrees", "Worktree sessions"),
    ]),
    ("Sandboxes", [
        ("policy", "Policy"),
        ("git-hosts", "Git hosts"),
        ("toolchains", "Toolchains"),
        ("skills", "Skills"),
        ("mcp", "MCP servers"),
        ("sandbox-image", "The sandbox image"),
    ]),
    ("Reference", [
        ("relay-api", "The relay's API"),
        ("cloud", "hura cloud"),
        ("architecture", "Architecture"),
        ("moon", "moon"),
    ]),
]

PAGES = [doc for _, items in NAV for doc, _ in items]
LABELS = {doc: label for _, items in NAV for doc, label in items}


def esc(s):
    return html.escape(s, quote=False)


def attr(s):
    return html.escape(s, quote=True)


def strip_tags(s):
    return html.unescape(re.sub(r"<[^>]+>", "", s))


def slugify(text):
    """GitHub's heading id: lower case, punctuation dropped, spaces to dashes."""
    return re.sub(r"[^\w\- ]", "", text.lower()).replace(" ", "-")


# --- inline ---------------------------------------------------------------

CODE_SPAN = re.compile(r"(`+)(.+?)(?<!`)\1(?!`)", re.S)
ESCAPED = re.compile(r"\\([!-/:-@\[-`{-~])")
IMAGE = re.compile(r"!\[([^\]]*)\]\(([^)\s]+)\)")
LINK = re.compile(r"\[((?:[^\[\]]|\x00\d+\x00)+)\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
BOLD = re.compile(r"\*\*(?=\S)(.+?)(?<=\S)\*\*", re.S)
EM_STAR = re.compile(r"(?<![*\w])\*(?=[^\s*])(.+?)(?<=[^\s*])\*(?![*\w])", re.S)
EM_UNDER = re.compile(r"(?<!\w)_(?=\S)(.+?)(?<=\S)_(?!\w)", re.S)
SLOT = re.compile(r"\x00(\d+)\x00")


def inline(text, link):
    """One block's text to HTML. `link` turns a Markdown href into the page's."""
    stash = []

    def keep(s):
        stash.append(s)
        return f"\x00{len(stash) - 1}\x00"

    def code(m):
        body = m.group(2).replace("\n", " ")
        if len(body) > 2 and body[0] == " " and body[-1] == " ":
            body = body[1:-1]
        return keep(f"<code>{esc(body)}</code>")

    text = CODE_SPAN.sub(code, text)
    text = ESCAPED.sub(lambda m: keep(esc(m.group(1))), text)
    text = esc(text)
    def image(m):
        src = link(html.unescape(m.group(2)))
        size = png_size(src)
        dims = f' width="{size[0]}" height="{size[1]}"' if size else ""
        return keep(f'<img src="{attr(src)}" alt="{attr(m.group(1))}"{dims} loading="lazy">')

    text = IMAGE.sub(image, text)
    def anchor(m):
        href, body = html.unescape(m.group(2)), m.group(1)
        # `[tickets.md](tickets.md)` reads as a file on GitHub; here it is a page.
        if re.fullmatch(r"[\w-]+\.md", body) and (label := getattr(link, "label", lambda _: None)(href)):
            before = m.string[:m.start()].rstrip()
            if label.startswith("The ") and before and before[-1] not in ".!?:(":
                label = "the" + label[3:]
            body = esc(label)
        return keep(f'<a href="{attr(link(href))}">') + body + keep("</a>")

    text = LINK.sub(anchor, text)
    text = BOLD.sub(r"<strong>\1</strong>", text)
    text = EM_STAR.sub(r"<em>\1</em>", text)
    text = EM_UNDER.sub(r"<em>\1</em>", text)
    text = re.sub(r" {2,}\n", "<br>\n", text)
    while SLOT.search(text):
        text = SLOT.sub(lambda m: stash[int(m.group(1))], text)
    return text


def png_size(src):
    """A picture's size in pixels, from its PNG header, so the page keeps its
    room before it loads and a link to a heading below one lands where it
    should. None for anything that is not one of the site's PNGs."""
    if src.startswith("images/"):
        path = DOCS / src
    elif src.startswith("../images/"):
        path = ROOT / "site" / src[3:]
    else:
        return None
    try:
        head = path.read_bytes()[:24]
    except OSError:
        return None
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    return int.from_bytes(head[16:20], "big"), int.from_bytes(head[20:24], "big")


# --- blocks ---------------------------------------------------------------

FENCE = re.compile(r"^( {0,3})(`{3,}|~{3,})\s*([\w+.-]*)")
HEADING = re.compile(r"^ {0,3}(#{1,6})\s+(.*?)(?:\s+#+)?\s*$")
RULE = re.compile(r"^ {0,3}([-*_])(?:\s*\1){2,}\s*$")
BULLET = re.compile(r"^( {0,3})([*+-])( +)(.*)$")
ORDERED = re.compile(r"^( {0,3})(\d{1,9})([.)])( +)(.*)$")
TABLE_RULE = re.compile(r"^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$")


def indent_of(line):
    return len(line) - len(line.lstrip(" "))


def table_cells(row):
    """A table row's cells, splitting on pipes that are not escaped or in code."""
    row = row.strip()
    if row.startswith("|"):
        row = row[1:]
    if row.endswith("|") and not row.endswith("\\|"):
        row = row[:-1]
    cells, cur, ticks, k = [], "", 0, 0
    while k < len(row):
        c = row[k]
        if c == "\\" and row[k + 1:k + 2] == "|":
            cur += "\\|" if ticks == 0 else "|"
            k += 2
        elif c == "`":
            run = len(row[k:]) - len(row[k:].lstrip("`"))
            ticks = run if ticks == 0 else (0 if run == ticks else ticks)
            cur += "`" * run
            k += run
        elif c == "|" and ticks == 0:
            cells.append(cur.strip())
            cur, k = "", k + 1
        else:
            cur += c
            k += 1
    cells.append(cur.strip())
    return cells


class Page:
    """One doc rendered: its body, its headings, and the ids they were given."""

    def __init__(self, link):
        self.link = link
        self.ids = {}
        self.toc = []  # (level, id, html)
        self.title = None

    def inline(self, text):
        return inline(text, self.link)

    def heading(self, level, text):
        body = self.inline(text)
        if level == 1 and self.title is None:
            self.title = strip_tags(body)
            return "h1", f"<h1>{body}</h1>"
        base = slugify(strip_tags(body))
        n = self.ids.get(base, 0)
        self.ids[base] = n + 1
        hid = base if n == 0 else f"{base}-{n}"
        if level in (2, 3):
            self.toc.append((level, hid, body))
        return "h", (
            f'<h{level} id="{hid}">{body}'
            f'<a class="anchor" href="#{hid}" aria-label="Link to this section">#</a></h{level}>'
        )

    def starts_block(self, lines, i):
        line = lines[i]
        if HEADING.match(line) or FENCE.match(line) or RULE.match(line) or BULLET.match(line):
            return True
        m = ORDERED.match(line)
        if m and m.group(2) == "1":
            return True
        return line.lstrip().startswith("|") and i + 1 < len(lines) and bool(TABLE_RULE.match(lines[i + 1]))

    def blocks(self, lines):
        """Lines to a list of (kind, html), kind telling a paragraph from the rest."""
        out, i, n = [], 0, len(lines)
        while i < n:
            line = lines[i]
            if not line.strip():
                i += 1
                continue
            if m := FENCE.match(line):
                pad, mark, lang = len(m.group(1)), m.group(2), m.group(3)
                body, i = [], i + 1
                while i < n and not (lines[i].strip().startswith(mark[0] * len(mark)) and not lines[i].strip().strip(mark[0])):
                    cut = min(pad, indent_of(lines[i]))
                    body.append(lines[i][cut:])
                    i += 1
                i += 1
                code = esc("\n".join(body))
                cls = f' class="language-{attr(lang)}"' if lang else ""
                label = f' data-lang="{attr(lang)}"' if lang else ""
                out.append(("pre", f'<div class="code"{label}><pre><code{cls}>{code}</code></pre></div>'))
                continue
            if m := HEADING.match(line):
                out.append(self.heading(len(m.group(1)), m.group(2)))
                i += 1
                continue
            if RULE.match(line):
                out.append(("hr", "<hr>"))
                i += 1
                continue
            if BULLET.match(line) or ORDERED.match(line):
                block, i = self.list(lines, i)
                out.append(("list", block))
                continue
            if line.lstrip().startswith("|") and i + 1 < n and TABLE_RULE.match(lines[i + 1]):
                head = table_cells(line)
                i += 2
                rows = []
                while i < n and lines[i].strip() and "|" in lines[i]:
                    rows.append(table_cells(lines[i]))
                    i += 1
                th = "".join(f"<th>{self.inline(c)}</th>" for c in head)
                thead = f"<thead><tr>{th}</tr></thead>" if any(head) else ""
                trs = "".join(
                    "<tr>" + "".join(f"<td>{self.inline(c)}</td>" for c in (r + [""] * len(head))[:len(head)]) + "</tr>"
                    for r in rows
                )
                out.append(("table", f'<div class="table"><table>{thead}<tbody>{trs}</tbody></table></div>'))
                continue
            para = [line.strip()]
            i += 1
            while i < n and lines[i].strip() and not self.starts_block(lines, i):
                para.append(lines[i].strip() if not lines[i].endswith("  ") else lines[i].lstrip())
                i += 1
            out.append(("p", f"<p>{self.inline(chr(10).join(para))}</p>"))
        return out

    def list(self, lines, i):
        n = len(lines)
        first = BULLET.match(lines[i])
        ordered = first is None
        start = int(ORDERED.match(lines[i]).group(2)) if ordered else 1

        def marker(line):
            m = (ORDERED if ordered else BULLET).match(line)
            if m and indent_of(line) == indent_of(lines[i]):
                return m
            return None

        items, loose = [], False
        while i < n and (m := marker(lines[i])):
            groups = m.groups()
            col = sum(len(g) for g in groups[:-1])
            body, i = [groups[-1]], i + 1
            while i < n:
                line = lines[i]
                if not line.strip():
                    j = i
                    while j < n and not lines[j].strip():
                        j += 1
                    if j < n and indent_of(lines[j]) >= col:
                        body.extend([""] * (j - i))
                        i = j
                        continue
                    break
                if indent_of(line) >= col:
                    body.append(line[col:])
                elif marker(line) or self.starts_block(lines, i):
                    break
                else:
                    body.append(line.strip())  # a lazy continuation
                i += 1
            if "" in body[:-1]:
                loose = loose or any(b.strip() for b in body[body.index(""):])
            items.append(body)
            j = i
            while j < n and not lines[j].strip():
                j += 1
            if j < n and marker(lines[j]):
                loose = loose or j > i
                i = j
            else:
                break

        lis = []
        for body in items:
            parts = self.blocks(body)
            if not loose:
                parts = [(k, h[3:-4] if k == "p" else h) for k, h in parts]
            lis.append("<li>" + "\n".join(h for _, h in parts) + "</li>")
        tag = "ol" if ordered else "ul"
        open_tag = f'<ol start="{start}">' if ordered and start != 1 else f"<{tag}>"
        return open_tag + "\n" + "\n".join(lis) + f"\n</{tag}>", i


# --- links ----------------------------------------------------------------

def linker(source):
    """Hrefs in docs/<source> to where they go from site/docs/."""
    here = posixpath.dirname(f"docs/{source}")

    def doc(href):
        """The page a href is, if it is one of the docs."""
        path = posixpath.normpath(posixpath.join(here, href.partition("#")[0]))
        if path.startswith("docs/") and path.endswith(".md") and path[5:-3] in PAGES:
            return path[5:-3]
        return None

    def link(href):
        if re.match(r"^[a-z][a-z0-9+.-]*:", href) or href.startswith("#"):
            return href
        path, _, frag = href.partition("#")
        frag = f"#{frag}" if frag else ""
        target = posixpath.normpath(posixpath.join(here, path))
        if target == "docs/README.md":
            return f"./{frag}"
        if page := doc(href):
            return f"{page}.html{frag}"
        # Pictures: the docs' own are copied beside the pages, and the landing
        # page's are already on the site, one directory up.
        if target.startswith("docs/images/"):
            return target[len("docs/"):]
        if target.startswith("site/images/"):
            return "../" + target[len("site/"):]
        kind = "tree" if (ROOT / target).is_dir() else "blob"
        return f"{REPO}/{kind}/main/{target}{frag}"

    link.label = lambda href: LABELS.get(doc(href) or "")
    return link


# --- pages ----------------------------------------------------------------

# Each doc ends with a rule and a line of links back to the index and the
# README, which the sidebar does here.
BACKLINKS = re.compile(r"\n-{3,}\s*\n+\[← Documentation\][^\n]*\s*$")


def sidebar(current):
    groups = []
    for group, items in NAV:
        links = "".join(
            f'<li><a href="{"./" if doc == "index" else doc + ".html"}"'
            + (' aria-current="page"' if doc == current else "")
            + f">{esc(label)}</a></li>"
            for doc, label in items
        )
        groups.append(f'<p class="side-group">{esc(group)}</p><ul>{links}</ul>')
    return "\n".join(groups)


def toc_html(toc):
    if not toc:
        return ""
    items = "".join(
        f'<li class="toc-{level}"><a href="#{hid}">{strip_anchor_links(body)}</a></li>'
        for level, hid, body in toc
    )
    return f'<p class="toc-title">On this page</p><ul>{items}</ul>'


def strip_anchor_links(body):
    """A heading's HTML without its links, so a TOC entry is one link."""
    return re.sub(r"</?a\b[^>]*>", "", body)


def pager(current):
    k = PAGES.index(current)
    cells = []
    for doc, rel, cls in ((PAGES[k - 1] if k else None, "Previous", "prev"),
                          (PAGES[k + 1] if k + 1 < len(PAGES) else None, "Next", "next")):
        if doc is None:
            cells.append("<span></span>")
            continue
        href = "./" if doc == "index" else f"{doc}.html"
        cells.append(f'<a class="pager-{cls}" href="{href}"><span>{rel}</span>{esc(LABELS[doc])}</a>')
    return f'<nav class="pager" aria-label="Previous and next">{"".join(cells)}</nav>'


def page_html(doc, title, description, article, toc, source):
    edit = (
        f'<p class="edit"><a href="{REPO}/blob/main/docs/{source}">Edit this page on GitHub</a></p>'
        if source else ""
    )
    head_title = "hura docs" if doc == "index" else f"{title} · hura docs"
    return f"""<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{esc(head_title)}</title>
  <meta name="description" content="{attr(description)}">
  <meta property="og:title" content="{attr(head_title)}">
  <meta property="og:description" content="{attr(description)}">
  <meta property="og:image" content="https://gethura.app/images/desktop-ask.png">
  <meta name="theme-color" content="#0b1711">
  <link rel="icon" href="../images/icon.svg" type="image/svg+xml">
  <link rel="icon" href="../images/icon.png" type="image/png">
  <link rel="apple-touch-icon" href="../images/apple-touch-icon.png">
  <link rel="stylesheet" href="../style.css">
  <link rel="stylesheet" href="docs.css">
  <script>document.documentElement.classList.add("js")</script>
  <script src="docs.js" defer></script>
</head>
<!-- Written by scripts/build-docs.py{f" from docs/{source}" if source else ""}. Change that, not this. -->
<body class="docs">
  <div class="aurora" aria-hidden="true"><i></i></div>
  <header class="nav docs-nav">
    <div class="docs-brand">
      <button class="menu-button" type="button" aria-controls="docs-side" aria-expanded="false" aria-label="Contents" hidden>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg>
      </button>
      <a class="brand" href="../"><img src="../images/icon.svg" alt="" width="28" height="28">hura</a>
      <a class="docs-label" href="./">Docs</a>
    </div>
    <button class="search-button" type="button" hidden>
      <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/></svg>
      <span>Search the docs</span><kbd>⌘K</kbd>
    </button>
    <nav>
      <a href="../">Home</a>
      <a href="{REPO}">GitHub</a>
      <a class="nav-cta" href="../#download">Download</a>
    </nav>
  </header>

  <div class="docs-shell">
    <aside class="docs-side" id="docs-side">
      <nav aria-label="Documentation">
{sidebar(doc)}
      </nav>
    </aside>

    <main class="docs-main">
      <article class="prose">
{article}
      </article>
      {edit}
      {pager(doc)}
    </main>

    <aside class="docs-toc" aria-label="On this page">
      {toc_html(toc)}
    </aside>
  </div>

  <footer>
    <span>hura · Apache-2.0</span>
    <a href="{REPO}">GitHub</a>
    <a href="./">Docs</a>
    <a href="../privacy.html">Privacy</a>
  </footer>

  <dialog class="search" aria-label="Search the docs">
    <div class="search-field">
      <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/></svg>
      <input type="search" placeholder="Search the docs" aria-label="Search the docs" autocomplete="off" spellcheck="false">
      <kbd>esc</kbd>
    </div>
    <ul class="search-results" role="listbox"></ul>
  </dialog>
</body>
</html>
"""


def sections(doc, title, article):
    """The page cut at each h2 and h3, as plain text, for search.json."""
    url = "./" if doc == "index" else f"{doc}.html"
    parts = re.split(r'(<h[23] id="[^"]+">.*?</h[23]>)', article)
    out, heading, anchor = [], "", ""
    for part in parts:
        if m := re.match(r'<h[23] id="([^"]+)">(.*?)</h[23]>', part):
            anchor, heading = m.group(1), strip_tags(re.sub(r'<a class="anchor".*?</a>', "", m.group(2)))
            continue
        part = re.sub(r"<h1>.*?</h1>", "", part)
        part = re.sub(r"</?(?:p|li|ul|ol|pre|div|table|tr|td|th|br)\b[^>]*>", " ", part)
        text = re.sub(r"\s+", " ", strip_tags(part)).strip()
        if text or heading:
            out.append({"p": LABELS[doc] if doc != "index" else title, "h": heading,
                        "u": url + (f"#{anchor}" if anchor else ""), "t": text})
    return out


def descriptions():
    """docs/README.md's table: what each doc covers, in its own words."""
    out = {}
    for line in (DOCS / "README.md").read_text().splitlines():
        if m := re.match(r"^\|\s*\[([\w-]+)\.md\]\([^)]*\)\s*\|\s*(.+?)\s*\|\s*$", line):
            out[m.group(1)] = m.group(2)
    return out


def render():
    """Every file the docs section is made of, as {path under site/docs: text,
    or bytes for a picture}."""
    files, index, problems = {}, [], []
    about = descriptions()

    on_disk = {p.stem for p in DOCS.glob("*.md")} - {"README"}
    for doc in sorted(on_disk - set(PAGES)):
        problems.append(f"docs/{doc}.md is not in NAV in scripts/build-docs.py")
    for doc in sorted(set(PAGES) - on_disk - {"index"}):
        problems.append(f"NAV names {doc}, and there is no docs/{doc}.md")

    rendered = {}
    for doc in PAGES:
        if doc == "index" or doc not in on_disk:
            continue
        source = f"{doc}.md"
        text = BACKLINKS.sub("\n", (DOCS / source).read_text())
        page = Page(linker(source))
        article = "\n".join(h for _, h in page.blocks(text.splitlines()))
        rendered[doc] = (page, article)

    # The overview: docs/README.md's table, as the sidebar's groups.
    link = linker("README.md")
    cards = []
    for group, items in NAV:
        entries = "".join(
            f'<a class="doc-card" href="{doc}.html"><strong>{esc(LABELS[doc])}</strong>'
            f"<span>{inline(about.get(doc, ''), link)}</span></a>"
            for doc, _ in items if doc != "index"
        )
        cards.append(f'<h2 id="{slugify(group)}">{esc(group)}</h2>\n<div class="doc-cards">{entries}</div>')
    overview = (
        '<h1>hura <span class="accent">documentation</span></h1>\n'
        '<p class="lede">Installing hura, running the server, and everything the desktop '
        "app, the iPhone app and the sandboxes can do. New here? Start with "
        '<a href="install.html">Installing hura</a>.</p>\n' + "\n".join(cards)
    )
    index_page = Page(link)
    index_page.toc = [(2, slugify(g), esc(g)) for g, _ in NAV]
    rendered["index"] = (index_page, overview)

    for doc, (page, article) in rendered.items():
        title = "hura documentation" if doc == "index" else (page.title or LABELS[doc])
        description = strip_tags(inline(about.get(doc, ""), page.link)) or title
        if doc != "index":
            description = f"{title}: {description}"
        source = None if doc == "index" else f"{doc}.md"
        files[f"{'index' if doc == 'index' else doc}.html"] = page_html(doc, title, description, article, page.toc, source)
        index.extend(sections(doc, title, article))

    # A link to a section of another page has to find that section.
    ids = {doc: set(page.ids) | {h for _, h, _ in page.toc} for doc, (page, _) in rendered.items()}
    for doc, (_, article) in rendered.items():
        for href in re.findall(r'href="([\w-]+)\.html#([^"]+)"', article):
            if href[0] in ids and href[1] not in ids[href[0]]:
                problems.append(f"docs/{doc}.md links to {href[0]}.md#{href[1]}, which has no such heading")
        for frag in re.findall(r'href="#([^"]+)"', article):
            if frag not in ids[doc]:
                problems.append(f"docs/{doc}.md links to #{frag}, which has no such heading")

    for image in sorted((DOCS / "images").glob("*")):
        files[f"images/{image.name}"] = image.read_bytes()

    # And a picture has to be there.
    for doc, (_, article) in rendered.items():
        for src in re.findall(r'<img src="([^"]+)"', article):
            if src.startswith("images/"):
                path = DOCS / src
            elif src.startswith("../"):
                path = ROOT / "site" / src[3:]
            else:
                continue
            if not path.exists():
                problems.append(f"docs/{doc}.md shows {src}, which is not there")

    files["search.json"] = json.dumps(index, ensure_ascii=False, separators=(",", ":")) + "\n"
    return files, problems


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail if site/docs is not what docs/ makes")
    args = parser.parse_args()

    files, problems = render()
    for problem in problems:
        print(f"error: {problem}", file=sys.stderr)
    if problems:
        return 1

    # Hand-written files that live beside the generated ones.
    keep = {"docs.css", "docs.js"}
    on_disk = sorted(p.relative_to(OUT).as_posix() for p in OUT.rglob("*") if p.is_file()) if OUT.exists() else []
    stale = [name for name in on_disk if name not in files and name not in keep]

    def same(name, content):
        path = OUT / name
        if not path.exists():
            return False
        return (path.read_bytes() if isinstance(content, bytes) else path.read_text()) == content

    if args.check:
        wrong = [name for name, content in files.items() if not same(name, content)]
        if wrong or stale:
            for name in wrong:
                print(f"site/docs/{name} is out of date", file=sys.stderr)
            for name in stale:
                print(f"site/docs/{name} is left over from a doc or picture that is gone", file=sys.stderr)
            print("run: python3 scripts/build-docs.py", file=sys.stderr)
            return 1
        return 0

    for name, content in files.items():
        if not same(name, content):
            path = OUT / name
            path.parent.mkdir(parents=True, exist_ok=True)
            if isinstance(content, bytes):
                path.write_bytes(content)
            else:
                path.write_text(content)
            print(f"wrote site/docs/{name}")
    for name in stale:
        (OUT / name).unlink()
        print(f"removed site/docs/{name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
