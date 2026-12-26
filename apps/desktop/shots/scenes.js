// Every screenshot of the desktop app in the docs, the README and on
// gethura.app, as the steps that set it up. take.mjs reloads the window,
// runs `prepare`, then a scene's `run`, and captures the window: all of it,
// or `crop` (in points, of the 1280x800 window). `out` is where it goes,
// from the repository's root; one capture can be several files.
//
// The data is scripts/fake-hurad.py's: relay-tls waits on a permission,
// docs-search is working, and so on. A scene that needs something the fake
// does not have is a change to the fake, not a mock here.

const SIDEBAR = "Projects sidebar width";
const DOCK = "Dock width";
const TICKETS = "Tickets width";

/// What every scene starts from: dark, at the size the window opens at, and
/// the columns at the widths the landing page's shots have always had.
export async function prepare(h) {
  const { applyAppearance } = await import("/src/theme.ts");
  applyAppearance("dark");
  // The window opens at 1280x800 (tauri.conf.json), and the app may not
  // resize itself, so a scene that finds it otherwise says so.
  if (innerWidth !== 1280 || innerHeight !== 800) throw new Error(`the window is ${innerWidth}x${innerHeight}`);
  await h.until(() => h.find("New Worktree"));
  await h.sleep(600);
  await h.width(SIDEBAR, 250);
  await h.width(DOCK, 300);
  // The window keeps its layout across a reload, so a scene that shut the
  // tickets column leaves it shut for the next: open it again.
  if (!h.$(`[role=separator][aria-label="${TICKETS}"]`)) {
    h.click(h.$('button[aria-label="Tickets and pull requests"]'));
    await h.until(() => h.$(`[role=separator][aria-label="${TICKETS}"]`));
  }
  await h.width(TICKETS, 290);
}

async function open(h, session) {
  h.click(h.find(session, "[role=treeitem], li, a, button, div"));
  await h.until(() => h.$("h1")?.textContent.trim() === session);
  await h.sleep(500);
}

/// The tickets column's tab: "Tickets" or "Pull Requests".
async function inbox(h, which) {
  const tab = h.$$("[aria-label]").find((b) => b.getAttribute("aria-label").startsWith(`${which},`));
  if (!tab) throw new Error(`no ${which} tab`);
  h.click(tab);
  await h.sleep(500);
}

async function dock(h, tab) {
  // The panel's tabs are icons at this width; their names are their labels.
  const t = h.$$("[role=tab], button").find((b) => b.getAttribute("aria-label") === tab || b.textContent.trim() === tab);
  if (!t) throw new Error(`no panel tab ${tab}`);
  h.click(t);
  await h.sleep(500);
}

/// Shut the tickets column, for a scene about the page itself.
async function noTickets(h) {
  if (!h.$(`[role=separator][aria-label="${TICKETS}"]`)) return;
  h.click(h.$('button[aria-label="Tickets and pull requests"]'));
  await h.sleep(400);
}

