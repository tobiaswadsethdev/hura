# Tickets and pull requests

What is yours on your trackers, in a sidebar on the far right of the window:
the tickets assigned to you or created by you, whatever your Jira filters hold,
and the pull requests you opened or that are waiting on you, with everybody
else's under them. It is there whatever worktree is selected and whatever
screen is open, because "what is mine right now?" is not a question about the
worktree in front of you.

![The column on Tickets: Assigned to me, with SHOP-412 In Progress carrying its worktree's mark and three comments, SHOP-398 To Do, and its sub-task SHOP-377 In Review set in under it; and Created by me, with SHOP-350](images/tickets.png)
![The column on Pull Requests: two waiting on your review; four of yours, two of them stacked on the price-rounding one and set in under it, and one with changes asked for and failing checks; and everyone else's, each with its author's picture, checks and comments](images/pulls.png)

It shows one list at a time, **Tickets** or **Pull Requests**, from the two
tabs at its top, each with its count, so neither is scrolled past to reach the
other. When the column is too narrow for their names, the tabs are their marks
and counts.

Tickets are in **Assigned to me** and **Created by me**, with a Jira tracker's
[filters](#filters) a group each between the two. A ticket that is both
assigned to you and created by you is in **Assigned to me**, because that is
the half that asks something of you. Pull requests are in **Waiting on me**
and **Created by me**. **Waiting on me** has the ones a review is asked of you
on, the ones you have reviewed that have moved on since (see
[A review you gave](#a-review-you-gave)), and the ones assigned to you. A pull
request you opened and assigned to yourself is in **Created by me**, because assigning yourself your
own pull request does not make it a review. Under them, **Everyone else** has
the open pull requests that are neither yours nor waiting on you, where a
tracker reads one repository, a GitHub server of its own or an Azure DevOps
project (not on a github.com tracker without a repository, which would be
every open pull request there is). Those are not counted on the tab and are
never a notification.

**Stacked pull requests are drawn as a stack.** One opened onto another pull
request's branch, rather than onto the repository's own, merges after that
one, so it is set in under it with a line from its picture, and the next one
up under that, in whatever order the list is sorted. Past the third step a
pull request is set in no further: it lines up under the one it is on, and the
line runs straight down from picture to picture. Its line says **on #231**
for the one it is opened onto, which a click opens, and the bottom of the
stack says how many are stacked on it, as in **2 stacked on it**. Neither forge
says a pull request is stacked; it is worked out from each one's branch and
base, in one repository, among the pull requests in the list. One whose base is
in another group, such as someone else's in **Everyone else**, keeps its place
in its own group and still says what it is on.

**A sub-task is drawn under its parent** in the same way: set in under it with
a line from its mark, and its own sub-tasks under it. The parent is the one
the tracker names: on Jira a sub-task's parent or an epic's child's epic, on
Azure DevOps a work item's parent, and on GitHub a sub-issue's parent in the
same repository. Fizzy, and a GitHub Enterprise Server tracker, do not say. A
ticket is only set in under a parent in the same group; one whose parent is
in another group, or not in the list at all, keeps its place.

The ⋯ at the top sorts the list: tickets by when they last changed (newest
first, which is the default, or oldest first), key, title or status; pull
requests by when they last changed, by what needs attention, number, title or
repository. **Read Them Again** is in the same menu. A group's name shuts it,
and the window remembers which ones you shut.

**Ctrl+Shift+T** (⌘⇧T on macOS) shows and hides the column, from anywhere in
the window, a terminal included; the **Keybindings** page of the settings can
change it. So does its toggle in the header over the worktree, and
**Tickets** and **Pull Requests** at the foot of the left sidebar, each with
its count, open the column on that list, or fold it when it is already showing
it. Folded, it takes no room. Ctrl+T on its own is left to the terminal, where
it transposes two characters. The column's left edge drags, like the other two
sidebars, between 240 and 520 pixels; it starts at 340.

**On the phone** the same lists are the **Inbox** tab, Tickets or Pull Requests
at the top of it. Its pull requests are grouped as **Waiting on my review**,
**My pull requests** and **Everyone else**, and a group with nothing in it is
left out. A tap on a group's head folds it. A swipe on a ticket starts a
worktree from it; on a pull request it offers **Review** and **Work**.

## A row

A row is two lines: the title and how long since it last changed (`3h`), and
under them where it stands in words, with marks at the end in fixed places so
that they line up down the list. Every mark is named by its tooltip.

A **ticket** is led by a ticket's mark, ringed in the colour of its status.
Its second line is its key, its status as a word in that colour, and its type.
A status is coloured from its words, since every tracker names its own: under
way is blue, in review or test amber, done green, blocked red, and anything
else grey. The marks are the worktree on it and how many comments it has (the
tooltip says who wrote the newest one), and on a GitHub or Azure DevOps ticket
a mark that says it opens in the browser.

A **pull request** is led by the picture of whoever opened it, with the pull
request's mark on it, dimmed for a draft. Its second line is its number and
where its reviews stand in one word: **Review** for one that waits on your
review, **Assigned** for the assignee field, and otherwise **Approved**,
**Changes** (changes asked for) or **In review**. The marks are a fork, the
worktree on it, conflicts with its base, its checks (passed ✓, failing ✕ or
still running ◌), and how many comments it has.

**A row knows its worktree.** A ticket a session was started from, or one whose
key a worktree's branch is named after (`tobias/PROJ-7-retry-uploads`), shows
that worktree with its agent's state; so does a pull request a session was
started from, or whose branch a worktree in the same repository is working on.
A click on it selects the worktree. A row with no worktree has a start button
instead (see [What a ticket becomes](#what-a-ticket-becomes) and [What a pull
request becomes](#what-a-pull-request-becomes)). The tree says it the other way
round: a worktree on one of these pull requests' branches has the pull
request's mark on its row, in the colour of its checks, and a click on it
opens the pull request.

A row's right-click menu has the rest: **Open**, **Open in the Browser**, **Go
to** its worktree, the ways to start one, and **Copy Key** (a pull request's
**Copy Branch**) and **Copy Link**.

**Click a Jira ticket or a Fizzy card** (or focus it and press Enter) and it
opens in full in the middle of the window, where a worktree would be. It is
laid out as a pull request is: a bar with its key and title, then the title
large, with **Start Work** at its end, and under it the status, type,
priority and reporter. Below are the description and the comments, newest
first (the order is a menu over them), and beside them a column with the
worktree on it, the assignee, reporter, parent, labels, due date, the
project's own fields that have a value (story points, a sprint, a team), and
when it was created and updated. Escape or the ✕ in the bar closes it, and so
does clicking the row again; opening the settings leaves it where it is. The
↗ in its bar, and **Open in the Browser** in a row's right-click menu, still
go to the tracker for what only it does: attaching, linking, logging work.
GitHub and Azure DevOps tickets open in the browser; pull requests open here,
as [Reading and reviewing a pull request](#reading-and-reviewing-a-pull-request)
describes.

A Fizzy card shows its board where a Jira ticket shows its type, everybody
assigned to it as the assignee, its creator as the reporter, its tags as
labels, *Golden* as its priority when it is marked so, and its steps as a
checklist. It is `GET /{account}/cards/{number}` and its `comments`; the
description and comments arrive as HTML, which is read into the same shapes a
Jira document becomes (paragraphs, headings, lists, code, quotes, links,
mentions) and never put into the window as markup. An image in one shows as its
file name: Fizzy keeps its files behind a redirect hura cloud does not follow.
Fizzy's people are their initials.

A Jira ticket is one `GET /rest/api/3/issue/{key}` with the tracker's own
token. The description and comments arrive in Jira's document format and are
drawn from that rather than from Jira's HTML: a comment is something anyone on
the project can write, and markup from it is never put into the window. A link
is a link only when it is `http`, `https` or `mailto`. An image attached to the
ticket is shown, fetched with the token by hura cloud
(`/rest/api/3/attachment/content/{id}`), since the window loads nothing from
the network itself; any other attachment is shown by name. People are their
pictures, from Atlassian's avatar host or Gravatar, read the same way, and
their initials where there is none.

## What is asked

Every tracker is asked the same question, so that part of the sidebar means the
same thing whichever tracker it reads. A tracker can leave out what you
created (see [Filters](#filters)); the table is what it asks otherwise.

| Tracker | Tickets | Pull requests |
| --- | --- | --- |
| Jira | `(assignee = currentUser() OR reporter = currentUser()) AND statusCategory != Done`, from `/rest/api/3/search/jql`, after `/myself` to know which of them are assigned to you | none: Jira has none |
| Azure DevOps | WIQL for work items in the project assigned to `@Me` or created by `@Me` and not Closed, Done, Removed or Resolved, then the work items themselves | the project's active pull requests by creator and by reviewer, from `/_apis/git/pullrequests`, and the whole active list for everyone else's |
| GitHub | `is:issue is:open` with `assignee:@me`, and with `author:@me` | `is:pr is:open` with `author:@me`, `review-requested:@me`, `reviewed-by:@me -author:@me` and `assignee:@me`, and `is:pr is:open` alone for everyone else's |
| Fizzy | `/my/identity` for who you are in each account, then each account's `/cards` with `assignee_ids[]` of you, and with `creator_ids[]` of you | none: Fizzy has none |

**GitHub is one GraphQL request** for all seven searches, scoped to the
tracker's repository when it names one, on github.com or the server the
tracker names. GraphQL rather than REST because it is the only way to ask in
one answer whether each pull request's checks pass and whether it is approved;
over REST that is a request per pull request. `review-requested` counts a
review asked of a team you are on. Everyone else's is asked for only with a
repository or on a server of the tracker's own.

### A review you gave

**A pull request you have reviewed waits on you again once it has moved on.**
GitHub forgets a review request as soon as the review is given, and asks again
only when somebody presses re-request, which most people do not; a team that
hands reviews out on a Jira board asks nobody on the pull request at all. So
the open pull requests you have reviewed and did not open are read as well,
and one is in **Waiting on me** when your latest review on it:

* was **dismissed**, as a push does where a repository dismisses stale
  reviews;
* **commented** or **asked for changes**, and commits have been pushed since
  the one you reviewed;
* is **started and not submitted**.

One you approved stays out while the approval stands, since what is left is the
author's; it is in **Everyone else** where the tracker reads everyone's.

**Azure DevOps asks who the token belongs to first**, from `connectionData`:
the work items are sorted into assigned and created by it, and the pull
requests are searched by it. A review **waits on you until you vote**. Once
you have voted, it is the author's move, and it leaves the group, which is what
GitHub means by a review request too. Azure DevOps keeps checks behind a request
per pull request, so its rows have no checks mark, and its list has no time of
last change, so its rows say when they were opened. Everyone else's is the
project's whole active list less yours, one you have voted on included; if
that request fails it is a warning, and the tracker's own rows still show.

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
it (the **Account** page of the settings; the phone's Account tab).
They are the same on every device signed in to the account. A hura server is
not involved: it holds no tracker, no token and no ticket, and needs no setup
for any of this.

A tracker that could not be read says so at the top of the sidebar rather than
leaving its rows quietly missing, which would look exactly like having nothing
assigned. An Azure DevOps token that can read work items but not code says
that its pull requests need *Code (read)*; its tickets still show.

A tracker that says it is being asked too often (GitHub's rate limits, a 429
from any of them) is left alone for a minute, and for twice as long each time
it says so again, up to an hour. All your devices and the notifications read
it with the same token, so none of them asks it until the wait is over; the
sidebar says how long is left. The first read it answers ends the wait.

## Filters

**A Jira tracker can have JQL filters of its own**, each a name and a query, set
under that tracker on the **Trackers** page of the settings (on the phone, by
tapping the tracker). Each is a group in the Tickets list, named after it,
between **Assigned to me** and **Created by me**, and holds every ticket the
query matches, yours included. Two trackers' filters of the same name are one
group. On hura cloud's `free` plan an account has room for three filters
across all its trackers; `pro` has no limit.

The JQL is sent as written, to the same `/rest/api/3/search/jql` with the same
fields, one request per filter after your own search, and the first hundred
results are read. Nothing is added to it, so a filter that should leave done
tickets out says `statusCategory != Done`. A filter with a query Jira refuses
says so at the top of the sidebar, as `work · ready: <what Jira said>`, and the
rest of the tracker is read as usual. A filter needs a name and a query, and
two on one tracker cannot share a name; that is checked when it is saved.

**Every tracker can leave out the tickets you created** that nobody has
assigned you: **Show the tickets I created**, under the tracker. On Jira that
narrows its own search to `assignee = currentUser()`. With every tracker leaving
them out, or none of them created by you, the **Created by me** group is gone. A ticket you created that a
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

Jira tickets can be changed where they are read, with the tracker's own token:

* **Status.** The status under the title is a list of the workflow's
  transitions out of it, named by where each lands. A transition whose screen has required
  fields fails with Jira's own message.
* **Fields.** **Edit Fields** in the bar, or the pencil on the description,
  turns it into the ticket's edit screen: the fields Jira's edit screen has for it, each as its control (title
  and text, Markdown for rich text, numbers such as story points, dates,
  selects and multi-selects, labels, priority, and people, found by name). A
  field of any other type is shown read-only with its value, and a field this
  account may not change is not on the form. Only the fields you changed are
  saved, so whatever somebody else changed since the form opened is left
  alone. Ctrl+Enter saves; Escape leaves a form with nothing changed on it.
* **Comments.** A new one is written in Markdown at the head of the
  comments, or at their foot when they are read oldest first, and Ctrl+Enter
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

**Fizzy cards** are changed in the same places, in Fizzy's terms:

* **Status.** A card is in *Maybe?*, in one of its board's columns, *Not Now*
  or *Done*, and the status line lists every one of those it is not in. Moving
  a done or postponed card into a column or back to *Maybe?* reopens it, as in
  Fizzy.
* **The card.** **Edit Fields** edits its title and description (Markdown here,
  HTML there, with the same warning about what Markdown cannot hold), who is
  assigned (everybody in the account, ticked), its tags, its steps (one per
  line, `- [x]` for a done one), and its board. Assignees and tags are toggles
  in Fizzy, so a save reads the card again and toggles only what differs from
  what you asked for. A card with more than five people on it shows them
  read-only, since Fizzy only says who the first five are.
* **Comments**, as for Jira: a new one beside the others, and your own edited or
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
a pull request's conversation, and in a terminal, where an address opens on
⌘-click (Ctrl-click elsewhere). On the desktop it opens in the middle of the
window; on the phone, over whatever it was tapped in. These are matched:

| Tracker | Links |
| --- | --- |
| Jira | `{site}/browse/WEB-12`, a project's issue list at `…/issues/WEB-12`, and a board with one open, `…?selectedIssue=WEB-12` |
| Fizzy | `{site}/{account}/cards/42` |
| GitHub | `https://{host}/{owner}/{repo}/pull/58`, and anything after it (`/files`, a comment), on github.com or the server a tracker names |
| Azure DevOps | `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/7`, and the older `{org}.visualstudio.com` form |

The site, the server or the organisation has to be one a tracker is set up
for. A GitHub issue or an Azure DevOps work item still opens in the browser,
as its row does. One the sidebar has a row for opens as that row, Everyone
else's included; one it does not is read first. Where more than one tracker
could read it (two GitHub tokens on one host that see different repositories,
say), each is asked in turn, the likeliest first, and the first that reads it
opens it. If none can (a repository no token can see, a card since deleted),
the link goes to the browser after all.

On the desktop, **⌘-click or a middle click** opens any other link in the
browser, and so does the ↗ in an open ticket's or pull request's bar. On the
phone, *Open in the Browser* in the ⋯ menu does.

**The command palette opens one by its key, its number or its link.** ⌘K
(Ctrl+K elsewhere) opens it; `#` at the start narrows it to tickets and pull
requests, and ⌘⇧O (Ctrl+Shift+O) opens it there. The sidebar's rows are in
it, by title, key and number, and what is typed is looked up besides:

| Typed | Opens |
| --- | --- |
| `WEB-12` | that Jira ticket, read first if the sidebar has no row for it |
| `#12` | pull request 12 in the repository of the project in front |
| `shop#12`, `owner/name#12` | one in that project's repository, or in that GitHub repository |
| `12`, after `#` | the same as `#12` |
| a link | whatever a click on it would open |

⌘↩ (Ctrl+Enter) on a ticket or a pull request starts a worktree from it
instead: a ticket in the project in front, a pull request in a clone of its
repository, to work on it if it is yours and to review it if not.

## Reading and reviewing a pull request

![A pull request read in the window: #233 with Submit Review and Work on It, Sam's branch going into main, the Overview's merge card saying one approval is still required with Enable Auto-Merge and Squash and Merge, the checks, comments and approvals bars, and the description](images/pull-request.png)

**Click a pull request** and it opens in the middle of the window, where a
worktree would be, laid out as GitHub's own pull request page is: a bar with
its number and title, **Submit Review** and the ↗; the title large, with the
worktree on it or **Work on It** at its end, and under it its state, who
opened it, which branch goes into which, and how many lines and files it
changes. One scroll takes the whole page, so the title and the tabs go up out
of the way while the files are read. The tabs:

* **Overview**: first a merge card saying whether it can merge, or the first
  thing holding it back (conflicts, required checks failing, changes asked
  for, a required review still to come, required checks running, nobody
  having approved). Under that, **Checks**, **Comments** and **Approvals**,
  each a bar of its parts that opens to the list: the checks, failing first;
  every review thread, unresolved first, a click going to its line in the
  files or its place in the conversation; and the reviewers and where each
  stands. Then the description, and the conversation: comments, reviews,
  threads on lines and commits, newest first (or oldest; the order is a menu),
  filtered **All**, **Unresolved** or **Mine**. A resolved thread starts shut,
  showing its file, its line and who started it, since a long review is mostly
  settled threads. Beside it all is a column of the worktree on it, its
  stack when it is in one, its reviewers, and everybody taking part.
* **Commits**: grouped by the day they were written. A commit's title opens
  its changes in Files Changed.
* **Checks**: every check by name, grouped by how it came out, each with a
  link to its log. A check opens to its steps, read again every five seconds
  while it runs: a GitHub Actions job's steps, and for an Azure Pipelines
  build, whether it reports on GitHub or on Azure DevOps, the build's timeline
  from Azure DevOps (a job's tasks, or the pipeline's jobs). That timeline is
  read with your Azure DevOps tracker for the build's organisation; without
  one, a public project still answers and a private one says which
  organisation to add.
* **Files Changed**: a tree of the files it changes, with a filter, beside one
  scroll of every file's diff, unchanged stretches folded away. Measured from
  where the branch left its base, the way the forge's own page measures it, so
  what landed on the base since is not shown as this pull request's. **All
  Commits** narrows to one commit, or with a shift-click to a run of them,
  with arrows to the one before and after. Once you have reviewed it, it also
  offers **Changes Since Your Last Review**: the commits pushed after the one
  your last review was given at, as GitHub's own picker does. On GitHub that
  is your last review of any verdict; Azure DevOps records no commit with a
  vote, so there it is the last push before your last vote. It is not offered
  when the commit you reviewed is no longer on the branch, after a force-push.
  A **Viewed** box on each file folds it and is counted; it is kept on this
  computer and forgotten when the branch moves. The iPhone app has the same
  as a circle on each file's header, kept on the phone: see
  [ios.md](ios.md#inbox). The bar over the files, and each file's name, stay at the top as
  its diff goes by; folding a file part way down its diff leaves its name
  where it was, with the next file straight under it.

![The Files Changed tab's commit picker open over the diffs: All Commits, the whole pull request, picked; under it Changes Since Your Last Review, two commits since you reviewed it at 1111111; then each of its three commits](images/pull-commits.png)

**From here you can do what a reviewer does.** Comment on the pull request;
on a line by clicking its number in a diff, or on several by dragging down the
numbers; or on words by selecting them and clicking **Comment** beside them.
The comment is written under the lines it is on. Azure DevOps marks the words
themselves; GitHub only takes whole lines, so there the words are quoted at the
top of the comment, as they are in a draft added to the review. Reply to a
thread, resolve it or open it again, or **Reply and Resolve** in one; rewrite or delete a comment of
your own; and review it from **Submit Review** in the bar. On GitHub that is
its two verdicts, Approve and Request Changes, and a request for changes needs
a comment, as on GitHub. Your own pull request offers neither, because GitHub
refuses a review of your own. Azure DevOps has its five votes (approve,
approve with suggestions, wait for the author, reject, and resetting yours),
and a comment written with one is posted beside it. Suggesting a change stays
on the forge, one click away on the ↗.

**It can be merged from here too**, from the merge card. On GitHub the button
starts on the method GitHub's own button would (the one you last used in that
repository, or its default), and the others are in its menu. On Azure DevOps
it is **Complete**, with the ways the branch's policy allows and *Delete the
Branch After*; GitHub deletes the branch or not as the repository says. It
asks first, naming the commit it merges: if anything was pushed since the page
was read, the forge refuses. While checks or reviews still hold it back,
**Enable Auto-Merge** (on Azure DevOps, **Set Auto-Complete**) has it merge
itself once they pass, and the card says it is set, by whom and how. A token
that may not merge it says *This account can't merge it*.

**In one of GitHub's own stacks**, merging a pull request merges every open one
below it as well, all into the stack's base. hura asks first and names them,
and refuses if another has joined below since the page was read. GitHub does
this in the background, so the merge can take a few seconds; after fifteen hura
stops waiting and says it is still going. GitHub has no auto-merge for a stack,
so there the card says *GitHub has no auto-merge for a stack* in place of
**Enable Auto-Merge**.

**A stacked pull request shows its stack.** For one in a stack, as the list
draws it, the column beside the overview has **Stack of 3** (or however many):
every pull request in it from the bottom, which merges first, set in under the
one each is opened onto, with this one marked and the others a click away. The
merge card of one stacked on a pull request that is still open says so, as in
*Stacked on #231, which merges first*, and that merged now it goes into that
one's branch rather than into the branch the bottom of the stack merges into,
because that is where the forge would put it. In one of GitHub's own stacks it
says *Stacked on #231, which GitHub merges with it* instead. Below the width that has room
for the column, the column, stack and all, is under the conversation.
The phone shows the same: see [ios.md](ios.md#inbox).

![#232 read in the window, stacked on #231: the merge card says it is stacked on #231, which merges first, and that merged now it goes into tobias/SHOP-412, not main; beside it, Stack of 3 lists #231, #232 marked, and #235 set in under it](images/pull-request-stack.png)

**What its reviewers said can go to the agent working on it.** With a
worktree on the pull request's branch, **Send Comments to the Agent**, in the
menu beside the worktree at the end of the title, sends it every thread that
is still open and has a word in it from someone other than the author, with
the author's replies, as one message by file and line. The server remembers
which comments each session has been sent, so the agent hears each one once.
**Send review comments to their agents**, on the **General** page of the
settings (on the phone, **Send Review Comments to Agents** on the Trackers
screen), does it for every pull request you opened each time the sidebar is
read, while the app is open. It is off by default, because it types into an
agent that may be busy with something else.

| What | GitHub | Azure DevOps |
| --- | --- | --- |
| the pull request, its checks, reviewers and conversation | one GraphQL query | `connectionData`, then `GET _apis/git/pullrequests/{id}`, its `threads` and `statuses`, and `_apis/policy/evaluations` for the branch policies; its `iterations` too once you have voted, for the commit you voted at |
| a check's steps | one GraphQL query for its check run | `GET _apis/build/builds/{id}/timeline` |
| the commits | `GET /repos/{repo}/pulls/{n}/commits` | its `commits` |
| the files | `GET /repos/{repo}/pulls/{n}`, then `compare/{base}...{head}` | the last of its `iterations`, and that one's `changes` |
| a commit's files, or a run's | `commits/{sha}`, or `compare/{before}...{to}` | the commit's changes, or the diff between two |
| both sides of a file | one GraphQL query for both blobs | `GET …/items` at each commit |
| a comment, a reply | `POST /repos/{repo}/issues/{n}/comments`, `…/pulls/{n}/comments/{id}/replies` | `POST …/threads`, `…/threads/{id}/comments` |
| a comment on a line | `POST /repos/{repo}/pulls/{n}/comments` | `POST …/threads` |
| rewriting, deleting yours | `PATCH`, `DELETE` on `…/issues/comments/{id}` or `…/pulls/comments/{id}` | `PATCH`, `DELETE …/threads/{t}/comments/{c}` |
| resolving a thread | `resolveReviewThread` and `unresolveReviewThread` | `PATCH …/threads/{id}`, as *fixed* or *active* |
| a review, a vote | `POST /repos/{repo}/pulls/{n}/reviews` | `PUT …/reviewers/{you}` |
| merging | `PUT /repos/{repo}/pulls/{n}/merge`, naming the commit; in a stack, one GraphQL query for it, then `PUT …/merge-async`, and `GET …/merge-async/{uuid}` until it is done | `PATCH` the pull request to *completed*, naming the commit |
| merging once it can | `enablePullRequestAutoMerge` and `disablePullRequestAutoMerge` | `PATCH` its `autoCompleteSetBy` |

The conversation is the newest hundred comments and the newest hundred threads;
a longer one says how many more are on the forge. An Azure DevOps thread that
only records something happening (a reviewer joining, a branch updated) is left
out, except a vote, which is shown as the review it is. Its checks are two
requests of their own, and a pull request whose checks could not be read still
opens, saying so.

## A review by an agent

**Review in Background**, in a pull request's right-click menu and in the menu
beside **Work on It** at the end of its title, starts a chat worktree on its
branch with the project's defaults, without the create form and without
leaving what you are doing. **Review It** does the same through the form (see
[What a pull request becomes](#what-a-pull-request-becomes)). The agent reads
the changes, runs the tests that cover them, and files what it finds as
**drafts** with the review tools its host gives it: comments on lines of the
diff, or on the pull request as a whole, each with a severity (blocking, risk,
nit or question), and then a summary with a verdict. It does not commit, push
or comment on the pull request.

The drafts appear in **Files Changed**, at their lines, while the agent is
still filing them, and the tab counts them. The **Review** bar over the files
holds the rest: the drafts on the whole, what the review says, its verdict,
what the agent has spent, and **Publish**. Each draft can be rewritten, given
another severity, dismissed and restored, or asked about, in which case the
question goes to the agent and its answer comes back on the draft. A line
comment of your own can join them with **Add to the Review**. The agent's own
conversation is the **Review Agent** tab.

**Publish** posts every kept draft as one review. On GitHub that is one review
with the line comments and the verdict; a draft on a line outside the diff's
hunks goes in the review's text, naming its lines, because GitHub refuses a
comment there and with it the whole review. On Azure DevOps, which has no
reviews, it is a thread for each, then the vote. A published draft remembers
it, so publishing again does not post it twice.

When the pull request moves on, the drafts written at an older commit say so,
and **Review What Changed** has the agent bring its working copy up to date,
move its drafts to their lines and review what is new. An agent's run stops
after 60 turns or an estimated $2, whichever comes first; the drafts it filed
are kept, and a message to it, or a question on a draft, carries on with as
much again. A review's worktree lives in the pull request's view, so it is
left off the sidebar's list unless it is pinned or waiting on you.

## Setting one up

Trackers are kept in your [hura cloud account](account.md), and set up on the
**Trackers** page of the settings, under Connections; on the phone, the
**Trackers** button on the Inbox tab. Signed out, the sidebar says
trackers need a hura cloud account, and its **Sign In** opens the settings to
sign in; signed in with none set up, its **Add a Tracker** opens the Trackers
page.

| Tracker | Asks for | Token |
| --- | --- | --- |
| Jira | the site (`https://your-org.atlassian.net`) and the email of the account the token belongs to | an API token, from id.atlassian.com → Security → API tokens |
| Azure DevOps | the organisation and the project | a personal access token with *Work Items (read)* for the tickets and *Code (read)* for the pull requests, or *Code (read & write)* to comment and vote on them |
| GitHub | a repository (`owner/name`), or nothing for every repository the token can see; and a server, or nothing for github.com, to read a GitHub Enterprise Server | a token that can read issues and pull requests, and write pull requests to comment and review |
| Fizzy | the site, or nothing for `https://app.fizzy.do`; and an account, by its name or the number in its address, or nothing for every account | a personal access token, from your profile → API → Personal access tokens; *Read* lists your cards, *Read + Write* also changes them and adds the [webhooks](#notifications) |

A **name** is optional, and only worth giving a second tracker of the same kind.

On hura cloud's `free` plan an account has room for one tracker and three
filters; `pro` has no limits (see [cloud.md](cloud.md)). Adding past the limit
is refused, saying so.

**A Fizzy or a GitHub Enterprise Server you run yourself** is the address it
is at. hura cloud is what reads it, and it only sends requests over HTTPS to an
address on the public internet (see [cloud.md](cloud.md)), so one reachable
only on your own network, behind a VPN or over plain HTTP cannot be read from
there.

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

Everyone else's pull requests are never announced.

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
webhooks. The tracker's row on the Trackers page says what was found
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
**When my tickets or pull requests change**, under Notifications on the
**General** page of the settings. Turned off, the sidebar is still read every
three minutes and on **Read Them Again** in its ⋯ menu, because it is on
screen; only the notifications stop.

**The phone** is told through the push relay, in the same words, as
notifications from the hura app, whether or not the app is open. It is
**Notify When They Change** on the Trackers screen (the Inbox tab's
**Trackers** button), off until you turn it on, because turning it on asks for
permission.

## What a ticket becomes

Starting from a row (its start button, or *Start in …* in its right-click
menu), from **Start Work** at the end of an open ticket's title, or from the
command palette's ⌘↩ fills in three things:

| | |
| --- | --- |
| the task | `PROJ-123: Add the changelog` and the ticket's URL, so the agent's first instruction says why it exists |
| the session name | `proj-123-add-the-changelog`, cut to what a session name may be |
| the branch | `<branch_prefix>/PROJ-123-add-the-changelog`. The key keeps its case, because a tracker's commit hooks and your reviewers both look for `PROJ-123` |

`branch_prefix` is the server's, **Branch prefix** on the **New Worktrees** page
of the settings, because it names every
session's branch there including the ones started from a terminal. It is the one
thing the sidebar asks the server for; without an answer the branch uses the
default `hura` prefix and a warning says so.

**A ticket does not know which repository it is about.** A Jira issue names a
project and a work item names an area path; neither is a clone URL, and guessing
from a name would be wrong in exactly the cases where it matters. So the start
button asks which project, the selected worktree's first; with one project it
starts there. **Start Work** starts in the selected worktree's project, and the
menu beside it picks another.

The session records which ticket it came from (tracker, key and link) as a
note about where the work came from, and that is how the row finds it again.
Nothing writes back through it.

## What a pull request becomes

A pull request's start button, *Work on It* and *Review It* in its right-click
menu, and **Work on It** at the end of its title with *Review It* in the menu
beside it, all open the create form in a project that is a clone of its
repository. *Review in Background* starts the same review without the form
(see [A review by an agent](#a-review-by-an-agent)); the phone has *Review It*
and *Work on It*, and a swipe for each. A project cloned over SSH counts:
`git@github.com:o/r.git` is the repository its pull requests call
`https://github.com/o/r`. With no such project there is nothing to start in,
and the start button's tooltip says so.

**Either way the worktree is on the pull request's own branch**, checked out
from the remote and tracking it, rather than a new branch made from its base.
The base is the branch it merges into, so the diff pane measures the whole of
the pull request and not only what the agent adds to it. If the branch has gone
from the remote by the time the sandbox clones (merged, say), the seeding fails
and says so rather than making a new branch of that name.

| | the task, filled in |
| --- | --- |
| **work on it** | its name, title and link, which branch this is and what it merges into, and that pushing updates the pull request; the instruction is yours to write under it |
| **review it** | the same, then the instruction: read the changes with `git diff origin/<base>...HEAD` and the commits with `git log origin/<base>..HEAD`, run the tests that cover them, and file what is wrong, what is risky and anything smaller as review drafts on their files and lines, then a summary with a verdict; and do not commit, push or comment on the pull request |

A review that does not push is asked, not enforced: the session has the same
policy and credentials as any other, because running the tests usually needs
them. What goes on the pull request is still yours to say, by publishing the
drafts from its view.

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
DevOps it writes only a comment, a reply, a resolved thread, a review or a
merge, and only when you press the button. Nothing else changes anything: the
timer only reads. Scope those tokens to what you use rather than reusing an
administrative one: *Work Items (read)* and *Code (read)*, or *Code (read &
write)* to review and complete from here, and a GitHub token that can read
issues and write pull requests (and contents, to merge) and nothing more.

---

[← Documentation](README.md) · [README](../README.md)
