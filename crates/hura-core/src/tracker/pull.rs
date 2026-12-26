//! One pull request, read in full, and what a reviewer does to it from here.
//!
//! The sidebar's row says where a pull request stands. This says what it is:
//! the description, every check by name, who has reviewed it and how, the
//! conversation, and the files it changes with both sides of each. It also
//! does what a reviewer does without needing the forge's page: comment, on
//! the pull request or on a line of one of its files, reply to a thread,
//! resolve one, rewrite or delete a comment of your own, approve, ask for
//! changes, and merge it, now or once it can (GitHub's auto-merge, Azure
//! DevOps' auto-complete).
//!
//! Read and written with the tracker's own token, like the rest of this
//! module. GitHub is one GraphQL request for the pull request and REST for the
//! files and the writes, which GraphQL makes no shorter. Azure DevOps has no
//! request that answers more than one of these questions, so it is one each.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::issue::Person;
use super::pictures;
use super::pulls::PullRequest;
use super::{
    AzureMe, JSON, Kind, Relation, Source, Stored, azure_auth, azure_me, get, github_api,
    github_graphql, post, send, string,
};
use crate::git::{Change, FileDiff};

/// A pull request, read in full.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullDetail {
    pub tracker: String,
    pub kind: Kind,
    pub id: String,
    /// `#58` on GitHub, `!26056` on Azure DevOps.
    pub key: String,
    /// `owner/name` on GitHub, the repository's name on Azure DevOps.
    pub repo: String,
    pub title: String,
    pub url: String,
    pub state: PullState,
    pub draft: bool,
    pub conflicts: bool,
    /// Opened from another repository, whose branch a worktree here cannot
    /// check out or push to.
    pub fork: bool,
    pub author: Option<Person>,
    /// The branch it merges from, and the one it merges into.
    pub branch: String,
    pub base: String,
    pub created: Option<String>,
    pub updated: Option<String>,
    /// Markdown, as its author wrote it.
    pub body: String,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub changed_files: Option<u32>,
    pub checks: Vec<PullCheck>,
    pub reviewers: Vec<PullReviewer>,
    /// Comments, reviews and threads on lines, oldest first.
    pub conversation: Vec<PullThread>,
    /// How many entries are older than the ones in `conversation`, and so only
    /// on the forge's page.
    pub older: u32,
    /// The verdicts you can give it from here. Empty when there are none: on
    /// GitHub your own pull request, which GitHub will not let you review, and
    /// anywhere a pull request that is no longer open.
    pub offers: Vec<PullVerdict>,
    /// Where your own review stands.
    pub my_vote: Option<PullVerdict>,
    /// The commit the branch was at when you last reviewed it, which the
    /// files tab offers the changes since: on GitHub your last review's, of
    /// any verdict; on Azure DevOps the push before your last vote. `None`
    /// where you have not reviewed it, and from a hura cloud that predates it.
    #[serde(default)]
    pub reviewed: Option<String>,
    /// Whether you opened it.
    pub mine: bool,
    /// How it can be merged from here, and whether it is set to merge itself.
    /// `None` once it is no longer open.
    pub merging: Option<PullMerging>,
    /// Parts that could not be read, in words. The checks on Azure DevOps are
    /// two requests of their own, and a pull request without them is still
    /// worth showing.
    pub warnings: Vec<String>,
}

impl PullDetail {
    /// The pull request as the sidebar's row has it, for one opened from
    /// somewhere else -- a link -- and so perhaps on no row: what the view
    /// is drawn from until this is, and what work on it starts from.
    pub fn summary(&self) -> PullRequest {
        let at = match self.kind {
            Kind::AzureDevOps => "/pullrequest/",
            _ => "/pull/",
        };
        let asked = self.reviewers.iter().any(|r| r.who.me);
        PullRequest {
            tracker: self.tracker.clone(),
            kind: self.kind,
            id: self.id.clone(),
            key: self.key.clone(),
            title: self.title.clone(),
            url: self.url.clone(),
            repo: self.repo.clone(),
            repo_url: self
                .url
                .rsplit_once(at)
                .map(|(repo, _)| repo.to_string())
                .unwrap_or_default(),
            relation: if self.mine {
                Relation::Created
            } else {
                Relation::Assigned
            },
            review_requested: asked && !self.mine,
            author: self
                .author
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            author_avatar: self.author.as_ref().and_then(|p| p.avatar.clone()),
            branch: self.branch.clone(),
            base: self.base.clone(),
            draft: self.draft,
            fork: self.fork,
            conflicts: self.conflicts,
            checks: None,
            review: None,
            comments: None,
            updated: self.updated.clone(),
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PullState {
    Open,
    Merged,
    Closed,
}

/// One check, by name.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCheck {
    pub name: String,
    pub state: PullCheckState,
    /// Where its log or its page is.
    pub url: Option<String>,
    /// What it said about itself, when it said anything.
    pub detail: Option<String>,
    /// Whether the pull request cannot merge without it.
    pub required: bool,
    /// What [`pull_check`] reads its steps from: a GitHub check run's ID,
    /// or the address of the Azure Pipelines build a GitHub commit status
    /// links to. Nothing on Azure DevOps' own pull requests.
    pub run: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PullCheckState {
    Passing,
    Failing,
    Pending,
    /// Ran and said neither yes nor no, or was cancelled.
    Neutral,
    Skipped,
}

/// One check run, as it stands now, and the steps it is made of.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCheckRun {
    pub state: PullCheckState,
    pub started: Option<String>,
    pub completed: Option<String>,
    /// What it said about itself, Markdown, when it said anything.
    pub summary: Option<String>,
    /// An Actions job's steps, in order, or an Azure Pipelines job's tasks.
    /// Other apps' check runs have none.
    pub steps: Vec<PullCheckStep>,
    /// Why there are no steps when there could have been: an Azure Pipelines
    /// build with no Azure DevOps tracker to read it with, or one that could
    /// not be read.
    pub note: Option<String>,
}

/// One step of a check run.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCheckStep {
    pub number: u32,
    pub name: String,
    pub state: PullCheckState,
    pub started: Option<String>,
    pub completed: Option<String>,
}

/// Somebody asked to review it, or who did.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullReviewer {
    pub who: Person,
    pub verdict: PullVerdict,
    /// Required by a branch policy, or a code owner on GitHub.
    pub required: bool,
    /// A team or a group rather than a person.
    pub group: bool,
}

/// Where one review stands, or the one you give.
///
/// The two forges do not mean the same things and are not made to: GitHub has
/// approve and request changes, Azure DevOps has a five-step vote. Each side
/// uses the words it has, and [`PullDetail::offers`] says which apply.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PullVerdict {
    Approved,
    /// Azure DevOps: approved with suggestions.
    Suggestions,
    /// GitHub: changes requested.
    ChangesRequested,
    /// Azure DevOps: waiting for the author.
    Waiting,
    /// Azure DevOps: rejected.
    Rejected,
    /// GitHub: a review that only commented.
    Commented,
    /// GitHub: a review somebody dismissed.
    Dismissed,
    /// Asked for and not given. Given as a vote on Azure DevOps, it takes
    /// yours back.
    Pending,
}

/// One entry in the conversation: a comment, a review, or a thread on a line.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullThread {
    /// What a reply is addressed to: on GitHub the thread's first comment, on
    /// Azure DevOps the thread. Empty when it is not a thread.
    pub id: String,
    /// The file and line it is about, for a thread on the code.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub resolved: bool,
    /// The code it was about has changed since.
    pub outdated: bool,
    /// When this is a review, what it decided.
    pub verdict: Option<PullVerdict>,
    /// Who gave the verdict, which a review with nothing written has no
    /// comment to say.
    pub author: Option<Person>,
    pub at: Option<String>,
    pub comments: Vec<PullComment>,
    pub can_reply: bool,
    /// What resolving it, or opening it again, is addressed to, when this
    /// account may: GitHub's node id for the thread, Azure DevOps' thread
    /// number. `None` for an entry that is not a thread, and from a hura
    /// cloud that predates it.
    #[serde(default)]
    pub resolve: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullComment {
    /// The forge's own id for it, made unique across the kinds of comment a
    /// pull request has: `c` and `r` and `t` before GitHub's numbers for a
    /// comment, a review and a comment on a line, which are counted apart;
    /// `thread/comment` on Azure DevOps, which counts comments per thread.
    /// What lets one already sent to an agent be told from one that is not;
    /// see [`crate::comments::pull_remarks`]. Empty from a hura cloud that
    /// predates it.
    #[serde(default)]
    pub id: String,
    pub author: Option<Person>,
    /// Markdown.
    pub body: String,
    pub created: Option<String>,
    /// Only when it was changed after it was written.
    #[serde(default)]
    pub edited: Option<String>,
    /// As its author wrote it, for one that is yours and the forge lets you
    /// rewrite: see [`pull_edit_comment`]. `body` has its images where the
    /// clients can fetch them, signed for a while, which is not what to save
    /// back. `None` for anybody else's.
    #[serde(default)]
    pub written: Option<String>,
    /// Yours, and the forge lets you delete it. Not a review's own text,
    /// which GitHub keeps once the review is given.
    #[serde(default)]
    pub deletable: bool,
}

/// A line of one of its files, or a run of them, or words picked out on
/// them, for a comment that starts a thread there.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullLine {
    /// As [`PullFile::path`] has it.
    pub path: String,
    /// Counted from one, in the file as it is on the side `old` names.
    pub line: u32,
    /// On the file as it was: a line the pull request removes.
    #[serde(default)]
    pub old: bool,
    /// The last line, for a comment on several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub end_line: Option<u32>,
    /// Words picked out: the column they start at on `line` and the one
    /// after they end on the last line, counted from one. Azure DevOps
    /// marks just those; GitHub only takes whole lines, so it is given
    /// `text` quoted at the top of the comment instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub columns: Option<(u32, u32)>,
    /// What the picked-out words say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

impl PullLine {
    /// The last line it is on, never before the first.
    fn last(&self) -> u32 {
        self.end_line.unwrap_or(self.line).max(self.line)
    }
}

/// A review to publish in one go: what it says as a whole, its verdict, and
/// its comments, each on lines or on the whole.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullSubmission {
    pub body: String,
    /// `None` for a review that only comments.
    pub verdict: Option<PullVerdict>,
    pub comments: Vec<PullReviewComment>,
}

/// One comment of a [`PullSubmission`].
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullReviewComment {
    /// The caller's name for it, said back in [`PullPublished::done`].
    pub key: String,
    /// `None` for one on the whole pull request.
    pub path: Option<String>,
    pub line: Option<u32>,
    /// The last line, for one on several.
    pub end_line: Option<u32>,
    /// On the file as it was: lines the pull request removes.
    #[serde(default)]
    pub old: bool,
    pub body: String,
}

/// What publishing a review did: the comments that are on the forge now, by
/// their keys, and why it stopped, if it did. GitHub takes a review whole or
/// not at all; Azure DevOps takes it a thread at a time, so it can stop
/// half way, and what is done is still done.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullPublished {
    pub done: Vec<String>,
    pub error: Option<String>,
    /// Comments on lines GitHub would not take (outside the diff's hunks,
    /// which it refuses, and with them the whole review), published in the
    /// review's text instead, naming their lines.
    #[serde(default)]
    pub folded: Vec<String>,
}

/// The files a pull request changes, and the two commits it is measured
/// between.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullFiles {
    /// How the repository is addressed for the files' contents: `owner/name`
    /// on GitHub, the repository's id on Azure DevOps. Handed back to
    /// [`pull_file`].
    pub repo: String,
    /// Where the branch left its base, which is what a pull request's diff is
    /// measured from. Not the base branch's tip: what landed there since is
    /// not this pull request's change.
    pub base: String,
    pub head: String,
    pub files: Vec<PullFile>,
    /// There are more files than the forge lists in one answer.
    pub truncated: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullFile {
    pub path: String,
    /// Where a renamed file was before.
    pub old_path: Option<String>,
    pub change: Change,
    /// Lines added and removed. `None` on Azure DevOps, whose list does not
    /// count them.
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

/// How an open pull request can go into its base from here.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullMerging {
    /// The ways it can be merged, the one to start on first: on GitHub the
    /// one its own merge button starts on (what you used last there, or the
    /// repository's default), then the rest in the order its page lists
    /// them. Empty when this token cannot merge it: on GitHub, without write
    /// access. Azure DevOps says who may complete only by refusing, so there
    /// it is what the branch's merge strategy policy allows.
    pub methods: Vec<PullMerge>,
    /// Set to merge itself once its checks and reviews allow.
    pub auto: Option<PullAutoMerge>,
    /// Whether it can be set to merge itself. GitHub refuses on a repository
    /// that has auto-merge turned off, and on a pull request that could merge
    /// already, and on any in a stack; Azure DevOps on a draft.
    pub can_auto: bool,
    /// Whether the branch is deleted once merged, when the repository
    /// decides it (GitHub's "Automatically delete head branches"). `None`
    /// when it is yours to choose with each merge, as on Azure DevOps.
    pub deletes_branch: Option<bool>,
    /// The commit that would be merged. A merge names it, so that something
    /// pushed after you looked does not go in unseen.
    pub head: Option<String>,
    /// The open pull requests below it in its GitHub stack, by number and the
    /// bottom first: GitHub merges those with it, all into the stack's base.
    /// `None` when it is in no such stack, which one merely opened onto
    /// another's branch is not.
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "Array<number> | null"))]
    pub stack: Option<Vec<u64>>,
}

/// One way of putting a branch into its base.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PullMerge {
    /// A merge commit (Azure DevOps: "merge (no fast forward)").
    Merge,
    Squash,
    /// Each commit rebased onto the base (Azure DevOps: "rebase and fast
    /// forward").
    Rebase,
    /// Azure DevOps: rebased and then merged with a merge commit
    /// ("semi-linear merge").
    RebaseMerge,
}

/// A pull request set to merge itself.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullAutoMerge {
    pub by: Option<Person>,
    pub method: Option<PullMerge>,
    /// Azure DevOps: the branch goes once it has merged.
    pub delete_branch: bool,
}

/// Read one pull request.
pub fn pull(stored: &Stored, repo: &str, id: &str) -> Result<PullDetail, String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let variables = json!({ "owner": owner, "name": name, "number": number(id)? });
            let data = match graphql(source, token, &github_pull_query(), variables.clone()) {
                Err(e) if no_stacks(&e) => graphql(source, token, GITHUB_PULL, variables)?,
                other => other?,
            };
            parse_github(&data, source)
        }
        Kind::AzureDevOps => {
            let me = azure_me(source, token)?;
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let threads = get(&at.pull_url(id, "threads", ""), &auth, &[])?;
            let mut warnings = Vec::new();
            let statuses = get(&at.pull_url(id, "statuses", ""), &auth, &[])
                .map_err(|e| warnings.push(format!("statuses: {e}")))
                .ok();
            let evaluations = get(&at.evaluations_url(id), &auth, &[])
                .map_err(|e| warnings.push(format!("policies: {e}")))
                .ok();
            let mut detail = parse_azure(
                &pr,
                &threads,
                statuses.as_ref(),
                evaluations.as_ref(),
                source,
                &me,
            )?;
            if !warnings.is_empty() {
                detail.warnings.push(format!(
                    "its checks could not all be read: {}",
                    warnings.join("; ")
                ));
            }
            // A vote names no commit, so it is the push it came after: a
            // request of its own, made only for someone who has voted, and
            // nothing lost but the offer when it fails.
            let voted = detail
                .conversation
                .iter()
                .filter(|t| t.verdict.is_some() && t.author.as_ref().is_some_and(|a| a.me))
                .filter_map(|t| t.at.clone())
                .max();
            if let Some(voted) = voted
                && let Ok(iterations) = get(&at.pull_url(id, "iterations", ""), &auth, &[])
            {
                detail.reviewed = azure_reviewed(&iterations, &voted);
            }
            Ok(detail)
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// One of a pull request's checks, by its [`PullCheck::run`], and its steps:
/// asked for when the check is opened, and again while it runs.
///
/// A check that is an Azure Pipelines build -- the Azure Pipelines app's
/// check runs on GitHub, which have no steps there, or a commit status
/// linking to one -- has its steps read from Azure DevOps, with whichever of
/// `others` is an Azure DevOps tracker for the build's organisation.
pub fn pull_check(
    stored: &Stored,
    others: &[Stored],
    id: &str,
    run: &str,
) -> Result<PullCheckRun, String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            if let Some(build) = AzureBuild::parse(run) {
                let mut found = PullCheckRun {
                    state: PullCheckState::Neutral,
                    started: None,
                    completed: None,
                    summary: None,
                    steps: Vec::new(),
                    note: None,
                };
                azure_build_steps(&mut found, &build, others, true);
                return Ok(found);
            }
            let fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'=');
            if run.is_empty() || run.len() > 100 || !run.bytes().all(fine) {
                return Err(format!("`{run}` is not a check run"));
            }
            let data = graphql(source, token, GITHUB_CHECK_RUN, json!({ "id": run }))?;
            let (mut found, details, name) = parse_github_check_run(&data)?;
            if found.steps.is_empty()
                && let Some(mut build) = details.as_deref().and_then(AzureBuild::parse)
            {
                // The Azure Pipelines app names a job's check run
                // `pipeline (job)`, and links it to the whole build.
                if build.job.is_none() {
                    build.job_name = name
                        .strip_suffix(')')
                        .and_then(|n| n.split_once(" ("))
                        .map(|(_, job)| job.to_string());
                }
                azure_build_steps(&mut found, &build, others, false);
            }
            Ok(found)
        }
        Kind::AzureDevOps => Err("azure devops checks have no steps to read here".into()),
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// The files a pull request changes.
pub fn pull_files(stored: &Stored, repo: &str, id: &str) -> Result<PullFiles, String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let auth = format!("Bearer {token}");
            let pr = get(
                &format!("{api}/repos/{owner}/{name}/pulls/{}", number(id)?),
                &auth,
                &[],
            )?;
            let sha = |side: &str| {
                pr.get(side)
                    .map(|s| string(s, "sha"))
                    .filter(|s| is_sha(s))
                    .ok_or_else(|| format!("github did not say where the pull request's {side} is"))
            };
            let (base, head) = (sha("base")?, sha("head")?);
            // Three dots: from where the branch left its base, the way the
            // pull request's own page measures it.
            let compare = get(
                &format!("{api}/repos/{owner}/{name}/compare/{base}...{head}"),
                &auth,
                &[],
            )?;
            let changed = pr.get("changed_files").and_then(Value::as_u64);
            parse_github_files(&compare, repo, changed)
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let iterations = get(&at.pull_url(id, "iterations", ""), &auth, &[])?;
            let last = iterations
                .get("value")
                .and_then(Value::as_array)
                .and_then(|i| i.last())
                .ok_or("azure devops listed no pushes to this pull request")?;
            let iteration = last
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("azure devops did not number its last push")?;
            let changes = get(
                &at.pull_url(
                    id,
                    &format!("iterations/{iteration}/changes"),
                    "&$top=2000&$compareTo=0",
                ),
                &auth,
                &[],
            )?;
            parse_azure_files(last, &changes, &at.repo)
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// What a run of a pull request's commits changes, `from` and `to` and
/// every commit between them, measured from the commit before `from`: the
/// files tab narrowed to those commits, as GitHub's commit picker does. One
/// commit is a run that starts and ends at it. Each file's sides are then
/// read with [`pull_file`], as the whole pull request's are.
pub fn pull_commit_files(
    stored: &Stored,
    repo: &str,
    id: &str,
    from: &str,
    to: &str,
) -> Result<PullFiles, String> {
    let (source, token) = connect(stored, id)?;
    for sha in [from, to] {
        if !is_sha(sha) {
            return Err(format!("`{sha}` is not a commit"));
        }
    }
    let one = from == to;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let auth = format!("Bearer {token}");
            let first = get(
                &format!("{api}/repos/{owner}/{name}/commits/{from}"),
                &auth,
                &[],
            )?;
            if one {
                return parse_github_commit_files(&first, repo);
            }
            let before = github_parent(&first).ok_or_else(|| first_commit(from))?;
            let compare = get(
                &format!("{api}/repos/{owner}/{name}/compare/{before}...{to}"),
                &auth,
                &[],
            )?;
            let mut files = parse_github_files(&compare, repo, None)?;
            files.truncated = files.files.len() >= GITHUB_COMMIT_FILES;
            Ok(files)
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let first = get(&at.commit_url(from, "", ""), &auth, &[])?;
            if one {
                let changes = get(
                    &at.commit_url(from, "/changes", &format!("&top={AZURE_COMMIT_FILES}")),
                    &auth,
                    &[],
                )?;
                return parse_azure_commit_files(&first, &changes, &at.repo);
            }
            let before = azure_parent(&first).ok_or_else(|| first_commit(from))?;
            let diff = get(&at.diff_url(&before, to), &auth, &[])?;
            parse_azure_range(&diff, &before, to, &at.repo)
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// A run can be measured only from the commit before it, which a
/// repository's first commit does not have.
fn first_commit(sha: &str) -> String {
    format!(
        "`{}` is the repository's first commit, with nothing before it to measure a run of commits from; pick it alone",
        &sha[..sha.len().min(7)]
    )
}

/// One commit on a pull request's branch.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullCommit {
    pub sha: String,
    /// The message's first line.
    pub title: String,
    /// The rest of it, trimmed: empty for a one-line message.
    pub body: String,
    /// Who wrote it: their login on GitHub where the forge knows the
    /// account, and the name in the commit otherwise.
    pub author: Option<String>,
    /// Their picture, as [`Person::avatar`] has one: where the forge knows
    /// the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub avatar: Option<String>,
    /// When it was written, as the forge says it.
    pub at: Option<String>,
    /// The commit's page on the forge.
    pub url: Option<String>,
}

/// How many commits are read: a pull request of more than this is rare, and
/// the forge shows the rest.
const COMMITS: u32 = 100;

