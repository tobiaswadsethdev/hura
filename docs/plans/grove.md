# Plan: Grove, hura's own look

hura took T3 Code's look in [t3-style-desktop.md](t3-style-desktop.md) and
[t3-style-ios.md](t3-style-ios.md). It kept the features that came with it
but now drops the look for one of its own, called Grove after the icon: a
seed pod in cream on deep green, with a blue glow at its heart. Both apps
take it. On the phone it sits under the system's Liquid Glass rather than
beside it.

The directions were drawn before anything was decided, and the mockups are
kept: [desktop.html](../design/desktop.html) ("B + Grove" is the one chosen)
and [ios.html](../design/ios.html) ("B · Grove glass").

## Why

T3 Code's look was a good teacher: one calm surface, hairlines instead of
greys, a composer that does a lot quietly. But it is T3 Code's. The black and
grey with one blue made hura read as a copy of it. The parts that are hura's
own (the sandbox, the policy, the trackers) had no look that said so.

The icon and the site already have a palette nobody else uses. The pull
request and ticket pages already have a layout that reads well, and the rest
of the window can grow into it.

## Decisions

| | |
|---|---|
| **The palette** | Grove, from the icon and `site/style.css`. Dark is green-black (`#0b1711`) with cream ink (`#f3ead7`), and cards a step up in green. Light is cream paper (`#fbf7ee`) with deep green ink (`#14261c`). |
| **The accent** | Cream in dark, deep green (`#1d4b36`) in light. It is the primary button, the focus ring, a link and a mention. It is never blue, because blue means working. |
| **The states** | Working is the pod's glow (`#8ad8ff`), needs you is amber, done is green and failed is coral-red, each in a deeper shade on light. As before, nothing else may use them. |
| **The layout (desktop)** | The page: what the pull request and ticket views have now. A hero with the title, its state as a pill, the branch, the model and the sandbox; tabs under it; cards in a reading column; facts in a column on the right. A session becomes one: Conversation, Changes, Sandbox, Ports and Shell are its tabs, and what the sandbox did shows as facts beside the conversation. |
| **The type** | The UI stays in the system's sans (Mona Sans off a Mac). Titles (a page's hero, the brand) are set in a serif: New York on Apple platforms. Elsewhere we need a bundled OFL serif, still to be chosen (Source Serif 4 is the first candidate). |
| **The phone** | Grove glass. The system's iOS 26 parts are used as they are: a `TabView` with search as its own tab, glass toolbars, swipe actions, sheets and `.glassProminent` buttons. They sit over a Grove canvas (green-black, lit from the top by the glow) with translucent tinted cards, so the glass takes on the colour. Before iOS 26 the same layout falls back to a material, as `Glass.swift` does; the app needs iOS 18. |
| **The tokens are still the contract** | Every colour comes from the custom properties at the top of `style.css` and from `Theme.swift`, under the same names. The first phase changes only their values, so the whole window turns at once and nothing moves. |
| **Kept from T3 Code** | The features and the behaviour: the composer and its footer, the work log, the queue, steer, `@` mentions, the drawer, the tooltips. Only the look changes. |

## Phases

- [x] **0. The palette.** Grove's values in place of T3 Code's, in both
  themes: `style.css`'s tokens, `Theme.swift`, and the phone's accent colour
  in the asset catalogue. No layout change. Check the terminal, Monaco and the
  diff (which copy the palette through `palette.ts`), and the contrast of the
  states on both canvases.
