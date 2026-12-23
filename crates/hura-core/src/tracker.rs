//! Tickets and pull requests: what is yours on each tracker, read over REST.
//!
//! **Yours first.** Every tracker is asked the same question: the tickets
//! assigned to you or created by you that are not done, and on GitHub and
//! Azure DevOps the open pull requests you opened or that wait on you. That
//! part involves no query language, so it means the same thing whichever
//! tracker it reads. A tracker can leave out the half you created.
//!
//! **Then whatever a Jira tracker's own filters hold.** Each is a named JQL
//! query, asked beside the question above, and its tickets are merged with
//! yours: one row per ticket, carrying the names of the filters it matched.
//!
//! **Read by the client, with the client's own tokens.** A tracker is set up in
//! the desktop application and stored on the machine it runs on, and the
//! requests go from there; the server holds no tracker, no token and no ticket.
//! A server is where sandboxes run, and a Jira token is not something a
//! sandbox -- or the machine hosting them -- has any business holding.
//!
//! REST is for what the *interface* shows: a list, on a timer, rendered as
//! rows. It is also what a person changes from there (a status moved, a field
//! edited, a comment written), each when somebody presses something and never
//! on the timer (see [`edit`]). What an *agent* does with a ticket
//! goes through an MCP server when the agent decides to, which is a different
//! consumer with different failure modes.
//!
//! ## Why curl
//!
//! Three hosts, ordinary public certificates, JSON in and out. `curl` is on
//! every Linux machine and on every Windows since 10 1803, and the alternative
//! is an HTTP client, a TLS root store and a redirect policy pulled in for a
//! handful of GETs.
//!
//! **The credential goes in on stdin, never in the argument list.** `curl -K -`
//! reads its configuration -- the url and the `Authorization` header
//! included -- from standard input, so a token never appears in `ps` output or
//! in the error text of a failed spawn.

use serde::{Deserialize, Serialize};

pub mod changes;
pub mod doc;
mod edit;
mod fizzy;
mod html;
mod issue;
pub mod link;
pub mod markdown;
mod pictures;
mod pull;
mod pulls;
pub mod request;
#[cfg(feature = "ureq")]
pub mod ureq;
pub use edit::{
    Choice, EditField, EditForm, Editable, FieldChange, Transition, UserChoice, comment,
    delete_comment, edit_comment, edit_form, save, transition, transitions, users,
};
pub use fizzy::hooks as fizzy_hooks;
pub use issue::{
    CustomField as IssueCustomField, Image as IssueImage, Issue, IssueComment,
    Parent as IssueParent, Person as IssuePerson, Stage as IssueStage, attachment, issue,
};
pub use pictures::{avatar, pull_image};
pub use pull::{
    PullAutoMerge, PullCheck, PullCheckRun, PullCheckState, PullCheckStep, PullComment, PullCommit,
    PullDetail, PullFile, PullFiles, PullLine, PullMerge, PullMerging, PullPublished,
    PullReviewComment, PullReviewer, PullState, PullSubmission, PullThread, PullVerdict, pull,
    pull_auto_merge, pull_check, pull_comment, pull_commit_files, pull_commits,
    pull_delete_comment, pull_edit_comment, pull_file, pull_files, pull_line_comment, pull_merge,
    pull_resolve, pull_review, pull_vote,
};
pub use pulls::{Checks, PullRequest, Review};

/// A tracker this knows how to read.
// `TrackerKind` on the wire: `session::Kind` is already `Kind` in the one flat
// directory the bindings land in. Caught by the count check in
// `scripts/gen-bindings.sh`, which is what that check is for.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, rename = "TrackerKind"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    GitHub,
    AzureDevOps,
    Jira,
    Fizzy,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "github" | "gh" => Ok(Kind::GitHub),
            "azure-devops" | "azure" | "ado" => Ok(Kind::AzureDevOps),
            "jira" | "atlassian" => Ok(Kind::Jira),
            "fizzy" => Ok(Kind::Fizzy),
            other => Err(format!(
                "`{other}` is not a tracker; use github, azure-devops, jira or fizzy"
            )),
        }
    }

    /// What it is called in a sentence: `Azure DevOps`, where
    /// [`label`](Self::label) is `azure-devops`.
    pub fn name(self) -> &'static str {
        match self {
            Kind::GitHub => "GitHub",
            Kind::AzureDevOps => "Azure DevOps",
            Kind::Jira => "Jira",
            Kind::Fizzy => "Fizzy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::GitHub => "github",
            Kind::AzureDevOps => "azure-devops",
            Kind::Jira => "jira",
            Kind::Fizzy => "fizzy",
        }
    }
}

/// One configured tracker, without its token.
///
/// Validated when it is saved, so a Jira entry with no site or an Azure DevOps
/// entry with no organisation fails against the form that made it rather than
/// against a 404 on a timer. The token is kept beside it rather than in it --
/// see [`Configured`] -- so this is safe to hand a webview.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, rename = "Tracker"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub kind: Kind,
    /// What the sidebar calls it. Defaults to the kind, which is right until
    /// somebody has two Jira sites.
    pub name: String,
    /// GitHub: `owner/name` to read one repository, or `None` for every one the
    /// token can see.
    pub repo: Option<String>,
    /// Azure DevOps organisation, and the project its work items and pull
    /// requests are read from. On Fizzy, the one account to read, by its name
    /// or the number in its address, or `None` for every account the token
    /// belongs to.
    pub org: Option<String>,
    pub project: Option<String>,
    /// Jira site, `https://your-org.atlassian.net`, and the account the token
    /// belongs to -- Jira Cloud is Basic auth with the email as the username.
    /// On Fizzy, a site of your own, or `None` for 37signals' `app.fizzy.do`.
    /// On GitHub, a GitHub Enterprise Server, `https://github.example.com`,
    /// or `None` for github.com.
    pub site: Option<String>,
    pub email: Option<String>,
    /// Leave out the tickets you created and nobody assigned you. Pull
    /// requests you opened are kept: those are still waiting on something.
    pub hide_created: bool,
    /// Jira only, connected through Atlassian's OAuth rather than an API
    /// token: the site's cloud ID, which sends requests to
    /// `api.atlassian.com/ex/jira/{id}` with the token as a bearer, and makes
    /// `email` unneeded. Set by hura cloud, which holds the connection; no
    /// client sends or shows it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cloud_id: Option<String>,
    /// Jira only: named JQL queries read beside your own tickets.
    ///
    /// Not called `filters`, because that is what a file from before the
    /// sidebar called something else -- a query that *replaced* the default
    /// one, on every kind -- and reading those back would bring them to life.
    pub jql_filters: Vec<JqlFilter>,
}

/// One named JQL query on a Jira tracker: a group of its own in the sidebar.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JqlFilter {
    /// What its group is called. Unique on its tracker.
    pub name: String,
    /// Sent as written. Done tickets are not left out unless it says so,
    /// because a filter is the place to ask for exactly that.
    pub jql: String,
}

impl Default for Source {
    /// Every field but the kind is optional on the wire, so a client sending a
    /// GitHub tracker does not have to send Jira's fields as nulls. The kind is
    /// the one thing there is no sensible default for, and `github` is the one
    /// that needs the least beside it.
    fn default() -> Self {
        Source {
            kind: Kind::GitHub,
            name: String::new(),
            repo: None,
            org: None,
            project: None,
            site: None,
            email: None,
            cloud_id: None,
            hide_created: false,
            jql_filters: Vec::new(),
        }
    }
}

impl Source {
    /// Trim every field, and fall back to the kind for an unnamed tracker.
    pub fn normalized(&self) -> Source {
        let text = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let name = self.name.trim();
        Source {
            kind: self.kind,
            name: if name.is_empty() {
                self.kind.label().to_string()
            } else {
                name.to_string()
            },
            repo: text(&self.repo),
            org: text(&self.org),
            project: text(&self.project),
            site: text(&self.site),
            email: text(&self.email),
            cloud_id: text(&self.cloud_id),
            hide_created: self.hide_created,
            jql_filters: self
                .jql_filters
                .iter()
                .map(|f| JqlFilter {
                    name: f.name.trim().to_string(),
                    // A phone's keyboard, and a Mac's with smart quotes on,
                    // types `“In Review”` for `"In Review"`; Jira refuses it.
                    jql: f
                        .jql
                        .trim()
                        .replace(['“', '”', '„'], "\"")
                        .replace(['‘', '’'], "'"),
                })
                .collect(),
        }
    }

    /// What is missing, if anything.
    pub fn problem(&self) -> Option<String> {
        let missing = |what: &str| {
            Some(format!(
                "`{}` is a {} tracker with no {what}",
                self.name,
                self.kind.label()
            ))
        };
        if !self.jql_filters.is_empty() && self.kind != Kind::Jira {
            return Some(format!(
                "`{}` is a {} tracker, and only a Jira tracker has JQL filters",
                self.name,
                self.kind.label()
            ));
        }
        for (i, f) in self.jql_filters.iter().enumerate() {
            if f.name.is_empty() {
                return Some(format!("`{}` has a filter with no name", self.name));
            }
            if f.jql.is_empty() {
                return Some(format!("the filter `{}` has no JQL", f.name));
            }
            if self.jql_filters[..i].iter().any(|g| g.name == f.name) {
                return Some(format!(
                    "`{}` has two filters called `{}`",
                    self.name, f.name
                ));
            }
        }
        match self.kind {
            Kind::Jira => {
                if self.site.is_none() {
                    return missing("site");
                }
                if self.email.is_none() && self.cloud_id.is_none() {
                    // Jira Cloud's Basic auth is email + API token; a token
                    // alone authenticates as nobody. Connected through OAuth,
                    // the token says who on its own.
                    return missing("email");
                }
                None
            }
            Kind::AzureDevOps => {
                if self.org.is_none() {
                    return missing("org");
                }
                if self.project.is_none() {
                    return missing("project");
                }
                None
            }
            Kind::GitHub => match self.site.as_deref() {
                Some(site) if !site.starts_with("https://") && !site.starts_with("http://") => {
                    Some(format!(
                        "`{}`'s server is an address, https://github.example.com",
                        self.name
                    ))
                }
                _ => None,
            },
            Kind::Fizzy => None,
        }
    }
}

/// Where a GitHub tracker's pages are: github.com, a GitHub Enterprise Cloud
/// host (`https://octo.ghe.com`), or its Enterprise Server.
pub(crate) fn github_web(source: &Source) -> String {
    match source.site.as_deref() {
        Some(site) if source.kind == Kind::GitHub => site.trim_end_matches('/').to_string(),
        _ => "https://github.com".to_string(),
    }
}

/// Where its REST API is: `api.github.com`, `api.octo.ghe.com` for a GHE.com
/// host, or `/api/v3` on a server.
///
/// A GHE.com host answers on `/api/v3` and `/api/graphql` too (measured on
/// 2026-12-17, both 200 with a token), but its API host is the address GitHub
/// documents and the one `gh` uses, so the one a session's policy opens.
pub(crate) fn github_api(source: &Source) -> String {
    if let Some(api) = ghe_com_api(source) {
        return api;
    }
    match source.site.as_deref() {
        Some(_) if source.kind == Kind::GitHub => format!("{}/api/v3", github_web(source)),
        _ => "https://api.github.com".to_string(),
    }
}

/// Where its GraphQL API is, which on a server is not under `/api/v3`.
pub(crate) fn github_graphql(source: &Source) -> String {
    if let Some(api) = ghe_com_api(source) {
        return format!("{api}/graphql");
    }
    match source.site.as_deref() {
        Some(_) if source.kind == Kind::GitHub => format!("{}/api/graphql", github_web(source)),
        _ => "https://api.github.com/graphql".to_string(),
    }
}

/// A GitHub tracker on a GHE.com host: its API host's address.
fn ghe_com_api(source: &Source) -> Option<String> {
    if source.kind != Kind::GitHub {
        return None;
    }
    let web = github_web(source);
    let host = web.strip_prefix("https://")?;
    crate::forge::is_ghe_com(host)
        .then(|| format!("https://{}", crate::forge::github_api_host(host)))
}