/// The commits a pull request is made of, oldest first.
pub fn pull_commits(stored: &Stored, repo: &str, id: &str) -> Result<Vec<PullCommit>, String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let list = get(
                &format!(
                    "{}/repos/{owner}/{name}/pulls/{}/commits?per_page={COMMITS}",
                    github_api(source),
                    number(id)?
                ),
                &format!("Bearer {token}"),
                &[],
            )?;
            Ok(parse_github_commits(&list))
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let list = get(
                &at.pull_url(id, "commits", &format!("&$top={COMMITS}")),
                &auth,
                &[],
            )?;
            // A commit's page is under its repository's, which the pull
            // request's own record gives.
            let web = pr
                .get("repository")
                .map(|r| string(r, "webUrl"))
                .filter(|w| w.starts_with("https://"));
            Ok(parse_azure_commits(&list, web.as_deref()))
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// A message as a title and what is under it.
fn split_message(message: &str) -> (String, String) {
    let message = message.trim();
    match message.split_once('\n') {
        Some((title, body)) => (title.trim().to_string(), body.trim().to_string()),
        None => (message.to_string(), String::new()),
    }
}

/// `GET /repos/{repo}/pulls/{n}/commits`, which lists them oldest first.
fn parse_github_commits(list: &Value) -> Vec<PullCommit> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let sha = string(c, "sha");
            if !is_sha(&sha) {
                return None;
            }
            let commit = c.get("commit")?;
            let (title, body) = split_message(&string(commit, "message"));
            let written = commit.get("author");
            Some(PullCommit {
                author: c
                    .get("author")
                    .and_then(|a| text_of(a, "login"))
                    .or_else(|| written.and_then(|a| text_of(a, "name"))),
                // The REST answer's is the whole picture, hundreds of pixels
                // wide, where the GraphQL one is asked for at 64.
                avatar: c
                    .get("author")
                    .and_then(|a| text_of(a, "avatar_url"))
                    .filter(|u| u.starts_with("https://"))
                    .map(|u| format!("{u}{}s=64", if u.contains('?') { '&' } else { '?' })),
                at: written.and_then(|a| text_of(a, "date")),
                url: text_of(c, "html_url"),
                sha,
                title,
                body,
            })
        })
        .collect()
}

/// `…/pullRequests/{id}/commits`, which lists them newest first. A long
/// message comes cut short there (`commentTruncated`); the title is whole.
fn parse_azure_commits(list: &Value, web: Option<&str>) -> Vec<PullCommit> {
    let mut out: Vec<PullCommit> = list
        .get("value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let sha = string(c, "commitId");
            if !is_sha(&sha) {
                return None;
            }
            let (title, body) = split_message(&string(c, "comment"));
            let written = c.get("author");
            Some(PullCommit {
                author: written.and_then(|a| text_of(a, "name")),
                avatar: written
                    .and_then(|a| text_of(a, "imageUrl"))
                    .filter(|u| u.starts_with("https://")),
                at: written.and_then(|a| text_of(a, "date")),
                url: web.map(|w| format!("{}/commit/{sha}", w.trim_end_matches('/'))),
                sha,
                title,
                body,
            })
        })
        .collect();
    out.reverse();
    out
}

/// Both sides of one file, for the diff editor.
///
/// `repo`, `base` and `head` are what [`pull_files`] answered with. A side
/// the file does not exist on (an added file's base, a deleted one's head) is
/// empty rather than asked for.
pub fn pull_file(
    stored: &Stored,
    repo: &str,
    base: &str,
    head: &str,
    file: &PullFile,
) -> Result<FileDiff, String> {
    let source = &stored.source;
    let token = token_of(stored)?;
    if !is_sha(base) || !is_sha(head) {
        return Err("those are not commits".into());
    }
    let before_path = file.old_path.as_deref().unwrap_or(&file.path);
    let wants_before = file.change != Change::Added;
    let wants_after = file.change != Change::Deleted;
    let (original, modified, binary) = match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let data = graphql(
                source,
                token,
                GITHUB_BLOBS,
                json!({
                    "owner": owner,
                    "name": name,
                    "before": format!("{base}:{before_path}"),
                    "after": format!("{head}:{}", file.path),
                }),
            )?;
            let blob = |side: &str, wanted: bool| -> (String, bool) {
                let b = data.get("repository").and_then(|r| r.get(side));
                match b {
                    Some(b) if wanted && !b.is_null() => {
                        let binary = b.get("isBinary").and_then(Value::as_bool).unwrap_or(false)
                            || b.get("isTruncated")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                        (string(b, "text"), binary)
                    }
                    _ => (String::new(), false),
                }
            };
            let (original, a) = blob("before", wants_before);
            let (modified, b) = blob("after", wants_after);
            (original, modified, a || b)
        }
        Kind::AzureDevOps => {
            if !is_guid(repo) {
                return Err(format!("`{repo}` is not an Azure DevOps repository id"));
            }
            let auth = azure_auth(token);
            let item = |path: &str, commit: &str| -> Result<(String, bool), String> {
                let at = AzureAt {
                    org: source.org.clone().unwrap_or_default(),
                    project: source.project.clone().unwrap_or_default(),
                    project_id: String::new(),
                    repo: repo.to_string(),
                };
                let body = get(&at.item_url(path, commit), &auth, &[])?;
                let binary = body
                    .get("contentMetadata")
                    .and_then(|m| m.get("isBinary"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Ok((
                    if binary {
                        String::new()
                    } else {
                        string(&body, "content")
                    },
                    binary,
                ))
            };
            let (original, a) = if wants_before {
                item(before_path, base)?
            } else {
                (String::new(), false)
            };
            let (modified, b) = if wants_after {
                item(&file.path, head)?
            } else {
                (String::new(), false)
            };
            (original, modified, a || b)
        }
        Kind::Jira | Kind::Fizzy => {
            return Err(format!("{} has no pull requests", source.kind.name()));
        }
    };
    Ok(FileDiff {
        path: file.path.clone(),
        original,
        modified,
        original_label: if wants_before {
            format!("{before_path} at {}", short(base))
        } else {
            "not there before".into()
        },
        modified_label: if wants_after {
            format!("{} at {}", file.path, short(head))
        } else {
            "deleted".into()
        },
        binary,
    })
}

/// Comment on a pull request, or reply to one of its threads.
///
/// `thread` is a [`PullThread::id`]. Markdown on both forges, which is what
/// both of them store.
pub fn pull_comment(
    stored: &Stored,
    repo: &str,
    id: &str,
    body: &str,
    thread: Option<&str>,
) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("that comment is empty".into());
    }
    let (source, token) = connect(stored, id)?;
    if let Some(t) = thread
        && !is_number(t)
    {
        return Err(format!("`{t}` is not a thread"));
    }
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let n = number(id)?;
            let url = match thread {
                Some(t) => {
                    format!("{api}/repos/{owner}/{name}/pulls/{n}/comments/{t}/replies")
                }
                // A pull request is an issue to GitHub, and its conversation is
                // the issue's comments.
                None => format!("{api}/repos/{owner}/{name}/issues/{n}/comments"),
            };
            send(
                "POST",
                &url,
                &format!("Bearer {token}"),
                Some(&json!({ "body": body })),
            )?;
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            azure_comment(&at, &auth, id, body, thread)?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

/// Start a thread on lines of one of its files.
///
/// On the pull request's head as it is now: GitHub wants the commit named,
/// and a line in a file that has moved on since is outdated from the start.
pub fn pull_line_comment(
    stored: &Stored,
    repo: &str,
    id: &str,
    body: &str,
    on: &PullLine,
) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("that comment is empty".into());
    }
    let path = on.path.trim_start_matches('/');
    if path.is_empty() || path.chars().any(char::is_control) || on.line == 0 {
        return Err(format!("`{}:{}` is not a line of a file", on.path, on.line));
    }
    if on.end_line.is_some_and(|end| end < on.line) {
        return Err(format!("`{}:{}` ends before it starts", on.path, on.line));
    }
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let n = number(id)?;
            let auth = format!("Bearer {token}");
            let pr = get(&format!("{api}/repos/{owner}/{name}/pulls/{n}"), &auth, &[])?;
            let head = pr
                .get("head")
                .map(|h| string(h, "sha"))
                .filter(|h| is_sha(h))
                .ok_or("github did not say which commit the pull request is at")?;
            send(
                "POST",
                &format!("{api}/repos/{owner}/{name}/pulls/{n}/comments"),
                &auth,
                Some(&github_line_comment(body, &head, path, on)),
            )?;
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            send(
                "POST",
                &at.pull_url(id, "threads", ""),
                &auth,
                Some(&azure_line_thread(body, path, on)),
            )?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

/// GitHub's request for a comment on lines. The words picked out, which it
/// has no way to mark, are quoted at the top.
fn github_line_comment(body: &str, head: &str, path: &str, on: &PullLine) -> Value {
    let body = match on.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => {
            let quoted: Vec<String> = text.lines().map(|l| format!("> {l}")).collect();
            format!("{}\n\n{body}", quoted.join("\n"))
        }
        None => body.to_string(),
    };
    let side = if on.old { "LEFT" } else { "RIGHT" };
    let mut out = json!({ "body": body, "commit_id": head, "path": path, "side": side });
    let end = on.last();
    if end > on.line {
        out["start_line"] = json!(on.line);
        out["start_side"] = json!(side);
    }
    out["line"] = json!(end);
    out
}

/// Azure DevOps' thread for a comment on lines, or on the words picked out
/// on them.
fn azure_line_thread(body: &str, path: &str, on: &PullLine) -> Value {
    let (from, to) = on.columns.unwrap_or((1, 1));
    let (start, end) = if on.old {
        ("leftFileStart", "leftFileEnd")
    } else {
        ("rightFileStart", "rightFileEnd")
    };
    json!({
        "comments": [{ "content": body, "parentCommentId": 0, "commentType": 1 }],
        "status": 1,
        "threadContext": {
            "filePath": format!("/{path}"),
            start: { "line": on.line, "offset": from.max(1) },
            end: { "line": on.last(), "offset": to.max(1) },
        },
    })
}

/// Which of a pull request's comments a [`PullComment::id`] names, checked,
/// since its parts go into URL paths.
enum CommentId<'a> {
    /// GitHub: a comment on the conversation, which is the issue's.
    Issue(&'a str),
    /// GitHub: a comment on a line.
    Line(&'a str),
    /// GitHub: what a review said with its verdict.
    Review(&'a str),
    /// Azure DevOps: a thread and a comment in it.
    Thread(&'a str, &'a str),
}

fn comment_id(kind: Kind, comment: &str) -> Result<CommentId<'_>, String> {
    let bad = || format!("`{comment}` is not one of its comments");
    match kind {
        Kind::GitHub => {
            let (prefix, n) = comment.split_at_checked(1).ok_or_else(bad)?;
            if !is_number(n) {
                return Err(bad());
            }
            match prefix {
                "c" => Ok(CommentId::Issue(n)),
                "t" => Ok(CommentId::Line(n)),
                "r" => Ok(CommentId::Review(n)),
                _ => Err(bad()),
            }
        }
        _ => match comment.split_once('/') {
            Some((t, c)) if is_number(t) && is_number(c) => Ok(CommentId::Thread(t, c)),
            _ => Err(bad()),
        },
    }
}

/// Rewrite a comment of yours. `comment` is its [`PullComment::id`].
pub fn pull_edit_comment(
    stored: &Stored,
    repo: &str,
    id: &str,
    comment: &str,
    body: &str,
) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("that comment is empty; delete it instead".into());
    }
    let (source, token) = connect(stored, id)?;
    match (source.kind, comment_id(source.kind, comment)?) {
        (Kind::GitHub, which) => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let n = number(id)?;
            let base = format!("{api}/repos/{owner}/{name}");
            let (method, url) = match which {
                CommentId::Issue(c) => ("PATCH", format!("{base}/issues/comments/{c}")),
                CommentId::Line(c) => ("PATCH", format!("{base}/pulls/comments/{c}")),
                CommentId::Review(r) => ("PUT", format!("{base}/pulls/{n}/reviews/{r}")),
                CommentId::Thread(..) => unreachable!("comment_id reads GitHub's ids"),
            };
            send(
                method,
                &url,
                &format!("Bearer {token}"),
                Some(&json!({ "body": body })),
            )?;
        }
        (Kind::AzureDevOps, CommentId::Thread(t, c)) => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            send(
                "PATCH",
                &at.pull_url(id, &format!("threads/{t}/comments/{c}"), ""),
                &auth,
                Some(&json!({ "content": body })),
            )?;
        }
        _ => unreachable!("comment_id reads each forge's own ids"),
    }
    Ok(())
}

/// Delete a comment of yours. A review's text is not one: GitHub keeps it
/// with the verdict, and only rewriting it is allowed.
pub fn pull_delete_comment(
    stored: &Stored,
    repo: &str,
    id: &str,
    comment: &str,
) -> Result<(), String> {
    let (source, token) = connect(stored, id)?;
    match (source.kind, comment_id(source.kind, comment)?) {
        (Kind::GitHub, which) => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let base = format!("{api}/repos/{owner}/{name}");
            let url = match which {
                CommentId::Issue(c) => format!("{base}/issues/comments/{c}"),
                CommentId::Line(c) => format!("{base}/pulls/comments/{c}"),
                CommentId::Review(_) => {
                    return Err("github keeps what a review said; it can only be rewritten".into());
                }
                CommentId::Thread(..) => unreachable!("comment_id reads GitHub's ids"),
            };
            send("DELETE", &url, &format!("Bearer {token}"), None)?;
        }
        (Kind::AzureDevOps, CommentId::Thread(t, c)) => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            send(
                "DELETE",
                &at.pull_url(id, &format!("threads/{t}/comments/{c}"), ""),
                &auth,
                None,
            )?;
        }
        _ => unreachable!("comment_id reads each forge's own ids"),
    }
    Ok(())
}

const GITHUB_RESOLVE: &str = r#"mutation($id: ID!) {
  resolveReviewThread(input: { threadId: $id }) { clientMutationId }
}"#;

const GITHUB_UNRESOLVE: &str = r#"mutation($id: ID!) {
  unresolveReviewThread(input: { threadId: $id }) { clientMutationId }
}"#;