- [x] **1. The type.** The serif for titles: the page hero, the brand in the
  sidebar's head, a screen's title, and the phone's large titles. A bundled
  serif for Windows and Linux.
  *Done:* `--font-title` (Tailwind's `font-display`) is `ui-serif`, New York
  in WebKit on a Mac, then Source Serif 4 with its optical sizes, bundled.
  It sets the page hero, a page's section heads, the new worktree's
  question, About's mark and the sidebar's name. On the phone, large titles
  (through the navigation bar's appearance, `Titles.useSerif()`) and a
  ticket's or pull request's title are in New York.
- [x] **2. The session as a page.** The header over the conversation becomes
  the hero (title, state, branch, model, sandbox, and Open pull request),
  with the tabs under it. The right panel's tabs move into the page's:
  Changes, Sandbox and Ports are tabs, and the Conversation tab keeps a facts
  column (this session, network, policy) that can fold away. Shells stay in
  the drawer, with Shell as a tab that opens it.
  *Done:* the head (`shell/SessionHero.tsx`), between the header and the
  tabs: the title in the serif with the slug beside it, then where it stands
  as a pill in the sidebar's words and the states' colours, its branch and
  what it grew from, the diff, the model, sandboxed or not, and its pull
  request and ticket as chips that open them. The breadcrumb and the panel's
  toggles stay in the header over it, as the pull request's page keeps its
  bar. *Merged, but beside rather than behind:* the panel's views did not
  become tabs in place of the conversation, since the files, the diff and
  the sandbox's activity are read beside it. Instead the panel is a column
  of the page, as a pull request's facts are of its: the head runs across
  both columns, the panel's tabs (Files, Git, Sandbox, Ports, Facts) sit in
  the same row as the worktree's and are drawn as they are, and the panel
  no longer stands at the window's full height with a strip of its own in
  the title bar. Its width, its handle and its toggle in the header are as
  they were.
  *The tabs* under the head are the page's: a label after its mark (the
  agent's on a conversation, a file's kind, a diff, a shell, a preview) and a
  rule in the primary under the open one, the cross only on the open one and
  under the pointer. They scroll in a strip of their own that the wheel
  scrolls sideways and that fades at an edge with more past it, with new and
  the drawer's toggle kept after it; the open tab is scrolled into view. The
  drawer's shells take the same strip.
  *The conversation and its composer* (docs/design/chat.html, "A · One
  card"): the composer is one card, as the phone's. Along its top the work
  beside the conversation, one or two as chips and more as the newest and a
  summary that opens a tray of all of them; Claude's question and an
  earlier message being edited are sections of the card. Its footer is the
  phone's: + (attach, send later, put aside), the model and the mode as
  pills, the context and the round button, the pills down to their marks in
  a narrow column. The pull request's bar left the conversation for the
  head. In the thread, each of the agent's turns is headed with its mark
  and name, and a turn's steps hang from a timeline.
- [x] **3. The sidebar.** Rows as the pages have them: the state as a pill on
  the right rather than a glyph, with the primary New session button.
  *Done:* a row's state is a pill tinted with its own colour, and New
  Worktree (New Chat outside a project) is a full-width primary button under
  the search, in place of the icon beside it.
  *Then as rows* (docs/design/lists.html, "A · Rows"): a session is a row,
  the title first, its state as a dot before it and a word where the age
  would be, and one quiet line under it (the branch, the pull request, the
  diff, and only the marks that are news). One waiting on you says what it
  asks in an amber line. Only the open one is a card. Tickets and pull
  requests are rows in the same shape: a mark in the colour of where it
  stands, the title and its age, and the key, the status or the review as a
  pill, and the rest under them. *Rethought* (docs/design/inbox.html,
  layout 3): a pull request is led by its author's picture with the forge's
  mark on it, a ticket by its mark ringed in its status's colour; the title
  takes one line with its age, and under it one sentence where a state is a
  word in its colour rather than a pill ("#229 · Changes requested · on
  saved-carts · checks failing"), cut short at the end, the worktree on it
  early so it is the last to go.
  *The foot* (docs/design/foot.html, B): where you are, as your initials,
  the server and whether it answers, opening a menu of the servers and the
  screens; and the tickets and pull requests as two toggles, the pull
  requests' count in amber while some wait on you. *The shelves*, Pinned,
  Snoozed and Settled, are headed as a project is, with their marks, and
  their rows are on the rows' grid: the shelf's mark in the dot's place and
  a short note (in 3h, Sun, 1d).
- [x] **4. The phone's canvas.** The Grove canvas and its glow behind the
  lists, the conversation and the detail screens. Cards as a translucent tint
  (`.card()`), and large titles in New York.
  *Done:* `GroveCanvas` (`.groveCanvas()`, and `canvasBackground()` through
  it) is the canvas lit from above the top by `.canvasGlow`, behind the
  servers, a server's worktrees, the inbox, the conversation, usage, the
  new worktree, the scripts and a project's defaults. `.card()` and a
  `CanvasForm`'s rows are `.cardTint`, the ink at 6% in dark and paper at 72%
  in light, and the worktree list's rows are clear, so the glow runs on
  behind them. `.surface` stays opaque for what floats.
- [x] **5. The phone's glass.** On iOS 26: `TabView` with `Tab(role:
  .search)` and `.tabBarMinimizeBehavior(.onScrollDown)`, toolbar buttons in
  shared glass, permission choices as `.glassProminent` and `.glass`, the
  pull request's segmented control and its bottom bar of actions.
  *Done:* from iOS 18 the tabs are `Tab`s and Search has the search role,
  which iOS 26 draws as its own glass button, and the bar folds away on
  scrolling down; on 17 the same four as items. `prominentButton()` is
  `.glassProminent` on 26 and `.borderedProminent` before, always in the
  accent's ink, and every prominent button that was the accent uses it. A
  pull request floats Review, prominent, beside Comment, in one glass group.
  *Changed on the way:* no bottom bar, since the screen had chosen floating
  buttons over one (a bar's scroll edge dims the whole width), and no
  segmented control, since the pull request reads as one form with its
  files and commits a tap away.
  *The composer,* after Messages and the Claude app: shut, one capsule of
  glass (attach, the message, send or stop); open while writing or with
  anything in it, a card growing with the message, with attach, the model
  and the mode as pills, the context and send under it. Send Later moved
  into the `+` menu with Put Aside, so the model keeps its effort.
- [ ] **6. The rest,** screen by screen in both themes on both apps:
  settings, the create forms, dialogs, empty states, the widgets and the
  notification's look.
  *Done so far:* the Live Activity in the app's shape: one row a session,
  its state as the sidebar's dot, the counts in the sidebar's words ("1
  working · 1 needs you"), Allow as the cream primary and Deny a quiet coral;
  the Dynamic Island marks it with the dot; and as the `.small` family on
  CarPlay's dashboard and the Watch's Smart Stack, the counts and the session
  that matters, with no buttons. For that the app needs iOS 18, as the
  families are iOS 18's and a widget can't take them only where they exist. Checked against `fake-hurad`: the
  desktop's workspace in dark and light, and on the phone the servers, a
  server's worktrees, the inbox, a conversation with a permission prompt
  and one with a question, and a pull request, in both. *Still to do:*
  settings and the dialogs looked at screen by screen (they take the
  palette through the tokens, but have not been looked at), the
  screenshots in `docs/images` and on the site, and the comments that
  still credit T3 Code for a look that is no longer its.