/// One ticket, as every tracker's answer is flattened into.
///
/// Normalised here rather than in a client, because there are two clients and
/// three trackers: nine renderings, or one shape. The `id` is the tracker's own
/// and is what the write-back addresses; the `key` is what a person calls it.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Which configured tracker this came from, by name.
    pub tracker: String,
    pub kind: Kind,
    /// The tracker's own identifier: a work item id, an issue number, a Jira
    /// key. What a comment or a transition is addressed to.
    pub id: String,
    /// What a person calls it: `PROJ-123`, `#45`, `AB#1234`.
    pub key: String,
    pub title: String,
    /// Where to open it in a browser.
    pub url: String,
    /// Its state, in the tracker's own words -- `In Progress`, `Active`,
    /// `open`. Not mapped onto a scheme of ours: a status somebody configured
    /// is a fact about their process, and renaming it would lose it.
    pub status: String,
    /// Bug, Story, Task, whatever the tracker calls it. Empty when it has no
    /// such notion.
    pub item_type: String,
    /// The session name this ticket suggests: `proj-123-add-the-changelog`.
    /// Derived here so both front ends offer the same one.
    pub session_name: String,
    /// The branch it suggests, prefix included.
    pub branch: String,
    /// `owner/name`, for a GitHub issue. `None` for the other two, whose
    /// write-back is addressed by organisation and project from the config
    /// file. Carried because a search spans repositories: a comment has to go
    /// to the one the issue is actually in, which the entry may not name.
    pub repo: Option<String>,
    /// Whether it is assigned to you, or only created by you. One row per
    /// ticket: one that is both is assigned, because that is the part that
    /// asks something of you.
    pub relation: Relation,
    /// The tracker's JQL filters this ticket is in, by name, in the order the
    /// tracker lists them. Independent of `relation`: a filter shows every
    /// ticket it matches, yours included.
    #[serde(default)]
    pub filters: Vec<String>,
    /// When the tracker last saw it change, in the tracker's own format. Only
    /// ever compared with an earlier value of itself.
    pub updated: Option<String>,
    /// How many comments it has. `None` where the tracker's list answer does
    /// not say.
    pub comments: Option<u32>,
    /// Who wrote the newest comment, as the tracker shows them.
    pub last_commenter: Option<String>,
    /// Whether the newest comment is the credential owner's own -- which is
    /// the one comment nobody needs to be told about.
    pub last_comment_mine: bool,
    /// The `id` of the ticket this one is part of: a Jira sub-task's or an
    /// epic's child's parent, an Azure DevOps work item's parent, a GitHub
    /// sub-issue's parent in the same repository. What the lists nest it
    /// under, where the parent is in the list too. `None` where it has none,
    /// or the tracker's list answer does not say (Fizzy, GitHub Enterprise
    /// Server).
    #[serde(default)]
    pub parent: Option<String>,
}

/// Which side of "mine" a ticket or a pull request is on.
///
/// The sidebar's two groups under each heading. Not a filter anybody wrote: it
/// is read off the ticket, the same way on every tracker. A ticket that is
/// there only because a filter matched it is neither, and says so.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Relation {
    /// A ticket assigned to you. A pull request somebody asked you to
    /// review, one you reviewed that waits on you again, or one assigned to
    /// you, that you did not open.
    Assigned,
    /// A ticket you created that is not assigned to you, or a pull request
    /// you opened.
    Created,
    /// A ticket that is not yours, read because one of the tracker's JQL
    /// filters matched it.
    Matched,
    /// A pull request that is neither yours nor waiting on you, read because
    /// it is open where the tracker reads. Only ever in [`Inbox::others`].
    Other,
}

/// What a session remembers about the ticket it was started from.
///
/// On the session record as a note about where the work came from: which
/// tracker, which ticket, and where to open it. Nothing writes back through
/// it -- commenting on or moving a ticket is an agent's job, through an MCP
/// server, or yours.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub tracker: String,
    pub kind: Kind,
    pub id: String,
    pub key: String,
    pub url: String,
    /// The GitHub repository the issue is in; see [`Task::repo`].
    #[serde(default)]
    pub repo: Option<String>,
}

/// The pull request a session was started from.
///
/// On the session record as a note of where the work came from, like
/// [`Ticket`], and for one thing more: a session with one is seeded onto the
/// pull request's own branch, which is already on the remote, rather than a
/// new branch made from its base. See `seed::clone_and_branch`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullOrigin {
    pub tracker: String,
    pub kind: Kind,
    pub id: String,
    /// `#58` or `!26056`.
    pub key: String,
    pub url: String,
    /// `owner/name` on GitHub, the repository's name on Azure DevOps.
    pub repo: String,
    /// Started to review it rather than to work on it: its agent files what
    /// it finds as drafts, through the host's review tools (see
    /// [`crate::chat::Review`]), and pushes nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<bool>"))]
    pub review: bool,
}

impl From<&PullRequest> for PullOrigin {
    fn from(p: &PullRequest) -> Self {
        PullOrigin {
            tracker: p.tracker.clone(),
            kind: p.kind,
            id: p.id.clone(),
            key: p.key.clone(),
            url: p.url.clone(),
            repo: p.repo.clone(),
            review: false,
        }
    }
}

impl From<&Task> for Ticket {
    fn from(t: &Task) -> Self {
        Ticket {
            tracker: t.tracker.clone(),
            kind: t.kind,
            id: t.id.clone(),
            key: t.key.clone(),
            url: t.url.clone(),
            repo: t.repo.clone(),
        }
    }
}

/// What is yours on every tracker, and whatever could not be read.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inbox {
    pub tasks: Vec<Task>,
    /// Open pull requests, from the GitHub and Azure DevOps trackers. Jira
    /// has none to give.
    #[serde(default)]
    pub pulls: Vec<PullRequest>,
    /// Everybody else's open pull requests, where a tracker's reach has an
    /// edge to it: its repository, or its own GitHub host, or its Azure
    /// DevOps project. Never one in `pulls`. Kept apart from them because
    /// those are what is yours: these are not counted, and nothing about
    /// them is a notification. A client from before this ignores them, and
    /// one after it finds none in an answer from a hura cloud before it.
    #[serde(default)]
    pub others: Vec<PullRequest>,
    /// One per tracker, or half of one, that failed, in words. A tracker that
    /// cannot be read is a row missing from a list, which is invisible, so it
    /// is said out loud rather than left as an empty sidebar.
    pub warnings: Vec<String>,
    /// The trackers whose tickets were read, whether or not they held any.
    ///
    /// What lets a client tell "nothing is yours" from "could not ask": a
    /// tracker missing from here was not read, so a ticket missing from it has
    /// not gone anywhere, and one appearing in it after an outage has not just
    /// arrived.
    #[serde(default)]
    pub read: Vec<String>,
    /// The same, for pull requests. Kept apart from `read` because Azure
    /// DevOps reads them with a scope its work items do not need, so one half
    /// of a tracker can answer while the other is refused.
    #[serde(default)]
    pub pulls_read: Vec<String>,
    /// The same, for each JQL filter: one with bad JQL fails on its own, and
    /// its tickets missing are not tickets that left it.
    #[serde(default)]
    pub filters_read: Vec<FilterRead>,
    /// The trackers that refused, or half refused, for being asked too often
    /// ([`rate_limited`]): for hura cloud, which leaves them alone for a
    /// while. Their warning says so; the apps need nothing more.
    #[serde(skip)]
    pub limited: Vec<String>,
}

/// A JQL filter that answered: which tracker, and which of its filters.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRead {
    pub tracker: String,
    pub filter: String,
}

/// How long to give a tracker before giving up on it.
///
/// The inbox is polled, so a tracker that has gone away must not make the
/// window feel broken. Twenty seconds is generous for a search API and short
/// enough that three of them cannot stack into a minute.
const TIMEOUT: &str = "20";

/// A tracker as the client keeps it: the entry, and the token beside it.
///
/// Stored on the machine the window runs on, in its private state file. The
/// token never leaves this type towards a webview: [`Configured`] is what one
/// is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub source: Source,
    #[serde(default)]
    pub token: Option<String>,
}

/// A tracker as a webview sees it: whether there is a token, never the token.
#[cfg_attr(
    feature = "ts",
    derive(ts_rs::TS),
    ts(export, rename = "ConfiguredTracker")
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Configured {
    pub source: Source,
    pub token_set: bool,
    /// Connected through the tracker's own sign-in rather than a pasted
    /// token, by hura cloud: who it is connected as: `@octocat` on GitHub,
    /// the site (`acme.atlassian.net`) on Jira. There is no token to paste for one of these;
    /// connecting again replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub connected: Option<String>,
    /// Whether hura cloud hears of a change on the tracker the moment it
    /// happens, in words: `webhooks on 3 boards`, or why it reads on its
    /// timer instead. Fizzy's only, for now; `None` until it has looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub webhooks: Option<String>,
}

impl From<&Stored> for Configured {
    fn from(s: &Stored) -> Self {
        Configured {
            token_set: s.token.as_deref().is_some_and(|t| !t.trim().is_empty()),
            source: s.source.clone(),
            connected: None,
            webhooks: None,
        }
    }
}

/// Read every tracker, one after another.
///
/// Sequentially, because there are one or two of them and a thread per tracker
/// would buy milliseconds at the cost of ordering the result.
pub fn inbox(trackers: &[Stored], branch_prefix: &str) -> Inbox {
    let mut out = Inbox::default();
    for Stored { source, token } in trackers {
        if let Some(problem) = source.problem() {
            out.warnings.push(problem);
            continue;
        }
        let Some(token) = token.as_deref().filter(|t| !t.trim().is_empty()) else {
            out.warnings.push(format!(
                "{}: no token yet, so nothing was read",
                source.name
            ));
            continue;
        };
        let name = &source.name;
        let tickets = out.tasks.len();
        let warned = out.warnings.len();
        match source.kind {
            Kind::Jira => match jira(source, token, branch_prefix) {
                Ok(read) => {
                    out.tasks.extend(read.tasks);
                    out.read.push(name.clone());
                    out.filters_read
                        .extend(read.filters_read.into_iter().map(|filter| FilterRead {
                            tracker: name.clone(),
                            filter,
                        }));
                    out.warnings
                        .extend(read.warnings.into_iter().map(|w| format!("{name} · {w}")));
                }
                Err(e) => out.warnings.push(format!("{name}: {e}")),
            },
            // One request for both halves, so they answer or fail together.
            Kind::GitHub => match github(source, token, branch_prefix) {
                Ok(mine) => {
                    out.tasks.extend(mine.tasks);
                    out.pulls.extend(mine.pulls);
                    out.others.extend(mine.others);
                    out.warnings
                        .extend(mine.warnings.into_iter().map(|w| format!("{name}: {w}")));
                    out.read.push(name.clone());
                    out.pulls_read.push(name.clone());
                }
                Err(e) => out.warnings.push(format!("{name}: {e}")),
            },
            Kind::Fizzy => match fizzy::read(source, token, branch_prefix) {
                Ok(read) => {
                    out.tasks.extend(read.tasks);
                    if read.complete {
                        out.read.push(name.clone());
                    }
                    out.warnings
                        .extend(read.warnings.into_iter().map(|w| format!("{name} · {w}")));
                }
                Err(e) => out.warnings.push(format!("{name}: {e}")),
            },
            Kind::AzureDevOps => {
                // Who the token belongs to, asked once: the work items are
                // sorted by it and the pull requests are searched by it. The
                // request is the cheapest one there is, so a failure here
                // stands for both halves rather than one warning each.
                let me = match azure_me(source, token) {
                    Ok(me) => me,
                    Err(e) => {
                        out.warnings.push(format!("{name}: {e}"));
                        continue;
                    }
                };
                match azure(source, token, &me, branch_prefix) {
                    Ok(tasks) => {
                        out.tasks.extend(tasks);
                        out.read.push(name.clone());
                    }
                    Err(e) => out.warnings.push(format!("{name} · work items: {e}")),
                }
                match pulls::azure(source, token, &me) {
                    Ok(read) => {
                        out.pulls.extend(read.mine);
                        out.others.extend(read.others);
                        if let Some(e) = read.others_failed {
                            out.warnings
                                .push(format!("{name} · everybody's pull requests: {e}"));
                        }
                        out.pulls_read.push(name.clone());
                    }
                    Err(e) => out.warnings.push(format!(
                        "{name} · pull requests: {}",
                        pulls::azure_refusal(&e)
                    )),
                }
            }
        }
        // In plain words: GitHub's run to a paragraph, with a link to its
        // terms of service and a request ID.
        if out.warnings[warned..].iter().any(|w| rate_limited(w)) {
            let these = out.warnings.split_off(warned);
            out.warnings
                .extend(these.into_iter().filter(|w| !rate_limited(w)));
            out.warnings.push(format!(
                "{name}: {} says it is being asked too often; it will be asked again later",
                source.kind.name()
            ));
            out.limited.push(name.clone());
        }
        // Here rather than in each tracker's query, so it means the same on
        // all of them. Jira also leaves them out of its JQL, and Fizzy does not
        // ask for them, which saves a request each, but this is the rule; a
        // ticket of yours that a filter matched is `Matched` and stays.
        if source.hide_created {
            let read = out.tasks.split_off(tickets);
            out.tasks
                .extend(read.into_iter().filter(|t| t.relation != Relation::Created));
        }
    }
    out
}