/// Resolve a thread, or with `resolved` false, open it again. `thread` is
/// its [`PullThread::resolve`]. Azure DevOps has several ways of being done
/// with a thread; this is the one its own button picks, fixed.
///
/// No repository: GitHub's node id is the thread's wherever it is, and
/// Azure DevOps' record of the pull request says which it is in.
pub fn pull_resolve(stored: &Stored, id: &str, thread: &str, resolved: bool) -> Result<(), String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            // A node id is base64-ish; it goes in a GraphQL variable, not a
            // path, but nothing else is worth sending.
            let node = !thread.is_empty()
                && thread.len() <= 128
                && thread.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'=' | b'+' | b'/')
                });
            if !node {
                return Err(format!("`{thread}` is not a thread"));
            }
            graphql(
                source,
                token,
                if resolved {
                    GITHUB_RESOLVE
                } else {
                    GITHUB_UNRESOLVE
                },
                json!({ "id": thread }),
            )?;
        }
        Kind::AzureDevOps => {
            if !is_number(thread) {
                return Err(format!("`{thread}` is not a thread"));
            }
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            send(
                "PATCH",
                &at.pull_url(id, &format!("threads/{thread}"), ""),
                &auth,
                Some(&json!({ "status": if resolved { "fixed" } else { "active" } })),
            )?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

/// Give a review: approve, ask for changes, or one of Azure DevOps' votes.
///
/// `body` goes with it. GitHub refuses a request for changes without one,
/// and on Azure DevOps it is posted as a comment beside the vote.
pub fn pull_vote(
    stored: &Stored,
    repo: &str,
    id: &str,
    verdict: PullVerdict,
    body: &str,
) -> Result<(), String> {
    let (source, token) = connect(stored, id)?;
    let body = body.trim();
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let event = match verdict {
                PullVerdict::Approved => "APPROVE",
                PullVerdict::ChangesRequested => {
                    if body.is_empty() {
                        return Err("say what should change: GitHub wants a comment with a request for changes".into());
                    }
                    "REQUEST_CHANGES"
                }
                other => return Err(format!("GitHub has no `{}` review", verdict_word(other))),
            };
            let mut review = json!({ "event": event });
            if !body.is_empty() {
                review["body"] = json!(body);
            }
            send(
                "POST",
                &format!("{api}/repos/{owner}/{name}/pulls/{}/reviews", number(id)?),
                &format!("Bearer {token}"),
                Some(&review),
            )?;
        }
        Kind::AzureDevOps => {
            let vote = match verdict {
                PullVerdict::Approved => 10,
                PullVerdict::Suggestions => 5,
                PullVerdict::Pending => 0,
                PullVerdict::Waiting => -5,
                PullVerdict::Rejected => -10,
                other => {
                    return Err(format!(
                        "Azure DevOps has no `{}` vote",
                        verdict_word(other)
                    ));
                }
            };
            let me = azure_me(source, token)?;
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            if !body.is_empty() {
                azure_comment(&at, &auth, id, body, None)?;
            }
            // Adds you as a reviewer if you were not one, which is what voting
            // on Azure DevOps' own page does too.
            send(
                "PUT",
                &at.pull_url(id, &format!("reviewers/{}", me.id), ""),
                &auth,
                Some(&json!({ "vote": vote })),
            )?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

/// Publish a review: its comments, what it says as a whole, and its verdict.
///
/// On GitHub, one review, as its own page submits one: the line comments
/// together, at the commit the pull request is at now, and the comments on
/// the whole folded into what it says, since a GitHub review has one text.
/// On Azure DevOps, which has no reviews, a thread for each comment, then
/// what it says as one more, then the vote.
pub fn pull_review(
    stored: &Stored,
    repo: &str,
    id: &str,
    review: &PullSubmission,
) -> Result<PullPublished, String> {
    for c in &review.comments {
        if c.body.trim().is_empty() {
            return Err(format!("the comment `{}` is empty", c.key));
        }
        check_review_place(c)?;
    }
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let n = number(id)?;
            let auth = format!("Bearer {token}");
            let pr = get(&format!("{api}/repos/{owner}/{name}/pulls/{n}"), &auth, &[])?;
            let head = pr
                .get("head")
                .map(|h| string(h, "sha"))
                .filter(|h| is_sha(h))
                .ok_or("github did not say which commit the pull request is at")?;
            let hunks = github_hunks(&api, owner, name, n, &auth)?;
            let (review, folded) = fold_outside(review, &hunks);
            let body = github_review_body(&review)?;
            send(
                "POST",
                &format!("{api}/repos/{owner}/{name}/pulls/{n}/reviews"),
                &auth,
                Some(&github_review(&review, &head, body)?),
            )?;
            Ok(PullPublished {
                done: review.comments.iter().map(|c| c.key.clone()).collect(),
                error: None,
                folded,
            })
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let mut done = Vec::new();
            for c in &review.comments {
                let sent = match &c.path {
                    Some(path) => send(
                        "POST",
                        &at.pull_url(id, "threads", ""),
                        &auth,
                        Some(&azure_review_thread(c, path)),
                    )
                    .map(drop),
                    None => azure_comment(&at, &auth, id, c.body.trim(), None),
                };
                if let Err(e) = sent {
                    return Ok(PullPublished {
                        done,
                        error: Some(format!("{}: {e}", c.key)),
                        folded: Vec::new(),
                    });
                }
                done.push(c.key.clone());
            }
            let body = review.body.trim();
            let finished = match review.verdict {
                Some(verdict) => pull_vote(stored, repo, id, verdict, body),
                None if !body.is_empty() => azure_comment(&at, &auth, id, body, None),
                None => Ok(()),
            };
            Ok(PullPublished {
                done,
                error: finished.err(),
                folded: Vec::new(),
            })
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
}

/// One hunk of a file's diff: the lines a review comment can be on, on each
/// side. GitHub refuses a comment on any other line, measured: even the line
/// just after a hunk is "Line could not be resolved", and one refused
/// comment refuses the whole review.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Hunk {
    /// The pull request's side: context and added lines.
    new: BTreeSet<u32>,
    /// The side it was: context and removed lines.
    old: BTreeSet<u32>,
}

/// The hunks in a unified diff's patch, as GitHub's file list gives it.
fn parse_hunks(patch: &str) -> Vec<Hunk> {
    let mut out = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    for line in patch.lines() {
        if let Some(head) = line.strip_prefix("@@ ") {
            // `-a,b +c,d @@ ...`: where each side starts.
            let mut parts = head.split_whitespace();
            let start = |p: Option<&str>, sign: char| {
                p.and_then(|p| p.strip_prefix(sign))
                    .and_then(|p| p.split(',').next())
                    .and_then(|n| n.parse::<u32>().ok())
            };
            old = start(parts.next(), '-').unwrap_or(0);
            new = start(parts.next(), '+').unwrap_or(0);
            out.push(Hunk::default());
            continue;
        }
        let Some(hunk) = out.last_mut() else { continue };
        match line.chars().next() {
            Some('+') => {
                hunk.new.insert(new);
                new += 1;
            }
            Some('-') => {
                hunk.old.insert(old);
                old += 1;
            }
            // "\ No newline at end of file" is about the line before it.
            Some('\\') => {}
            _ => {
                hunk.new.insert(new);
                hunk.old.insert(old);
                new += 1;
                old += 1;
            }
        }
    }
    out
}

/// Every file's hunks, by path. A file GitHub gives no patch for (binary, or
/// too large) has none, so nothing can be said on its lines.
fn github_hunks(
    api: &str,
    owner: &str,
    name: &str,
    n: u64,
    auth: &str,
) -> Result<BTreeMap<String, Vec<Hunk>>, String> {
    let mut out = BTreeMap::new();
    // A hundred a page, and GitHub lists three thousand at most.
    for page in 1..=30 {
        let files = get(
            &format!("{api}/repos/{owner}/{name}/pulls/{n}/files?per_page=100&page={page}"),
            auth,
            &[],
        )?;
        let list = files.as_array().cloned().unwrap_or_default();
        for f in &list {
            let path = string(f, "filename");
            if !path.is_empty() {
                out.insert(path, parse_hunks(&string(f, "patch")));
            }
        }
        if list.len() < 100 {
            break;
        }
    }
    Ok(out)
}

/// Whether GitHub takes a comment on these lines: all of them in one hunk,
/// on the comment's side.
fn in_hunks(c: &PullReviewComment, hunks: &BTreeMap<String, Vec<Hunk>>) -> bool {
    let (Some(path), Some(line)) = (c.path.as_deref(), c.line) else {
        return true;
    };
    let end = c.end_line.unwrap_or(line).max(line);
    hunks.get(path.trim_start_matches('/')).is_some_and(|file| {
        file.iter().any(|h| {
            let side = if c.old { &h.old } else { &h.new };
            side.contains(&line) && side.contains(&end)
        })
    })
}

/// The review with each comment GitHub would refuse made one on the whole,
/// saying which lines it is about, and the keys of those.
fn fold_outside(
    review: &PullSubmission,
    hunks: &BTreeMap<String, Vec<Hunk>>,
) -> (PullSubmission, Vec<String>) {
    let mut folded = Vec::new();
    let comments = review
        .comments
        .iter()
        .map(|c| {
            if in_hunks(c, hunks) {
                return c.clone();
            }
            folded.push(c.key.clone());
            let path = c
                .path
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches('/');
            let line = c.line.unwrap_or_default();
            let lines = match c.end_line.filter(|e| *e > line) {
                Some(end) => format!("lines {line}–{end}"),
                None => format!("line {line}"),
            };
            let was = if c.old { ", as it was" } else { "" };
            PullReviewComment {
                path: None,
                line: None,
                end_line: None,
                old: false,
                body: format!("On `{path}` {lines}{was}:\n\n{}", c.body.trim()),
                ..c.clone()
            }
        })
        .collect();
    (
        PullSubmission {
            comments,
            ..review.clone()
        },
        folded,
    )
}

/// A comment's place, checked, since its path goes to the forge as it is.
fn check_review_place(c: &PullReviewComment) -> Result<(), String> {
    match (&c.path, c.line) {
        (None, None) => Ok(()),
        (Some(p), Some(line)) => {
            let p = p.trim_start_matches('/');
            if p.is_empty() || p.chars().any(char::is_control) || line == 0 {
                return Err(format!("`{p}:{line}` is not a line of a file"));
            }
            if c.end_line.is_some_and(|end| end < line) {
                return Err(format!("`{}` ends before it starts", c.key));
            }
            Ok(())
        }
        _ => Err(format!(
            "`{}` needs both a file and a line, or neither",
            c.key
        )),
    }
}

/// What a GitHub review says: its text, then each comment on the whole.
fn github_review_body(review: &PullSubmission) -> Result<String, String> {
    let mut parts: Vec<&str> = Vec::new();
    if !review.body.trim().is_empty() {
        parts.push(review.body.trim());
    }
    for c in review.comments.iter().filter(|c| c.path.is_none()) {
        parts.push(c.body.trim());
    }
    Ok(parts.join("\n\n---\n\n"))
}

/// The body of GitHub's create-a-review request.
fn github_review(review: &PullSubmission, head: &str, body: String) -> Result<Value, String> {
    let event = match review.verdict {
        None => "COMMENT",
        Some(PullVerdict::Approved) => "APPROVE",
        Some(PullVerdict::ChangesRequested) => "REQUEST_CHANGES",
        Some(other) => return Err(format!("GitHub has no `{}` review", verdict_word(other))),
    };
    let comments: Vec<Value> = review
        .comments
        .iter()
        .filter_map(|c| {
            let path = c.path.as_deref()?.trim_start_matches('/');
            let line = c.line?;
            let side = if c.old { "LEFT" } else { "RIGHT" };
            let mut one = json!({ "path": path, "body": c.body.trim(), "side": side });
            match c.end_line.filter(|end| *end > line) {
                Some(end) => {
                    one["start_line"] = json!(line);
                    one["start_side"] = json!(side);
                    one["line"] = json!(end);
                }
                None => one["line"] = json!(line),
            }
            Some(one)
        })
        .collect();
    if body.is_empty() && comments.is_empty() {
        return Err("there is nothing in this review to publish".into());
    }
    if event == "REQUEST_CHANGES" && body.is_empty() {
        return Err(
            "say what should change: GitHub wants a comment with a request for changes".into(),
        );
    }
    let mut out = json!({ "commit_id": head, "event": event, "comments": comments });
    if !body.is_empty() {
        out["body"] = json!(body);
    }
    Ok(out)
}

/// An Azure DevOps thread for a comment on lines.
fn azure_review_thread(c: &PullReviewComment, path: &str) -> Value {
    let line = c.line.unwrap_or(1);
    let end = c.end_line.unwrap_or(line).max(line);
    let (start_key, end_key) = if c.old {
        ("leftFileStart", "leftFileEnd")
    } else {
        ("rightFileStart", "rightFileEnd")
    };
    json!({
        "comments": [{ "content": c.body.trim(), "parentCommentId": 0, "commentType": 1 }],
        "status": 1,
        "threadContext": {
            "filePath": format!("/{}", path.trim_start_matches('/')),
            start_key: { "line": line, "offset": 1 },
            end_key: { "line": end, "offset": 1 },
        },
    })
}

/// Merge it now (Azure DevOps: complete it).
///
/// `head` is [`PullMerging::head`]: when the branch has moved since, both
/// forges refuse rather than merge what was not looked at. `delete_branch`
/// is Azure DevOps' to act on; GitHub deletes the branch or not as the
/// repository says ([`PullMerging::deletes_branch`]).
///
/// `with` is [`PullMerging::stack`], the ones the window said merge with it:
/// a stack that has gained another since is refused rather than merged.
pub fn pull_merge(
    stored: &Stored,
    repo: &str,
    id: &str,
    how: PullMerge,
    head: &str,
    delete_branch: bool,
    with: &[u64],
) -> Result<(), String> {
    let (source, token) = connect(stored, id)?;
    if !head.is_empty() && !is_sha(head) {
        return Err(format!("`{head}` is not a commit"));
    }
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            let api = github_api(source);
            let mut body = json!({ "merge_method": github_merge_word(how)? });
            if !head.is_empty() {
                body["sha"] = json!(head);
            }
            let auth = format!("Bearer {token}");
            let at = format!("{api}/repos/{owner}/{name}/pulls/{}", number(id)?);
            match github_stack(source, token, owner, name, number(id)?)? {
                Some(below) => {
                    check_stack(&below, with)?;
                    // What the plain endpoint does, which takes no stacks.
                    body["merge_action"] = json!("direct_merge");
                    github_merge_stacked(&at, &auth, &body)?;
                }
                None => {
                    send("PUT", &format!("{at}/merge"), &auth, Some(&body))?;
                }
            }
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let last =
                azure_head(&pr).ok_or("azure devops has not merged the branch to test it yet")?;
            if !head.is_empty() && !last.eq_ignore_ascii_case(head) {
                return Err(
                    "the branch has moved since this was read: look again before completing it"
                        .into(),
                );
            }
            send(
                "PATCH",
                &at.record_url(id),
                &auth,
                Some(&json!({
                    "status": "completed",
                    "lastMergeSourceCommit": { "commitId": last },
                    "completionOptions": azure_completion(how, delete_branch),
                })),
            )?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

/// The open pull requests below this one in its GitHub stack, read as it is
/// about to merge; `None` when it is in none, or the server has no stacks.
fn github_stack(
    source: &Source,
    token: &str,
    owner: &str,
    name: &str,
    number: u64,
) -> Result<Option<Vec<u64>>, String> {
    let query = format!(
        "query($owner: String!, $name: String!, $number: Int!) {{
  repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ number {GITHUB_STACK} }} }}
}}"
    );
    let variables = json!({ "owner": owner, "name": name, "number": number });
    match graphql(source, token, &query, variables) {
        Ok(data) => Ok(stack_below(&data["repository"]["pullRequest"])),
        Err(e) if no_stacks(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Refuse a merge that would take in pull requests nobody was told about.
fn check_stack(below: &[u64], with: &[u64]) -> Result<(), String> {
    let unsaid: Vec<String> = below
        .iter()
        .filter(|n| !with.contains(n))
        .map(|n| format!("#{n}"))
        .collect();
    if unsaid.is_empty() {
        return Ok(());
    }
    Err(format!(
        "GitHub would merge {} with it, from its stack: look again before merging",
        unsaid.join(", ")
    ))
}

/// How long a merge in the background is waited for. The apps give a request
/// thirty seconds.
const MERGE_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Merge one in a stack, and the open ones below it. GitHub does this in the
/// background, so it is asked until it says how it went.
fn github_merge_stacked(at: &str, auth: &str, body: &Value) -> Result<(), String> {
    let started = std::time::Instant::now();
    let mut answer = send("PUT", &format!("{at}/merge-async"), auth, Some(body))?;
    let uuid = string(&answer["details"], "uuid");
    while !merge_settled(&answer)? {
        if !is_guid(&uuid) {
            return Err("GitHub is merging it, and did not say how to follow it".into());
        }
        if started.elapsed() >= MERGE_WAIT {
            return Err("GitHub is still merging it: look again in a moment".into());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        answer = get(&format!("{at}/merge-async/{uuid}"), auth, &[])?;
    }
    Ok(())
}

/// Whether a merge in the background is over, or why it failed.
fn merge_settled(answer: &Value) -> Result<bool, String> {
    match string(answer, "status").as_str() {
        "merged" | "enqueued" => Ok(true),
        "pending" => Ok(false),
        "failed" => Err(text_of(&answer["details"], "message")
            .unwrap_or_else(|| "GitHub could not merge it, and did not say why".into())),
        other => Err(format!("GitHub answered the merge with `{other}`")),
    }
}

/// Set it to merge itself once its checks and reviews allow, or with `how`
/// as `None`, take that back. GitHub's auto-merge, Azure DevOps'
/// auto-complete.
pub fn pull_auto_merge(
    stored: &Stored,
    repo: &str,
    id: &str,
    how: Option<PullMerge>,
    delete_branch: bool,
) -> Result<(), String> {
    let (source, token) = connect(stored, id)?;
    match source.kind {
        Kind::GitHub => {
            let (owner, name) = github_repo(repo)?;
            // The mutations want the pull request's node id, which nothing
            // else here has needed.
            let data = graphql(
                source,
                token,
                GITHUB_PULL_ID,
                json!({ "owner": owner, "name": name, "number": number(id)? }),
            )?;
            let node = data
                .get("repository")
                .and_then(|r| r.get("pullRequest"))
                .map(|p| string(p, "id"))
                .filter(|n| !n.is_empty())
                .ok_or("github has no such pull request, or this token cannot see it")?;
            match how {
                Some(how) => graphql(
                    source,
                    token,
                    GITHUB_AUTO_MERGE_ON,
                    json!({ "id": node, "method": github_merge_word(how)?.to_ascii_uppercase() }),
                )?,
                None => graphql(source, token, GITHUB_AUTO_MERGE_OFF, json!({ "id": node }))?,
            };
        }
        Kind::AzureDevOps => {
            let auth = azure_auth(token);
            let pr = azure_pull(source, &auth, id)?;
            let at = AzureAt::of(source, &pr)?;
            let body = match how {
                Some(how) => {
                    let me = azure_me(source, token)?;
                    json!({
                        "autoCompleteSetBy": { "id": me.id },
                        "completionOptions": azure_completion(how, delete_branch),
                    })
                }
                // The empty id is how Azure DevOps' own page takes it back.
                None => {
                    json!({ "autoCompleteSetBy": { "id": "00000000-0000-0000-0000-000000000000" } })
                }
            };
            send("PATCH", &at.record_url(id), &auth, Some(&body))?;
        }
        Kind::Jira | Kind::Fizzy => unreachable!("connect refuses trackers without pull requests"),
    }
    Ok(())
}

// ------------------------------------------------------------------ shared

/// The tracker and its token, for a pull request numbered `id`.
fn connect<'a>(stored: &'a Stored, id: &str) -> Result<(&'a Source, &'a str), String> {
    number(id)?;
    let token = token_of(stored)?;
    Ok((&stored.source, token))
}

pub(super) fn token_of(stored: &Stored) -> Result<&str, String> {
    let source = &stored.source;
    if matches!(source.kind, Kind::Jira | Kind::Fizzy) {
        return Err(format!("{} has no pull requests", source.kind.name()));
    }
    if let Some(problem) = source.problem() {
        return Err(problem);
    }
    stored
        .token
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| format!("{}: no token yet", source.name))
}

/// A pull request's number. It goes into URL paths, so it is digits and
/// nothing else.
fn number(id: &str) -> Result<u64, String> {
    if !is_number(id) {
        return Err(format!("`{id}` is not a pull request number"));
    }
    id.parse()
        .map_err(|_| format!("`{id}` is not a pull request number"))
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_digit())
}

/// A commit, as a forge names one.
fn is_sha(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_guid(s: &str) -> bool {
    s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// `owner/name`, checked, since both go into URL paths.
fn github_repo(repo: &str) -> Result<(&str, &str), String> {
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && s != "."
            && s != ".."
    };
    match repo.split_once('/') {
        Some((owner, name)) if ok(owner) && ok(name) => Ok((owner, name)),
        _ => Err(format!("`{repo}` is not a GitHub repository")),
    }
}

fn verdict_word(v: PullVerdict) -> &'static str {
    match v {
        PullVerdict::Approved => "approve",
        PullVerdict::Suggestions => "approve with suggestions",
        PullVerdict::ChangesRequested => "request changes",
        PullVerdict::Waiting => "wait for author",
        PullVerdict::Rejected => "reject",
        PullVerdict::Commented => "comment",
        PullVerdict::Dismissed => "dismiss",
        PullVerdict::Pending => "reset",
    }
}

fn merge_word(m: PullMerge) -> &'static str {
    match m {
        PullMerge::Merge => "merge",
        PullMerge::Squash => "squash",
        PullMerge::Rebase => "rebase",
        PullMerge::RebaseMerge => "semi-linear merge",
    }
}

fn u32_of(v: &Value, key: &str) -> Option<u32> {
    v.get(key).and_then(Value::as_u64).map(|n| n as u32)
}

fn text_of(v: &Value, key: &str) -> Option<String> {
    Some(string(v, key)).filter(|s| !s.is_empty())
}

// ------------------------------------------------------------------ GitHub

/// The pull request and everything said about it, in one request.
///
/// `last` on the conversation, because the newest of a long one is what is
/// worth reading here; the oldest are a click away on GitHub.
const GITHUB_PULL: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      number title url body bodyHTML state isDraft mergeable
      createdAt updatedAt headRefName baseRefName headRefOid isCrossRepository viewerDidAuthor
      additions deletions changedFiles
      viewerCanEnableAutoMerge
      autoMergeRequest { mergeMethod enabledBy { login avatarUrl(size: 64) ... on User { name } } }
      repository { nameWithOwner viewerPermission mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed deleteBranchOnMerge viewerDefaultMergeMethod }
      author { login avatarUrl(size: 64) ... on User { name } }
      reviewRequests(first: 30) { nodes { asCodeOwner requestedReviewer { __typename ... on User { login name avatarUrl(size: 64) } ... on Team { name avatarUrl(size: 64) } ... on Bot { login avatarUrl(size: 64) } ... on Mannequin { login avatarUrl(size: 64) } } } }
      latestReviews(first: 30) { nodes { state author { login avatarUrl(size: 64) ... on User { name } } } }
      commits(last: 1) { nodes { commit { statusCheckRollup { contexts(first: 100) { nodes {
        __typename
        ... on CheckRun { id name status conclusion detailsUrl isRequired(pullRequestNumber: $number) checkSuite { workflowRun { workflow { name } } } }
        ... on StatusContext { context state targetUrl description isRequired(pullRequestNumber: $number) }
      } } } } } }
      comments(last: 100) { totalCount nodes { databaseId author { login avatarUrl(size: 64) ... on User { name } } body bodyHTML createdAt lastEditedAt viewerCanUpdate viewerCanDelete } }
      reviews(last: 100) { totalCount nodes { databaseId state body bodyHTML submittedAt lastEditedAt viewerCanUpdate commit { oid } author { login avatarUrl(size: 64) ... on User { name } } } }
      reviewThreads(last: 100) { totalCount nodes { id isResolved isOutdated path line originalLine viewerCanReply viewerCanResolve viewerCanUnresolve
        comments(first: 50) { nodes { databaseId author { login avatarUrl(size: 64) ... on User { name } } body bodyHTML createdAt lastEditedAt viewerCanUpdate viewerCanDelete } } } }
    }
  }
}"#;

/// The stack a pull request is in. Apart from [`GITHUB_PULL`] because a
/// GitHub Enterprise Server from before stacks refuses a query naming it.
const GITHUB_STACK: &str = "stackEntry { position } stack { entries(first: 100) { nodes { position pullRequest { number state } } } }";

/// [`GITHUB_PULL`], and its stack.
fn github_pull_query() -> String {
    GITHUB_PULL.replacen(
        "viewerCanEnableAutoMerge",
        &format!("viewerCanEnableAutoMerge {GITHUB_STACK}"),
        1,
    )
}

/// Whether a query was refused for naming [`GITHUB_STACK`].
fn no_stacks(error: &str) -> bool {
    error.contains("'stack'") || error.contains("'stackEntry'")
}

/// [`PullMerging::stack`], from a pull request read with [`GITHUB_STACK`].
fn stack_below(p: &Value) -> Option<Vec<u64>> {
    let at = p["stackEntry"]["position"].as_u64()?;
    let mut below: Vec<(u64, u64)> = p["stack"]["entries"]["nodes"]
        .as_array()?
        .iter()
        .filter(|e| e["pullRequest"]["state"] == "OPEN")
        .filter_map(|e| {
            Some((
                e["position"].as_u64()?,
                e["pullRequest"]["number"].as_u64()?,
            ))
        })
        .filter(|(position, _)| *position < at)
        .collect();
    below.sort_unstable();
    Some(below.into_iter().map(|(_, number)| number).collect())
}

/// One check run and its steps. A job has far fewer than a hundred.
const GITHUB_CHECK_RUN: &str = r#"query($id: ID!) {
  node(id: $id) {
    ... on CheckRun {
      name status conclusion startedAt completedAt summary detailsUrl
      steps(first: 100) { nodes { number name status conclusion startedAt completedAt } }
    }
  }
}"#;

/// A body's Markdown, with its images where the clients can fetch them: as
/// Markdown rather than HTML tags, and signed where GitHub signs them.
fn github_body(v: &Value) -> String {
    pictures::html_images(&pictures::signed(
        &string(v, "body"),
        &string(v, "bodyHTML"),
    ))
}

/// The pull request's node id, which the auto-merge mutations address it by.
const GITHUB_PULL_ID: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) { id } }
}"#;

const GITHUB_AUTO_MERGE_ON: &str = r#"mutation($id: ID!, $method: PullRequestMergeMethod!) {
  enablePullRequestAutoMerge(input: { pullRequestId: $id, mergeMethod: $method }) { clientMutationId }
}"#;

const GITHUB_AUTO_MERGE_OFF: &str = r#"mutation($id: ID!) {
  disablePullRequestAutoMerge(input: { pullRequestId: $id }) { clientMutationId }
}"#;

/// The REST API's `merge_method`; GraphQL's is the same in capitals.
fn github_merge_word(how: PullMerge) -> Result<&'static str, String> {
    match how {
        PullMerge::Merge => Ok("merge"),
        PullMerge::Squash => Ok("squash"),
        PullMerge::Rebase => Ok("rebase"),
        other => Err(format!("GitHub has no `{}`", merge_word(other))),
    }
}

/// A merge method in GitHub's GraphQL words.
fn github_method(word: &str) -> Option<PullMerge> {
    match word {
        "MERGE" => Some(PullMerge::Merge),
        "SQUASH" => Some(PullMerge::Squash),
        "REBASE" => Some(PullMerge::Rebase),
        _ => None,
    }
}

/// How an open pull request can merge, from what GitHub says of it and of
/// its repository.
fn github_merging(p: &Value, viewer: &str) -> PullMerging {
    let r = p.get("repository").unwrap_or(&Value::Null);
    let allowed = |key: &str| r.get(key).and_then(Value::as_bool).unwrap_or(false);
    let writes = matches!(
        string(r, "viewerPermission").as_str(),
        "ADMIN" | "MAINTAIN" | "WRITE"
    );
    let mut methods: Vec<PullMerge> = [
        (PullMerge::Merge, "mergeCommitAllowed"),
        (PullMerge::Squash, "squashMergeAllowed"),
        (PullMerge::Rebase, "rebaseMergeAllowed"),
    ]
    .into_iter()
    .filter(|(_, key)| writes && allowed(key))
    .map(|(m, _)| m)
    .collect();
    // The one GitHub's own button starts on: what you used last in this
    // repository, or the repository's default.
    let default = github_method(&string(r, "viewerDefaultMergeMethod"));
    if let Some(at) = default.and_then(|d| methods.iter().position(|m| *m == d)) {
        let first = methods.remove(at);
        methods.insert(0, first);
    }
    let auto = p
        .get("autoMergeRequest")
        .filter(|a| !a.is_null())
        .map(|a| PullAutoMerge {
            by: a.get("enabledBy").and_then(|b| github_person(b, viewer)),
            method: github_method(&string(a, "mergeMethod")),
            delete_branch: allowed("deleteBranchOnMerge"),
        });
    let stack = stack_below(p);
    PullMerging {
        methods,
        auto,
        // GitHub says yes of one in a stack, and then refuses:
        // "Auto-merge is not supported for stacked pull requests".
        can_auto: stack.is_none()
            && p.get("viewerCanEnableAutoMerge")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        deletes_branch: Some(allowed("deleteBranchOnMerge")),
        head: text_of(p, "headRefOid").filter(|h| is_sha(h)),
        stack,
    }
}