export const scenes = {
  // The window as a whole: a worktree asking for a permission, its files,
  // and the pull requests waiting on you.
  workspace: {
    out: ["site/images/desktop-ask.png", "docs/images/workspace.png"],
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Pull Requests");
      await dock(h, "Files");
    },
  },

  // A working session's conversation beside its Git tab.
  chat: {
    out: ["site/images/desktop-chat.png", "docs/images/chat.png"],
    async run(h) {
      await open(h, "docs-search");
      await inbox(h, "Pull Requests");
      await dock(h, "Git");
    },
  },

  // A code review's findings, on their own card in the conversation.
  findings: {
    out: ["docs/images/findings.png"],
    crop: { x: 250, y: 183, w: 725, h: 440 },
    async run(h) {
      await open(h, "checkout-flow");
      await noTickets(h);
      const card = await h.until(() => h.$(".chat-findings")?.closest(".chat-tool"));
      // The folded steps above it, and the reply that talks about it.
      card.scrollIntoView({ block: "start" });
      const { scrollParent } = await import("/src/Fold.tsx");
      scrollParent(card)?.scrollBy(0, -50);
      await h.sleep(500);
      const r = card.getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].map(Math.round).join(" ");
    },
  },

  // The Git tab with a review written and not yet sent.
  review: {
    out: ["docs/images/review.png"],
    async run(h) {
      await open(h, "docs-search");
      await noTickets(h);
      await h.width(DOCK, 420);
      await dock(h, "Git");
      await h.until(() => h.find("Send Review to the Agent"));
    },
  },

  // The Sandbox tab's Activity, wide enough for every host to fit.
  events: {
    out: ["docs/images/events.png"],
    async run(h) {
      await open(h, "relay-tls");
      await noTickets(h);
      await h.width(DOCK, 420);
      await dock(h, "Sandbox");
      h.click(h.find("Activity"));
      await h.sleep(500);
    },
  },

  // A denied host's menu.
  "events-menu": {
    out: ["docs/images/events-menu.png"],
    crop: { x: 620, y: 240, w: 660, h: 310 },
    async run(h) {
      await scenes.events.run(h);
      // On the host's name, as a person would right-click it.
      const host = h.$$("span, div").filter((e) => e.textContent.trim() === "fonts.googleapis.com:443").at(-1);
      h.contextMenu(host);
      await h.until(() => h.$$("[role=menuitem]").length);
      await h.sleep(400);
      const r = h.$("[role=menu]").getBoundingClientRect();
      return [r.x, r.y, r.width, r.height].map(Math.round).join(" ");
    },
  },

  // The Sandbox tab's Rules.
  policy: {
    out: ["docs/images/policy.png"],
    async run(h) {
      await scenes.events.run(h);
      h.click(h.find("Rules"));
      await h.sleep(500);
    },
  },

  // The tickets column, on each of its tabs.
  tickets: {
    out: ["docs/images/tickets.png"],
    crop: { x: 990, y: 0, w: 290, h: 360 },
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Tickets");
    },
  },
  pulls: {
    out: ["docs/images/pulls.png"],
    crop: { x: 990, y: 0, w: 290, h: 560 },
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Pull Requests");
    },
  },

  // A pull request read in the middle.
  "pull-request": {
    out: ["docs/images/pull-request.png"],
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Pull Requests");
      h.click(h.find("Search: debounce the filter input"));
      await h.sleep(1200);
    },
  },

  // The files tab's commit picker, open, offering the commits since your
  // last review.
  "pull-commits": {
    out: ["docs/images/pull-commits.png"],
    crop: { x: 450, y: 170, w: 540, h: 400 },
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Pull Requests");
      h.click(h.find("Search: debounce the filter input"));
      await h.sleep(1200);
      h.click(h.$$("[role=tab], button").find((b) => b.textContent.trim().startsWith("Files Changed")));
      await h.until(() => h.$(".commit-picker-button:not(:disabled)"));
      h.click(h.$(".commit-picker-button"));
      await h.until(() => h.find("Changes Since Your Last Review"));
      await h.sleep(400);
    },
  },

  // The middle of a stack of three: its merge card, and the stack beside it
  // with the tickets column shut to make room.
  "pull-request-stack": {
    out: ["docs/images/pull-request-stack.png"],
    async run(h) {
      await open(h, "relay-tls");
      await inbox(h, "Pull Requests");
      h.click(h.find("Price rounding: show the rounded total in the cart"));
      await h.sleep(1200);
      // Room for the column beside the overview, where the stack is.
      await noTickets(h);
    },
  },

  // Settings › Servers, with a pairing string pasted in.
  servers: {
    out: ["docs/images/servers.png"],
    async run(h) {
      h.click(h.find("devbox"));
      await h.sleep(400);
      h.click(h.find("Pair a Server…"));
      const pairing = await h.until(() => h.$("textarea[placeholder^='hura://']"));
      h.type(pairing, "hura://box.lan:17671/8f3c1d0e9b2a47c6e21a#d8faa48b0c9e7f13a5b2e140");
      h.type(h.$("input[placeholder='Defaults to the host']"), "work");
      await h.sleep(400);
    },
  },

  // The command palette, with nothing typed.
  palette: {
    out: ["docs/images/palette.png"],
    async run(h) {
      await open(h, "relay-tls");
      h.key("k", { metaKey: true }, window);
      await h.until(() => h.$("[role=dialog] input"));
      await h.sleep(500);
    },
  },

  // A new worktree, before it starts.
  "new-worktree": {
    out: ["docs/images/new-worktree.png"],
    async run(h) {
      await open(h, "relay-tls");
      h.click(h.find("New Worktree"));
      await h.sleep(1000);
    },
  },

  // A new worktree on Codex: the agent menu open over the draft, with Codex
  // chosen, its ChatGPT account and its model beside it.
  "new-worktree-codex": {
    out: ["docs/images/new-worktree-codex.png"],
    async run(h) {
      await open(h, "relay-tls");
      h.click(h.find("New Worktree"));
      await h.until(() => h.find("Claude Code", "button"));
      await h.sleep(500);
      h.click(h.find("Claude Code", "button"));
      await h.sleep(300);
      // The item's own click: the harness's pointer sequence on a menu item
      // never settles.
      h.$$("[role=menuitemradio]").find((e) => e.textContent.trim().startsWith("Codex")).click();
      await h.sleep(400);
      h.click(h.find("Codex", "button"));
      await h.sleep(600);
    },
  },
};
