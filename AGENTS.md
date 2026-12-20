# Notes for coding agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first: the loop, the house style and
how releases work are there, and they apply to you too. The map of the code is
[docs/architecture.md](docs/architecture.md). This file is the two things that
are easiest to leave behind when a change is otherwise done: the docs and the
pictures.

## Keep the docs true

The docs in [docs/](docs/README.md) are what people read instead of the code,
on GitHub and at [gethura.app/docs](https://gethura.app/docs/). A change that
someone using hura could notice updates them **in the same change**. That
covers:

- a `hurad` command, subcommand or flag, its output, or a `hurad doctor` check
  and its fix line;
- a key in `config.toml`, a default, a path, an environment variable;
- anything in the apps with a name on it: a screen, pane, tab, menu item,
  button, setting, shortcut or message -- the docs quote the labels exactly,
  in bold, as the app writes them;
- behaviour: what happens, when, and what it costs (a token's reach, a hole in
  the isolation -- say it plainly, as [docs/mcp.md](docs/mcp.md) does);
- anything removed: delete what the docs say about it rather than leave it.

Find the places with `grep -rn` over `docs/` and `README.md` for the old name,
label or flag, not just the page you expect. A feature with no page gets a
section in the page it belongs to, or a new page if it is big enough to need
one; a new page goes in the table in `docs/README.md` and in `NAV` at the top
of `scripts/build-docs.py`, which is the site's sidebar.

Write as the docs already do: plain declarative sentences, British spelling,
no marketing, no emoji, what a thing is for before how it works. Link another
page as `[tickets.md](tickets.md)` or to a heading as `tickets.md#setting-one-up`
(GitHub's heading ids); renaming a heading means finding the links to it.

Then render the site's copy and commit it with the change:

```sh
python3 scripts/build-docs.py           # writes site/docs/
python3 scripts/build-docs.py --check   # what CI's site:docs task runs
```

Never edit `site/docs/*.html` or `search.json` by hand. `--check` also fails on
a doc missing from `NAV`, a link to a heading that is not there, and a picture
that is not there.

## Keep the pictures true

A screen that is pictured and has changed gets its picture taken again, in the
same change. **Never draw the app's UI in a code block**; show a screenshot.
Diagrams of how things connect are fine as text.

| where | what | used by |
| --- | --- | --- |
| `site/images/desktop-*.png` | the desktop window | the landing page, and docs that show them from `../site/images/` |
| `site/images/ios-*.png` | the iPhone app | the landing page and `docs/ios.md` |
| `docs/images/*.png` | the desktop app's screens and parts of them | the docs and the README |

**The desktop's** are all scenes in
[`apps/desktop/shots/scenes.js`](apps/desktop/shots/scenes.js): each names the
files it writes and the steps that set the window up. On a Mac:

```sh
node apps/desktop/shots/take.mjs                 # every scene
node apps/desktop/shots/take.mjs events policy   # just these
```

It builds the app, runs it against `scripts/fake-hurad.py`, drives the page
from inside (synthetic clicks into the window are refused without
Accessibility permission) and captures the window. Retake the scenes that show
what you changed, **look at every picture it wrote** before committing it, and
update the alt text where the picture now shows something else. A new picture
is a new scene; data a scene needs and the fake lacks goes into the fake, so
the next retake has it too. Off a Mac, say in the pull request which scenes
need retaking rather than leave stale ones unmentioned.

**The iPhone's** are taken by hand in a simulator against the same fake
(`-HuraOpen <screen>` goes straight to a screen; the fake prints the launch
line), scaled to 645 pixels wide: see [site/README.md](site/README.md).

Every picture is of the real app against the fake. Nothing is mocked up, and
nothing private is in one.
