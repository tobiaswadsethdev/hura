# Tickets and pull requests

What is yours on your trackers, in a sidebar on the far right of the window:
the tickets assigned to you or created by you, whatever your Jira filters hold,
and the pull requests you opened or that are waiting on you. It is there whatever worktree is selected and
whatever screen is open, because "what is mine right now?" is not a question
about the worktree in front of you.

```
 ┌ mine                          ⟳ ▸ ┐
 │ TICKETS                         4 │
 │ ⌄ assigned to me                2 │
 │   PROJ-7  Bug        In Progress  │
 │   Retry uploads that time out …   │
 │   1h ago · 4 · Sam   ● retry-up…  │
 │   PROJ-12 Story            Ready  │
 │ ⌄ created by me                 2 │
 │   PROJ-28 Task             To Do  │
 │ PULL REQUESTS                   4 │
 │ ⌄ waiting on me                 1 │
 │   Spoon-Knife #61   ◌ review      │
 │ ⌄ created by me                 3 │
 │   Hello-World #58   ✓ approved    │
 │   Shop !26056       changes       │
 └───────────────────────────────────┘
```

Each heading has two groups. A ticket that is both assigned to you and created
by you is in **assigned to me**, because that is the half that asks something
of you. A Jira tracker's [filters](#filters) are a group each, between the two. A pull request you opened and assigned to yourself is in **created by
me**, because assigning yourself your own pull request does not make it a
review. Within a group, the newest change is first. A group's name shuts it,
and the window remembers which ones you shut.

**Ctrl+Shift+T** (⌘⇧T on macOS) folds the sidebar to a 40-pixel rail with two
counts and opens it again, from anywhere in the window, a terminal included.
Ctrl+T on its own is left to the terminal, where it transposes two characters.
The sidebar's left edge drags, like the other two sidebars, and its width is
also on the settings screen.

## A row

A **ticket** shows its key, type and status, its title, how long since it last
changed, and how many comments it has and who wrote the newest one.

A **pull request** shows the repository and number, whether its checks pass
(✓), fail (✕) or are still running (◌), and where its reviews stand: approved,
changes asked for, or still in review. A draft has the draft mark and says so;
one that will not merge as it stands says **conflicts**. On the ones waiting on
you it says who opened it, and whether it is a review asked of you or the
assignee field.