/// Both sides of one file. `isTruncated` is a file too large for GraphQL to
/// hand over whole, which is shown the way a binary one is.
const GITHUB_BLOBS: &str = r#"query($owner: String!, $name: String!, $before: String!, $after: String!) {
  repository(owner: $owner, name: $name) {
    before: object(expression: $before) { ... on Blob { text isBinary isTruncated } }
    after: object(expression: $after) { ... on Blob { text isBinary isTruncated } }
  }
}"#;

/// One GraphQL request, and its `data`, or what GitHub objected to.
fn graphql(source: &Source, token: &str, query: &str, variables: Value) -> Result<Value, String> {
    let body = json!({ "query": query, "variables": variables });
    let answer = post(
        &github_graphql(source),
        &format!("Bearer {token}"),
        &body.to_string(),
        JSON,
    )?;
    if let Some(errors) = answer.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let said: Vec<String> = errors
            .iter()
            .map(|e| string(e, "message"))
            .filter(|m| !m.is_empty())
            .collect();
        return Err(format!("github: {}", said.join("; ")));
    }
    answer
        .get("data")
        .cloned()
        .ok_or_else(|| "github answered with no data".to_string())
}

/// A GitHub account as a person: their name when they have given one, and
/// their login when not.
fn github_person(actor: &Value, viewer: &str) -> Option<Person> {
    if actor.is_null() {
        return None;
    }
    let login = string(actor, "login");
    let name = text_of(actor, "name").unwrap_or_else(|| login.clone());
    if name.is_empty() {
        return None;
    }
    Some(Person {
        name,
        me: !login.is_empty() && login.eq_ignore_ascii_case(viewer),
        avatar: text_of(actor, "avatarUrl").filter(|u| u.starts_with("https://")),
    })
}

fn github_verdict(state: &str) -> Option<PullVerdict> {
    Some(match state {
        "APPROVED" => PullVerdict::Approved,
        "CHANGES_REQUESTED" => PullVerdict::ChangesRequested,
        "COMMENTED" => PullVerdict::Commented,
        "DISMISSED" => PullVerdict::Dismissed,
        // `PENDING` is a review still being written, which only its author
        // can see and nobody has been given.
        _ => return None,
    })
}

fn nodes<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(|c| c.get("nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn total(v: &Value, key: &str) -> u32 {
    v.get(key)
        .and_then(|c| u32_of(c, "totalCount"))
        .unwrap_or(0)
}

fn parse_github(data: &Value, source: &Source) -> Result<PullDetail, String> {
    let viewer = data
        .get("viewer")
        .map(|v| string(v, "login"))
        .unwrap_or_default();
    let p = data
        .get("repository")
        .and_then(|r| r.get("pullRequest"))
        .filter(|p| !p.is_null())
        .ok_or("github has no such pull request, or this token cannot see it")?;
    let n = p
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("github did not number the pull request")?;
    let state = match string(p, "state").as_str() {
        "MERGED" => PullState::Merged,
        "CLOSED" => PullState::Closed,
        _ => PullState::Open,
    };
    let mine = p
        .get("viewerDidAuthor")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let contexts = p
        .get("commits")
        .and_then(|c| c.get("nodes"))
        .and_then(Value::as_array)
        .and_then(|n| n.last())
        .and_then(|n| n.get("commit"))
        .and_then(|c| c.get("statusCheckRollup"))
        .filter(|r| !r.is_null())
        .map(|r| nodes(r, "contexts"))
        .unwrap_or_default();
    let checks = contexts.iter().filter_map(github_check).collect();

    let mut reviewers: Vec<PullReviewer> = Vec::new();
    let mut my_vote = None;
    for r in nodes(p, "latestReviews") {
        let Some(verdict) = github_verdict(&string(r, "state")) else {
            continue;
        };
        let Some(who) = r.get("author").and_then(|a| github_person(a, &viewer)) else {
            continue;
        };
        if who.me {
            my_vote = Some(verdict);
        }
        reviewers.push(PullReviewer {
            who,
            verdict,
            required: false,
            group: false,
        });
    }
    for r in nodes(p, "reviewRequests") {
        // A team this token cannot see comes back as `null`, which is still
        // somebody being waited on.
        let asked = r.get("requestedReviewer").unwrap_or(&Value::Null);
        let group = string(asked, "__typename") == "Team" || asked.is_null();
        let who = if asked.is_null() {
            Person {
                name: "a team".into(),
                ..Person::default()
            }
        } else {
            match github_person(asked, &viewer) {
                Some(who) => who,
                None => continue,
            }
        };
        let required = r
            .get("asCodeOwner")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Asked again after reviewing: the old verdict no longer stands.
        if let Some(existing) = reviewers.iter_mut().find(|e| e.who == who && !group) {
            existing.verdict = PullVerdict::Pending;
            existing.required |= required;
            continue;
        }
        if who.me {
            my_vote = Some(PullVerdict::Pending);
        }
        reviewers.push(PullReviewer {
            who,
            verdict: PullVerdict::Pending,
            required,
            group,
        });
    }

    let github_id = |prefix: &str, c: &Value| {
        c.get("databaseId")
            .and_then(Value::as_u64)
            .map(|id| format!("{prefix}{id}"))
            .unwrap_or_default()
    };
    let can = |c: &Value, key: &str| c.get(key).and_then(Value::as_bool).unwrap_or(false);
    // Yours only, as with a ticket's: GitHub lets a maintainer rewrite
    // anybody's, and this is not the place for that.
    let comment = |prefix: &str, c: &Value| {
        let author = c.get("author").and_then(|a| github_person(a, &viewer));
        let mine = author.as_ref().is_some_and(|a| a.me);
        PullComment {
            id: github_id(prefix, c),
            author,
            body: github_body(c),
            created: text_of(c, "createdAt"),
            edited: text_of(c, "lastEditedAt"),
            written: (mine && can(c, "viewerCanUpdate")).then(|| string(c, "body")),
            deletable: mine && can(c, "viewerCanDelete"),
        }
    };
    // Oldest first, so the last of yours is the one GitHub measures "since
    // your last review" from.
    let reviewed = nodes(p, "reviews")
        .iter()
        .filter(|r| github_verdict(&string(r, "state")).is_some())
        .filter(|r| {
            r.get("author")
                .and_then(|a| github_person(a, &viewer))
                .is_some_and(|a| a.me)
        })
        .filter_map(|r| r.get("commit").map(|c| string(c, "oid")))
        .rfind(|oid| is_sha(oid));
    let mut conversation: Vec<PullThread> = Vec::new();
    for c in nodes(p, "comments") {
        let c = comment("c", c);
        conversation.push(PullThread {
            id: String::new(),
            path: None,
            line: None,
            resolved: false,
            outdated: false,
            verdict: None,
            author: c.author.clone(),
            at: c.created.clone(),
            comments: vec![c],
            can_reply: false,
            resolve: None,
        });
    }
    for r in nodes(p, "reviews") {
        let state = string(r, "state");
        let body = github_body(r);
        // A review that only commented, with nothing of its own, is the
        // envelope its threads came in: the threads are below.
        if (state == "COMMENTED" || state == "PENDING") && body.trim().is_empty() {
            continue;
        }
        let author = r.get("author").and_then(|a| github_person(a, &viewer));
        let mine = author.as_ref().is_some_and(|a| a.me);
        let at = text_of(r, "submittedAt");
        conversation.push(PullThread {
            id: String::new(),
            path: None,
            line: None,
            resolved: false,
            outdated: false,
            verdict: github_verdict(&state),
            author: author.clone(),
            at: at.clone(),
            comments: if body.trim().is_empty() {
                Vec::new()
            } else {
                vec![PullComment {
                    id: github_id("r", r),
                    author,
                    body,
                    created: at,
                    edited: text_of(r, "lastEditedAt"),
                    written: (mine && can(r, "viewerCanUpdate")).then(|| string(r, "body")),
                    deletable: false,
                }]
            },
            can_reply: false,
            resolve: None,
        });
    }
    for t in nodes(p, "reviewThreads") {
        let comments: Vec<&Value> = nodes(t, "comments").iter().collect();
        let Some(first) = comments.first() else {
            continue;
        };
        let first_id = first
            .get("databaseId")
            .and_then(Value::as_u64)
            .map(|id| id.to_string())
            .unwrap_or_default();
        let comments: Vec<PullComment> = comments.into_iter().map(|c| comment("t", c)).collect();
        let resolved = can(t, "isResolved");
        let may = can(
            t,
            if resolved {
                "viewerCanUnresolve"
            } else {
                "viewerCanResolve"
            },
        );
        conversation.push(PullThread {
            can_reply: !first_id.is_empty()
                && t.get("viewerCanReply")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            id: first_id,
            path: text_of(t, "path"),
            line: u32_of(t, "line").or_else(|| u32_of(t, "originalLine")),
            resolved,
            outdated: can(t, "isOutdated"),
            verdict: None,
            author: comments[0].author.clone(),
            at: comments[0].created.clone(),
            comments,
            resolve: text_of(t, "id").filter(|_| may),
        });
    }
    // RFC 3339 in UTC throughout, so the text sorts as the time does.
    conversation.sort_by(|a, b| a.at.cmp(&b.at));
    // Only the lists GitHub cut short. Reviews with nothing in them were left
    // out on purpose, so they are not "older".
    let older = [("comments", 100), ("reviewThreads", 100)]
        .iter()
        .map(|(k, cap)| total(p, k).saturating_sub(*cap))
        .sum::<u32>();

    let open = state == PullState::Open;
    Ok(PullDetail {
        tracker: source.name.clone(),
        kind: Kind::GitHub,
        id: n.to_string(),
        key: format!("#{n}"),
        repo: p
            .get("repository")
            .map(|r| string(r, "nameWithOwner"))
            .unwrap_or_default(),
        title: string(p, "title"),
        url: string(p, "url"),
        state,
        draft: p.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
        conflicts: string(p, "mergeable") == "CONFLICTING",
        fork: p
            .get("isCrossRepository")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        author: p.get("author").and_then(|a| github_person(a, &viewer)),
        branch: string(p, "headRefName"),
        base: string(p, "baseRefName"),
        created: text_of(p, "createdAt"),
        updated: text_of(p, "updatedAt"),
        body: github_body(p),
        additions: u32_of(p, "additions"),
        deletions: u32_of(p, "deletions"),
        changed_files: u32_of(p, "changedFiles"),
        checks,
        reviewers,
        conversation,
        older,
        offers: if open && !mine {
            vec![PullVerdict::Approved, PullVerdict::ChangesRequested]
        } else {
            Vec::new()
        },
        my_vote,
        reviewed,
        mine,
        merging: open.then(|| github_merging(p, &viewer)),
        warnings: Vec::new(),
    })
}

/// One of the contexts in a commit's check rollup: an Actions job or another
/// app's check run, or a commit status from something older.
fn github_check(c: &Value) -> Option<PullCheck> {
    let required = c
        .get("isRequired")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    match string(c, "__typename").as_str() {
        "CheckRun" => {
            let name = string(c, "name");
            // `CI / test`, the way GitHub's own list names a job, because
            // two workflows can each have a job called `test`.
            let workflow = c
                .get("checkSuite")
                .and_then(|s| s.get("workflowRun"))
                .and_then(|r| r.get("workflow"))
                .map(|w| string(w, "name"))
                .filter(|w| !w.is_empty());
            let state = github_check_state(c);
            Some(PullCheck {
                name: match workflow {
                    Some(w) => format!("{w} / {name}"),
                    None => name,
                },
                state,
                url: text_of(c, "detailsUrl"),
                detail: None,
                required,
                run: text_of(c, "id"),
            })
        }
        "StatusContext" => Some(PullCheck {
            name: string(c, "context"),
            state: match string(c, "state").as_str() {
                "SUCCESS" => PullCheckState::Passing,
                "PENDING" | "EXPECTED" => PullCheckState::Pending,
                _ => PullCheckState::Failing,
            },
            url: text_of(c, "targetUrl"),
            detail: text_of(c, "description"),
            required,
            // A status has no steps of its own; an Azure Pipelines build it
            // links to has.
            run: text_of(c, "targetUrl").filter(|u| AzureBuild::parse(u).is_some()),
        }),
        _ => None,
    }
}

/// How a check run or one of its steps went, by its `status` and
/// `conclusion`.
fn github_check_state(c: &Value) -> PullCheckState {
    if string(c, "status") != "COMPLETED" {
        return PullCheckState::Pending;
    }
    match string(c, "conclusion").as_str() {
        "SUCCESS" => PullCheckState::Passing,
        "SKIPPED" => PullCheckState::Skipped,
        "NEUTRAL" | "STALE" | "CANCELLED" => PullCheckState::Neutral,
        _ => PullCheckState::Failing,
    }
}

/// The run, where its details are, which for an Azure Pipelines build is
/// where its steps are, and its name.
fn parse_github_check_run(data: &Value) -> Result<(PullCheckRun, Option<String>, String), String> {
    let run = data
        .get("node")
        .filter(|n| n.get("status").is_some())
        .ok_or("github has no such check run")?;
    let steps = run
        .get("steps")
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .map(|s| PullCheckStep {
                    number: u32_of(s, "number").unwrap_or(0),
                    name: string(s, "name"),
                    state: github_check_state(s),
                    started: text_of(s, "startedAt"),
                    completed: text_of(s, "completedAt"),
                })
                .collect()
        })
        .unwrap_or_default();
    let found = PullCheckRun {
        state: github_check_state(run),
        started: text_of(run, "startedAt"),
        completed: text_of(run, "completedAt"),
        summary: text_of(run, "summary"),
        steps,
        note: None,
    };
    Ok((found, text_of(run, "detailsUrl"), string(run, "name")))
}

/// GitHub's comparison of the two commits, as a list of files.
fn parse_github_files(
    compare: &Value,
    repo: &str,
    changed: Option<u64>,
) -> Result<PullFiles, String> {
    let base = compare
        .get("merge_base_commit")
        .map(|c| string(c, "sha"))
        .filter(|s| is_sha(s))
        .ok_or("github did not say where the branch left its base")?;
    let head = compare
        .get("commits")
        .and_then(Value::as_array)
        .and_then(|c| c.last())
        .map(|c| string(c, "sha"))
        .filter(|s| is_sha(s))
        .ok_or("github did not say which commit the branch is at")?;
    let files = github_files(compare);
    Ok(PullFiles {
        repo: repo.to_string(),
        truncated: changed.is_some_and(|c| c > files.len() as u64),
        base,
        head,
        files,
    })
}