/// Whether a tracker's refusal asks to be asked less often: a 429 from any of
/// them, or GitHub's 403 for a rate limit, primary or secondary, which says
/// so only in its words. So does a GraphQL answer refused for its rate limit,
/// which comes back 200 with the reason in its errors.
pub fn rate_limited(error: &str) -> bool {
    error.contains("429: ") || error.to_ascii_lowercase().contains("rate limit")
}

// ---------------------------------------------------------------- GitHub

/// What one GitHub tracker holds. Both halves come back from one request.
struct GitHubMine {
    tasks: Vec<Task>,
    pulls: Vec<PullRequest>,
    /// Everybody else's, when the tracker's reach has an edge.
    others: Vec<PullRequest>,
    /// What GitHub said went wrong beside an answer: an organisation behind
    /// SAML the token is not authorised for, say. The rest still counts.
    warnings: Vec<String>,
}

/// Every search a GitHub tracker makes, as one GraphQL request.
///
/// GraphQL rather than `/issues` and `/search`, because it is the one way to
/// ask every question in one request, and the only one that says in the same
/// answer whether a pull request's checks pass and whether it is approved.
/// REST would be a request per pull request for each of those.
const GITHUB_QUERY: &str = concat!(
    r#"query($assigned: String!, $created: String!, $mine: String!, $review: String!, $reviewed: String!, $assignee: String!, $others: String!, $wide: Boolean!) {
  viewer { login }
  assigned: search(type: ISSUE, first: 50, query: $assigned) { nodes { ...issue } }
  created: search(type: ISSUE, first: 50, query: $created) { nodes { ...issue } }
  mine: search(type: ISSUE, first: 50, query: $mine) { nodes { ...pull } }
  review: search(type: ISSUE, first: 50, query: $review) { nodes { ...pull } }
  reviewed: search(type: ISSUE, first: 50, query: $reviewed) { nodes { ...pull ... on PullRequest {
    headRefOid
    latestReviews(first: 50) { nodes { author { login } state commit { oid } } }
  } } }
  assignee: search(type: ISSUE, first: 50, query: $assignee) { nodes { ...pull } }
  others: search(type: ISSUE, first: 50, query: $others) @include(if: $wide) { nodes { ...pull } }
}
fragment issue on Issue {
  number title url state updatedAt
  repository { nameWithOwner }
  labels(first: 1) { nodes { name } }
  comments(last: 1) { totalCount nodes { author { login } } }
  # parent
}
"#,
    r#"fragment pull on PullRequest {
  number title url isDraft updatedAt headRefName baseRefName mergeable reviewDecision
  isCrossRepository
  author { login avatarUrl(size: 64) }
  repository { nameWithOwner }
  comments { totalCount }
  commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
}"#
);

/// [`GITHUB_QUERY`] for this tracker's host. A sub-issue's parent is asked
/// for only where the host has sub-issues: github.com and GHE.com. GitHub
/// Enterprise Server may predate them, and GraphQL refuses a whole query
/// with a field it does not know, so there the line stays a comment.
fn github_query(source: &Source) -> String {
    if source.site.is_none() || ghe_com_api(source).is_some() {
        GITHUB_QUERY.replace("# parent", "parent { number repository { nameWithOwner } }")
    } else {
        GITHUB_QUERY.to_string()
    }
}

/// The searches, scoped to the tracker's repository when it names one.
///
/// `review-requested` rather than `user-review-requested`, so a review asked
/// of a team you are on counts: that is how most reviews are asked for.
/// `reviewed`, the ones you have reviewed, are kept only where they wait on
/// you again ([`pulls::waits_on_reviewer`]), because GitHub forgets the
/// request once the review is given.
///
/// Everybody's open pull requests (`others`) are asked for only where that
/// has an edge: one repository, or a host of one's own (GitHub Enterprise
/// Server, GHE.com), which holds one company's. On github.com without a
/// repository it would be every open pull request in the world.
fn github_searches(repo: Option<&str>, own_host: bool) -> serde_json::Value {
    let open = "is:open archived:false sort:updated-desc";
    let scoped = |q: &str| match repo {
        Some(repo) => format!("{q} {open} repo:{repo}"),
        None => format!("{q} {open}"),
    };
    serde_json::json!({
        "assigned": scoped("is:issue assignee:@me"),
        "created": scoped("is:issue author:@me"),
        "mine": scoped("is:pr author:@me"),
        "review": scoped("is:pr review-requested:@me"),
        "reviewed": scoped("is:pr reviewed-by:@me -author:@me"),
        "assignee": scoped("is:pr assignee:@me"),
        "others": scoped("is:pr"),
        "wide": repo.is_some() || own_host,
    })
}

fn github(source: &Source, token: &str, prefix: &str) -> Result<GitHubMine, String> {
    let body = serde_json::json!({
        "query": github_query(source),
        "variables": github_searches(source.repo.as_deref(), source.site.is_some()),
    });
    let answer = post(
        &github_graphql(source),
        &format!("Bearer {token}"),
        &body.to_string(),
        JSON,
    )?;
    parse_github(&answer, source, prefix)
}