**A row knows its worktree.** A ticket a session was started from, or one whose
key a worktree's branch is named after (`tobias/PROJ-7-retry-uploads`), shows
that worktree with its agent's state; so does a pull request a session was
started from, or whose branch a worktree in the same repository is working on.
A click on it selects the worktree. A row with no worktree has a start button
instead (see [What a ticket becomes](#what-a-ticket-becomes) and [What a pull
request becomes](#what-a-pull-request-becomes)). The tree says it the other way
round: a worktree on one of these pull requests' branches has the pull
request's number and checks on its branch line, and a click on them opens it.

**Click a Jira ticket or a Fizzy card** (or focus it and press Enter) and it
opens in full beside the sidebar, over the dock: its status, assignee,
reporter, priority, parent, labels and dates, the description, and the
comments oldest first. Escape closes it, and so does clicking the row again.
The ↗ in its header, and *Open in the browser* in a row's right-click menu,
still go to the tracker for what only it does: attaching, linking, logging
work. GitHub and Azure DevOps tickets open in the browser; pull requests open
here, as [Reading and reviewing a pull request](#reading-and-reviewing-a-pull-request)
describes.

A Fizzy card shows its board where a Jira ticket shows its type, everybody
assigned to it as the assignee, its creator as the reporter, its tags as
labels, *Golden* as its priority when it is marked so, and its steps as a
checklist. It is `GET /{account}/cards/{number}` and its `comments`; the
description and comments arrive as HTML, which is read into the same shapes a
Jira document becomes (paragraphs, headings, lists, code, quotes, links,
mentions) and never put into the window as markup. An image in one shows as its
file name: Fizzy keeps its files behind a redirect hura cloud does not follow.

It is one `GET /rest/api/3/issue/{key}` with the tracker's own token. The
description and comments arrive in Jira's document format and are drawn from
that rather than from Jira's HTML: a comment is something anyone on the project
can write, and markup from it is never put into the window. A link is a link
only when it is `http`, `https` or `mailto`; an image or attachment is shown by
name, since fetching it would need the token in a request the window does not
make; and people are their initials rather than their avatars, for the same
reason.

## What is asked

Every tracker is asked the same question, so that part of the sidebar means the
same thing whichever tracker it reads. A tracker can leave out what you
created (see [Filters](#filters)); the table is what it asks otherwise.

| Tracker | Tickets | Pull requests |
| --- | --- | --- |
| Jira | `(assignee = currentUser() OR reporter = currentUser()) AND statusCategory != Done`, from `/rest/api/3/search/jql`, after `/myself` to know which of them are assigned to you | none: Jira has none |
| Azure DevOps | WIQL for work items in the project assigned to `@Me` or created by `@Me` and not Closed, Done, Removed or Resolved, then the work items themselves | the project's active pull requests by creator and by reviewer, from `/_apis/git/pullrequests` |
| GitHub | `is:issue is:open` with `assignee:@me`, and with `author:@me` | `is:pr is:open` with `author:@me`, `review-requested:@me` and `assignee:@me` |
| Fizzy | `/my/identity` for who you are in each account, then each account's `/cards` with `assignee_ids[]` of you, and with `creator_ids[]` of you | none: Fizzy has none |

**GitHub is one GraphQL request** for all five searches, scoped to the
tracker's repository when it names one. GraphQL rather than REST because it is
the only way to ask in one answer whether each pull request's checks pass and
whether it is approved; over REST that is a request per pull request.
`review-requested` counts a review asked of a team you are on.

**Azure DevOps asks who the token belongs to first**, from `connectionData`:
the work items are sorted into assigned and created by it, and the pull
requests are searched by it. A review **waits on you until you vote**. Once
you have voted, it is the author's move, and it leaves the group, which is what
GitHub means by a review request too. Azure DevOps keeps checks behind a request
per pull request, so its rows have no checks mark, and its list has no time of
last change, so its rows say when they were opened.

**Fizzy is read account by account.** Its token is yours rather than an
account's, so a tracker reads every account the token belongs to, or the one
it names. Its card list leaves out closed cards and the ones put off as *not
now* unless asked for them, which is "not done" in Fizzy's own terms. A card's
status is its column, or *Maybe?* while it waits to be triaged, and where
another tracker shows a type, a card shows its board. The list does not count
comments, so a Fizzy card is announced when it moves column or becomes yours,
and not for a comment; that would be a request per card on every read. A
card's key is its number, `#42`, and its branch `<prefix>/42-<title>`, the
way a GitHub issue's is. Read beside other accounts, every one of which has a
`#42`, the key says which account it is in, `acme#42`, and so does its branch,
`<prefix>/acme-42-<title>`. An account that cannot be read is a warning about
that account, and the others' cards still show. The few hundred cards active
most recently are read in each search, and a search with more says so.

GitHub, Azure DevOps, Jira and Fizzy are read over REST **by [hura cloud](cloud.md),
with the tokens your account keeps there**, so trackers need you signed in to
it (the **account** section of the settings screen; the phone's Account tab).
They are the same on every device signed in to the account. A hura server is
not involved: it holds no tracker, no token and no ticket, and needs no setup
for any of this.

A tracker that could not be read says so at the top of the sidebar rather than
leaving its rows quietly missing, which would look exactly like having nothing
assigned. An Azure DevOps token that can read work items but not code says
that its pull requests need *Code (read)*; its tickets still show.

## Filters

**A Jira tracker can have JQL filters of its own**, each a name and a query, set
under that tracker on the settings screen (on the phone, by tapping the
tracker). Each is a group in the sidebar, named after it, between **assigned to
me** and **created by me**, and holds every ticket the query matches, yours
included. Two trackers' filters of the same name are one group.

```
 │ ⌄ assigned to me                2 │
 │ ⌄ ready for review              3 │
 │ ⌄ created by me                 1 │
```

The JQL is sent as written, to the same `/rest/api/3/search/jql` with the same
fields, one request per filter after your own search, and the first hundred
results are read. Nothing is added to it, so a filter that should leave done
tickets out says `statusCategory != Done`. A filter with a query Jira refuses
says so at the top of the sidebar, as `work · ready: <what Jira said>`, and the
rest of the tracker is read as usual. A filter needs a name and a query, and
two on one tracker cannot share a name; that is checked when it is saved.

**Every tracker can leave out the tickets you created** that nobody has
assigned you: *show the tickets I created*, under the tracker. On Jira that
narrows its own search to `assignee = currentUser()`. With every tracker leaving
them out, the **created by me** group is gone. A ticket you created that a
filter matches is still in that filter. Pull requests you opened are not
affected.

Filters are kept with the tracker in the account, beside its token, as
`jql_filters`.

## REST here, MCP there

The agent may also have a Jira MCP server; this is not that, and the difference
is deliberate. REST is for what the *interface* shows: a list, on a timer,
rendered as rows. MCP is for what the *agent* gets: a tool it calls when it
decides to, which is also how a ticket gets a comment or moves along, if you
want the agent to do it. The window changes a ticket only when you press
something, and never on a timer.

## Changing a ticket

Jira tickets can be changed from the panel, with the tracker's own token:

* **Status.** The status in the panel is a list of the workflow's transitions
  out of it, named by where each lands. A transition whose screen has required
  fields fails with Jira's own message.
* **Fields.** The pencil in the panel's header turns it into the ticket's edit
  screen: the fields Jira's edit screen has for it, each as its control (title
  and text, Markdown for rich text, numbers such as story points, dates,
  selects and multi-selects, labels, priority, and people, found by name). A
  field of any other type is shown read-only with its value, and a field this
  account may not change is not on the form. Only the fields you changed are
  saved, so whatever somebody else changed since the form opened is left
  alone. Ctrl+Enter saves; Escape leaves a form with nothing changed on it.
* **Comments.** A new one goes under the last, in Markdown, and Ctrl+Enter
  sends it. Your own comments have an edit and a delete (the delete asks
  first); other people's do not.

**Rich text is Markdown here and Jira's document format there.** Paragraphs,
headings, lists and checklists, code, quotes, rules, bold, italics,
strike-through, inline code and links go both ways intact. Tables, panels,
collapsible sections, mentions, status lozenges, dates and images do not exist
in Markdown, so they become their text, or nothing for an image. When a
description or comment holds any of those, the box says which, under it,
*before* you save. Saving from here flattens them, and Jira is where to edit it
if they matter.

| What | Request |
| --- | --- |
| the edit screen | `GET /rest/api/3/issue/{key}?expand=editmeta&fields=*all` |
| save | `PUT /rest/api/3/issue/{key}` with the changed fields |
| statuses | `GET` and `POST /rest/api/3/issue/{key}/transitions` |
| comments | `POST`, `PUT` and `DELETE /rest/api/3/issue/{key}/comment[/{id}]` |
| people | `GET /rest/api/3/user/assignable/search` for the assignee, `/user/search` otherwise |

**Fizzy cards** are changed from the same panel, in Fizzy's terms:

* **Status.** A card is in *Maybe?*, in one of its board's columns, *Not Now*
  or *Done*, and the status line lists every one of those it is not in. Moving
  a done or postponed card into a column or back to *Maybe?* reopens it, as in
  Fizzy.
* **The card.** The pencil edits its title and description (Markdown here,
  HTML there, with the same warning about what Markdown cannot hold), who is
  assigned (everybody in the account, ticked), its tags, its steps (one per
  line, `- [x]` for a done one), and its board. Assignees and tags are toggles
  in Fizzy, so a save reads the card again and toggles only what differs from
  what you asked for. A card with more than five people on it shows them
  read-only, since Fizzy only says who the first five are.
* **Comments**, as for Jira: a new one at the bottom, and your own edited or
  deleted in place.

| What | Request |
| --- | --- |
| the card | `GET /{account}/cards/{n}`, its `comments`, and the account's `users` and `boards` for the form |
| save | `PUT /{account}/cards/{n}`; `POST …/assignments` and `…/taggings` per toggle; `POST`, `PUT` and `DELETE …/steps[/{id}]`; `PUT …/board` |
| status | `POST …/triage` with a column, `DELETE …/triage` for *Maybe?*, `POST …/not_now`, `POST …/closure` |
| comments | `POST`, `PUT` and `DELETE …/comments[/{id}]` |

Changing a card needs a token with *Read + Write*; one that can only read
gets Fizzy's refusal, repeated.

GitHub and Azure DevOps tickets are still changed in the browser.

## A link to one

**A link to a ticket or a pull request one of your trackers reads opens it
here**, the same as clicking its row: in a chat, in a ticket's description, in
a pull request's conversation. On the desktop it opens beside the sidebar; on
the phone, over whatever it was tapped in. These are matched:

| Tracker | Links |
| --- | --- |
| Jira | `{site}/browse/WEB-12`, a project's issue list at `…/issues/WEB-12`, and a board with one open, `…?selectedIssue=WEB-12` |
| Fizzy | `{site}/{account}/cards/42` |
| GitHub | `https://{host}/{owner}/{repo}/pull/58`, and anything after it (`/files`, a comment), on github.com or the server a tracker names |
| Azure DevOps | `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/7`, and the older `{org}.visualstudio.com` form |

The site, the server or the organisation has to be one a tracker is set up
for. A GitHub issue or an Azure DevOps work item still opens in the browser,
as its row does. One the sidebar has a row for opens as that row; one it does
not is read first, and if the tracker cannot read it (a repository the token
cannot see, a card since deleted) the link goes to the browser after all.

On the desktop, **⌘-click or a middle click** opens any link in the browser,
and so does the ↗ in an open ticket's or pull request's header. On the phone,
*Open in the Browser* in the ⋯ menu does.

## Reading and reviewing a pull request

**Click a pull request** and it opens beside the sidebar like a ticket, wider,
because one of its tabs is a diff:

* **overview**: the description, every check by name (failing first, each with
  a link to its log), the reviewers and where each stands, and your own review;
* **conversation**: comments, reviews and threads on lines, oldest first. A
  resolved thread starts shut, showing its file, its line and who started it,
  since a long review is mostly settled threads;
* **files**: the files it changes with the lines added and removed, each opening
  to both sides in the diff editor the dock uses, with unchanged stretches
  folded away. Measured from where the branch left its base, the way the
  forge's own page measures it, so what landed on the base since is not shown
  as this pull request's.

**From here you can comment, reply to a thread, approve and ask for changes.**
On GitHub those are its two verdicts, and a request for changes needs a
comment, as on GitHub. Your own pull request offers neither, because GitHub
refuses a review of your own. Azure DevOps has its five votes (approve, approve
with suggestions, wait for the author, reject, and resetting yours), and a
comment written with one is posted beside it. Merging, resolving a thread and
suggesting a change stay on the forge, one click away in the header.

| What | GitHub | Azure DevOps |
| --- | --- | --- |
| the pull request, its checks, reviewers and conversation | one GraphQL query | `connectionData`, then `GET _apis/git/pullrequests/{id}`, its `threads` and `statuses`, and `_apis/policy/evaluations` for the branch policies |
| the files | `GET /repos/{repo}/pulls/{n}`, then `compare/{base}...{head}` | the last of its `iterations`, and that one's `changes` |
| both sides of a file | one GraphQL query for both blobs | `GET …/items` at each commit |
| a comment, a reply | `POST /repos/{repo}/issues/{n}/comments`, `…/pulls/{n}/comments/{id}/replies` | `POST …/threads`, `…/threads/{id}/comments` |
| a review, a vote | `POST /repos/{repo}/pulls/{n}/reviews` | `PUT …/reviewers/{you}` |

The conversation is the newest hundred comments and the newest hundred threads;
a longer one says how many more are on the forge. An Azure DevOps thread that
only records something happening (a reviewer joining, a branch updated) is left
out, except a vote, which is shown as the review it is. Its checks are two
requests of their own, and a pull request whose checks could not be read still
opens, saying so.

## Setting one up

Trackers are the **trackers** section of the settings screen, under the
account they are kept in. Signed out, the sidebar says trackers need a hura
cloud account, and its **sign in** opens the settings screen there; signed in
with none set up, its **add a tracker** does the same.

| Tracker | Asks for | Token |
| --- | --- | --- |
| Jira | the site (`https://your-org.atlassian.net`) and the email of the account the token belongs to | an API token, from id.atlassian.com → Security → API tokens |
| Azure DevOps | the organisation and the project | a personal access token with *Work Items (read)* for the tickets and *Code (read)* for the pull requests, or *Code (read & write)* to comment and vote on them |
| GitHub | a repository (`owner/name`), or nothing for every repository the token can see | a token that can read issues and pull requests, and write pull requests to comment and review |
| Fizzy | the site, or nothing for `https://app.fizzy.do`; and an account, by its name or the number in its address, or nothing for every account | a personal access token, from your profile → API → Personal access tokens; *Read* lists your cards, *Read + Write* also changes them and adds the [webhooks](#notifications) |

A **name** is optional, and only worth giving a second tracker of the same kind.

**A Fizzy you run yourself** is the site it is at. hura cloud is what reads it,
and it only sends requests over HTTPS to an address on the public internet (see
[cloud.md](cloud.md)), so one reachable only on your own network or over plain
HTTP cannot be read from there.

The token is kept in your hura cloud account, encrypted, and never shown
again. A tracker whose token has expired has a field on its row to paste a new
one; removing a tracker removes its token with it. GitHub and Jira can also be
**connected** through their own sign-in instead of a pasted token (see
[cloud.md](cloud.md#connecting-a-tracker-through-its-own-sign-in)).

## Notifications

hura cloud reads the account's trackers on its plan's timer (every hour on
`free`, every minute on `pro`) and tells every device signed in to it when:

* a ticket **changes status**: `PROJ-7 · To Do → In Progress`;
* a ticket **gets a comment from somebody else**. Your own are never announced,
  which is why Jira is asked who the token belongs to;
* a ticket **becomes yours**: `PROJ-12 · assigned to you`;
* a ticket **turns up in one of your filters**: `PROJ-40 · new in ready for review`.
  A ticket that is only there for a filter is also announced when it changes
  status or gets a comment, like your own;
* a pull request **starts waiting on you**: `Spoon-Knife #61 · review requested`;
* one of **your** pull requests' **checks fail**, or it is **approved**, or
  **changes are asked for**.

Other edits are deliberately left out: a notification for every re-estimate is
one nobody reads by Friday. More than three changes at once is one
notification listing them.

What was seen is kept with the account, so a change is announced once, on every
device, and never twice. The first read is the baseline and says nothing, and so is the first read of a tracker or a filter
you have just added. A tracker that could not be read is not a list of things
that left it, and it coming back is not a list of arrivals. A filter that could
not be read starts again from a baseline when it next answers.

**A Fizzy tracker is told at once.** As it is added, given a token or pointed
at another account, hura cloud puts a webhook on every board in each account
the token runs (an owner's or an admin's: Fizzy lets nobody else add one),
named *hura*, sending every card and comment event. A delivery makes the
account due, and it is read within seconds rather than at its next turn; what
changed is still found by reading, never taken from the delivery. The boards
are looked at again every six hours, for a board added since or a webhook Fizzy
turned off after failed deliveries, and removing the tracker removes its
webhooks. The tracker's row on the settings screen says what was found
(`webhooks on 3 boards`), or why there are none: a token that can only read, or
an account you are only a member of, which is read on the timer as before.
(On `free` a webhook does not hasten a read: the account waits for its hourly
one.)

**So is a Jira site connected through Atlassian.** As it is connected, hura
cloud registers a webhook on the site with that connection's token, for every
issue and comment event. Atlassian allows an app five per person and site, and
a little JQL with no `currentUser()` and no saved filters, and not an empty
one, so it asks for every project the connection can see, by name, and the
service sorts it: a delivery makes the account due when its
issue is assigned to you or reported by you (or was assigned to you until
then), or was in the last read of the tracker, a filter's included. Any
other issue on a tracker with filters is asked about a few seconds later,
when Jira's search has caught up: every such issue of the tracker's in one
search, `issuekey in (…) AND ((filter) OR (filter) …)` with each filter's
`ORDER BY` left off, and the account is due if any filter holds one. A filter
Jira refuses is left out of that and the rest asked again. Jira stops
sending a webhook thirty days after it was made or renewed, so it is renewed
every day, and made again if it is gone or the site's projects have changed
(a project added in between is read on the timer until then); removing
the tracker removes it. A
Jira tracker with a pasted API token cannot have one and is read on the
timer, and so is one connected before hura asked for `manage:jira-webhook`,
whose row says to connect it again.

**The desktop** is told over a connection it keeps open to the service while
its window is, as an OS notification, and reads the sidebar again. It is
**notify when my tickets or pull requests change** on the settings screen.
Turned off, the sidebar is still read every three minutes and on the refresh
button in its header, because it is on screen; only the notifications stop.

**The phone** is told through the push relay, in the same words, as
notifications from the hura app, whether or not the app is open. It is
**Notify When They Change** on the app's trackers screen, off until you turn
it on, because turning it on asks for permission.

## What a ticket becomes

Starting from a row (its start button, or *Start in …* in its right-click
menu, or **start** at the foot of the panel) fills in three things:

| | |
| --- | --- |
| the task | `PROJ-123: Add the changelog` and the ticket's URL, so the agent's first instruction says why it exists |
| the session name | `proj-123-add-the-changelog`, cut to what a session name may be |
| the branch | `<branch_prefix>/PROJ-123-add-the-changelog`. The key keeps its case, because a tracker's commit hooks and your reviewers both look for `PROJ-123` |

`branch_prefix` is the server's, from its settings screen, because it names every
session's branch there including the ones started from a terminal. It is the one
thing the sidebar asks the server for; without an answer the branch uses the
default `hura` prefix and a warning says so.

**A ticket does not know which repository it is about.** A Jira issue names a
project and a work item names an area path; neither is a clone URL, and guessing
from a name would be wrong in exactly the cases where it matters. So the start
button asks which project, the selected worktree's first; with one project it
starts there.

The session records which ticket it came from (tracker, key and link) as a
note about where the work came from, and that is how the row finds it again.
Nothing writes back through it.

## What a pull request becomes

A pull request's start button, *Work on it* and *Review it* in its right-click
menu, and the two buttons at the foot of its panel all open the create form in
a project that is a clone of its repository. A project cloned over SSH counts:
`git@github.com:o/r.git` is the repository its pull requests call
`https://github.com/o/r`. With no such project there is nothing to start in,
and the panel says so.

**Either way the worktree is on the pull request's own branch**, checked out
from the remote and tracking it, rather than a new branch made from its base.
The base is the branch it merges into, so the diff pane measures the whole of
the pull request and not only what the agent adds to it. If the branch has gone
from the remote by the time the sandbox clones (merged, say), the seeding fails
and says so rather than making a new branch of that name.

| | the task, filled in |
| --- | --- |
| **work on it** | its name, title and link, which branch this is and what it merges into, and that pushing updates the pull request; the instruction is yours to write under it |
| **review it** | the same, then the instruction: read the changes with `git diff origin/<base>...HEAD`, run the tests that cover them, and report what is wrong, then what is risky, then anything smaller, with files and lines; and do not commit, push or comment on the pull request |

A review that does not push is asked, not enforced: the session has the same
policy and credentials as any other, because running the tests usually needs
them. What goes on the pull request is still yours to say, from its panel.

**A pull request opened from a fork cannot be started on.** Its branch is in
the fork, which this worktree's clone does not have and could not push to, so
its row says *fork* and has no start button.

The session records which pull request it came from, beside where it records a
ticket, and that is how its row and its tree mark find it. The create goes to
the server as a request of its own, `create-from-pull`, so a server from before
this answers that it does not know it, and the form says to `hurad update` it,
rather than ignoring the pull request and making a new branch with its name.

## What it costs

Your hura cloud account holds a token that can read your tickets, encrypted
with a key of the account's own (see [cloud.md](cloud.md)). Neither this
computer nor the phone keeps one.

A Jira API token acts as you, so it can do whatever your account can, and the
window uses that to change tickets when you ask it to. On GitHub and Azure
DevOps it writes only a comment, a reply or a review, and only when you press
the button. Nothing else changes anything: the timer only reads. Scope those
tokens to what you use rather than reusing an administrative one: *Work Items
(read)* and *Code (read)*, or *Code (read & write)* to review from here, and a
GitHub token that can read issues and write pull requests and nothing more.

---

[← Documentation](README.md) · [README](../README.md)