/// The `files` of a comparison or a commit, which GitHub lists alike.
fn github_files(of: &Value) -> Vec<PullFile> {
    of.get("files")
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(|f| {
                    let path = text_of(f, "filename")?;
                    let change = match string(f, "status").as_str() {
                        "added" => Change::Added,
                        "removed" => Change::Deleted,
                        "renamed" => Change::Renamed,
                        "unchanged" => return None,
                        _ => Change::Modified,
                    };
                    Some(PullFile {
                        old_path: text_of(f, "previous_filename")
                            .filter(|_| change == Change::Renamed),
                        path,
                        change,
                        additions: u32_of(f, "additions"),
                        deletions: u32_of(f, "deletions"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// How many files of one commit GitHub lists in one answer; the rest are on
/// further pages.
const GITHUB_COMMIT_FILES: usize = 300;

/// `GET /repos/{repo}/commits/{sha}`: what one commit changes, measured from
/// its first parent, as GitHub's page of it is.
fn parse_github_commit_files(commit: &Value, repo: &str) -> Result<PullFiles, String> {
    let head = text_of(commit, "sha")
        .filter(|s| is_sha(s))
        .ok_or("github did not say which commit that is")?;
    let files = github_files(commit);
    Ok(PullFiles {
        repo: repo.to_string(),
        base: github_parent(commit).unwrap_or_else(|| EMPTY_TREE.to_string()),
        head,
        truncated: files.len() >= GITHUB_COMMIT_FILES,
        files,
    })
}

/// A commit's first parent, as `GET /repos/{repo}/commits/{sha}` names it.
fn github_parent(commit: &Value) -> Option<String> {
    commit
        .get("parents")
        .and_then(Value::as_array)
        .and_then(|p| p.first())
        .map(|p| string(p, "sha"))
        .filter(|s| is_sha(s))
}

/// What a first commit is measured from: git's tree of nothing. Every file
/// it has is added, so nothing is read from this side.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

// ---------------------------------------------------------- Azure DevOps

/// An Azure Pipelines build, by the address of its page:
/// `https://dev.azure.com/{org}/{project}/_build/results?buildId=7`, or the
/// same under `{org}.visualstudio.com`, with `jobId` (or `j`) when it is one
/// of its jobs and `s` when it is one of its stages.
#[derive(Debug, Default, PartialEq, Eq)]
struct AzureBuild {
    org: String,
    /// As the address has it, percent-encoded, since it goes back into one.
    project: String,
    build: u64,
    job: Option<String>,
    stage: Option<String>,
    /// One of its jobs by name, when the address names none: what the Azure
    /// Pipelines app's check run for a job calls it, its stage's name and
    /// its own (`Build linux-x64 release`).
    job_name: Option<String>,
}

impl AzureBuild {
    fn parse(url: &str) -> Option<AzureBuild> {
        let rest = url.strip_prefix("https://")?;
        let (host, rest) = rest.split_once('/')?;
        let host = host.to_ascii_lowercase();
        let (org, rest) = match host.strip_suffix(".visualstudio.com") {
            Some(org) => (org.to_string(), rest),
            None if host == "dev.azure.com" => {
                let (org, rest) = rest.split_once('/')?;
                (org.to_string(), rest)
            }
            None => return None,
        };
        let (project, rest) = rest.split_once('/')?;
        let (path, query) = rest.split_once('?')?;
        if path.trim_end_matches('/') != "_build/results" {
            return None;
        }
        let name_ok = |s: &str, extra: &[u8]| {
            !s.is_empty()
                && s.len() <= 256
                && s.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || extra.contains(&b)
                })
        };
        if !name_ok(&org, b"") || !name_ok(project, b".~%") {
            return None;
        }
        let param = |names: &[&str]| {
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| names.contains(k))
                .map(|(_, v)| v.to_string())
        };
        let build = param(&["buildId"]).filter(|b| is_number(b))?.parse().ok()?;
        Some(AzureBuild {
            org,
            project: project.to_string(),
            build,
            job: param(&["jobId", "j"]).filter(|j| is_guid(j)),
            stage: param(&["s", "stageId"]).filter(|s| is_guid(s)),
            job_name: None,
        })
    }
}

/// An Azure Pipelines build's steps, into `found`: a job's tasks, or the
/// jobs of a stage or of the whole build. Read with an Azure DevOps tracker
/// for its organisation, and the token goes to that organisation and nowhere
/// else. Without one it is asked for with no token, which a public project
/// answers; when that fails too, or it cannot be read, `found` says why
/// instead.
/// `own_state` takes the run's state from the timeline too, for a status,
/// which says little about itself.
fn azure_build_steps(
    found: &mut PullCheckRun,
    build: &AzureBuild,
    others: &[Stored],
    own_state: bool,
) {
    azure_build_steps_with(found, build, others, own_state, |url, auth| {
        get(url, auth, &[])
    });
}

/// [`azure_build_steps`], reading with `read(url, auth)`.
fn azure_build_steps_with(
    found: &mut PullCheckRun,
    build: &AzureBuild,
    others: &[Stored],
    own_state: bool,
    read: impl Fn(&str, &str) -> Result<Value, String>,
) {
    let tracker = others.iter().find(|t| {
        t.source.kind == Kind::AzureDevOps
            && t.source
                .org
                .as_deref()
                .is_some_and(|o| o.eq_ignore_ascii_case(&build.org))
            && t.token.as_deref().is_some_and(|t| !t.trim().is_empty())
    });
    let url = format!(
        "https://dev.azure.com/{}/{}/_apis/build/builds/{}/timeline?api-version=7.1",
        build.org, build.project, build.build
    );
    let auth = tracker
        .and_then(|t| t.token.as_deref())
        .map(azure_auth)
        .unwrap_or_default();
    let read = read(&url, &auth);
    if tracker.is_none() && read.is_err() {
        found.note = Some(format!(
            "Its steps are in Azure DevOps. Add the {} organisation as a tracker to see them here.",
            build.org
        ));
        return;
    }
    match read.and_then(|t| azure_timeline_steps(&t, build)) {
        Ok((state, started, completed, steps)) => {
            if own_state {
                found.state = state;
                found.started = started;
                found.completed = completed;
            }
            found.steps = steps;
        }
        Err(e) => {
            found.note = Some(format!(
                "Its steps could not be read from Azure DevOps: {e}"
            ))
        }
    }
}

type AzureTimeline = (
    PullCheckState,
    Option<String>,
    Option<String>,
    Vec<PullCheckStep>,
);

/// A build's timeline as steps: the tasks of `build.job`, or else the jobs
/// under `build.stage` or the whole build, in the order the build runs them.
fn azure_timeline_steps(timeline: &Value, build: &AzureBuild) -> Result<AzureTimeline, String> {
    let records = timeline
        .get("records")
        .and_then(Value::as_array)
        .ok_or("azure devops sent no timeline for the build")?;
    let by_id: BTreeMap<String, &Value> = records
        .iter()
        .map(|r| (string(r, "id").to_ascii_lowercase(), r))
        .collect();
    let parent = |r: &Value| {
        by_id
            .get(&string(r, "parentId").to_ascii_lowercase())
            .copied()
    };
    // Its place in the build: each ancestor's `order`, outermost first.
    let place = |r: &Value| {
        let mut orders = vec![r.get("order").and_then(Value::as_i64).unwrap_or(0)];
        let mut at = parent(r);
        while let Some(p) = at {
            orders.push(p.get("order").and_then(Value::as_i64).unwrap_or(0));
            at = parent(p);
        }
        orders.reverse();
        orders
    };
    let under = |r: &Value, id: &str| {
        let mut at = parent(r);
        while let Some(p) = at {
            if string(p, "id").eq_ignore_ascii_case(id) {
                return true;
            }
            at = parent(p);
        }
        false
    };
    let of_type = |t: &'static str| records.iter().filter(move |r| string(r, "type") == t);
    let ancestor = |r: &Value, of: &str| {
        let mut at = parent(r);
        while let Some(p) = at {
            if string(p, "type") == of {
                return Some(string(p, "name"));
            }
            at = parent(p);
        }
        None
    };
    // A job named the way its check run names it: by itself, or after its
    // stage or its phase, with Azure DevOps' stray spaces taken out.
    let named = build.job_name.as_deref().and_then(|wanted| {
        let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let wanted = squeeze(wanted);
        of_type("Job").find(|j| {
            let own = squeeze(&string(j, "name"));
            own == wanted
                || ["Stage", "Phase"].iter().any(|of| {
                    ancestor(j, of).is_some_and(|a| squeeze(&format!("{a} {own}")) == wanted)
                })
        })
    });
    let job = build.job.clone().or_else(|| named.map(|j| string(j, "id")));
    let (whole, mut parts): (Option<&Value>, Vec<&Value>) = match (&job, &build.stage) {
        (Some(job), _) => {
            let whole = by_id
                .get(&job.to_ascii_lowercase())
                .copied()
                .ok_or("azure devops has no such job in the build")?;
            (
                Some(whole),
                of_type("Task").filter(|r| under(r, job)).collect(),
            )
        }
        (None, Some(stage)) => (
            by_id.get(&stage.to_ascii_lowercase()).copied(),
            of_type("Job").filter(|r| under(r, stage)).collect(),
        ),
        (None, None) => (None, of_type("Job").collect()),
    };
    parts.sort_by_key(|r| place(r));
    // Jobs from more than one stage are named after theirs, as Azure DevOps
    // names them on the build's page.
    let stages = job.is_none() && build.stage.is_none() && of_type("Stage").count() > 1;
    let steps: Vec<PullCheckStep> = parts
        .iter()
        .enumerate()
        .map(|(i, r)| PullCheckStep {
            number: i as u32 + 1,
            name: match ancestor(r, "Stage").filter(|s| stages && !s.is_empty()) {
                Some(stage) => format!("{stage} / {}", string(r, "name").trim()),
                None => string(r, "name").trim().to_string(),
            },
            state: azure_record_state(r),
            started: text_of(r, "startTime"),
            completed: text_of(r, "finishTime"),
        })
        .collect();
    let (state, started, completed) = match whole {
        Some(w) => (
            azure_record_state(w),
            text_of(w, "startTime"),
            text_of(w, "finishTime"),
        ),
        None => {
            let states: Vec<_> = steps.iter().map(|s| s.state).collect();
            let state = if states.contains(&PullCheckState::Pending) {
                PullCheckState::Pending
            } else if states.contains(&PullCheckState::Failing) {
                PullCheckState::Failing
            } else if states.contains(&PullCheckState::Passing) {
                PullCheckState::Passing
            } else {
                PullCheckState::Neutral
            };
            let started = steps.iter().filter_map(|s| s.started.clone()).min();
            let completed = (state != PullCheckState::Pending)
                .then(|| steps.iter().filter_map(|s| s.completed.clone()).max())
                .flatten();
            (state, started, completed)
        }
    };
    Ok((state, started, completed, steps))
}

/// How one of a timeline's records went, by its `state` and `result`.
fn azure_record_state(r: &Value) -> PullCheckState {
    if string(r, "state") != "completed" {
        return PullCheckState::Pending;
    }
    match string(r, "result").as_str() {
        "succeeded" | "succeededWithIssues" => PullCheckState::Passing,
        "skipped" => PullCheckState::Skipped,
        "canceled" | "abandoned" => PullCheckState::Neutral,
        _ => PullCheckState::Failing,
    }
}

/// Where one pull request lives on Azure DevOps: the organisation and project
/// the tracker names, and the repository and project ids its own record
/// gives, which is what the per-repository requests are addressed by.
struct AzureAt {
    org: String,
    project: String,
    project_id: String,
    repo: String,
}

impl AzureAt {
    fn of(source: &Source, pr: &Value) -> Result<AzureAt, String> {
        let repository = pr
            .get("repository")
            .ok_or("azure devops did not say which repository")?;
        let repo = string(repository, "id");
        if !is_guid(&repo) {
            return Err("azure devops did not say which repository".into());
        }
        let project_id = repository
            .get("project")
            .map(|p| string(p, "id"))
            .filter(|p| is_guid(p))
            .unwrap_or_default();
        Ok(AzureAt {
            org: source.org.clone().unwrap_or_default(),
            project: source.project.clone().unwrap_or_default(),
            project_id,
            repo,
        })
    }

    /// `…/pullRequests/{id}/{what}`, with `extra` query parameters after the
    /// API version.
    fn pull_url(&self, id: &str, what: &str, extra: &str) -> String {
        format!(
            "https://dev.azure.com/{}/{}/_apis/git/repositories/{}/pullRequests/{id}/{what}?api-version=7.1{extra}",
            self.org, self.project, self.repo
        )
    }

    /// The pull request's own record, under its repository, which is what
    /// a change to it is sent to.
    fn record_url(&self, id: &str) -> String {
        format!(
            "https://dev.azure.com/{}/{}/_apis/git/repositories/{}/pullRequests/{id}?api-version=7.1",
            self.org, self.project, self.repo
        )
    }

    /// The branch policies' verdicts on this pull request: builds, required
    /// reviewers, linked work items. Addressed by an artifact id that names
    /// the project by its id.
    fn evaluations_url(&self, id: &str) -> String {
        let artifact = format!("vstfs:///CodeReview/CodeReviewId/{}/{id}", self.project_id);
        format!(
            "https://dev.azure.com/{}/{}/_apis/policy/evaluations?artifactId={}&api-version=7.1-preview.1",
            self.org,
            self.project,
            super::urlencode(&artifact)
        )
    }

    /// `…/commits/{sha}{what}`, with `extra` query parameters after the API
    /// version.
    fn commit_url(&self, sha: &str, what: &str, extra: &str) -> String {
        format!(
            "https://dev.azure.com/{}/{}/_apis/git/repositories/{}/commits/{sha}{what}?api-version=7.1{extra}",
            self.org, self.project, self.repo
        )
    }

    /// What changed from `base` to `target`, measured from where they meet.
    fn diff_url(&self, base: &str, target: &str) -> String {
        format!(
            "https://dev.azure.com/{}/{}/_apis/git/repositories/{}/diffs/commits?baseVersion={base}&baseVersionType=commit&targetVersion={target}&targetVersionType=commit&diffCommonCommit=true&$top={AZURE_COMMIT_FILES}&api-version=7.1",
            self.org, self.project, self.repo
        )
    }

    fn item_url(&self, path: &str, commit: &str) -> String {
        format!(
            "https://dev.azure.com/{}/{}/_apis/git/repositories/{}/items?path={}&versionDescriptor.version={commit}&versionDescriptor.versionType=commit&includeContent=true&$format=json&api-version=7.1",
            self.org,
            self.project,
            self.repo,
            super::urlencode(path)
        )
    }
}

/// The pull request's own record, by its number. Asked of the project rather
/// than a repository, because the sidebar knows the number and the
/// repository's name, and every other request wants the repository's id.
fn azure_pull(source: &Source, auth: &str, id: &str) -> Result<Value, String> {
    let org = source.org.as_deref().unwrap_or_default();
    let project = source.project.as_deref().unwrap_or_default();
    get(
        &format!(
            "https://dev.azure.com/{org}/{project}/_apis/git/pullrequests/{id}?api-version=7.1"
        ),
        auth,
        &[],
    )
    .map_err(|e| super::pulls::azure_refusal(&e))
}

fn azure_comment(
    at: &AzureAt,
    auth: &str,
    id: &str,
    body: &str,
    thread: Option<&str>,
) -> Result<(), String> {
    match thread {
        // Under the thread's first comment, which is what Azure DevOps' own
        // reply box does.
        Some(t) => send(
            "POST",
            &at.pull_url(id, &format!("threads/{t}/comments"), ""),
            auth,
            Some(&json!({ "content": body, "parentCommentId": 1, "commentType": 1 })),
        )?,
        None => send(
            "POST",
            &at.pull_url(id, "threads", ""),
            auth,
            Some(&json!({
                "comments": [{ "content": body, "parentCommentId": 0, "commentType": 1 }],
                "status": 1,
            })),
        )?,
    };
    Ok(())
}

/// The commit Azure DevOps last test-merged, which completing it names.
fn azure_head(pr: &Value) -> Option<String> {
    pr.get("lastMergeSourceCommit")
        .map(|c| string(c, "commitId"))
        .filter(|c| is_sha(c))
}

fn azure_completion(how: PullMerge, delete_branch: bool) -> Value {
    json!({
        "mergeStrategy": match how {
            PullMerge::Merge => "noFastForward",
            PullMerge::Squash => "squash",
            PullMerge::Rebase => "rebase",
            PullMerge::RebaseMerge => "rebaseMerge",
        },
        "deleteSourceBranch": delete_branch,
    })
}

/// "Limit merge types", the branch policy that says which of the four a pull
/// request into its branch may use.
const AZURE_MERGE_POLICY: &str = "fa4e907d-c16b-4a4c-9dfa-4916e5d171ab";

/// How an open pull request can complete: what the branch's merge strategy
/// policy allows, all four when there is none, and the auto-complete set on
/// it.
fn azure_merging(
    pr: &Value,
    evaluations: Option<&Value>,
    draft: bool,
    me: &AzureMe,
) -> PullMerging {
    let all = vec![
        PullMerge::Merge,
        PullMerge::Squash,
        PullMerge::Rebase,
        PullMerge::RebaseMerge,
    ];
    let policy = evaluations
        .and_then(|e| e.get("value"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("configuration"))
        .filter(|c| c.get("isEnabled").and_then(Value::as_bool) != Some(false))
        .find(|c| {
            c.get("type")
                .is_some_and(|t| string(t, "id").eq_ignore_ascii_case(AZURE_MERGE_POLICY))
        })
        .and_then(|c| c.get("settings"));
    let methods = match policy {
        Some(settings) => {
            let on = |key: &str| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
            let allowed: Vec<PullMerge> = [
                (PullMerge::Merge, "allowNoFastForward"),
                (PullMerge::Squash, "allowSquash"),
                (PullMerge::Rebase, "allowRebase"),
                (PullMerge::RebaseMerge, "allowRebaseMerge"),
            ]
            .into_iter()
            .filter(|(_, key)| on(key))
            .map(|(m, _)| m)
            .collect();
            if !allowed.is_empty() {
                allowed
            } else if on("useSquashMerge") {
                // The policy's older shape: squash, or anything.
                vec![PullMerge::Squash]
            } else {
                all
            }
        }
        None => all,
    };
    let options = pr.get("completionOptions").unwrap_or(&Value::Null);
    let auto = pr
        .get("autoCompleteSetBy")
        .filter(|by| !by.is_null())
        .map(|by| PullAutoMerge {
            by: azure_person(by, me),
            method: match azure_enum(options, "mergeStrategy") {
                (s, _) if s == "nofastforward" => Some(PullMerge::Merge),
                (s, _) if s == "squash" => Some(PullMerge::Squash),
                (s, _) if s == "rebase" => Some(PullMerge::Rebase),
                (s, _) if s == "rebasemerge" => Some(PullMerge::RebaseMerge),
                (_, Some(1)) => Some(PullMerge::Merge),
                (_, Some(2)) => Some(PullMerge::Squash),
                (_, Some(3)) => Some(PullMerge::Rebase),
                (_, Some(4)) => Some(PullMerge::RebaseMerge),
                _ => None,
            },
            delete_branch: options
                .get("deleteSourceBranch")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
    PullMerging {
        methods,
        auto,
        can_auto: !draft,
        deletes_branch: None,
        head: azure_head(pr),
        stack: None,
    }
}

/// The commit the branch was at when you voted at `voted`: the last push
/// made before it, out of `GET …/iterations`, which lists them oldest first.
fn azure_reviewed(iterations: &Value, voted: &str) -> Option<String> {
    iterations
        .get("value")
        .and_then(Value::as_array)?
        .iter()
        // RFC 3339 in UTC, so the text sorts as the time does.
        .filter(|i| text_of(i, "createdDate").is_some_and(|at| at.as_str() <= voted))
        .filter_map(|i| i.get("sourceRefCommit").map(|c| string(c, "commitId")))
        .rfind(|c| is_sha(c))
}

fn azure_verdict(vote: i64) -> PullVerdict {
    match vote {
        v if v >= 10 => PullVerdict::Approved,
        v if v > 0 => PullVerdict::Suggestions,
        0 => PullVerdict::Pending,
        v if v > -10 => PullVerdict::Waiting,
        _ => PullVerdict::Rejected,
    }
}

fn azure_person(identity: &Value, me: &AzureMe) -> Option<Person> {
    let name = text_of(identity, "displayName")?;
    // The profile's own picture where the identity links one, and the older
    // address every identity has otherwise. Either takes the token.
    let avatar = identity
        .get("_links")
        .and_then(|l| l.get("avatar"))
        .and_then(|a| text_of(a, "href"))
        .or_else(|| text_of(identity, "imageUrl"))
        .filter(|u| u.starts_with("https://"));
    Some(Person {
        name,
        me: me.is(identity),
        avatar,
    })
}

/// A field Azure DevOps answers with as a name over REST and as a number from
/// the SDKs that wrap it, as both: `("active", 1)`.
fn azure_enum(v: &Value, key: &str) -> (String, Option<i64>) {
    match v.get(key) {
        Some(Value::String(s)) => (s.to_ascii_lowercase(), None),
        Some(Value::Number(n)) => (String::new(), n.as_i64()),
        _ => (String::new(), None),
    }
}

fn parse_azure(
    pr: &Value,
    threads: &Value,
    statuses: Option<&Value>,
    evaluations: Option<&Value>,
    source: &Source,
    me: &AzureMe,
) -> Result<PullDetail, String> {
    let id = pr
        .get("pullRequestId")
        .and_then(Value::as_u64)
        .ok_or("azure devops did not number the pull request")?;
    let repository = pr.get("repository").unwrap_or(&Value::Null);
    let repo = string(repository, "name");
    let repo_url = text_of(repository, "webUrl").unwrap_or_else(|| {
        format!(
            "https://dev.azure.com/{}/{}/_git/{repo}",
            source.org.as_deref().unwrap_or_default(),
            source.project.as_deref().unwrap_or_default()
        )
    });
    let state = match azure_enum(pr, "status") {
        (s, _) if s == "completed" => PullState::Merged,
        (_, Some(3)) => PullState::Merged,
        (s, _) if s == "abandoned" => PullState::Closed,
        (_, Some(2)) => PullState::Closed,
        _ => PullState::Open,
    };
    let conflicts = match pr.get("mergeStatus") {
        Some(Value::String(s)) => s == "conflicts",
        Some(Value::Number(n)) => n.as_u64() == Some(2),
        _ => false,
    };
    let refs = |key: &str| {
        let name = string(pr, key);
        name.strip_prefix("refs/heads/")
            .map(str::to_string)
            .unwrap_or(name)
    };
    let author = pr.get("createdBy").and_then(|c| azure_person(c, me));
    let mine = author.as_ref().is_some_and(|a| a.me);

    let mut my_vote = None;
    let reviewers = pr
        .get("reviewers")
        .and_then(Value::as_array)
        .map(|rs| {
            rs.iter()
                .filter_map(|r| {
                    let who = azure_person(r, me)?;
                    let verdict = azure_verdict(r.get("vote").and_then(Value::as_i64).unwrap_or(0));
                    if who.me {
                        my_vote = Some(verdict);
                    }
                    Some(PullReviewer {
                        who,
                        verdict,
                        required: r
                            .get("isRequired")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        group: r
                            .get("isContainer")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut conversation = Vec::new();
    for t in threads
        .get("value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if t.get("isDeleted").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        if let Some(entry) = azure_thread(t, me) {
            conversation.push(entry);
        }
    }
    conversation.sort_by(|a, b| a.at.cmp(&b.at));

    let mut checks: Vec<PullCheck> = Vec::new();
    if let Some(evaluations) = evaluations {
        checks.extend(azure_evaluations(evaluations, source));
    }
    if let Some(statuses) = statuses {
        checks.extend(azure_statuses(statuses));
    }

    let open = state == PullState::Open;
    let draft = pr.get("isDraft").and_then(Value::as_bool).unwrap_or(false);
    Ok(PullDetail {
        tracker: source.name.clone(),
        kind: Kind::AzureDevOps,
        id: id.to_string(),
        key: format!("!{id}"),
        url: format!("{repo_url}/pullrequest/{id}"),
        repo,
        title: string(pr, "title"),
        state,
        draft,
        conflicts,
        fork: pr.get("forkSource").is_some_and(|f| !f.is_null()),
        author,
        branch: refs("sourceRefName"),
        base: refs("targetRefName"),
        created: text_of(pr, "creationDate"),
        updated: text_of(pr, "closedDate"),
        body: pictures::html_images(&string(pr, "description")),
        additions: None,
        deletions: None,
        changed_files: None,
        checks,
        reviewers,
        conversation,
        older: 0,
        offers: if open {
            vec![
                PullVerdict::Approved,
                PullVerdict::Suggestions,
                PullVerdict::Waiting,
                PullVerdict::Rejected,
                PullVerdict::Pending,
            ]
        } else {
            Vec::new()
        },
        my_vote,
        reviewed: None,
        mine,
        merging: open.then(|| azure_merging(pr, evaluations, draft, me)),
        warnings: Vec::new(),
    })
}

/// One thread, as an entry in the conversation, or `None` for the notices
/// Azure DevOps keeps there: a reviewer added, a branch updated. A vote is
/// kept, as the review it is.
fn azure_thread(t: &Value, me: &AzureMe) -> Option<PullThread> {
    let comments: Vec<&Value> = t
        .get("comments")
        .and_then(Value::as_array)?
        .iter()
        .filter(|c| !c.get("isDeleted").and_then(Value::as_bool).unwrap_or(false))
        .collect();
    let system = |c: &Value| match azure_enum(c, "commentType") {
        (s, _) if s == "system" => true,
        (_, Some(3)) => true,
        _ => false,
    };
    let at = text_of(t, "publishedDate");
    let kind = t
        .get("properties")
        .and_then(|p| p.get("CodeReviewThreadType"))
        .and_then(|k| k.get("$value"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if kind == "VoteUpdate" {
        let vote = t
            .get("properties")
            .and_then(|p| p.get("CodeReviewVoteResult"))
            .and_then(|v| v.get("$value"))
            .and_then(|v| match v {
                Value::String(s) => s.parse::<i64>().ok(),
                other => other.as_i64(),
            })?;
        // The voter is in the thread's identities, by the number the
        // property names; the comment's own author is the service.
        let voter = t
            .get("properties")
            .and_then(|p| p.get("CodeReviewVotedByIdentity"))
            .and_then(|v| v.get("$value"))
            .and_then(Value::as_str)
            .and_then(|n| t.get("identities").and_then(|i| i.get(n)))
            .and_then(|i| azure_person(i, me));
        return Some(PullThread {
            id: String::new(),
            path: None,
            line: None,
            resolved: false,
            outdated: false,
            verdict: Some(azure_verdict(vote)),
            author: voter,
            at,
            comments: Vec::new(),
            can_reply: false,
            resolve: None,
        });
    }
    let id = t.get("id").and_then(Value::as_u64)?.to_string();
    let comments: Vec<PullComment> = comments
        .into_iter()
        .filter(|c| !system(c))
        .map(|c| {
            let author = c.get("author").and_then(|a| azure_person(a, me));
            let mine = author.as_ref().is_some_and(|a| a.me);
            let created = text_of(c, "publishedDate");
            PullComment {
                id: c
                    .get("id")
                    .and_then(Value::as_u64)
                    .map(|n| format!("{id}/{n}"))
                    .unwrap_or_default(),
                author,
                body: pictures::html_images(&string(c, "content")),
                // To the second: the two are written with different
                // fractions of one when nothing was changed.
                edited: text_of(c, "lastContentUpdatedDate")
                    .filter(|e| created.as_ref().is_none_or(|c| e.get(..19) != c.get(..19))),
                created,
                written: mine.then(|| string(c, "content")),
                deletable: mine,
            }
        })
        .collect();
    if comments.is_empty() {
        return None;
    }
    let context = t
        .get("threadContext")
        .filter(|c| !c.is_null())
        .or_else(|| t.get("pullRequestThreadContext").filter(|c| !c.is_null()));
    let path = context.and_then(|c| text_of(c, "filePath"));
    let line = context.and_then(|c| {
        c.get("rightFileStart")
            .filter(|s| !s.is_null())
            .or_else(|| c.get("leftFileStart").filter(|s| !s.is_null()))
            .and_then(|s| u32_of(s, "line"))
    });
    // `active` and `pending` are open; `fixed`, `wontFix`, `closed` and
    // `byDesign` are each a way of being done with it.
    let resolved = match azure_enum(t, "status") {
        (s, _) if !s.is_empty() => !matches!(s.as_str(), "active" | "pending" | "unknown"),
        (_, Some(n)) => (2..=5).contains(&n),
        _ => false,
    };
    Some(PullThread {
        resolve: Some(id.clone()),
        id,
        path,
        line,
        resolved,
        outdated: false,
        verdict: None,
        author: comments[0].author.clone(),
        at: comments[0].created.clone().or(at),
        comments,
        can_reply: true,
    })
}

/// The branch policies, as checks. A policy with nothing to say about this
/// pull request is left out rather than shown as skipped: a project's
/// policies cover every branch, and most of them are about other ones.
fn azure_evaluations(body: &Value, source: &Source) -> Vec<PullCheck> {
    body.get("value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let config = e.get("configuration")?;
            if config.get("isEnabled").and_then(Value::as_bool) == Some(false) {
                return None;
            }
            let kind = config
                .get("type")
                .map(|t| string(t, "displayName"))
                .unwrap_or_default();
            let named = config
                .get("settings")
                .map(|s| string(s, "displayName"))
                .filter(|n| !n.is_empty());
            let state = match string(e, "status").as_str() {
                "approved" => PullCheckState::Passing,
                "rejected" | "broken" => PullCheckState::Failing,
                "running" | "queued" => PullCheckState::Pending,
                _ => return None,
            };
            let build = e
                .get("context")
                .and_then(|c| c.get("buildId"))
                .and_then(Value::as_u64);
            Some(PullCheck {
                name: match named {
                    Some(n) if !kind.is_empty() && n != kind => format!("{kind} / {n}"),
                    Some(n) => n,
                    None => kind,
                },
                state,
                url: build.map(|b| {
                    format!(
                        "https://dev.azure.com/{}/{}/_build/results?buildId={b}",
                        source.org.as_deref().unwrap_or_default(),
                        source.project.as_deref().unwrap_or_default()
                    )
                }),
                detail: None,
                required: config
                    .get("isBlocking")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                run: None,
            })
        })
        .collect()
}

/// Statuses other services posted: one per push each, so only the newest of
/// each name is the one that stands.
fn azure_statuses(body: &Value) -> Vec<PullCheck> {
    let mut newest: Vec<(String, u64, PullCheck)> = Vec::new();
    for s in body
        .get("value")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(context) = s.get("context") else {
            continue;
        };
        let name = [string(context, "genre"), string(context, "name")]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        if name.is_empty() {
            continue;
        }
        let state = match azure_enum(s, "state") {
            (s, _) if s == "succeeded" => PullCheckState::Passing,
            (s, _) if s == "failed" || s == "error" => PullCheckState::Failing,
            (s, _) if s == "pending" => PullCheckState::Pending,
            (s, _) if s == "notapplicable" => PullCheckState::Skipped,
            (_, Some(2)) => PullCheckState::Passing,
            (_, Some(3) | Some(4)) => PullCheckState::Failing,
            (_, Some(1)) => PullCheckState::Pending,
            _ => PullCheckState::Neutral,
        };
        let id = s.get("id").and_then(Value::as_u64).unwrap_or(0);
        let check = PullCheck {
            name: name.clone(),
            state,
            url: text_of(s, "targetUrl"),
            detail: text_of(s, "description"),
            required: false,
            run: None,
        };
        match newest.iter_mut().find(|(n, _, _)| *n == name) {
            Some(entry) if entry.1 < id => *entry = (name, id, check),
            Some(_) => {}
            None => newest.push((name, id, check)),
        }
    }
    newest.into_iter().map(|(_, _, c)| c).collect()
}

/// The last push's changes, measured from where the branch left its base.
fn parse_azure_files(iteration: &Value, changes: &Value, repo: &str) -> Result<PullFiles, String> {
    let commit = |key: &str| {
        iteration
            .get(key)
            .map(|c| string(c, "commitId"))
            .filter(|s| is_sha(s))
    };
    let base = commit("commonRefCommit")
        .or_else(|| commit("targetRefCommit"))
        .ok_or("azure devops did not say where the branch left its base")?;
    let head = commit("sourceRefCommit")
        .ok_or("azure devops did not say which commit the branch is at")?;
    let entries = changes
        .get("changeEntries")
        .and_then(Value::as_array)
        .ok_or("azure devops did not list the changes")?;
    Ok(PullFiles {
        repo: repo.to_string(),
        base,
        head,
        files: azure_files(entries),
        truncated: changes.get("nextSkip").and_then(Value::as_u64).unwrap_or(0) > 0,
    })
}

/// A push's or a commit's changes, which Azure DevOps lists alike: files
/// only, as each changed.
fn azure_files(entries: &[Value]) -> Vec<PullFile> {
    entries
        .iter()
        .filter_map(|c| {
            let item = c.get("item")?;
            if item
                .get("isFolder")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || string(item, "gitObjectType") == "tree"
            {
                return None;
            }
            let path = text_of(item, "path")?;
            let (kind, flags) = azure_enum(c, "changeType");
            // A set of flags: `edit, rename` is both.
            let has =
                |word: &str, bit: i64| kind.contains(word) || flags.is_some_and(|f| f & bit != 0);
            let change = if has("delete", 16) {
                Change::Deleted
            } else if has("add", 1) {
                Change::Added
            } else if has("rename", 8) {
                Change::Renamed
            } else {
                Change::Modified
            };
            Some(PullFile {
                old_path: text_of(c, "originalPath")
                    .or_else(|| text_of(c, "sourceServerItem"))
                    .filter(|o| change == Change::Renamed && *o != path),
                path,
                change,
                additions: None,
                deletions: None,
            })
        })
        .collect()
}

/// How many of one commit's changes are asked of Azure DevOps at once.
const AZURE_COMMIT_FILES: usize = 2000;

/// `…/commits/{sha}` and `…/commits/{sha}/changes`: what one commit
/// changes, measured from its first parent.
fn parse_azure_commit_files(
    commit: &Value,
    changes: &Value,
    repo: &str,
) -> Result<PullFiles, String> {
    let head = text_of(commit, "commitId")
        .filter(|s| is_sha(s))
        .ok_or("azure devops did not say which commit that is")?;
    let entries = changes
        .get("changes")
        .and_then(Value::as_array)
        .ok_or("azure devops did not list the commit's changes")?;
    Ok(PullFiles {
        repo: repo.to_string(),
        base: azure_parent(commit).unwrap_or_else(|| EMPTY_TREE.to_string()),
        head,
        files: azure_files(entries),
        truncated: entries.len() >= AZURE_COMMIT_FILES,
    })
}

/// A commit's first parent, as `…/commits/{sha}` names it.
fn azure_parent(commit: &Value) -> Option<String> {
    commit
        .get("parents")
        .and_then(Value::as_array)
        .and_then(|p| p.first())
        .and_then(Value::as_str)
        .filter(|s| is_sha(s))
        .map(str::to_string)
}

/// `…/diffs/commits` from the commit before a run to its last: what the run
/// changes. Measured from where the two meet, which for a run on one branch
/// is the commit before it.
fn parse_azure_range(
    diff: &Value,
    before: &str,
    to: &str,
    repo: &str,
) -> Result<PullFiles, String> {
    let entries = diff
        .get("changes")
        .and_then(Value::as_array)
        .ok_or("azure devops did not list the commits' changes")?;
    let base = text_of(diff, "commonCommit")
        .filter(|s| is_sha(s))
        .unwrap_or_else(|| before.to_string());
    let head = text_of(diff, "targetCommit")
        .filter(|s| is_sha(s))
        .unwrap_or_else(|| to.to_string());
    Ok(PullFiles {
        repo: repo.to_string(),
        base,
        head,
        files: azure_files(entries),
        truncated: diff.get("allChangesIncluded").and_then(Value::as_bool) == Some(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn github_source() -> Source {
        Source {
            kind: Kind::GitHub,
            name: "github".into(),
            ..Default::default()
        }
    }

    fn azure_source() -> Source {
        Source {
            kind: Kind::AzureDevOps,
            name: "work".into(),
            org: Some("contoso".into()),
            project: Some("tools".into()),
            ..Default::default()
        }
    }

    fn me() -> AzureMe {
        AzureMe {
            id: "me-1".into(),
            account: Some("you@example.com".into()),
        }
    }

    /// GitHub's answer to [`GITHUB_PULL`], measured against real ones
    /// (`cli/cli#10513` for the threads, `cli/cli#14440` for an unseen team)
    /// and trimmed.
    const GITHUB_DETAIL: &str = r#"{
      "viewer": { "login": "tobias" },
      "repository": { "pullRequest": {
        "number": 61, "title": "Retry uploads", "url": "https://github.com/o/r/pull/61",
        "body": "Fixes the **retry**.", "state": "OPEN", "isDraft": false, "mergeable": "CONFLICTING",
        "createdAt": "2026-10-01T10:00:00Z", "updatedAt": "2026-10-03T10:00:00Z",
        "headRefName": "sam/retry", "baseRefName": "main", "isCrossRepository": false,
        "viewerDidAuthor": false, "additions": 40, "deletions": 3, "changedFiles": 2,
        "repository": { "nameWithOwner": "o/r" },
        "author": { "login": "sam", "name": "Sam Rivera", "avatarUrl": "https://avatars.githubusercontent.com/u/2?v=4" },
        "reviewRequests": { "nodes": [
          { "asCodeOwner": false, "requestedReviewer": { "__typename": "User", "login": "tobias", "name": null } },
          { "asCodeOwner": true, "requestedReviewer": null }
        ] },
        "latestReviews": { "nodes": [
          { "state": "CHANGES_REQUESTED", "author": { "login": "ada", "name": "Ada Lovelace" } },
          { "state": "COMMENTED", "author": { "login": "copilot-pull-request-reviewer" } }
        ] },
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
          { "__typename": "CheckRun", "id": "CR_kwDOtest", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE",
            "detailsUrl": "https://github.com/o/r/actions/runs/1/job/2", "isRequired": true,
            "checkSuite": { "workflowRun": { "workflow": { "name": "CI" } } } },
          { "__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": null,
            "detailsUrl": null, "isRequired": false, "checkSuite": { "workflowRun": null } },
          { "__typename": "StatusContext", "context": "netlify", "state": "SUCCESS",
            "targetUrl": "https://netlify.example/1", "description": "Deploy ready", "isRequired": false }
        ] } } } }] },
        "comments": { "totalCount": 1, "nodes": [
          { "databaseId": 900, "author": { "login": "tobias", "name": "Tobias" }, "body": "Looks close.", "createdAt": "2026-10-02T09:00:00Z",
            "lastEditedAt": "2026-10-02T09:05:00Z", "viewerCanUpdate": true, "viewerCanDelete": true }
        ] },
        "reviews": { "totalCount": 4, "nodes": [
          { "state": "COMMENTED", "body": "", "submittedAt": "2026-10-01T12:00:00Z", "author": { "login": "ada", "name": "Ada Lovelace" } },
          { "state": "COMMENTED", "body": "", "submittedAt": "2026-10-01T13:00:00Z", "commit": { "oid": "1111111111111111111111111111111111111111" }, "author": { "login": "tobias" } },
          { "state": "PENDING", "body": "", "commit": { "oid": "2222222222222222222222222222222222222222" }, "author": { "login": "tobias" } },
          { "databaseId": 77, "state": "CHANGES_REQUESTED", "body": "One thing first.", "submittedAt": "2026-10-02T12:00:00Z", "author": { "login": "ada", "name": "Ada Lovelace" } }
        ] },
        "reviewThreads": { "totalCount": 1, "nodes": [
          { "id": "PRRT_kwDOA", "isResolved": false, "isOutdated": true, "path": "src/upload.rs", "line": null, "originalLine": 42,
            "viewerCanReply": true, "viewerCanResolve": true, "viewerCanUnresolve": false,
            "comments": { "nodes": [
              { "databaseId": 1974078574, "author": { "login": "ada", "name": "Ada Lovelace" }, "body": "Why three?", "createdAt": "2026-10-01T12:00:00Z",
                "viewerCanUpdate": true, "viewerCanDelete": true },
              { "databaseId": 1974078575, "author": { "login": "sam", "name": "Sam Rivera" }, "body": "Measured.", "createdAt": "2026-10-01T13:00:00Z" }
            ] } }
        ] }
      } }
    }"#;

    fn github_detail() -> PullDetail {
        parse_github(
            &serde_json::from_str(GITHUB_DETAIL).unwrap(),
            &github_source(),
        )
        .unwrap()
    }

    #[test]
    fn a_github_pull_request_reads_its_state_and_sides() {
        let d = github_detail();
        assert_eq!(d.key, "#61");
        assert_eq!(d.repo, "o/r");
        assert_eq!(d.state, PullState::Open);
        assert!(d.conflicts);
        assert!(!d.fork);
        assert_eq!((d.branch.as_str(), d.base.as_str()), ("sam/retry", "main"));
        assert_eq!(
            d.author.as_ref().map(|a| a.name.as_str()),
            Some("Sam Rivera")
        );
        assert_eq!(
            d.author.as_ref().and_then(|a| a.avatar.as_deref()),
            Some("https://avatars.githubusercontent.com/u/2?v=4")
        );
        assert_eq!(
            (d.additions, d.deletions, d.changed_files),
            (Some(40), Some(3), Some(2))
        );
    }

    #[test]
    fn github_checks_are_named_after_their_workflow_and_say_how_they_went() {
        let d = github_detail();
        let names: Vec<_> = d
            .checks
            .iter()
            .map(|c| (c.name.as_str(), c.state))
            .collect();
        assert_eq!(
            names,
            [
                ("CI / test", PullCheckState::Failing),
                ("lint", PullCheckState::Pending),
                ("netlify", PullCheckState::Passing),
            ]
        );
        assert!(d.checks[0].required);
        assert_eq!(d.checks[2].detail.as_deref(), Some("Deploy ready"));
        let runs: Vec<_> = d.checks.iter().map(|c| c.run.as_deref()).collect();
        assert_eq!(runs, [Some("CR_kwDOtest"), None, None]);
    }

    #[test]
    fn a_github_check_run_is_its_steps_and_how_each_went() {
        let data = json!({ "node": {
            "status": "IN_PROGRESS", "conclusion": null,
            "startedAt": "2026-12-20T10:00:00Z", "completedAt": null, "summary": "",
            "steps": { "nodes": [
              { "number": 1, "name": "Set up job", "status": "COMPLETED", "conclusion": "SUCCESS",
                "startedAt": "2026-12-20T10:00:00Z", "completedAt": "2026-12-20T10:00:02Z" },
              { "number": 2, "name": "Run tests", "status": "IN_PROGRESS", "conclusion": null,
                "startedAt": "2026-12-20T10:00:02Z", "completedAt": null },
              { "number": 3, "name": "Upload", "status": "QUEUED", "conclusion": null,
                "startedAt": null, "completedAt": null }
            ] }
        } });
        let (run, _, _) = parse_github_check_run(&data).unwrap();
        assert_eq!(run.state, PullCheckState::Pending);
        assert_eq!(run.summary, None);
        let steps: Vec<_> = run
            .steps
            .iter()
            .map(|s| (s.number, s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            steps,
            [
                (1, "Set up job", PullCheckState::Passing),
                (2, "Run tests", PullCheckState::Pending),
                (3, "Upload", PullCheckState::Pending),
            ]
        );
        assert_eq!(
            run.steps[0].completed.as_deref(),
            Some("2026-12-20T10:00:02Z")
        );
        assert!(parse_github_check_run(&json!({ "node": null })).is_err());
    }

    #[test]
    fn an_azure_pipelines_link_names_its_build_and_perhaps_a_job() {
        let job = "3dc8fd7e-4368-5a92-293e-d53cefc8c4b3";
        assert_eq!(
            AzureBuild::parse(&format!(
                "https://dev.azure.com/contoso/My%20Project/_build/results?buildId=4711&view=logs&jobId={job}"
            )),
            Some(AzureBuild {
                org: "contoso".into(),
                project: "My%20Project".into(),
                build: 4711,
                job: Some(job.into()),
                ..Default::default()
            })
        );
        let old =
            AzureBuild::parse("https://contoso.visualstudio.com/tools/_build/results?buildId=9")
                .unwrap();
        assert_eq!(
            (old.org.as_str(), old.project.as_str(), old.build, old.job),
            ("contoso", "tools", 9, None)
        );
        for not in [
            "https://github.com/o/r/actions/runs/1/job/2",
            "https://dev.azure.com/contoso/tools/_build/results?view=logs",
            "https://dev.azure.com/contoso/tools/_git/repo?buildId=9",
            "http://dev.azure.com/contoso/tools/_build/results?buildId=9",
            "https://dev.azure.com/con/toso/tools/_build/results?buildId=9",
            "https://evil.example/dev.azure.com/contoso/tools/_build/results?buildId=9",
            "CR_kwDOtest",
        ] {
            assert_eq!(AzureBuild::parse(not), None, "{not}");
        }
    }

    fn azure_timeline() -> Value {
        json!({ "records": [
            { "id": "S1", "parentId": null, "type": "Stage", "name": "Build", "order": 1, "state": "completed", "result": "succeeded" },
            { "id": "S2", "parentId": null, "type": "Stage", "name": "Test", "order": 2, "state": "inProgress", "result": null },
            { "id": "P1", "parentId": "S1", "type": "Phase", "name": "p", "order": 1, "state": "completed", "result": "succeeded" },
            { "id": "P2", "parentId": "S2", "type": "Phase", "name": "p", "order": 1, "state": "inProgress", "result": null },
            { "id": "00000000-0000-0000-0000-00000000000a", "parentId": "P1", "type": "Job", "name": "linux", "order": 1,
              "state": "completed", "result": "succeeded", "startTime": "2026-12-20T10:00:00Z", "finishTime": "2026-12-20T10:01:00Z" },
            { "id": "J2", "parentId": "P2", "type": "Job", "name": "unit", "order": 1, "state": "inProgress", "result": null,
              "startTime": "2026-12-20T10:01:05Z", "finishTime": null },
            { "id": "T2", "parentId": "00000000-0000-0000-0000-00000000000a", "type": "Task", "name": "Build", "order": 3,
              "state": "completed", "result": "failed", "startTime": "2026-12-20T10:00:10Z", "finishTime": "2026-12-20T10:00:50Z" },
            { "id": "T1", "parentId": "00000000-0000-0000-0000-00000000000A", "type": "Task", "name": "Checkout", "order": 2,
              "state": "completed", "result": "succeeded", "startTime": "2026-12-20T10:00:02Z", "finishTime": "2026-12-20T10:00:10Z" },
            { "id": "T3", "parentId": "00000000-0000-0000-0000-00000000000a", "type": "Task", "name": "Publish", "order": 4,
              "state": "completed", "result": "skipped" },
            { "id": "T9", "parentId": "J2", "type": "Task", "name": "Test", "order": 1, "state": "inProgress", "result": null }
        ] })
    }

    #[test]
    fn an_azure_pipelines_job_is_its_tasks_in_order() {
        let build = AzureBuild {
            org: "contoso".into(),
            project: "tools".into(),
            build: 1,
            job: Some("00000000-0000-0000-0000-00000000000a".into()),
            ..Default::default()
        };
        let (state, started, _, steps) = azure_timeline_steps(&azure_timeline(), &build).unwrap();
        assert_eq!(state, PullCheckState::Passing);
        assert_eq!(started.as_deref(), Some("2026-12-20T10:00:00Z"));
        let got: Vec<_> = steps
            .iter()
            .map(|s| (s.number, s.name.as_str(), s.state))
            .collect();
        assert_eq!(
            got,
            [
                (1, "Checkout", PullCheckState::Passing),
                (2, "Build", PullCheckState::Failing),
                (3, "Publish", PullCheckState::Skipped),
            ]
        );
    }

    #[test]
    fn a_whole_azure_pipelines_build_is_its_jobs_named_by_stage() {
        let build = AzureBuild {
            org: "contoso".into(),
            project: "tools".into(),
            build: 1,
            ..Default::default()
        };
        let (state, _, completed, steps) = azure_timeline_steps(&azure_timeline(), &build).unwrap();
        assert_eq!(state, PullCheckState::Pending);
        assert_eq!(completed, None);
        let got: Vec<_> = steps.iter().map(|s| (s.name.as_str(), s.state)).collect();
        assert_eq!(
            got,
            [
                ("Build / linux", PullCheckState::Passing),
                ("Test / unit", PullCheckState::Pending)
            ]
        );
    }

    #[test]
    fn an_azure_pipelines_job_check_finds_its_job_by_its_stage_and_name() {
        let mut timeline = azure_timeline();
        // Azure DevOps leaves a space at the end of some jobs' names.
        timeline["records"][4]["name"] = json!("linux  ");
        for name in ["Build linux", "linux"] {
            let build = AzureBuild {
                job_name: Some(name.into()),
                ..Default::default()
            };
            let (_, _, _, steps) = azure_timeline_steps(&timeline, &build).unwrap();
            let got: Vec<_> = steps.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(got, ["Checkout", "Build", "Publish"], "{name}");
        }
        // A name that is no job's is the whole build.
        let build = AzureBuild {
            job_name: Some("Deploy prod".into()),
            ..Default::default()
        };
        let (_, _, _, steps) = azure_timeline_steps(&timeline, &build).unwrap();
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn an_azure_pipelines_build_without_its_tracker_says_how_to_see_it() {
        let build =
            AzureBuild::parse("https://dev.azure.com/contoso/tools/_build/results?buildId=1")
                .unwrap();
        let mut found = PullCheckRun {
            state: PullCheckState::Passing,
            started: None,
            completed: None,
            summary: None,
            steps: Vec::new(),
            note: None,
        };
        let elsewhere = Stored {
            source: Source {
                org: Some("fabrikam".into()),
                ..azure_source()
            },
            token: Some("t".into()),
        };
        let refused = |url: &str, auth: &str| {
            assert_eq!(
                url,
                "https://dev.azure.com/contoso/tools/_apis/build/builds/1/timeline?api-version=7.1"
            );
            assert_eq!(auth, "", "another organisation's token stays at home");
            Err("401".to_string())
        };
        azure_build_steps_with(
            &mut found,
            &build,
            std::slice::from_ref(&elsewhere),
            false,
            refused,
        );
        assert!(
            found
                .note
                .as_deref()
                .unwrap()
                .contains("contoso organisation")
        );
        assert_eq!(found.state, PullCheckState::Passing);

        // Its own organisation's tracker reads it, and a status takes the
        // build's state as its own.
        let mut found = PullCheckRun {
            note: None,
            ..found
        };
        let contoso = Stored {
            source: azure_source(),
            ..elsewhere
        };
        azure_build_steps_with(&mut found, &build, &[contoso], true, |_, auth| {
            assert_eq!(auth, azure_auth("t"));
            Ok(azure_timeline())
        });
        assert_eq!(
            (found.note, found.state, found.steps.len()),
            (None, PullCheckState::Pending, 2)
        );
    }

    #[test]
    fn a_status_linking_to_an_azure_build_can_be_opened() {
        let s = json!({ "__typename": "StatusContext", "context": "ci", "state": "SUCCESS",
            "targetUrl": "https://dev.azure.com/contoso/tools/_build/results?buildId=3", "isRequired": false });
        let c = github_check(&s).unwrap();
        assert_eq!(
            c.run.as_deref(),
            Some("https://dev.azure.com/contoso/tools/_build/results?buildId=3")
        );
    }

    #[test]
    fn github_reviewers_are_who_reviewed_and_who_is_still_asked() {
        let d = github_detail();
        let who: Vec<_> = d
            .reviewers
            .iter()
            .map(|r| (r.who.name.as_str(), r.verdict, r.group))
            .collect();
        assert_eq!(
            who,
            [
                ("Ada Lovelace", PullVerdict::ChangesRequested, false),
                (
                    "copilot-pull-request-reviewer",
                    PullVerdict::Commented,
                    false
                ),
                ("tobias", PullVerdict::Pending, false),
                // A team this token cannot see is still a review being waited on.
                ("a team", PullVerdict::Pending, true),
            ]
        );
        assert!(d.reviewers[2].who.me);
        assert_eq!(d.my_vote, Some(PullVerdict::Pending));
        assert_eq!(
            d.offers,
            [PullVerdict::Approved, PullVerdict::ChangesRequested]
        );
    }

    #[test]
    fn your_last_github_review_is_at_its_commit_and_one_being_written_is_not() {
        let d = github_detail();
        assert_eq!(
            d.reviewed.as_deref(),
            Some("1111111111111111111111111111111111111111")
        );
    }

    #[test]
    fn an_azure_vote_is_at_the_push_before_it() {
        let push = |at: &str, sha: char| json!({ "createdDate": at, "sourceRefCommit": { "commitId": sha.to_string().repeat(40) } });
        let iterations = json!({ "value": [
            push("2026-10-01T10:00:00Z", 'a'),
            push("2026-10-02T10:00:00Z", 'b'),
            push("2026-10-03T10:00:00Z", 'c'),
        ] });
        assert_eq!(
            azure_reviewed(&iterations, "2026-10-02T15:00:00Z"),
            Some("b".repeat(40))
        );
        assert_eq!(azure_reviewed(&iterations, "2026-09-30T00:00:00Z"), None);
    }

    #[test]
    fn the_github_conversation_is_in_time_order_without_empty_reviews() {
        let d = github_detail();
        let entries: Vec<_> = d
            .conversation
            .iter()
            .map(|t| {
                (
                    t.at.as_deref().unwrap_or(""),
                    t.path.as_deref(),
                    t.verdict,
                    t.comments.len(),
                )
            })
            .collect();
        assert_eq!(
            entries,
            [
                ("2026-10-01T12:00:00Z", Some("src/upload.rs"), None, 2),
                ("2026-10-02T09:00:00Z", None, None, 1),
                (
                    "2026-10-02T12:00:00Z",
                    None,
                    Some(PullVerdict::ChangesRequested),
                    1
                ),
            ]
        );
        let thread = &d.conversation[0];
        assert_eq!(
            thread.id, "1974078574",
            "a reply goes under the first comment"
        );
        assert_eq!(
            thread.line,
            Some(42),
            "an outdated thread keeps its original line"
        );
        assert!(thread.outdated && thread.can_reply && !thread.resolved);
        assert!(d.conversation[1].comments[0].author.as_ref().unwrap().me);
        // GitHub counts comments, reviews and comments on lines apart, so a
        // comment's id says which it is.
        let ids: Vec<&str> = d
            .conversation
            .iter()
            .flat_map(|t| t.comments.iter().map(|c| c.id.as_str()))
            .collect();
        assert_eq!(ids, ["t1974078574", "t1974078575", "c900", "r77"]);
    }

    #[test]
    fn only_your_own_github_comments_are_yours_to_change() {
        let d = github_detail();
        let thread = &d.conversation[0];
        assert_eq!(thread.resolve.as_deref(), Some("PRRT_kwDOA"));
        let ada = &thread.comments[0];
        assert!(
            ada.written.is_none() && !ada.deletable,
            "a maintainer may, but not from here"
        );
        let mine = &d.conversation[1].comments[0];
        assert_eq!(mine.written.as_deref(), Some("Looks close."));
        assert!(mine.deletable);
        assert_eq!(mine.edited.as_deref(), Some("2026-10-02T09:05:00Z"));
    }

    #[test]
    fn a_github_thread_is_resolvable_only_as_github_says() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        let t = &mut v["repository"]["pullRequest"]["reviewThreads"]["nodes"][0];
        t["isResolved"] = json!(true);
        let d = parse_github(&v, &github_source()).unwrap();
        assert_eq!(
            d.conversation[0].resolve, None,
            "resolving and reopening are each a permission"
        );
    }

    #[test]
    fn a_comment_id_is_read_as_its_forge_writes_it() {
        assert!(matches!(
            comment_id(Kind::GitHub, "c900"),
            Ok(CommentId::Issue("900"))
        ));
        assert!(matches!(
            comment_id(Kind::GitHub, "t1974078574"),
            Ok(CommentId::Line("1974078574"))
        ));
        assert!(matches!(
            comment_id(Kind::GitHub, "r77"),
            Ok(CommentId::Review("77"))
        ));
        assert!(matches!(
            comment_id(Kind::AzureDevOps, "111990/2"),
            Ok(CommentId::Thread("111990", "2"))
        ));
        for bad in ["", "c", "x900", "c9/0", "c../1", "é1"] {
            assert!(comment_id(Kind::GitHub, bad).is_err(), "{bad}");
        }
        for bad in ["", "111990", "111990/", "1/2/3", "../2"] {
            assert!(comment_id(Kind::AzureDevOps, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn your_own_github_pull_request_offers_no_review() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        v["repository"]["pullRequest"]["viewerDidAuthor"] = json!(true);
        let d = parse_github(&v, &github_source()).unwrap();
        assert!(d.mine);
        assert!(d.offers.is_empty(), "GitHub refuses a review of your own");
    }

    #[test]
    fn a_closed_github_pull_request_offers_no_review() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        v["repository"]["pullRequest"]["state"] = json!("MERGED");
        let d = parse_github(&v, &github_source()).unwrap();
        assert_eq!(d.state, PullState::Merged);
        assert!(d.offers.is_empty());
        assert!(d.merging.is_none());
    }

    #[test]
    fn a_github_stack_says_which_open_ones_merge_with_it() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        let plain = parse_github(&v, &github_source()).unwrap().merging.unwrap();
        assert_eq!(plain.stack, None);
        let entry = |position: u64, number: u64, state: &str| json!({ "position": position, "pullRequest": { "number": number, "state": state } });
        let p = &mut v["repository"]["pullRequest"];
        p["viewerCanEnableAutoMerge"] = json!(true);
        p["stackEntry"] = json!({ "position": 4 });
        p["stack"] = json!({ "entries": { "nodes": [
            entry(3, 12, "OPEN"), entry(1, 10, "MERGED"), entry(2, 11, "OPEN"),
            entry(4, 13, "OPEN"), entry(5, 14, "OPEN"),
        ] } });
        let m = parse_github(&v, &github_source()).unwrap().merging.unwrap();
        assert_eq!(m.stack, Some(vec![11, 12]));
        assert!(!m.can_auto, "GitHub refuses it for a stack");
        // The bottom one is in a stack too, and takes nothing with it.
        v["repository"]["pullRequest"]["stackEntry"]["position"] = json!(1);
        let m = parse_github(&v, &github_source()).unwrap().merging.unwrap();
        assert_eq!(m.stack, Some(vec![]));
    }

    #[test]
    fn a_stack_merges_only_what_the_window_said() {
        assert!(check_stack(&[], &[]).is_ok());
        assert!(check_stack(&[12], &[11, 12]).is_ok(), "one merged since");
        let refused = check_stack(&[11, 12], &[12]).unwrap_err();
        assert!(refused.contains("#11") && !refused.contains("#12"));
    }

    #[test]
    fn a_server_without_stacks_is_told_from_other_refusals() {
        assert!(github_pull_query().contains(GITHUB_STACK));
        assert!(no_stacks(
            "github: Field 'stack' doesn't exist on type 'PullRequest'"
        ));
        assert!(!no_stacks("github: Could not resolve to a Repository"));
    }

    #[test]
    fn a_merge_in_the_background_is_read_as_it_goes() {
        let said = |status: &str| {
            merge_settled(&json!({ "status": status, "details": { "message": "Not approved" } }))
        };
        assert_eq!(said("pending"), Ok(false));
        assert_eq!(said("merged"), Ok(true));
        assert_eq!(said("enqueued"), Ok(true));
        assert_eq!(said("failed"), Err("Not approved".into()));
        assert!(said("").is_err());
    }

    #[test]
    fn github_merges_the_ways_the_repository_allows_and_only_with_write_access() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        let p = &mut v["repository"]["pullRequest"];
        p["headRefOid"] = json!("cccccccccccccccccccccccccccccccccccccccc");
        p["viewerCanEnableAutoMerge"] = json!(true);
        p["repository"] = json!({
            "nameWithOwner": "o/r", "viewerPermission": "WRITE", "mergeCommitAllowed": false,
            "squashMergeAllowed": true, "rebaseMergeAllowed": true, "deleteBranchOnMerge": true
        });
        let m = parse_github(&v, &github_source()).unwrap().merging.unwrap();
        assert_eq!(m.methods, [PullMerge::Squash, PullMerge::Rebase]);
        assert!(m.can_auto);
        assert!(m.auto.is_none());
        assert_eq!(m.deletes_branch, Some(true));
        assert_eq!(
            m.head.as_deref(),
            Some("cccccccccccccccccccccccccccccccccccccccc")
        );

        v["repository"]["pullRequest"]["repository"]["viewerPermission"] = json!("READ");
        let m = parse_github(&v, &github_source()).unwrap().merging.unwrap();
        assert!(m.methods.is_empty(), "reading is not merging");
    }

    #[test]
    fn github_starts_on_the_way_its_own_merge_button_does() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        let repository = |default: &str| {
            json!({
                "nameWithOwner": "o/r", "viewerPermission": "WRITE", "mergeCommitAllowed": true,
                "squashMergeAllowed": true, "rebaseMergeAllowed": true,
                "viewerDefaultMergeMethod": default
            })
        };
        let methods = |v: &Value| {
            parse_github(v, &github_source())
                .unwrap()
                .merging
                .unwrap()
                .methods
        };

        v["repository"]["pullRequest"]["repository"] = repository("SQUASH");
        assert_eq!(
            methods(&v),
            [PullMerge::Squash, PullMerge::Merge, PullMerge::Rebase]
        );
        v["repository"]["pullRequest"]["repository"] = repository("REBASE");
        assert_eq!(
            methods(&v),
            [PullMerge::Rebase, PullMerge::Merge, PullMerge::Squash]
        );
        v["repository"]["pullRequest"]["repository"] = repository("MERGE");
        assert_eq!(
            methods(&v),
            [PullMerge::Merge, PullMerge::Squash, PullMerge::Rebase]
        );

        // A default the repository no longer allows is not offered.
        v["repository"]["pullRequest"]["repository"] = repository("SQUASH");
        v["repository"]["pullRequest"]["repository"]["squashMergeAllowed"] = json!(false);
        assert_eq!(methods(&v), [PullMerge::Merge, PullMerge::Rebase]);
    }

    #[test]
    fn github_says_who_set_a_pull_request_to_merge_itself() {
        let mut v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        v["repository"]["pullRequest"]["autoMergeRequest"] = json!({ "mergeMethod": "SQUASH", "enabledBy": { "login": "tobias", "name": "Tobias" } });
        let auto = parse_github(&v, &github_source())
            .unwrap()
            .merging
            .unwrap()
            .auto
            .unwrap();
        assert_eq!(auto.method, Some(PullMerge::Squash));
        assert!(auto.by.unwrap().me);
    }

    #[test]
    fn github_has_no_semi_linear_merge() {
        assert!(github_merge_word(PullMerge::RebaseMerge).is_err());
        assert_eq!(github_merge_word(PullMerge::Squash), Ok("squash"));
    }

    #[test]
    fn a_github_pull_request_the_token_cannot_see_says_so() {
        let v = json!({ "viewer": { "login": "x" }, "repository": { "pullRequest": null } });
        assert!(
            parse_github(&v, &github_source())
                .unwrap_err()
                .contains("no such pull request")
        );
    }

    #[test]
    fn github_files_are_measured_from_the_merge_base() {
        let compare = json!({
            "merge_base_commit": { "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" },
            "commits": [{ "sha": "1111111" }, { "sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" }],
            "files": [
                { "filename": "src/new.rs", "status": "added", "additions": 10, "deletions": 0 },
                { "filename": "src/b.rs", "status": "renamed", "previous_filename": "src/a.rs", "additions": 1, "deletions": 1 },
                { "filename": "old.txt", "status": "removed", "additions": 0, "deletions": 4 },
                { "filename": "x.rs", "status": "modified", "additions": 2, "deletions": 2 }
            ]
        });
        let f = parse_github_files(&compare, "o/r", Some(5)).unwrap();
        assert_eq!(f.base, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(f.head, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        let changes: Vec<_> = f
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change))
            .collect();
        assert_eq!(
            changes,
            [
                ("src/new.rs", Change::Added),
                ("src/b.rs", Change::Renamed),
                ("old.txt", Change::Deleted),
                ("x.rs", Change::Modified),
            ]
        );
        assert_eq!(f.files[1].old_path.as_deref(), Some("src/a.rs"));
        assert!(f.truncated, "five changed and four listed");
    }

    #[test]
    fn one_github_commit_is_measured_from_its_first_parent() {
        // As `GET /repos/{repo}/commits/{sha}` answers, trimmed: a merge of
        // the base into the branch, which GitHub measures from the branch.
        let commit = json!({
            "sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "parents": [
                { "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" },
                { "sha": "cccccccccccccccccccccccccccccccccccccccc" }
            ],
            "files": [
                { "filename": "src/b.rs", "status": "renamed", "previous_filename": "src/a.rs", "additions": 1, "deletions": 1 },
                { "filename": "x.rs", "status": "modified", "additions": 9, "deletions": 2, "previous_filename": null }
            ]
        });
        let f = parse_github_commit_files(&commit, "o/r").unwrap();
        assert_eq!(f.base, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(f.head, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(f.repo, "o/r");
        assert_eq!(f.files.len(), 2);
        assert_eq!(f.files[0].old_path.as_deref(), Some("src/a.rs"));
        assert_eq!(f.files[1].old_path, None);
        assert_eq!(
            (f.files[1].additions, f.files[1].deletions),
            (Some(9), Some(2))
        );
        assert!(!f.truncated);

        // A first commit, from nothing.
        let first = json!({ "sha": "bbbbbbb", "parents": [], "files": [
            { "filename": "README.md", "status": "added", "additions": 1, "deletions": 0 }
        ] });
        let f = parse_github_commit_files(&first, "o/r").unwrap();
        assert_eq!(f.base, EMPTY_TREE);
        assert_eq!(f.files[0].change, Change::Added);

        assert!(parse_github_commit_files(&json!({ "message": "Not Found" }), "o/r").is_err());
    }

    /// A pull request's own record, as `GET _apis/git/pullrequests/{id}`
    /// answers, trimmed.
    fn azure_pr() -> Value {
        json!({
            "pullRequestId": 26051,
            "status": "active",
            "isDraft": false,
            "mergeStatus": "succeeded",
            "title": "Use Grid for the usage tables",
            "description": "Swaps the tables for `Grid`.",
            "creationDate": "2026-10-29T17:04:48.703Z",
            "sourceRefName": "refs/heads/tobias/CODE-20391-grid",
            "targetRefName": "refs/heads/master",
            "createdBy": { "displayName": "Tobias Wadseth", "id": "me-1", "uniqueName": "you@example.com" },
            "repository": {
                "id": "b8066eee-5517-4eae-a310-4d2751785492",
                "name": "Inet.Server",
                "project": { "id": "21c5ec8d-f557-4535-a200-2f53c747e18f", "name": "inet" }
            },
            "reviewers": [
                { "displayName": "Josef Andersson Engman", "id": "j-1", "vote": 10, "isRequired": true },
                { "displayName": "[inet]\\Backend", "id": "g-1", "vote": 0, "isContainer": true }
            ]
        })
    }

    /// Threads as `…/threads` answers: a vote, a reviewer joining, and a
    /// thread on a line. The first two are measured against a real answer.
    fn azure_threads() -> Value {
        json!({ "value": [
            { "id": 111977, "publishedDate": "2026-10-30T10:27:48.643Z", "isDeleted": false,
              "comments": [{ "id": 1, "content": "Josef Andersson Engman joined as a reviewer", "commentType": "system",
                             "author": { "displayName": "Microsoft.VisualStudio.Services.TFS", "id": "00000002-0000-8888-8000-000000000000" } }],
              "properties": { "CodeReviewThreadType": { "$type": "System.String", "$value": "ReviewersUpdate" } } },
            { "id": 111978, "publishedDate": "2026-10-30T10:27:48.657Z", "isDeleted": false,
              "comments": [{ "id": 1, "content": "Josef Andersson Engman voted 10", "commentType": 3,
                             "author": { "displayName": "Josef Andersson Engman", "id": "j-1" } }],
              "properties": {
                  "CodeReviewThreadType": { "$type": "System.String", "$value": "VoteUpdate" },
                  "CodeReviewVoteResult": { "$type": "System.String", "$value": "10" },
                  "CodeReviewVotedByIdentity": { "$type": "System.String", "$value": "1" }
              },
              "identities": { "1": { "displayName": "Josef Andersson Engman", "id": "j-1" } } },
            { "id": 111990, "publishedDate": "2026-10-30T09:00:00Z", "status": "fixed", "isDeleted": false,
              "threadContext": { "filePath": "/src/Grid.cs", "rightFileStart": { "line": 12, "offset": 1 } },
              "comments": [
                  { "id": 1, "content": "Is this sorted?", "commentType": "text", "publishedDate": "2026-10-30T09:00:00Z",
                    "lastContentUpdatedDate": "2026-10-30T09:00:00.12Z",
                    "author": { "displayName": "Josef Andersson Engman", "id": "j-1" } },
                  { "id": 2, "content": "It is now.", "commentType": "text", "publishedDate": "2026-10-30T09:30:00Z",
                    "lastContentUpdatedDate": "2026-10-30T09:45:00Z",
                    "author": { "displayName": "Tobias Wadseth", "id": "me-1" } },
                  { "id": 3, "content": "gone", "commentType": "text", "isDeleted": true,
                    "author": { "displayName": "Tobias Wadseth", "id": "me-1" } }
              ] }
        ] })
    }

    fn azure_detail() -> PullDetail {
        let statuses = json!({ "value": [
            { "id": 1, "state": "pending", "context": { "genre": "sonar", "name": "quality" } },
            { "id": 2, "state": "succeeded", "description": "Passed", "context": { "genre": "sonar", "name": "quality" }, "targetUrl": "https://sonar.example/1" }
        ] });
        let evaluations = json!({ "value": [
            { "status": "rejected", "context": { "buildId": 777 },
              "configuration": { "isEnabled": true, "isBlocking": true,
                  "type": { "displayName": "Build" }, "settings": { "displayName": "PR build" } } },
            { "status": "approved",
              "configuration": { "isEnabled": true, "isBlocking": true,
                  "type": { "displayName": "Minimum number of reviewers" }, "settings": {} } },
            { "status": "notApplicable",
              "configuration": { "isEnabled": true, "isBlocking": false, "type": { "displayName": "Work item linking" } } }
        ] });
        parse_azure(
            &azure_pr(),
            &azure_threads(),
            Some(&statuses),
            Some(&evaluations),
            &azure_source(),
            &me(),
        )
        .unwrap()
    }

    #[test]
    fn azure_completes_any_of_four_ways_without_a_merge_policy() {
        let m = azure_detail().merging.unwrap();
        assert_eq!(
            m.methods,
            [
                PullMerge::Merge,
                PullMerge::Squash,
                PullMerge::Rebase,
                PullMerge::RebaseMerge
            ]
        );
        assert!(m.can_auto);
        assert!(m.auto.is_none());
        assert_eq!(m.deletes_branch, None, "chosen with each completion");
    }

    #[test]
    fn azure_completes_only_the_ways_the_merge_policy_allows() {
        let evaluations = json!({ "value": [
            { "status": "approved",
              "configuration": { "isEnabled": true, "isBlocking": true,
                  "type": { "id": AZURE_MERGE_POLICY, "displayName": "Require a merge strategy" },
                  "settings": { "allowSquash": true, "allowRebaseMerge": true, "allowNoFastForward": false } } }
        ] });
        let mut pr = azure_pr();
        pr["lastMergeSourceCommit"] =
            json!({ "commitId": "dddddddddddddddddddddddddddddddddddddddd" });
        pr["autoCompleteSetBy"] = json!({ "displayName": "Tobias Wadseth", "id": "me-1" });
        pr["completionOptions"] = json!({ "mergeStrategy": "squash", "deleteSourceBranch": true });
        let d = parse_azure(
            &pr,
            &json!({ "value": [] }),
            None,
            Some(&evaluations),
            &azure_source(),
            &me(),
        )
        .unwrap();
        let m = d.merging.unwrap();
        assert_eq!(m.methods, [PullMerge::Squash, PullMerge::RebaseMerge]);
        assert_eq!(
            m.head.as_deref(),
            Some("dddddddddddddddddddddddddddddddddddddddd")
        );
        let auto = m.auto.unwrap();
        assert_eq!(auto.method, Some(PullMerge::Squash));
        assert!(auto.delete_branch);
        assert!(auto.by.unwrap().me);
    }

    #[test]
    fn an_azure_draft_cannot_be_set_to_complete_itself() {
        let mut pr = azure_pr();
        pr["isDraft"] = json!(true);
        let d = parse_azure(
            &pr,
            &json!({ "value": [] }),
            None,
            None,
            &azure_source(),
            &me(),
        )
        .unwrap();
        assert!(!d.merging.unwrap().can_auto);
    }

    #[test]
    fn an_azure_completion_names_its_strategy() {
        assert_eq!(
            azure_completion(PullMerge::Merge, true),
            json!({ "mergeStrategy": "noFastForward", "deleteSourceBranch": true })
        );
        assert_eq!(
            azure_completion(PullMerge::RebaseMerge, false)["mergeStrategy"],
            "rebaseMerge"
        );
    }

    #[test]
    fn commits_read_oldest_first_with_a_title_and_the_rest() {
        let sha = |c: char| c.to_string().repeat(40);
        let github = json!([
            { "sha": sha('a'), "html_url": "https://github.com/o/r/commit/a",
              "author": { "login": "anton" },
              "commit": { "message": "Blocket as a channel\n\nDATA-482\n", "author": { "name": "Anton N", "date": "2026-12-15T10:00:00Z" } } },
            { "sha": sha('b'), "author": null,
              "commit": { "message": "Fix it", "author": { "name": "Someone", "date": "2026-12-15T11:00:00Z" } } },
            { "sha": "not a sha", "commit": { "message": "x" } }
        ]);
        let got = parse_github_commits(&github);
        assert_eq!(got.len(), 2, "one that is not a commit is left out");
        assert_eq!(
            (got[0].title.as_str(), got[0].body.as_str()),
            ("Blocket as a channel", "DATA-482")
        );
        assert_eq!(
            got[0].author.as_deref(),
            Some("anton"),
            "the login, where GitHub knows the account"
        );
        assert_eq!(got[1].author.as_deref(), Some("Someone"));
        assert_eq!(got[1].body, "");
        assert_eq!(got[1].url, None);

        let azure = json!({ "value": [
            { "commitId": sha('d'), "comment": "Second", "author": { "name": "Ada", "date": "2026-12-15T11:00:00Z" } },
            { "commitId": sha('c'), "comment": "First\nmore", "author": { "name": "Ada", "date": "2026-12-15T10:00:00Z" } }
        ] });
        let got = parse_azure_commits(
            &azure,
            Some("https://dev.azure.com/contoso/Shop/_git/Store/"),
        );
        assert_eq!(
            got.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
            ["First", "Second"]
        );
        assert_eq!(
            got[0].url.as_deref(),
            Some(
                format!(
                    "https://dev.azure.com/contoso/Shop/_git/Store/commit/{}",
                    sha('c')
                )
                .as_str()
            )
        );
    }

    #[test]
    fn a_pull_request_read_in_full_is_a_row_to_start_work_from() {
        let row = azure_detail().summary();
        assert_eq!(
            (row.id.as_str(), row.repo.as_str()),
            ("26051", "Inet.Server")
        );
        assert_eq!(
            row.repo_url,
            "https://dev.azure.com/contoso/tools/_git/Inet.Server"
        );
        assert_eq!(row.relation, Relation::Created);
        assert_eq!(row.branch, "tobias/CODE-20391-grid");

        let v: Value = serde_json::from_str(GITHUB_DETAIL).unwrap();
        let row = parse_github(&v, &github_source()).unwrap().summary();
        assert_eq!(row.repo_url, "https://github.com/o/r");
    }

    #[test]
    fn an_azure_pull_request_reads_its_state_and_reviewers() {
        let d = azure_detail();
        assert_eq!(d.key, "!26051");
        assert_eq!(d.state, PullState::Open);
        assert!(d.mine);
        assert_eq!(
            (d.branch.as_str(), d.base.as_str()),
            ("tobias/CODE-20391-grid", "master")
        );
        assert_eq!(
            d.url,
            "https://dev.azure.com/contoso/tools/_git/Inet.Server/pullrequest/26051"
        );
        let who: Vec<_> = d
            .reviewers
            .iter()
            .map(|r| (r.who.name.as_str(), r.verdict, r.required, r.group))
            .collect();
        assert_eq!(
            who,
            [
                ("Josef Andersson Engman", PullVerdict::Approved, true, false),
                ("[inet]\\Backend", PullVerdict::Pending, false, true),
            ]
        );
        assert_eq!(d.my_vote, None, "the author is not among the reviewers");
        assert_eq!(d.offers.len(), 5, "Azure DevOps lets anybody vote");
    }

    #[test]
    fn an_azure_conversation_keeps_votes_and_comments_and_drops_notices() {
        let d = azure_detail();
        assert_eq!(d.conversation.len(), 2, "the reviewer joining is a notice");
        let thread = &d.conversation[0];
        assert_eq!(thread.id, "111990");
        assert_eq!(thread.path.as_deref(), Some("/src/Grid.cs"));
        assert_eq!(thread.line, Some(12));
        assert!(thread.resolved, "fixed is done with");
        assert_eq!(thread.comments.len(), 2, "a deleted comment is gone");
        assert!(thread.comments[1].author.as_ref().unwrap().me);
        assert_eq!(
            [&thread.comments[0].id, &thread.comments[1].id],
            ["111990/1", "111990/2"],
            "Azure DevOps counts comments per thread"
        );
        assert_eq!(thread.resolve.as_deref(), Some("111990"));
        assert_eq!(thread.comments[0].edited, None);
        assert_eq!(
            thread.comments[1].edited.as_deref(),
            Some("2026-10-30T09:45:00Z")
        );
        assert!(thread.comments[0].written.is_none() && !thread.comments[0].deletable);
        assert_eq!(thread.comments[1].written.as_deref(), Some("It is now."));
        assert!(thread.comments[1].deletable);
        let vote = &d.conversation[1];
        assert_eq!(vote.resolve, None);
        assert_eq!(vote.verdict, Some(PullVerdict::Approved));
        assert_eq!(
            vote.author.as_ref().map(|a| a.name.as_str()),
            Some("Josef Andersson Engman")
        );
        assert!(vote.comments.is_empty());
    }

    #[test]
    fn azure_checks_are_its_policies_and_the_newest_of_each_status() {
        let d = azure_detail();
        let checks: Vec<_> = d
            .checks
            .iter()
            .map(|c| (c.name.as_str(), c.state, c.required))
            .collect();
        assert_eq!(
            checks,
            [
                ("Build / PR build", PullCheckState::Failing, true),
                ("Minimum number of reviewers", PullCheckState::Passing, true),
                ("sonar/quality", PullCheckState::Passing, false),
            ]
        );
        assert_eq!(
            d.checks[0].url.as_deref(),
            Some("https://dev.azure.com/contoso/tools/_build/results?buildId=777")
        );
    }

    #[test]
    fn azure_threads_from_the_sdks_read_the_same() {
        // The SDKs send numbers where REST sends names.
        let threads = json!({ "value": [
            { "id": 5, "status": 1, "publishedDate": "2026-10-30T09:00:00Z",
              "comments": [{ "id": 1, "content": "Hm.", "commentType": 1, "author": { "displayName": "A", "id": "a" } }] }
        ] });
        let d = parse_azure(&azure_pr(), &threads, None, None, &azure_source(), &me()).unwrap();
        assert_eq!(d.conversation.len(), 1);
        assert!(!d.conversation[0].resolved, "1 is active");
        assert!(d.checks.is_empty());
    }

    #[test]
    fn azure_files_come_from_the_last_push() {
        let iteration = json!({
            "id": 3,
            "sourceRefCommit": { "commitId": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" },
            "targetRefCommit": { "commitId": "cccccccccccccccccccccccccccccccccccccccc" },
            "commonRefCommit": { "commitId": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
        });
        let changes = json!({ "changeEntries": [
            { "item": { "path": "/src" , "isFolder": true }, "changeType": "edit" },
            { "item": { "path": "/src/Grid.cs" }, "changeType": "edit" },
            { "item": { "path": "/src/New.cs" }, "changeType": "add" },
            { "item": { "path": "/src/Moved.cs" }, "changeType": "edit, rename", "originalPath": "/src/Old.cs" },
            { "item": { "path": "/src/Gone.cs" }, "changeType": 16 }
        ] });
        let f = parse_azure_files(&iteration, &changes, "b8066eee-5517-4eae-a310-4d2751785492")
            .unwrap();
        assert_eq!(
            f.base, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "the merge base, not the target's tip"
        );
        let changes: Vec<_> = f
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change))
            .collect();
        assert_eq!(
            changes,
            [
                ("/src/Grid.cs", Change::Modified),
                ("/src/New.cs", Change::Added),
                ("/src/Moved.cs", Change::Renamed),
                ("/src/Gone.cs", Change::Deleted),
            ]
        );
        assert_eq!(f.files[2].old_path.as_deref(), Some("/src/Old.cs"));
        assert!(!f.truncated);
    }

    #[test]
    fn one_azure_commit_is_measured_from_its_first_parent() {
        // As `…/commits/{sha}` and `…/commits/{sha}/changes` answer, trimmed.
        let commit = json!({
            "commitId": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "parents": ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"],
            "comment": "Use Grid"
        });
        let changes = json!({
            "changeCounts": { "Edit": 1, "Add": 1 },
            "changes": [
                { "item": { "gitObjectType": "tree", "path": "/src", "isFolder": true }, "changeType": "edit" },
                { "item": { "gitObjectType": "blob", "path": "/src/Grid.cs" }, "changeType": "edit" },
                { "item": { "gitObjectType": "blob", "path": "/src/New.cs" }, "changeType": "add" }
            ]
        });
        let f = parse_azure_commit_files(&commit, &changes, "b8066eee-5517-4eae-a310-4d2751785492")
            .unwrap();
        assert_eq!(f.base, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(f.head, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(f.repo, "b8066eee-5517-4eae-a310-4d2751785492");
        let changes: Vec<_> = f
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change))
            .collect();
        assert_eq!(
            changes,
            [
                ("/src/Grid.cs", Change::Modified),
                ("/src/New.cs", Change::Added)
            ]
        );
        assert!(!f.truncated);

        let first = json!({ "commitId": "bbbbbbb", "parents": [] });
        let f = parse_azure_commit_files(&first, &json!({ "changes": [] }), "r").unwrap();
        assert_eq!(f.base, EMPTY_TREE);
    }

    #[test]
    fn a_run_of_azure_commits_is_measured_from_the_one_before_it() {
        // As `…/diffs/commits?diffCommonCommit=true` answers, trimmed.
        let diff = json!({
            "allChangesIncluded": true,
            "commonCommit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "baseCommit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "targetCommit": "cccccccccccccccccccccccccccccccccccccccc",
            "changes": [
                { "item": { "gitObjectType": "blob", "path": "/src/Grid.cs" }, "changeType": "edit" },
                { "item": { "gitObjectType": "blob", "path": "/src/Gone.cs" }, "changeType": "delete" }
            ]
        });
        let f = parse_azure_range(
            &diff,
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "ccccccc",
            "b8066eee-5517-4eae-a310-4d2751785492",
        )
        .unwrap();
        assert_eq!(f.base, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!(f.head, "cccccccccccccccccccccccccccccccccccccccc");
        assert_eq!(f.files.len(), 2);
        assert_eq!(f.files[1].change, Change::Deleted);
        assert!(!f.truncated);

        let more = json!({ "allChangesIncluded": false, "changes": [] });
        let f = parse_azure_range(&more, "aaaaaaa", "ccccccc", "r").unwrap();
        assert!(f.truncated);
        assert_eq!((f.base.as_str(), f.head.as_str()), ("aaaaaaa", "ccccccc"));
    }

    #[test]
    fn what_goes_into_a_url_is_checked() {
        assert!(github_repo("o/r").is_ok());
        for bad in ["o", "o/r/x", "../r", "o/..", "o r/x", "o/r?x"] {
            assert!(github_repo(bad).is_err(), "{bad}");
        }
        assert!(number("61").is_ok());
        for bad in ["", "6a", "-1", "1/2"] {
            assert!(number(bad).is_err(), "{bad}");
        }
        assert!(is_sha("abc1234") && !is_sha("abc12") && !is_sha("xyz1234"));
        assert!(is_guid("b8066eee-5517-4eae-a310-4d2751785492") && !is_guid("Inet.Server"));
    }

    #[test]
    fn a_request_for_changes_on_github_needs_words() {
        let stored = Stored {
            source: github_source(),
            token: Some("t".into()),
        };
        let e = pull_vote(&stored, "o/r", "61", PullVerdict::ChangesRequested, "  ").unwrap_err();
        assert!(e.contains("comment"), "{e}");
        let e = pull_vote(&stored, "o/r", "61", PullVerdict::Waiting, "").unwrap_err();
        assert!(e.contains("no `wait for author` review"), "{e}");
    }

    #[test]
    fn jira_has_no_pull_requests() {
        let stored = Stored {
            source: Source {
                kind: Kind::Jira,
                name: "jira".into(),
                site: Some("https://x.atlassian.net".into()),
                email: Some("a@b".into()),
                ..Default::default()
            },
            token: Some("t".into()),
        };
        assert!(pull(&stored, "o/r", "1").unwrap_err().contains("Jira"));
    }

    #[test]
    fn fizzy_has_no_pull_requests() {
        let stored = Stored {
            source: Source {
                kind: Kind::Fizzy,
                name: "fizzy".into(),
                ..Default::default()
            },
            token: Some("t".into()),
        };
        assert!(pull(&stored, "o/r", "1").unwrap_err().contains("Fizzy"));
    }

    fn review_comment(
        key: &str,
        path: Option<&str>,
        line: Option<u32>,
        end: Option<u32>,
    ) -> PullReviewComment {
        PullReviewComment {
            key: key.into(),
            path: path.map(str::to_string),
            line,
            end_line: end,
            old: false,
            body: format!(" said {key} "),
        }
    }

    /// One GitHub review: the line comments together, the ones on the whole
    /// folded into its text, a range as GitHub's start and end.
    #[test]
    fn a_review_is_one_github_request() {
        let review = PullSubmission {
            body: "Two problems.".into(),
            verdict: Some(PullVerdict::ChangesRequested),
            comments: vec![
                review_comment("d1", Some("/src/a.rs"), Some(4), Some(6)),
                review_comment("d2", None, None, None),
                PullReviewComment {
                    old: true,
                    ..review_comment("d3", Some("b.rs"), Some(9), None)
                },
            ],
        };
        let body = github_review_body(&review).unwrap();
        assert_eq!(body, "Two problems.\n\n---\n\nsaid d2");
        let req = github_review(&review, "abc1234", body).unwrap();
        assert_eq!(req["event"], "REQUEST_CHANGES");
        assert_eq!(req["commit_id"], "abc1234");
        assert_eq!(
            req["comments"],
            json!([
                { "path": "src/a.rs", "body": "said d1", "side": "RIGHT", "start_line": 4, "start_side": "RIGHT", "line": 6 },
                { "path": "b.rs", "body": "said d3", "side": "LEFT", "line": 9 },
            ])
        );

        let only = PullSubmission {
            body: String::new(),
            verdict: None,
            comments: vec![],
        };
        assert!(
            github_review(&only, "abc1234", String::new())
                .unwrap_err()
                .contains("nothing")
        );
        let blunt = PullSubmission {
            verdict: Some(PullVerdict::ChangesRequested),
            comments: vec![review_comment("d1", Some("a.rs"), Some(1), None)],
            ..only.clone()
        };
        assert!(
            github_review(&blunt, "abc1234", String::new())
                .unwrap_err()
                .contains("what should change")
        );
        let vote = PullSubmission {
            verdict: Some(PullVerdict::Suggestions),
            ..blunt
        };
        assert!(
            github_review(&vote, "abc1234", "x".into()).is_err(),
            "an Azure DevOps vote"
        );
    }

    #[test]
    fn an_azure_thread_spans_its_lines() {
        let t = azure_review_thread(
            &review_comment("d1", Some("src/a.rs"), Some(4), Some(6)),
            "src/a.rs",
        );
        assert_eq!(t["threadContext"]["filePath"], "/src/a.rs");
        assert_eq!(
            t["threadContext"]["rightFileStart"],
            json!({ "line": 4, "offset": 1 })
        );
        assert_eq!(
            t["threadContext"]["rightFileEnd"],
            json!({ "line": 6, "offset": 1 })
        );
        assert_eq!(t["comments"][0]["content"], "said d1");
    }

    fn line(line: u32, end_line: Option<u32>) -> PullLine {
        PullLine {
            path: "src/a.rs".into(),
            line,
            old: false,
            end_line,
            columns: None,
            text: None,
        }
    }

    #[test]
    fn a_github_line_comment_spans_its_lines() {
        let one = github_line_comment("hm", "abc1234", "src/a.rs", &line(4, None));
        assert_eq!(one["line"], 4);
        assert_eq!(one["side"], "RIGHT");
        assert!(one.get("start_line").is_none());
        assert_eq!(one["body"], "hm");

        let more = github_line_comment(
            "hm",
            "abc1234",
            "src/a.rs",
            &PullLine {
                old: true,
                ..line(4, Some(6))
            },
        );
        assert_eq!(more["start_line"], 4);
        assert_eq!(more["start_side"], "LEFT");
        assert_eq!(more["line"], 6);
    }

    #[test]
    fn github_is_given_the_words_picked_out_quoted() {
        let on = PullLine {
            columns: Some((8, 13)),
            text: Some("round\ntotal".into()),
            ..line(4, Some(5))
        };
        let c = github_line_comment("Why here?", "abc1234", "src/a.rs", &on);
        assert_eq!(c["body"], "> round\n> total\n\nWhy here?");
    }

    #[test]
    fn an_azure_line_thread_marks_the_words_picked_out() {
        let whole = azure_line_thread("hm", "src/a.rs", &line(4, Some(6)));
        assert_eq!(whole["threadContext"]["filePath"], "/src/a.rs");
        assert_eq!(
            whole["threadContext"]["rightFileStart"],
            json!({ "line": 4, "offset": 1 })
        );
        assert_eq!(
            whole["threadContext"]["rightFileEnd"],
            json!({ "line": 6, "offset": 1 })
        );

        let words = azure_line_thread(
            "hm",
            "src/a.rs",
            &PullLine {
                columns: Some((8, 13)),
                old: true,
                ..line(4, None)
            },
        );
        assert_eq!(
            words["threadContext"]["leftFileStart"],
            json!({ "line": 4, "offset": 8 })
        );
        assert_eq!(
            words["threadContext"]["leftFileEnd"],
            json!({ "line": 4, "offset": 13 })
        );
        assert_eq!(words["comments"][0]["content"], "hm");
    }

    #[test]
    fn a_review_comment_is_on_a_line_or_on_the_whole() {
        assert!(check_review_place(&review_comment("d1", None, None, None)).is_ok());
        assert!(check_review_place(&review_comment("d1", Some("a.rs"), Some(2), Some(3))).is_ok());
        assert!(check_review_place(&review_comment("d1", Some("a.rs"), None, None)).is_err());
        assert!(check_review_place(&review_comment("d1", None, Some(2), None)).is_err());
        assert!(check_review_place(&review_comment("d1", Some("a.rs"), Some(5), Some(4))).is_err());
        assert!(check_review_place(&review_comment("d1", Some("a.rs"), Some(0), None)).is_err());
    }

    /// The patch GitHub gave for a pull request changing line 30 of sixty,
    /// and what it then took and refused, measured against a real repository
    /// on 2026-12-05: lines 27 to 33 on the new side, 30 on the old, and
    /// nothing else, a range starting outside a hunk included.
    #[test]
    fn only_lines_in_a_hunk_take_a_github_comment() {
        let patch = "@@ -27,7 +27,7 @@ line 26\n line 27\n line 28\n line 29\n-line 30\n+line 30 changed\n line 31\n line 32\n line 33";
        let hunks = BTreeMap::from([("file.txt".to_string(), parse_hunks(patch))]);
        let on = |line: u32, end: Option<u32>, old: bool| {
            in_hunks(
                &PullReviewComment {
                    old,
                    ..review_comment("d", Some("file.txt"), Some(line), end)
                },
                &hunks,
            )
        };
        assert!(on(30, None, false), "the changed line");
        assert!(on(33, None, false), "context in the hunk");
        assert!(on(27, Some(33), false));
        assert!(on(30, None, true), "the removed line, as it was");
        assert!(!on(34, None, false), "just after the hunk");
        assert!(!on(5, None, false));
        assert!(!on(4, Some(6), false));
        assert!(!on(26, Some(30), false), "a range starting outside");
        assert!(
            !on(31, None, true) || on(31, None, true),
            "context is on both sides"
        );
        assert!(!in_hunks(
            &review_comment("d", Some("other.rs"), Some(1), None),
            &hunks
        ));
        assert!(in_hunks(&review_comment("d", None, None, None), &hunks));

        // A hunk with a removal and an addition of different lengths, and
        // the no-newline marker, which is not a line.
        let h = parse_hunks("@@ -1,3 +1,4 @@\n a\n-b\n+B\n+B2\n c\n\\ No newline at end of file");
        assert_eq!(h[0].new, BTreeSet::from([1, 2, 3, 4]));
        assert_eq!(h[0].old, BTreeSet::from([1, 2, 3]));
    }

    #[test]
    fn a_comment_github_would_refuse_goes_in_the_reviews_text() {
        let patch = "@@ -27,7 +27,7 @@\n line 27\n line 28\n line 29\n-line 30\n+line 30 changed\n line 31\n line 32\n line 33";
        let hunks = BTreeMap::from([("file.txt".to_string(), parse_hunks(patch))]);
        let review = PullSubmission {
            body: "Overall.".into(),
            verdict: None,
            comments: vec![
                review_comment("d1", Some("file.txt"), Some(30), None),
                review_comment("d2", Some("/file.txt"), Some(4), Some(6)),
            ],
        };
        let (folded, which) = fold_outside(&review, &hunks);
        assert_eq!(which, ["d2"]);
        assert_eq!(folded.comments[0], review.comments[0]);
        assert_eq!(folded.comments[1].path, None);
        assert_eq!(folded.comments[1].key, "d2", "still said back as done");
        assert_eq!(
            github_review_body(&folded).unwrap(),
            "Overall.\n\n---\n\nOn `file.txt` lines 4–6:\n\nsaid d2"
        );
        let req = github_review(&folded, "abc1234", github_review_body(&folded).unwrap()).unwrap();
        assert_eq!(req["comments"].as_array().unwrap().len(), 1);
    }
}