/// GitHub's answer, flattened. Separate from the request so every shape it
/// sends can be asserted on without a network, which is the only way to have
/// any confidence in a reader of somebody else's JSON.
fn parse_github(
    body: &serde_json::Value,
    source: &Source,
    prefix: &str,
) -> Result<GitHubMine, String> {
    // GraphQL answers 200 with its errors in the body, and with whatever it
    // could read beside them.
    let errors: Vec<String> = body
        .get("errors")
        .and_then(|e| e.as_array())
        .map(|e| {
            e.iter()
                .map(|e| string(e, "message"))
                .filter(|m| !m.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let Some(data) = body.get("data").filter(|d| !d.is_null()) else {
        return Err(if errors.is_empty() {
            "github did not answer with any data".to_string()
        } else {
            errors.join("; ")
        });
    };
    let me = data
        .get("viewer")
        .map(|v| string(v, "login"))
        .unwrap_or_default();
    let nodes = |alias: &str| -> Vec<serde_json::Value> {
        data.get(alias)
            .and_then(|s| s.get("nodes"))
            .and_then(|n| n.as_array())
            .cloned()
            .unwrap_or_default()
    };

    // Assigned first, so a ticket that is both is the one that asks
    // something of you.
    let mut tasks: Vec<Task> = Vec::new();
    for (alias, relation) in [
        ("assigned", Relation::Assigned),
        ("created", Relation::Created),
    ] {
        for node in nodes(alias) {
            let Some(task) = github_issue(&node, source, &me, relation, prefix) else {
                continue;
            };
            if !tasks.iter().any(|t| t.repo == task.repo && t.id == task.id) {
                tasks.push(task);
            }
        }
    }

    // Yours first, the other way round: assigning yourself your own pull
    // request is a habit, and it does not make it a review.
    let mut pulls: Vec<PullRequest> = Vec::new();
    for (alias, relation, review) in [
        ("mine", Relation::Created, false),
        ("review", Relation::Assigned, true),
        ("reviewed", Relation::Assigned, true),
        ("assignee", Relation::Assigned, false),
    ] {
        for node in nodes(alias) {
            // One you have reviewed only while it waits on you again; the
            // rest are everybody else's, below.
            if alias == "reviewed" && !pulls::waits_on_reviewer(&node, &me) {
                continue;
            }
            let Some(pull) = pulls::github(&node, source, relation, review) else {
                continue;
            };
            if !pulls.iter().any(|p| p.repo == pull.repo && p.id == pull.id) {
                pulls.push(pull);
            }
        }
    }
    let mut others: Vec<PullRequest> = Vec::new();
    for node in nodes("others") {
        let Some(pull) = pulls::github(&node, source, Relation::Other, false) else {
            continue;
        };
        let had = |p: &PullRequest| p.repo == pull.repo && p.id == pull.id;
        if !pulls.iter().any(had) && !others.iter().any(had) {
            others.push(pull);
        }
    }

    Ok(GitHubMine {
        tasks,
        pulls,
        others,
        warnings: errors,
    })
}

fn github_issue(
    i: &serde_json::Value,
    source: &Source,
    me: &str,
    relation: Relation,
    prefix: &str,
) -> Option<Task> {
    let number = i.get("number")?.as_u64()?;
    let title = string(i, "title");
    let repo = i
        .get("repository")
        .map(|r| string(r, "nameWithOwner"))
        .filter(|s| !s.is_empty())
        .or_else(|| source.repo.clone());
    let key = format!("#{number}");
    let comments = i.get("comments");
    let last = comments
        .and_then(|c| c.get("nodes"))
        .and_then(|n| n.as_array())
        .and_then(|n| n.last())
        .and_then(|c| c.get("author"))
        .map(|a| string(a, "login"))
        .filter(|s| !s.is_empty());
    Some(Task {
        tracker: source.name.clone(),
        kind: Kind::GitHub,
        id: number.to_string(),
        session_name: session_name(&key, &title),
        branch: branch(prefix, &key, &title),
        key,
        title,
        url: string(i, "url"),
        // `OPEN` in GraphQL, `open` everywhere else GitHub says it.
        status: string(i, "state").to_lowercase(),
        item_type: label_of(i).unwrap_or_default(),
        relation,
        filters: Vec::new(),
        updated: Some(string(i, "updatedAt")).filter(|s| !s.is_empty()),
        comments: comments
            .and_then(|c| c.get("totalCount"))
            .and_then(|c| c.as_u64())
            .map(|c| c as u32),
        last_comment_mine: !me.is_empty() && last.as_deref() == Some(me),
        last_commenter: last,
        // A parent in another repository is a different `#n`, and the lists
        // match a parent by its number, so only one in this one is said.
        parent: i
            .get("parent")
            .filter(|p| {
                p.get("repository")
                    .map(|r| string(r, "nameWithOwner"))
                    .as_deref()
                    == repo.as_deref()
            })
            .and_then(|p| p.get("number")?.as_u64())
            .map(|n| n.to_string()),
        repo,
    })
}

/// The first label, which is the closest GitHub has to a type.
fn label_of(issue: &serde_json::Value) -> Option<String> {
    let labels = issue.get("labels")?.get("nodes")?.as_array()?;
    labels
        .first()
        .map(|l| string(l, "name"))
        .filter(|s| !s.is_empty())
}

// ---------------------------------------------------------- Azure DevOps

/// Who an Azure DevOps token belongs to: the identity a work item's assignee
/// and a pull request's reviewers are compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AzureMe {
    id: String,
    /// The sign-in name, `you@example.com`. A second way to recognise the
    /// account, for an answer that carries the name and not the id.
    account: Option<String>,
}

impl AzureMe {
    fn is(&self, identity: &serde_json::Value) -> bool {
        let id = string(identity, "id");
        if !id.is_empty() && id.eq_ignore_ascii_case(&self.id) {
            return true;
        }
        let name = string(identity, "uniqueName");
        self.account
            .as_deref()
            .is_some_and(|a| !name.is_empty() && a.eq_ignore_ascii_case(&name))
    }
}

fn azure_me(source: &Source, token: &str) -> Result<AzureMe, String> {
    let org = source.org.as_deref().unwrap_or_default();
    let url = format!("https://dev.azure.com/{org}/_apis/connectionData");
    let body = get(&url, &azure_auth(token), &[])?;
    parse_azure_me(&body)
}

fn parse_azure_me(body: &serde_json::Value) -> Result<AzureMe, String> {
    let user = body
        .get("authenticatedUser")
        .ok_or("azure devops did not say who the token belongs to")?;
    let id = string(user, "id");
    if id.is_empty() {
        return Err("azure devops did not say who the token belongs to".into());
    }
    let account = user
        .get("properties")
        .and_then(|p| p.get("Account"))
        .and_then(|a| a.get("$value"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(AzureMe { id, account })
}

/// Assigned to you or created by you, in this project, and not finished.
///
/// A list of state names rather than a category: WIQL has no state category to
/// ask by, and these four are what the shipped processes call "over".
const AZURE_MINE: &str = "SELECT [System.Id] FROM WorkItems \
     WHERE [System.TeamProject] = @project \
     AND ([System.AssignedTo] = @Me OR [System.CreatedBy] = @Me) \
     AND [System.State] NOT IN ('Closed', 'Done', 'Removed', 'Resolved') \
     ORDER BY [System.ChangedDate] DESC";

fn azure(source: &Source, token: &str, me: &AzureMe, prefix: &str) -> Result<Vec<Task>, String> {
    let org = source.org.as_deref().unwrap_or_default();
    let project = source.project.as_deref().unwrap_or_default();
    let auth = azure_auth(token);

    // Two requests, and there is no way around it: WIQL answers with ids only.
    let query_url =
        format!("https://dev.azure.com/{org}/{project}/_apis/wit/wiql?api-version=7.1&$top=100");
    let body = serde_json::json!({ "query": AZURE_MINE });
    let answer = post(&query_url, &auth, &body.to_string(), JSON)?;

    let ids = parse_azure_ids(&answer);
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    // `fields` rather than the whole work item: a work item with its history is
    // tens of kilobytes and these are the whole row.
    let detail_url = format!(
        "https://dev.azure.com/{org}/{project}/_apis/wit/workitems?ids={}&fields=System.Id,System.Title,System.State,System.WorkItemType,System.ChangedDate,System.CommentCount,System.AssignedTo,System.Parent&api-version=7.1",
        ids.join(",")
    );
    let detail = get(&detail_url, &auth, &[])?;
    parse_azure(&detail, source, me, prefix)
}

/// The ids a WIQL query answered with. Its own function because the two-request
/// shape is the thing worth asserting: a query that matches nothing must not
/// produce a second request for zero ids, which Azure DevOps answers with a
/// 400.
fn parse_azure_ids(body: &serde_json::Value) -> Vec<String> {
    body.get("workItems")
        .and_then(|w| w.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.get("id").and_then(|v| v.as_u64()))
                .map(|id| id.to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_azure(
    detail: &serde_json::Value,
    source: &Source,
    me: &AzureMe,
    prefix: &str,
) -> Result<Vec<Task>, String> {
    let org = source.org.as_deref().unwrap_or_default();
    let project = source.project.as_deref().unwrap_or_default();
    let items = detail
        .get("value")
        .and_then(|v| v.as_array())
        .ok_or("azure devops did not answer with work items")?;

    Ok(items
        .iter()
        .filter_map(|i| {
            let id = i.get("id")?.as_u64()?;
            let fields = i.get("fields")?;
            let title = string(fields, "System.Title");
            let key = format!("AB#{id}");
            let mine = fields.get("System.AssignedTo").is_some_and(|a| me.is(a));
            Some(Task {
                tracker: source.name.clone(),
                kind: Kind::AzureDevOps,
                id: id.to_string(),
                session_name: session_name(&key, &title),
                branch: branch(prefix, &key, &title),
                key,
                title,
                // Built rather than read from `_links`, which needs `$expand`
                // and doubles the payload for a URL whose shape is fixed.
                url: format!("https://dev.azure.com/{org}/{project}/_workitems/edit/{id}"),
                status: string(fields, "System.State"),
                item_type: string(fields, "System.WorkItemType"),
                repo: None,
                relation: if mine {
                    Relation::Assigned
                } else {
                    Relation::Created
                },
                filters: Vec::new(),
                updated: Some(string(fields, "System.ChangedDate")).filter(|s| !s.is_empty()),
                comments: fields
                    .get("System.CommentCount")
                    .and_then(|c| c.as_u64())
                    .map(|c| c as u32),
                last_commenter: None,
                last_comment_mine: false,
                parent: fields
                    .get("System.Parent")
                    .and_then(|p| p.as_u64())
                    .map(|p| p.to_string()),
            })
        })
        .collect())
}

/// Azure DevOps PATs are HTTP Basic with the token as the *password* and an
/// empty username. A bearer token gets a 302 to a sign-in page rather than a
/// 401, which is a singularly unhelpful way to fail -- the same lesson
/// [`crate::forge`] records for git.
fn azure_auth(token: &str) -> String {
    format!(
        "Basic {}",
        crate::skills::base64(format!(":{token}").as_bytes())
    )
}

// ------------------------------------------------------------------ Jira

fn jira_site(source: &Source) -> &str {
    source
        .site
        .as_deref()
        .unwrap_or_default()
        .trim_end_matches('/')
}

/// Where Jira's REST API is for this tracker: the site itself with an API
/// token, or Atlassian's gateway for the site with an OAuth token. Links for a
/// browser stay on the site either way ([`jira_site`]).
fn jira_api(source: &Source) -> String {
    match source.cloud_id.as_deref() {
        Some(id) => format!("https://api.atlassian.com/ex/jira/{id}"),
        None => jira_site(source).to_string(),
    }
}

fn jira_auth(source: &Source, token: &str) -> String {
    if source.cloud_id.is_some() {
        return format!("Bearer {token}");
    }
    let email = source.email.as_deref().unwrap_or_default();
    format!(
        "Basic {}",
        crate::skills::base64(format!("{email}:{token}").as_bytes())
    )
}

/// The credential owner's account id, which is how a comment says who wrote
/// it and an assignee says whose it is. Emails are hidden on most Jira Cloud
/// sites, so the configured one cannot be matched against either.
///
/// Also the cheapest question that says whether the site and the token work
/// at all: a failure here is the answer for the search too.
fn jira_me(source: &Source, token: &str) -> Result<Option<String>, String> {
    let url = format!("{}/rest/api/3/myself", jira_api(source));
    let body = get(
        &url,
        &jira_auth(source, token),
        &["Accept: application/json"],
    )?;
    Ok(Some(string(&body, "accountId")).filter(|s| !s.is_empty()))
}

/// Assigned to you or reported by you, and not done.
///
/// `statusCategory != Done` rather than a list of status names: every Jira
/// project renames its statuses and none of them rename the categories.
const JIRA_MINE: &str = "(assignee = currentUser() OR reporter = currentUser()) \
     AND statusCategory != Done ORDER BY updated DESC";

/// The same, without the half you created, for a tracker that hides it.
const JIRA_ASSIGNED: &str =
    "assignee = currentUser() AND statusCategory != Done ORDER BY updated DESC";

/// What one Jira tracker holds: your tickets, and its filters' merged in.
struct JiraRead {
    tasks: Vec<Task>,
    /// The filters that answered, by name.
    filters_read: Vec<String>,
    /// A filter that did not, in words. The rest of the tracker still counts.
    warnings: Vec<String>,
}

fn jira(source: &Source, token: &str, prefix: &str) -> Result<JiraRead, String> {
    let me = jira_me(source, token)?;
    let mine = if source.hide_created {
        JIRA_ASSIGNED
    } else {
        JIRA_MINE
    };
    let mut read = JiraRead {
        tasks: jira_search(source, token, mine, me.as_deref(), prefix)?,
        filters_read: Vec::new(),
        warnings: Vec::new(),
    };
    // One request per filter, one after another, like the trackers: a bad
    // query fails alone and says which.
    for f in &source.jql_filters {
        match jira_search(source, token, &f.jql, me.as_deref(), prefix) {
            Ok(found) => {
                merge_filter(&mut read.tasks, found, &f.name);
                read.filters_read.push(f.name.clone());
            }
            Err(e) => read.warnings.push(format!("{}: {e}", f.name)),
        }
    }
    Ok(read)
}

/// One JQL search, as tasks.
fn jira_search(
    source: &Source,
    token: &str,
    jql: &str,
    me: Option<&str>,
    prefix: &str,
) -> Result<Vec<Task>, String> {
    let api = jira_api(source);
    // `/search/jql`, not `/search`: the older endpoint is deprecated on Jira
    // Cloud and answers 410 on newer sites. `comment` is what makes a new
    // comment noticeable without a request per issue, `assignee` is what
    // says which group a ticket goes in, and `parent` is what it nests under.
    let url = format!(
        "{api}/rest/api/3/search/jql?jql={}&fields=summary,status,issuetype,updated,comment,assignee,parent&maxResults=100",
        urlencode(jql)
    );
    let body = get(
        &url,
        &jira_auth(source, token),
        &["Accept: application/json"],
    )?;
    parse_jira(&body, source, me, prefix)
}

/// A filter's tickets, into what has been read so far: one already there gets
/// the filter's name, and one that is not is there only because of it.
fn merge_filter(tasks: &mut Vec<Task>, found: Vec<Task>, filter: &str) {
    for mut t in found {
        match tasks.iter_mut().find(|have| have.id == t.id) {
            Some(have) => {
                if !have.filters.iter().any(|f| f == filter) {
                    have.filters.push(filter.to_string());
                }
            }
            None => {
                t.relation = Relation::Matched;
                t.filters = vec![filter.to_string()];
                tasks.push(t);
            }
        }
    }
}

fn parse_jira(
    body: &serde_json::Value,
    source: &Source,
    me: Option<&str>,
    prefix: &str,
) -> Result<Vec<Task>, String> {
    let issues = body
        .get("issues")
        .and_then(|i| i.as_array())
        .ok_or("jira did not answer with issues")?;
    Ok(issues
        .iter()
        .filter_map(|i| jira_task(i, source, me, prefix))
        .collect())
}

/// One issue from a Jira search, as a task.
fn jira_task(
    i: &serde_json::Value,
    source: &Source,
    me: Option<&str>,
    prefix: &str,
) -> Option<Task> {
    let site = jira_site(source);
    let key = string(i, "key");
    if key.is_empty() {
        return None;
    }
    let fields = i.get("fields")?;
    let title = string(fields, "summary");
    let comment = fields.get("comment");
    // The newest by `created`, rather than the last in the list: the list is a
    // page, and its order is Jira's to change.
    let last = comment
        .and_then(|c| c.get("comments"))
        .and_then(|c| c.as_array())
        .and_then(|list| list.iter().max_by_key(|c| string(c, "created")));
    let assignee = fields
        .get("assignee")
        .map(|a| string(a, "accountId"))
        .filter(|s| !s.is_empty());
    Some(Task {
        tracker: source.name.clone(),
        kind: Kind::Jira,
        // The key *is* the id in Jira's API: every write-back path takes an
        // issue key or its numeric id interchangeably.
        id: key.clone(),
        session_name: session_name(&key, &title),
        branch: branch(prefix, &key, &title),
        url: format!("{site}/browse/{key}"),
        key,
        title,
        status: fields
            .get("status")
            .map(|s| string(s, "name"))
            .unwrap_or_default(),
        item_type: fields
            .get("issuetype")
            .map(|t| string(t, "name"))
            .unwrap_or_default(),
        repo: None,
        // The search matched it as assigned or as reported. Without knowing
        // who "me" is, an assignee is the better guess at which.
        relation: match (me, assignee.as_deref()) {
            (Some(me), Some(assignee)) if me == assignee => Relation::Assigned,
            (None, Some(_)) => Relation::Assigned,
            _ => Relation::Created,
        },
        filters: Vec::new(),
        updated: Some(string(fields, "updated")).filter(|s| !s.is_empty()),
        comments: comment
            .and_then(|c| c.get("total"))
            .and_then(|t| t.as_u64())
            .map(|t| t as u32),
        last_commenter: last
            .and_then(|c| c.get("author"))
            .map(|a| string(a, "displayName"))
            .filter(|s| !s.is_empty()),
        last_comment_mine: match (me, last.and_then(|c| c.get("author"))) {
            (Some(me), Some(author)) => string(author, "accountId") == me,
            _ => false,
        },
        // A sub-task's parent, or an epic's child's epic: Jira says both as
        // `parent` now.
        parent: fields
            .get("parent")
            .map(|p| string(p, "key"))
            .filter(|k| !k.is_empty()),
    })
}

// --------------------------------------------------------- naming things

/// The session name a ticket suggests: `proj-123-add-the-changelog`.
///
/// The key first, because that is what makes a session findable next to a
/// tracker, and the title after it for the sake of the person reading the list.
/// Truncated to what [`crate::session::validate_name`] accepts, at a dash, so
/// the result never ends mid-word or -- worse -- mid-dash.
pub fn session_name(key: &str, title: &str) -> String {
    let key = slug(key);
    let rest = slug(title);
    let joined = if rest.is_empty() {
        key.clone()
    } else {
        format!("{key}-{rest}")
    };
    // 40 is the session name limit; see `session::MAX_NAME`.
    let cut = truncate_at_dash(&joined, 40);
    if cut.is_empty() { key } else { cut }
}

/// The branch a ticket suggests, which is the convention this whole loop exists
/// to keep: `<prefix>/<KEY>-<description>`.
///
/// The key keeps its case here where the session name lowercases it: a branch
/// name is read by people and by the tracker's own commit hooks, and `PROJ-123`
/// is what both look for.
pub fn branch(prefix: &str, key: &str, title: &str) -> String {
    let key = key.trim().trim_start_matches('#').replace(' ', "");
    let rest = slug(title);
    let stem = if rest.is_empty() {
        key
    } else {
        format!("{key}-{}", truncate_at_dash(&rest, 40))
    };
    match prefix.trim().trim_matches('/') {
        "" => stem,
        prefix => format!("{prefix}/{stem}"),
    }
}

/// Lowercase, dashes, and nothing else. Deliberately not
/// [`crate::session::slugify`], which drops filler words to make a name out of
/// a *task description*; a ticket title is already a title and dropping "the"
/// from it would make it harder to recognise, not easier.
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn truncate_at_dash(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let cut = &s[..max];
    match cut.rfind('-') {
        Some(i) if i > 0 => cut[..i].to_string(),
        _ => cut.trim_end_matches('-').to_string(),
    }
}

// -------------------------------------------------------------------- curl

const JSON: &str = "application/json";

fn get(url: &str, auth: &str, headers: &[&str]) -> Result<serde_json::Value, String> {
    curl(url, auth, headers, None)
}

fn post(
    url: &str,
    auth: &str,
    body: &str,
    content_type: &str,
) -> Result<serde_json::Value, String> {
    curl(url, auth, &[], Some(("POST", body, content_type)))
}

/// A write with a JSON body -- `POST`, `PUT` -- or none, for a `DELETE`.
fn send(
    method: &str,
    url: &str,
    auth: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let body = body.map(serde_json::Value::to_string).unwrap_or_default();
    curl(url, auth, &[], Some((method, &body, JSON)))
}

/// One request as the trackers are sent it: every header written out, the
/// credential's included, ready for a client to put on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    /// `Name: value` lines.
    pub headers: Vec<String>,
    pub body: Option<String>,
    /// Seconds before giving up.
    pub timeout: u64,
}

/// Something that can send an [`HttpRequest`] and answer with the status and
/// the body, as bytes: most answers are JSON, but an attachment is an image.
///
/// `curl` is how the desktop and the command line send them, and needs no
/// such thing. A platform that cannot run a program -- iOS -- brings its own
/// client and installs it once with [`use_transport`]; everything above this
/// layer, and how an answer is read, is the same either way.
pub trait Transport: Send + Sync {
    fn send(&self, request: &HttpRequest) -> Result<(u16, Vec<u8>), String>;

    /// The same, and where a redirect points when the answer is one, for a
    /// transport that does not follow redirects itself: [`get_bytes`] then
    /// sends the next request, back through this one. One that does not say
    /// leaves the redirect an answer, which is read as a failure.
    fn send_located(
        &self,
        request: &HttpRequest,
    ) -> Result<(u16, Vec<u8>, Option<String>), String> {
        self.send(request).map(|(code, body)| (code, body, None))
    }
}

static TRANSPORT: std::sync::OnceLock<Box<dyn Transport>> = std::sync::OnceLock::new();

/// Send every tracker request through `transport` rather than `curl`, for the
/// life of the process. Only the first call counts.
pub fn use_transport(transport: Box<dyn Transport>) {
    let _ = TRANSPORT.set(transport);
}

/// One request, through the installed transport when there is one, and
/// otherwise through curl.
fn curl(
    url: &str,
    auth: &str,
    headers: &[&str],
    body: Option<(&str, &str, &str)>,
) -> Result<serde_json::Value, String> {
    let (code, body) = raw(url, auth, JSON, headers, body)?;
    answer(&String::from_utf8_lossy(&body), code)
}

/// The most an attachment fetched here may be. A screenshot is a few hundred
/// kilobytes; this is for the one somebody pasted from a 5K display.
pub const ATTACHMENT_LIMIT: usize = 20 * 1024 * 1024;

/// The body of a `GET` as it came, for what is not JSON: an attachment.
///
/// One with no credential follows a few redirects: a signed image's address
/// may hand over to the store that has it, as a GHE.com host's
/// `objects-origin` does to a blob store with a signature of its own. curl
/// follows them itself; through a transport, each is a request of its own,
/// so a transport that checks where requests go checks every one. One with a
/// credential follows none, so the credential goes nowhere it was not sent.
fn get_bytes(url: &str, auth: &str) -> Result<Vec<u8>, String> {
    let (code, body) = match TRANSPORT.get() {
        Some(transport) if auth.is_empty() => follow(transport.as_ref(), url)?,
        _ => raw(url, auth, "*/*", &[], None)?,
    };
    if !(200..300).contains(&code) {
        // A refusal is JSON, or prose, like any other.
        return answer(&String::from_utf8_lossy(&body), code).map(|_| Vec::new());
    }
    if body.len() > ATTACHMENT_LIMIT {
        return Err(format!(
            "it is more than {} MB, too large to show here",
            ATTACHMENT_LIMIT / 1024 / 1024
        ));
    }
    Ok(body)
}

/// One request, through the installed transport when there is one, and
/// otherwise through curl: its status and its body.
fn raw(
    url: &str,
    auth: &str,
    accept: &str,
    headers: &[&str],
    body: Option<(&str, &str, &str)>,
) -> Result<(u16, Vec<u8>), String> {
    let Some(transport) = TRANSPORT.get() else {
        return run_curl(url, auth, accept, headers, body);
    };
    transport.send(&request_of(url, auth, accept, headers, body))
}

/// The most redirects [`follow`] takes: a signed address hands over once.
const REDIRECTS: usize = 3;

/// A `GET` with no credential, through `transport`, following its redirects
/// to https addresses.
fn follow(transport: &dyn Transport, url: &str) -> Result<(u16, Vec<u8>), String> {
    let mut url = url.to_string();
    for _ in 0..=REDIRECTS {
        let (code, body, location) =
            transport.send_located(&request_of(&url, "", "*/*", &[], None))?;
        match location {
            Some(next) if (300..400).contains(&code) => url = redirected(&url, &next)?,
            _ => return Ok((code, body)),
        }
    }
    Err(format!("{url} redirects more than {REDIRECTS} times"))
}

/// Where a redirect from `from` to `location` goes: an https address, or a
/// path on the same host.
fn redirected(from: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") {
        return Ok(location.to_string());
    }
    let host_end = from
        .strip_prefix("https://")
        .and_then(|rest| rest.find('/').map(|i| i + "https://".len()))
        .unwrap_or(from.len());
    match location.strip_prefix('/') {
        Some(path) if !path.starts_with('/') => Ok(format!("{}/{path}", &from[..host_end])),
        _ => Err(format!(
            "{from} redirects to {location}, which is not an https address"
        )),
    }
}

/// A request as a transport is given it.
fn request_of(
    url: &str,
    auth: &str,
    accept: &str,
    headers: &[&str],
    body: Option<(&str, &str, &str)>,
) -> HttpRequest {
    let mut lines = vec![
        format!("Accept: {accept}"),
        // GitHub refuses a request with no user agent.
        "User-Agent: hura".to_string(),
    ];
    // None for a URL that is signed, or public.
    if !auth.is_empty() {
        lines.insert(0, auth_header(auth));
    }
    lines.extend(headers.iter().map(|h| h.to_string()));
    let (method, body) = match body {
        Some((method, body, content_type)) => {
            if !body.is_empty() {
                lines.push(format!("Content-Type: {content_type}"));
            }
            (method, (!body.is_empty()).then(|| body.to_string()))
        }
        None => ("GET", None),
    };
    HttpRequest {
        method: method.to_string(),
        url: url.to_string(),
        headers: lines,
        body,
        timeout: TIMEOUT.parse().unwrap_or(20),
    }
}

/// One request, with the credential on stdin: its status and its body.
///
/// `-K -` makes curl read its configuration from standard input, which is how
/// the url and the `Authorization` header stay out of the argument list -- and
/// so out of `ps`, out of a failed spawn's error text, and out of anything that
/// logs a command line. The body goes the same way, since a body can carry a
/// credential too.
///
/// The status code is asked for separately and printed after the body, because
/// curl's exit code is about the transport: a 401 is a request that worked and
/// an answer that has to be read as one.
fn run_curl(
    url: &str,
    auth: &str,
    accept: &str,
    headers: &[&str],
    body: Option<(&str, &str, &str)>,
) -> Result<(u16, Vec<u8>), String> {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut config = String::new();
    config.push_str(&format!("url = {}\n", quote(url)));
    if !auth.is_empty() {
        config.push_str(&format!("header = {}\n", quote(&auth_header(auth))));
    }
    // Every one of these APIs answers JSON and some of them need to be told.
    config.push_str(&format!(
        "header = {}\n",
        quote(&format!("Accept: {accept}"))
    ));
    // GitHub refuses a request with no user agent, with a 403 that says so in
    // prose.
    config.push_str("user-agent = \"hura\"\n");
    for header in headers {
        config.push_str(&format!("header = {}\n", quote(header)));
    }
    config.push_str("silent\nshow-error\nlocation\n");
    config.push_str(&format!("max-time = {TIMEOUT}\n"));
    // Refused before it is read, when the size is said up front.
    config.push_str(&format!("max-filesize = {}\n", ATTACHMENT_LIMIT + 1));
    // The status code, after the body, on its own line.
    config.push_str("write-out = \"\\n%{http_code}\"\n");
    if let Some((method, body, content_type)) = body {
        config.push_str(&format!("request = {}\n", quote(method)));
        // A `DELETE` has no body, and a `Content-Type` with nothing after it
        // is a request some servers refuse.
        if !body.is_empty() {
            config.push_str(&format!(
                "header = {}\n",
                quote(&format!("Content-Type: {content_type}"))
            ));
            config.push_str(&format!("data-raw = {}\n", quote(body)));
        }
    }

    // Without a console window: a GUI process that spawns a console program
    // gets one for it, flashing up every time the tickets are read.
    let mut command = crate::host::command(crate::host::system_tool("curl"));
    command
        .arg("-K")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| crate::plain::spawn("curl", &e))?;
    child
        .stdin
        .as_mut()
        .ok_or("curl took no input")?
        .write_all(config.as_bytes())
        .map_err(|e| format!("could not write to curl: {e}"))?;
    let out = child
        .wait_with_output()
        .map_err(|e| format!("curl did not finish: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "the request failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    split_status(out.stdout)
}

/// Split the body from the status line curl appended. The body may be an
/// image, so this is bytes: everything up to the last newline.
fn split_status(mut stdout: Vec<u8>) -> Result<(u16, Vec<u8>), String> {
    let at = stdout
        .iter()
        .rposition(|&b| b == b'\n')
        .ok_or("the request produced nothing at all")?;
    let code = String::from_utf8_lossy(&stdout[at + 1..])
        .trim()
        .parse()
        .unwrap_or(0);
    stdout.truncate(at);
    Ok((code, stdout))
}

/// Split the body from the status line curl appended, and read one as the other
/// asks for.
///
/// Separate from the request so every status the trackers answer with can be
/// asserted on without a network.
#[cfg(test)]
fn interpret(stdout: &str) -> Result<serde_json::Value, String> {
    let (code, body) = split_status(stdout.as_bytes().to_vec())?;
    answer(&String::from_utf8_lossy(&body), code)
}

/// Read an answer as its status asks for: the JSON of a success, and the
/// tracker's own words for a failure.
fn answer(body: &str, code: u16) -> Result<serde_json::Value, String> {
    let body = body.trim();

    if (200..300).contains(&code) {
        if body.is_empty() {
            // A comment posts and answers 201 with a body some of the time and
            // 204 with none the rest; neither is a failure.
            return Ok(serde_json::Value::Null);
        }
        return serde_json::from_str(body)
            .map_err(|e| format!("the answer was not json: {e}: {}", first_line(body)));
    }

    // Each of the three says what is wrong in a different field, and all three
    // are worth quoting rather than replacing with "the request failed": a
    // wrong project name and an expired token are the same status code.
    let said = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            if let Some(said) = jira_errors(&v) {
                return Some(said);
            }
            for key in ["message", "errorMessages", "error_description", "detail"] {
                if let Some(found) = v.get(key) {
                    return Some(match found {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            }
            None
        })
        .unwrap_or_else(|| first_line(body));

    Err(match code {
        401 => format!("{code}: {said} (is the stored credential still valid?)"),
        404 => format!("404: {said} (check the org, project or site in the config file)"),
        0 => format!("no status came back: {said}"),
        _ => format!("{code}: {said}"),
    })
}

/// Jira's refusal of a write: `errorMessages` for the request as a whole and
/// `errors` per field -- `summary: You must specify a summary` -- either of
/// which may be the empty one. `None` when neither says anything.
fn jira_errors(v: &serde_json::Value) -> Option<String> {
    let mut said: Vec<String> = v
        .get("errorMessages")
        .and_then(|m| m.as_array())
        .map(|m| {
            m.iter()
                .filter_map(|m| m.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if let Some(errors) = v.get("errors").and_then(|e| e.as_object()) {
        for (field, message) in errors {
            let message = message
                .as_str()
                .map_or_else(|| message.to_string(), str::to_string);
            said.push(format!("{field}: {message}"));
        }
    }
    (!said.is_empty()).then(|| said.join("; "))
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").chars().take(200).collect()
}

/// The credential as a header line.
///
/// Every caller above builds the *value* -- `Bearer x`, `Basic y` -- and the
/// name is added here, so nothing that reaches this file can name a header of
/// its own. It was missing, briefly, and the failure is worth recording: curl
/// takes a `-H` string with no colon in it as an instruction to *remove* a
/// header, so the request went out with no `Authorization` at all and the
/// trackers answered 401. Nothing in the unit tests could see it, which is why
/// there is a test that sends a request to a listener and reads the headers.
fn auth_header(auth: &str) -> String {
    format!("Authorization: {auth}")
}

/// A curl config value: double quotes, with backslashes and quotes escaped.
///
/// Written out rather than assumed, because everything interpolated above is
/// attacker-influenced in the general case -- a ticket title, a JQL string, a
/// token -- and an unescaped quote would end the value and start a new
/// configuration line, which in a curl config file can name a file to write.
pub(crate) fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            // A newline would end the line whatever the quoting; there is no
            // escape for one in a curl config, so it is dropped. None of the
            // values here legitimately contain one.
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Percent-encode everything that is not unreserved.
///
/// JQL is full of spaces, quotes, equals signs and parentheses, and it goes in
/// a query string. A small table rather than a dependency: this is the only
/// place in the crate that needs one.
fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn string(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers from a list, by URL: a redirect's location, or a body.
    struct Script(Vec<(&'static str, u16, Option<&'static str>)>);

    impl Transport for Script {
        fn send(&self, _: &HttpRequest) -> Result<(u16, Vec<u8>), String> {
            unreachable!("only send_located is asked")
        }

        fn send_located(&self, r: &HttpRequest) -> Result<(u16, Vec<u8>, Option<String>), String> {
            assert!(
                !r.headers.iter().any(|h| h.starts_with("Authorization")),
                "a redirect is followed with no credential"
            );
            let (_, code, location) = self
                .0
                .iter()
                .find(|(url, ..)| *url == r.url)
                .unwrap_or_else(|| panic!("nothing scripted for {}", r.url));
            Ok((*code, r.url.as_bytes().to_vec(), location.map(String::from)))
        }
    }

    /// A signed image's handover, as GHE.com makes it: each redirect is a
    /// request of its own, through the transport, to https only.
    #[test]
    fn a_signed_address_is_followed_to_the_store_it_hands_over_to() {
        let signed = "https://objects-origin.octo.ghe.com/assets/1-abc.png?sig=1";
        let blob = "https://store.blob.example/1-abc.png?sig=2";
        let script = Script(vec![(signed, 307, Some(blob)), (blob, 200, None)]);
        assert_eq!(
            follow(&script, signed).unwrap(),
            (200, blob.as_bytes().to_vec())
        );

        // A path is on the same host.
        let from = "https://a.example/x?y=1";
        let script = Script(vec![
            (from, 302, Some("/files/2.png")),
            ("https://a.example/files/2.png", 200, None),
        ]);
        assert_eq!(follow(&script, from).unwrap().0, 200);

        // Not to plain http, nor to a host a `//` names.
        let script = Script(vec![(from, 302, Some("http://a.example/2.png"))]);
        assert!(follow(&script, from).is_err());
        let script = Script(vec![(from, 302, Some("//other.example/2.png"))]);
        assert!(follow(&script, from).is_err());

        // A loop ends.
        let script = Script(vec![(from, 302, Some(from))]);
        assert!(
            follow(&script, from)
                .unwrap_err()
                .contains("redirects more than")
        );

        // A redirect with nowhere to go is the answer.
        let script = Script(vec![(from, 302, None)]);
        assert_eq!(follow(&script, from).unwrap().0, 302);
    }

    fn source(kind: Kind) -> Source {
        Source {
            kind,
            name: kind.label().to_string(),
            repo: None,
            org: Some("contoso".into()),
            project: Some("tools".into()),
            site: Some("https://example.atlassian.net".into()),
            email: Some("you@example.com".into()),
            ..Default::default()
        }
    }

    /// The GraphQL answer's shape, measured against a real one and trimmed to
    /// what is read: an issue in both of its searches, one only created, a
    /// pull request of yours that you also assigned yourself, and one
    /// waiting on your review.
    const GITHUB: &str = r#"{
      "data": {
        "viewer": { "login": "me" },
        "assigned": { "nodes": [
          {
            "number": 45,
            "title": "Readme says the wrong port",
            "url": "https://github.com/o/r/issues/45",
            "state": "OPEN",
            "updatedAt": "2026-10-20T10:00:00Z",
            "repository": { "nameWithOwner": "o/r" },
            "labels": { "nodes": [{ "name": "bug" }] },
            "comments": { "totalCount": 3, "nodes": [{ "author": { "login": "me" } }] }
          }
        ] },
        "created": { "nodes": [
          {
            "number": 45,
            "title": "Readme says the wrong port",
            "url": "https://github.com/o/r/issues/45",
            "state": "OPEN",
            "repository": { "nameWithOwner": "o/r" },
            "labels": { "nodes": [] },
            "comments": { "totalCount": 3, "nodes": [] }
          },
          {
            "number": 9,
            "title": "Flaky spec",
            "url": "https://github.com/o/other/issues/9",
            "state": "OPEN",
            "repository": { "nameWithOwner": "o/other" },
            "labels": { "nodes": [] },
            "comments": { "totalCount": 1, "nodes": [{ "author": { "login": "sam" } }] }
          }
        ] },
        "mine": { "nodes": [
          { "number": 46, "title": "Bump the lockfile", "url": "https://github.com/o/r/pull/46",
            "headRefName": "me/bump", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } }
        ] },
        "review": { "nodes": [
          { "number": 50, "title": "Cache the dashboard", "url": "https://github.com/o/r/pull/50",
            "headRefName": "sam/cache", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } },
          {}
        ] },
        "reviewed": { "nodes": [
          { "number": 52, "title": "Retry the webhook", "url": "https://github.com/o/r/pull/52",
            "headRefName": "sam/retry", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" },
            "headRefOid": "c2",
            "latestReviews": { "nodes": [
              { "author": { "login": "me" }, "state": "DISMISSED", "commit": { "oid": "c1" } }
            ] } },
          { "number": 53, "title": "Rename the job", "url": "https://github.com/o/r/pull/53",
            "headRefName": "alex/rename", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" },
            "headRefOid": "d1",
            "latestReviews": { "nodes": [
              { "author": { "login": "me" }, "state": "APPROVED", "commit": { "oid": "d1" } }
            ] } }
        ] },
        "assignee": { "nodes": [
          { "number": 46, "title": "Bump the lockfile", "url": "https://github.com/o/r/pull/46",
            "headRefName": "me/bump", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } }
        ] },
        "others": { "nodes": [
          { "number": 52, "title": "Retry the webhook", "url": "https://github.com/o/r/pull/52",
            "headRefName": "sam/retry", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } },
          { "number": 53, "title": "Rename the job", "url": "https://github.com/o/r/pull/53",
            "author": { "login": "alex" },
            "headRefName": "alex/rename", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } },
          { "number": 50, "title": "Cache the dashboard", "url": "https://github.com/o/r/pull/50",
            "headRefName": "sam/cache", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } },
          { "number": 51, "title": "Fix the footer", "url": "https://github.com/o/r/pull/51",
            "author": { "login": "alex" },
            "headRefName": "alex/footer", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } },
          { "number": 46, "title": "Bump the lockfile", "url": "https://github.com/o/r/pull/46",
            "headRefName": "me/bump", "baseRefName": "main", "repository": { "nameWithOwner": "o/r" } }
        ] }
      }
    }"#;

    #[test]
    fn everybody_elses_github_pull_requests_are_the_ones_not_yours() {
        let mine = parse_github(
            &serde_json::from_str(GITHUB).unwrap(),
            &source(Kind::GitHub),
            "tobias",
        )
        .unwrap();
        let others: Vec<(&str, Relation, &str)> = mine
            .others
            .iter()
            .map(|p| (p.id.as_str(), p.relation, p.author.as_str()))
            .collect();
        // #53 too: you reviewed it, and your approval stands.
        assert_eq!(
            others,
            [
                ("53", Relation::Other, "alex"),
                ("51", Relation::Other, "alex")
            ]
        );
    }

    #[test]
    fn github_issues_and_pull_requests_come_back_once_each() {
        let mine = parse_github(
            &serde_json::from_str(GITHUB).unwrap(),
            &source(Kind::GitHub),
            "tobias",
        )
        .unwrap();

        // #45 is assigned and created: one row, in the group that asks
        // something of you.
        let keys: Vec<(&str, Relation)> = mine
            .tasks
            .iter()
            .map(|t| (t.key.as_str(), t.relation))
            .collect();
        assert_eq!(
            keys,
            [("#45", Relation::Assigned), ("#9", Relation::Created)]
        );
        let t = &mine.tasks[0];
        assert_eq!(t.id, "45");
        assert_eq!(t.status, "open", "the word GitHub uses everywhere else");
        assert_eq!(t.item_type, "bug", "the first label is the closest thing");
        assert_eq!(t.repo.as_deref(), Some("o/r"), "a comment needs it");
        assert_eq!(t.comments, Some(3));
        assert!(t.last_comment_mine, "the viewer wrote the last one");
        assert_eq!(t.session_name, "45-readme-says-the-wrong-port");
        assert_eq!(t.branch, "tobias/45-readme-says-the-wrong-port");
        assert_eq!(mine.tasks[1].last_commenter.as_deref(), Some("sam"));
        assert!(!mine.tasks[1].last_comment_mine);

        // #46 is yours even though you assigned it to yourself; #50 waits on
        // your review; the empty node is one the token could not see. #52
        // waits on you again with nobody asking, your review dismissed; #53,
        // which you approved, is the author's.
        let pulls: Vec<(&str, Relation, bool)> = mine
            .pulls
            .iter()
            .map(|p| (p.key.as_str(), p.relation, p.review_requested))
            .collect();
        assert_eq!(
            pulls,
            [
                ("#46", Relation::Created, false),
                ("#50", Relation::Assigned, true),
                ("#52", Relation::Assigned, true)
            ]
        );
        assert!(mine.warnings.is_empty());
    }

    /// GraphQL answers 200 either way. Errors with no data are a failure;
    /// errors beside data are said, and the data still counts.
    #[test]
    fn a_graphql_error_is_a_failure_only_without_data() {
        let refused = serde_json::json!({
            "data": null,
            "errors": [{ "message": "Bad credentials" }]
        });
        let e = parse_github(&refused, &source(Kind::GitHub), "t")
            .err()
            .unwrap();
        assert!(e.contains("Bad credentials"), "{e}");

        let partial = serde_json::json!({
            "data": { "viewer": { "login": "me" }, "assigned": { "nodes": [] } },
            "errors": [{ "message": "Resource protected by organization SAML enforcement" }]
        });
        let mine = parse_github(&partial, &source(Kind::GitHub), "t").unwrap();
        assert_eq!(mine.warnings.len(), 1);
    }

    /// Every search is the same question, scoped to the repository when the
    /// tracker names one.
    #[test]
    fn the_github_searches_are_mine_and_open() {
        let all = github_searches(None, false);
        assert_eq!(
            all["review"],
            "is:pr review-requested:@me is:open archived:false sort:updated-desc"
        );
        let one = github_searches(Some("o/r"), false);
        assert_eq!(
            all["reviewed"],
            "is:pr reviewed-by:@me -author:@me is:open archived:false sort:updated-desc"
        );
        for alias in [
            "assigned", "created", "mine", "review", "reviewed", "assignee", "others",
        ] {
            let q = one[alias].as_str().unwrap();
            assert!(q.ends_with(" repo:o/r"), "{alias}: {q}");
            assert!(q.contains("is:open"), "{alias}: {q}");
        }
    }

    /// Everybody's pull requests only where that has an edge: not every open
    /// one on github.com.
    #[test]
    fn everybodys_github_pull_requests_are_read_only_within_an_edge() {
        assert_eq!(github_searches(None, false)["wide"], false);
        assert_eq!(github_searches(Some("o/r"), false)["wide"], true);
        assert_eq!(github_searches(None, true)["wide"], true);
        assert_eq!(
            github_searches(None, true)["others"],
            "is:pr is:open archived:false sort:updated-desc"
        );
    }

    /// Two requests, because WIQL answers with ids only.
    #[test]
    fn a_wiql_answer_of_ids_becomes_one_detail_request_or_none() {
        let ids = parse_azure_ids(
            &serde_json::from_str(r#"{ "workItems": [{ "id": 1234 }, { "id": 99 }] }"#).unwrap(),
        );
        assert_eq!(ids, ["1234", "99"]);

        // A query that matches nothing: asking for zero ids is a 400, so the
        // second request has to be skipped rather than built.
        assert!(parse_azure_ids(&serde_json::json!({ "workItems": [] })).is_empty());
        assert!(parse_azure_ids(&serde_json::json!({})).is_empty());
    }

    const AZURE: &str = r#"{
      "count": 1,
      "value": [
        {
          "id": 1234,
          "fields": {
            "System.Id": 1234,
            "System.Title": "Order backfill throws on empty batch",
            "System.State": "Active",
            "System.WorkItemType": "Bug",
            "System.AssignedTo": { "id": "ME-1", "displayName": "You", "uniqueName": "you@example.com" }
          }
        },
        {
          "id": 77,
          "fields": {
            "System.Title": "Filed, and handed to somebody else",
            "System.State": "New",
            "System.WorkItemType": "Task",
            "System.Parent": 1234,
            "System.AssignedTo": { "id": "them-2", "uniqueName": "them@example.com" }
          }
        }
      ]
    }"#;

    fn azure_me_() -> AzureMe {
        AzureMe {
            id: "me-1".into(),
            account: Some("you@example.com".into()),
        }
    }

    #[test]
    fn a_work_item_becomes_a_task_with_a_url_that_was_not_in_the_answer() {
        let tasks = parse_azure(
            &serde_json::from_str(AZURE).unwrap(),
            &source(Kind::AzureDevOps),
            &azure_me_(),
            "tobias",
        )
        .unwrap();

        assert_eq!(tasks.len(), 2);
        let t = &tasks[0];
        assert_eq!(t.key, "AB#1234");
        assert_eq!(t.relation, Relation::Assigned, "ids compare without case");
        assert_eq!(tasks[1].relation, Relation::Created);
        assert_eq!(t.id, "1234");
        assert_eq!(t.status, "Active");
        assert_eq!(t.item_type, "Bug");
        // Built rather than read: `_links` needs `$expand` and doubles the
        // payload for a url whose shape is fixed.
        assert_eq!(
            t.url,
            "https://dev.azure.com/contoso/tools/_workitems/edit/1234"
        );
        assert_eq!(
            t.branch,
            "tobias/AB#1234-order-backfill-throws-on-empty-batch"
        );
        // Its parent's id, which is what the other row is under.
        assert_eq!(t.parent, None);
        assert_eq!(tasks[1].parent.as_deref(), Some("1234"));
    }

    const JIRA: &str = r#"{
      "issues": [
        {
          "key": "PROJ-123",
          "fields": {
            "summary": "Add the changelog",
            "status": { "name": "In Progress", "statusCategory": { "key": "indeterminate" } },
            "issuetype": { "name": "Story" },
            "assignee": { "accountId": "me-1" }
          }
        },
        {
          "key": "PROJ-124",
          "fields": {
            "summary": "Reported, and nobody has it",
            "status": { "name": "To Do" },
            "issuetype": { "name": "Bug" },
            "assignee": null,
            "parent": { "id": "10042", "key": "PROJ-123", "fields": { "summary": "Add the changelog" } }
          }
        }
      ]
    }"#;

    #[test]
    fn a_jira_issue_keeps_its_own_status_words() {
        let tasks = parse_jira(
            &serde_json::from_str(JIRA).unwrap(),
            &source(Kind::Jira),
            Some("me-1"),
            "tobias",
        )
        .unwrap();

        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].relation, Relation::Assigned);
        assert_eq!(
            tasks[1].relation,
            Relation::Created,
            "reported, not assigned"
        );
        let t = &tasks[0];
        assert_eq!(t.key, "PROJ-123");
        assert_eq!(t.id, "PROJ-123", "jira addresses writes by key");
        // Not mapped onto a scheme of ours: a renamed status is a fact about
        // somebody's process.
        assert_eq!(t.status, "In Progress");
        assert_eq!(t.item_type, "Story");
        assert_eq!(t.url, "https://example.atlassian.net/browse/PROJ-123");
        assert_eq!(t.session_name, "proj-123-add-the-changelog");
        assert_eq!(t.branch, "tobias/PROJ-123-add-the-changelog");
        assert_eq!(t.parent, None);
        assert_eq!(
            tasks[1].parent.as_deref(),
            Some("PROJ-123"),
            "by key, its id"
        );
    }

    /// A sub-issue says its parent by number, and only one in its own
    /// repository: `#3` of another is not this one's `#3`.
    #[test]
    fn a_github_sub_issue_is_under_its_parent_in_the_same_repository() {
        let body = r#"{
          "data": {
            "viewer": { "login": "me" },
            "assigned": { "nodes": [
              { "number": 45, "title": "Readme", "url": "u", "state": "OPEN",
                "repository": { "nameWithOwner": "o/r" },
                "parent": { "number": 40, "repository": { "nameWithOwner": "o/r" } } },
              { "number": 9, "title": "Flaky", "url": "u", "state": "OPEN",
                "repository": { "nameWithOwner": "o/other" },
                "parent": { "number": 3, "repository": { "nameWithOwner": "o/r" } } },
              { "number": 40, "title": "Docs", "url": "u", "state": "OPEN",
                "repository": { "nameWithOwner": "o/r" }, "parent": null }
            ] },
            "created": { "nodes": [] }, "mine": { "nodes": [] }, "review": { "nodes": [] },
            "reviewed": { "nodes": [] }, "assignee": { "nodes": [] }
          }
        }"#;
        let mine = parse_github(
            &serde_json::from_str(body).unwrap(),
            &source(Kind::GitHub),
            "tobias",
        )
        .unwrap();
        let parents: Vec<(&str, Option<&str>)> = mine
            .tasks
            .iter()
            .map(|t| (t.key.as_str(), t.parent.as_deref()))
            .collect();
        assert_eq!(parents, [("#45", Some("40")), ("#9", None), ("#40", None)]);
    }

    /// Asked for on github.com and GHE.com, and left a comment on a server of
    /// one's own, which may not know the field.
    #[test]
    fn a_sub_issues_parent_is_asked_for_where_the_host_has_them() {
        let asks = |s: &Source| github_query(s).contains("parent { number");
        let at = |site: Option<&str>| Source {
            site: site.map(String::from),
            ..source(Kind::GitHub)
        };
        assert!(asks(&at(None)));
        assert!(asks(&at(Some("https://acme.ghe.com"))));
        let server = Source {
            site: Some("https://git.example.com".into()),
            ..source(Kind::GitHub)
        };
        assert!(!asks(&server));
        assert!(github_query(&server).contains("# parent"));
    }

    /// What a notification is made from: when it last changed, how many
    /// comments it has, and whose the newest is. The newest by `created`,
    /// whatever order the page came in.
    #[test]
    fn a_jira_issue_says_what_changed_and_who_commented_last() {
        let body = r#"{
          "issues": [{
            "key": "PROJ-7",
            "fields": {
              "summary": "Retry uploads",
              "status": { "name": "To Do" },
              "issuetype": { "name": "Bug" },
              "updated": "2026-09-28T10:00:00.000+0000",
              "comment": {
                "total": 3,
                "comments": [
                  { "created": "2026-09-27T09:00:00.000+0000",
                    "author": { "accountId": "me-1", "displayName": "Tobias" } },
                  { "created": "2026-09-28T09:30:00.000+0000",
                    "author": { "accountId": "them-2", "displayName": "Alex" } },
                  { "created": "2026-09-26T08:00:00.000+0000",
                    "author": { "accountId": "me-1", "displayName": "Tobias" } }
                ]
              }
            }
          }]
        }"#;
        let tasks = parse_jira(
            &serde_json::from_str(body).unwrap(),
            &source(Kind::Jira),
            Some("me-1"),
            "tobias",
        )
        .unwrap();
        let t = &tasks[0];
        assert_eq!(t.updated.as_deref(), Some("2026-09-28T10:00:00.000+0000"));
        assert_eq!(t.comments, Some(3), "the total, not the page");
        assert_eq!(t.last_commenter.as_deref(), Some("Alex"));
        assert!(!t.last_comment_mine);

        // The same answer, read as Alex: now it is theirs.
        let tasks = parse_jira(
            &serde_json::from_str(body).unwrap(),
            &source(Kind::Jira),
            Some("them-2"),
            "tobias",
        )
        .unwrap();
        assert!(tasks[0].last_comment_mine);
    }

    /// The token is the one thing a webview is never handed: it learns there
    /// is one, and that is all.
    #[test]
    fn a_webview_is_told_there_is_a_token_and_not_what_it_is() {
        let stored = Stored {
            source: source(Kind::Jira),
            token: Some("s3cret-api-token".into()),
        };
        let shown = Configured::from(&stored);
        assert!(shown.token_set);
        let json = serde_json::to_string(&shown).unwrap();
        assert!(!json.contains("s3cret"), "{json}");

        let blank = Configured::from(&Stored {
            source: source(Kind::Jira),
            token: Some("  ".into()),
        });
        assert!(!blank.token_set, "whitespace is not a token");
    }

    /// Who an Azure DevOps token belongs to, from `connectionData`.
    #[test]
    fn an_azure_token_says_whose_it_is() {
        let body = serde_json::json!({
            "authenticatedUser": {
                "id": "a9c18208-1768-682e-a929-635c8db024ca",
                "providerDisplayName": "You",
                "properties": { "Account": { "$type": "System.String", "$value": "you@example.com" } }
            }
        });
        let me = parse_azure_me(&body).unwrap();
        assert_eq!(me.id, "a9c18208-1768-682e-a929-635c8db024ca");
        assert_eq!(me.account.as_deref(), Some("you@example.com"));
        assert!(me.is(&serde_json::json!({ "uniqueName": "YOU@example.com" })));
        assert!(!me.is(&serde_json::json!({ "id": "", "uniqueName": "" })));
        assert!(parse_azure_me(&serde_json::json!({})).is_err());
    }

    /// The questions are fixed, and these are them.
    #[test]
    fn the_queries_ask_for_what_is_mine_and_not_done() {
        assert!(JIRA_MINE.contains("assignee = currentUser() OR reporter = currentUser()"));
        assert!(JIRA_MINE.contains("statusCategory != Done"));
        assert!(AZURE_MINE.contains("[System.AssignedTo] = @Me OR [System.CreatedBy] = @Me"));
        assert!(AZURE_MINE.contains("@project"));
    }

    /// The convention this whole loop exists to keep. The key keeps its case in
    /// a branch -- commit hooks and people both look for `PROJ-123` -- and
    /// loses it in a session name, which has to satisfy `validate_name`.
    #[test]
    fn a_ticket_names_its_session_and_its_branch() {
        let long = "Make the nightly reconciliation job cope with a partial batch from upstream";
        let name = session_name("PROJ-123", long);
        assert!(name.len() <= 40, "{name} is {}", name.len());
        assert!(
            crate::session::validate_name(&name).is_ok(),
            "{name}: {:?}",
            crate::session::validate_name(&name)
        );
        assert!(!name.ends_with('-'), "{name}");
        assert!(name.starts_with("proj-123-"), "{name}");

        assert_eq!(branch("", "PROJ-1", "Fix it"), "PROJ-1-fix-it");
        assert_eq!(
            branch("/tobias/", "PROJ-1", "Fix it"),
            "tobias/PROJ-1-fix-it"
        );
        // A title that survives nothing still gives a usable name.
        assert_eq!(session_name("PROJ-9", "!!!"), "proj-9");
        assert_eq!(branch("t", "PROJ-9", "  "), "t/PROJ-9");
    }

    /// A status code is not a transport failure, and each tracker says what is
    /// wrong in a different field. All three are quoted rather than replaced,
    /// because an expired token and a misspelled project are the same code.
    #[test]
    fn a_failed_request_is_read_rather_than_summarised() {
        assert_eq!(
            interpret("{\"ok\":true}\n200").unwrap(),
            serde_json::json!({ "ok": true })
        );
        // 204, which a posted comment answers with.
        assert_eq!(interpret("\n204").unwrap(), serde_json::Value::Null);

        let e = interpret("{\"message\":\"Bad credentials\"}\n401").unwrap_err();
        assert!(
            e.contains("Bad credentials") && e.contains("still valid"),
            "{e}"
        );

        // Jira's shape.
        let e = interpret("{\"errorMessages\":[\"Issue does not exist\"]}\n404").unwrap_err();
        assert!(e.contains("Issue does not exist"), "{e}");
        assert!(e.contains("config file"), "{e}");

        // Azure DevOps sends HTML for some failures, and quoting the first
        // line of it beats saying nothing.
        let e = interpret("<html><head><title>Sign in</title>\n203").unwrap_err();
        assert!(e.contains("203") || e.contains("html"), "{e}");
    }

    /// An image has newlines and bytes that are not UTF-8 in it; only the
    /// last line is the status.
    #[test]
    fn a_binary_body_keeps_its_bytes() {
        let mut out = vec![0x89, b'P', b'N', b'G', b'\n', 0xff, 0x00];
        out.extend_from_slice(b"\n200");
        let (code, body) = split_status(out).unwrap();
        assert_eq!(code, 200);
        assert_eq!(body, [0x89, b'P', b'N', b'G', b'\n', 0xff, 0x00]);
    }

    /// Everything interpolated into a curl config is attacker-influenced in the
    /// general case -- a ticket title, a JQL string, a token -- and an
    /// unescaped quote would end the value and start a new configuration line,
    /// which in a curl config can name a file to write.
    #[test]
    fn a_config_value_cannot_start_a_new_line() {
        let hostile = "a\" \noutput = \"/tmp/owned\" \"b";
        let quoted = quote(hostile);
        assert!(quoted.starts_with('"') && quoted.ends_with('"'));
        assert!(!quoted[1..quoted.len() - 1].contains('\n'), "{quoted}");
        assert_eq!(quoted.matches("\\\"").count(), 4, "{quoted}");
        // And the one that would escape the escaping.
        assert_eq!(quote(r"a\b"), r#""a\\b""#);
    }

    /// JQL is spaces, quotes, equals signs and parentheses, and it goes in a
    /// query string.
    #[test]
    fn jql_survives_being_a_query_parameter() {
        assert_eq!(
            urlencode("assignee = currentUser() AND status != \"Done\""),
            "assignee%20%3D%20currentUser%28%29%20AND%20status%20%21%3D%20%22Done%22"
        );
        assert_eq!(urlencode("plain-Text_1.0~"), "plain-Text_1.0~");
    }

    /// A tracker entry that cannot work says so against the config file rather
    /// than against a 404 on a timer.
    #[test]
    fn an_incomplete_tracker_entry_says_what_is_missing() {
        let mut jira = source(Kind::Jira);
        assert_eq!(jira.problem(), None);
        jira.email = None;
        assert!(jira.problem().unwrap().contains("no email"));
        jira.site = None;
        assert!(jira.problem().unwrap().contains("no site"));

        let mut azure = source(Kind::AzureDevOps);
        assert_eq!(azure.problem(), None);
        azure.project = None;
        assert!(azure.problem().unwrap().contains("no project"));

        // GitHub needs nothing beyond a token: with no repo it reads
        // everything assigned to whoever the token belongs to.
        let github = source(Kind::GitHub);
        assert_eq!(github.problem(), None);
    }

    /// A JQL filter is a Jira tracker's alone, and one that could not run
    /// is refused when it is saved rather than failing on the timer.
    #[test]
    fn a_jql_filter_needs_a_name_some_jql_and_a_jira_tracker() {
        let filter = |name: &str, jql: &str| JqlFilter {
            name: name.into(),
            jql: jql.into(),
        };
        let mut jira = source(Kind::Jira);
        jira.jql_filters = vec![filter(" ready ", " status = Ready ")];
        let jira = jira.normalized();
        assert_eq!(jira.problem(), None);
        assert_eq!(jira.jql_filters[0], filter("ready", "status = Ready"));
        let mut typed = source(Kind::Jira);
        typed.jql_filters = vec![filter("review", "status = “In Review” AND labels = ‘x’")];
        assert_eq!(
            typed.normalized().jql_filters[0].jql,
            r#"status = "In Review" AND labels = 'x'"#,
            "smart quotes are straightened"
        );

        let with = |filters: Vec<JqlFilter>| Source {
            jql_filters: filters,
            ..source(Kind::Jira)
        };
        let e = with(vec![filter("", "x = 1")]).problem().unwrap();
        assert!(e.contains("no name"), "{e}");
        let e = with(vec![filter("ready", "")]).problem().unwrap();
        assert!(e.contains("no JQL"), "{e}");
        let e = with(vec![filter("ready", "a = 1"), filter("ready", "b = 2")])
            .problem()
            .unwrap();
        assert!(e.contains("two filters called `ready`"), "{e}");

        let github = Source {
            jql_filters: vec![filter("ready", "status = Ready")],
            ..source(Kind::GitHub)
        };
        assert!(github.problem().unwrap().contains("only a Jira tracker"));
    }

    /// A filter's tickets join what was read: one already there takes the
    /// filter's name and keeps its relation, a new one is `Matched`.
    #[test]
    fn a_filter_merges_into_what_was_read() {
        let tasks = || {
            parse_jira(
                &serde_json::from_str(JIRA).unwrap(),
                &source(Kind::Jira),
                Some("me-1"),
                "tobias",
            )
            .unwrap()
        };
        let mut read = tasks();
        read.truncate(1);
        merge_filter(&mut read, tasks(), "board");
        merge_filter(&mut read, tasks(), "board");
        merge_filter(&mut read, tasks()[..1].to_vec(), "mine");
        let rows: Vec<(&str, Relation, Vec<&str>)> = read
            .iter()
            .map(|t| {
                (
                    t.key.as_str(),
                    t.relation,
                    t.filters.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("PROJ-123", Relation::Assigned, vec!["board", "mine"]),
                ("PROJ-124", Relation::Matched, vec!["board"]),
            ]
        );
    }

    #[test]
    fn being_asked_too_often_is_told_from_any_other_refusal() {
        // GitHub Enterprise Server's secondary limit, as it answered.
        let secondary = r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes before you try again.","documentation_url":"https://docs.github.com/"}"#;
        assert!(rate_limited(&answer(secondary, 403).unwrap_err()));
        // Its primary one, through GraphQL: a 200 with no data.
        let graphql = serde_json::json!({
            "errors": [{ "type": "RATE_LIMITED", "message": "API rate limit exceeded for user ID 1." }]
        });
        let e = parse_github(&graphql, &source(Kind::GitHub), "hura")
            .err()
            .unwrap();
        assert!(rate_limited(&e), "{e}");
        assert!(rate_limited(&answer("Too Many Requests", 429).unwrap_err()));

        let refused = r#"{"message":"Resource not accessible by personal access token"}"#;
        assert!(!rate_limited(&answer(refused, 403).unwrap_err()));
        assert!(!rate_limited(&answer("{}", 401).unwrap_err()));
    }

    #[test]
    fn a_tracker_kind_is_read_generously_and_refused_clearly() {
        assert_eq!(Kind::parse("GitHub").unwrap(), Kind::GitHub);
        assert_eq!(Kind::parse("azure_devops").unwrap(), Kind::AzureDevOps);
        assert_eq!(Kind::parse(" ado ").unwrap(), Kind::AzureDevOps);
        assert_eq!(Kind::parse("jira").unwrap(), Kind::Jira);
        let e = Kind::parse("linear").unwrap_err();
        assert!(e.contains("github") && e.contains("jira"), "{e}");
    }

    #[test]
    fn a_jira_tracker_connected_through_oauth_goes_through_atlassians_gateway() {
        let mut s = Source {
            kind: Kind::Jira,
            name: "work".into(),
            site: Some("https://x.atlassian.net".into()),
            ..Source::default()
        };
        assert!(s.problem().is_some(), "no email and no connection");
        s.cloud_id = Some("abc-123".into());
        assert_eq!(s.problem(), None, "the token says who");
        assert_eq!(jira_api(&s), "https://api.atlassian.com/ex/jira/abc-123");
        assert_eq!(jira_auth(&s, "t"), "Bearer t");
        assert_eq!(
            jira_site(&s),
            "https://x.atlassian.net",
            "links stay on the site"
        );

        // Never written out when it is not set, so no client's copy of a
        // tracker changes shape.
        let plain = Source {
            cloud_id: None,
            ..s.clone()
        };
        assert!(!serde_json::to_string(&plain).unwrap().contains("cloud_id"));
    }

    /// A GHE.com site's API is its own host, `api.` and the site's, as `gh`
    /// calls it; its pages stay on the site.
    #[test]
    fn a_github_tracker_on_ghe_com_asks_its_api_host() {
        let ghe = Source {
            kind: Kind::GitHub,
            name: "work".into(),
            site: Some("https://contoso.ghe.com/".into()),
            ..Default::default()
        }
        .normalized();
        assert_eq!(ghe.problem(), None);
        assert_eq!(github_web(&ghe), "https://contoso.ghe.com");
        assert_eq!(github_api(&ghe), "https://api.contoso.ghe.com");
        assert_eq!(github_graphql(&ghe), "https://api.contoso.ghe.com/graphql");
    }

    #[test]
    fn a_github_tracker_on_a_server_asks_the_server() {
        let cloud = Source {
            kind: Kind::GitHub,
            ..Default::default()
        };
        assert_eq!(github_web(&cloud), "https://github.com");
        assert_eq!(github_api(&cloud), "https://api.github.com");
        assert_eq!(github_graphql(&cloud), "https://api.github.com/graphql");
        let server = Source {
            kind: Kind::GitHub,
            name: "work".into(),
            site: Some(" https://github.example.com/ ".into()),
            ..Default::default()
        }
        .normalized();
        assert_eq!(server.problem(), None);
        assert_eq!(github_web(&server), "https://github.example.com");
        assert_eq!(github_api(&server), "https://github.example.com/api/v3");
        assert_eq!(
            github_graphql(&server),
            "https://github.example.com/api/graphql"
        );
        let typed = Source {
            site: Some("github.example.com".into()),
            ..server
        };
        assert!(
            typed.problem().unwrap().contains("https://"),
            "{:?}",
            typed.problem()
        );
    }
}
