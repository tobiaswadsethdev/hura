//! Pull requests waiting for review, as a Jira board hands them out.
//!
//! Some teams ask nobody on the pull request. It is opened with no reviewers,
//! its link is pasted into a comment on its ticket, and the ticket moves to a
//! status like *Ready for Review*. Whoever picks it moves the ticket on to
//! *Review* and puts themselves in a person field like *Responsible
//! Reviewer*. The forge never hears who is reviewing, so its "waiting on you"
//! search finds nothing; the board is where the queue is.
//!
//! So a Jira tracker with a [`ReviewQueue`] is asked two things beside its
//! tickets: what waits in the ready status, and what is in the picked status
//! with you in the reviewer field. Each ticket's pull requests are the links
//! in what people wrote on it, its comments newest first and then its
//! description. **Not Jira's development panel**: the integration that fills
//! it guesses from branch names and commit messages, and links the wrong pull
//! requests to the wrong tickets often enough that a list built on it would
//! be wrong in the same way.
//!
//! A linked pull request is read with the tracker for where it is: an Azure
//! DevOps one for its organisation, one active list per project however many
//! tickets point there; a GitHub one for its host, github.com or an
//! Enterprise Server, every linked pull request in one GraphQL request. One
//! that is no longer open is left out. It is a row of that tracker's with the
//! ticket on it: ready ones as [`Relation::Matched`], nobody's yet, and
//! picked ones as [`Relation::Assigned`], a review asked of you. Your own
//! pull requests are not in the queue: you cannot review them.
//!
//! [`review_pick`] is what picking does on the board, from here.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::pulls::{self, PullRequest};
use super::{
    AzureMe, GITHUB_PULL_FRAGMENT, Inbox, JSON, Kind, Relation, ReviewQueue, Source, Stored,
    Ticket, azure_auth, azure_me, get, github_graphql, github_web, jira_api, jira_auth, jira_me,
    jira_site, post, send, string, urlencode,
};

/// A pull request link found on a ticket.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Link {
    Azure(AzureLink),
    GitHub(GitHubLink),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct AzureLink {
    pub org: String,
    pub project: String,
    pub repo: String,
    pub id: u64,
}

/// `https://{host}/{owner}/{repo}/pull/{number}`, on github.com or a server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct GitHubLink {
    /// Lowercased, without a port's worth of anything else.
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

/// One ticket in the queue: what it is, and the pull requests it links.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Queued {
    ticket: Ticket,
    links: Vec<Link>,
}

/// Every Jira tracker's review queue, into the inbox: its pull requests read
/// with the Azure DevOps and GitHub trackers in `trackers`.
///
/// After the trackers' own reads, so a pull request already there (yours, or
/// one somebody did ask you to review) gets the ticket rather than a second
/// row.
pub(super) fn read(trackers: &[Stored], out: &mut Inbox) {
    // Every queue's tickets first, so GitHub's can be asked about at once.
    let mut queues: Vec<(&str, Vec<(Relation, Queued)>)> = Vec::new();
    for stored in trackers {
        let source = &stored.source;
        let Some(queue) = source.review.as_ref() else {
            continue;
        };
        if source.kind != Kind::Jira || source.problem().is_some() {
            continue;
        }
        let Some(token) = stored.token.as_deref().filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        match queued(source, token, queue) {
            Ok(t) => queues.push((&source.name, t)),
            Err(e) => out
                .warnings
                .push(format!("{} · review queue: {e}", source.name)),
        }
    }
    let wanted: Vec<&GitHubLink> = queues
        .iter()
        .flat_map(|(_, t)| t.iter())
        .flat_map(|(_, q)| q.links.iter())
        .filter_map(|l| match l {
            Link::GitHub(g) => Some(g),
            Link::Azure(_) => None,
        })
        .collect();
    let mut github = GitHub::read(trackers, &wanted);
    let mut azure = Azure::default();
    for (name, tickets) in queues {
        for (relation, q) in tickets {
            for link in &q.links {
                let found = match link {
                    Link::Azure(a) => azure.pull(trackers, a),
                    Link::GitHub(g) => github.pull(g),
                };
                match found {
                    Ok(Some(found)) => place(out, found, relation, &q.ticket),
                    Ok(None) => {}
                    Err(e) => {
                        let warning = format!("{name} · {}: {e}", q.ticket.key);
                        if !out.warnings.contains(&warning) {
                            out.warnings.push(warning);
                        }
                    }
                }
            }
        }
    }
    // A tracker that could not be asked here may still have answered its own
    // read, and then its queued pull requests would look like they left. Not
    // read is the honest answer for it, which keeps what was seen.
    for name in azure.failed.into_iter().chain(github.failed) {
        out.pulls_read.retain(|n| *n != name);
    }
}

/// A queued pull request into the inbox, beside what is already there.
fn place(out: &mut Inbox, found: Found, relation: Relation, ticket: &Ticket) {
    let Found { mut pull, mine } = found;
    if let Some(have) = out
        .pulls
        .iter_mut()
        .find(|p| p.tracker == pull.tracker && p.repo == pull.repo && p.id == pull.id)
    {
        have.ticket.get_or_insert_with(|| ticket.clone());
        // Picked by you outranks waiting for anybody, and one the forge
        // already said is yours keeps saying so.
        if relation == Relation::Assigned && have.relation == Relation::Matched {
            have.relation = Relation::Assigned;
            have.review_requested = true;
            have.ticket = Some(ticket.clone());
        }
        return;
    }
    if mine {
        return;
    }
    pull.relation = relation;
    pull.review_requested = relation == Relation::Assigned;
    pull.ticket = Some(ticket.clone());
    out.pulls.push(pull);
}

/// The two searches: picked by you first, then waiting for anybody, so a
/// ticket in both (it cannot be, but a scope can be odd) is yours.
fn queued(
    source: &Source,
    token: &str,
    queue: &ReviewQueue,
) -> Result<Vec<(Relation, Queued)>, String> {
    let mut out = Vec::new();
    for (relation, jql) in [
        (Relation::Assigned, picked_jql(queue)),
        (Relation::Matched, ready_jql(queue)),
    ] {
        for q in search(source, token, &jql)? {
            if !out
                .iter()
                .any(|(_, have): &(Relation, Queued)| have.ticket.id == q.ticket.id)
            {
                out.push((relation, q));
            }
        }
    }
    Ok(out)
}

/// What waits for anybody.
fn ready_jql(queue: &ReviewQueue) -> String {
    scoped(queue, format!("status = {}", jql_string(&queue.ready)))
}

/// What you picked.
fn picked_jql(queue: &ReviewQueue) -> String {
    scoped(
        queue,
        format!(
            "status = {} AND {} = currentUser()",
            jql_string(&queue.picked),
            jql_string(&queue.reviewer)
        ),
    )
}

fn scoped(queue: &ReviewQueue, clause: String) -> String {
    let scope = queue.scope.trim();
    if scope.is_empty() {
        format!("{clause} ORDER BY updated DESC")
    } else {
        format!("{clause} AND ({scope}) ORDER BY updated DESC")
    }
}

/// A value in JQL, quoted: a status or a field name with a space in it is
/// one word only between quotes.
fn jql_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn search(source: &Source, token: &str, jql: &str) -> Result<Vec<Queued>, String> {
    let url = format!(
        "{}/rest/api/3/search/jql?jql={}&fields=summary,comment,description&maxResults=100",
        jira_api(source),
        urlencode(jql)
    );
    let body = get(
        &url,
        &jira_auth(source, token),
        &["Accept: application/json"],
    )?;
    parse_search(&body, source)
}

fn parse_search(body: &Value, source: &Source) -> Result<Vec<Queued>, String> {
    let issues = body
        .get("issues")
        .and_then(Value::as_array)
        .ok_or("jira did not answer with issues")?;
    let site = jira_site(source);
    Ok(issues
        .iter()
        .filter_map(|i| {
            let key = string(i, "key");
            if key.is_empty() {
                return None;
            }
            let fields = i.get("fields")?;
            Some(Queued {
                ticket: Ticket {
                    tracker: source.name.clone(),
                    kind: Kind::Jira,
                    id: key.clone(),
                    url: format!("{site}/browse/{key}"),
                    key,
                    repo: None,
                },
                links: ticket_links(fields),
            })
        })
        .collect())
}

/// The pull requests a ticket links: in its comments, the newest first, and
/// then in its description. Each once, in the order first met.
fn ticket_links(fields: &Value) -> Vec<Link> {
    let mut comments: Vec<&Value> = fields
        .get("comment")
        .and_then(|c| c.get("comments"))
        .and_then(Value::as_array)
        .map(|c| c.iter().collect())
        .unwrap_or_default();
    comments.sort_by_key(|c| std::cmp::Reverse(string(c, "created")));
    let mut texts = Vec::new();
    for c in comments {
        if let Some(body) = c.get("body") {
            strings(body, &mut texts);
        }
    }
    if let Some(d) = fields.get("description") {
        strings(d, &mut texts);
    }
    let mut out: Vec<Link> = Vec::new();
    for text in texts {
        for link in links(text) {
            if !out.contains(&link) {
                out.push(link);
            }
        }
    }
    out
}

/// Every string in a document, in order: a comment's text, and the targets
/// of its links and link cards, which is where a pasted link usually ends
/// up. A comment that is plain text (an older API's answer) is one string.
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(o) => o.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

/// The pull request links in some text, either forge's.
pub(super) fn links(text: &str) -> Vec<Link> {
    text.split(|c: char| c.is_whitespace() || "\"'<>()[]{}|,".contains(c))
        .filter_map(|w| {
            azure_link(w)
                .map(Link::Azure)
                .or_else(|| github_link(w).map(Link::GitHub))
        })
        .collect()
}

/// One link, `https://{host}/{owner}/{repo}/pull/{number}`, and anything
/// after the number (`/files`, `#discussion_r1`). Any host: which ones are
/// GitHub is for the trackers to say.
pub(super) fn github_link(word: &str) -> Option<GitHubLink> {
    let rest = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/');
    let host = parts.next()?.to_ascii_lowercase();
    let (owner, repo, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let name = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    if host.is_empty() || pull != "pull" || !name(owner) || !name(repo) {
        return None;
    }
    if number.is_empty() || number.len() > 12 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(GitHubLink {
        host,
        owner: owner.to_string(),
        repo: repo.to_string(),
        number: number.parse().ok()?,
    })
}

/// One link, `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/{n}`
/// or the older `https://{org}.visualstudio.com/{project}/_git/...`.
pub(super) fn azure_link(word: &str) -> Option<AzureLink> {
    let rest = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/');
    let host = parts.next()?.to_ascii_lowercase();
    let path: Vec<&str> = parts.collect();
    let (org, path) = if host == "dev.azure.com" {
        (path.first()?.to_string(), &path[1..])
    } else {
        let org = host.strip_suffix(".visualstudio.com")?;
        (org.to_string(), &path[..])
    };
    let git = path.iter().position(|p| *p == "_git")?;
    if git == 0 || !path.get(git + 2)?.eq_ignore_ascii_case("pullrequest") {
        return None;
    }
    let id = path.get(git + 3)?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(AzureLink {
        org: decode(&org),
        project: decode(path[git - 1]),
        repo: decode(path.get(git + 1)?),
        id: id.parse().ok()?,
    })
}

/// `%20` back to a space, and the rest as written.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (
                b.get(i + 1).and_then(|c| hex(*c)),
                b.get(i + 2).and_then(|c| hex(*c)),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A linked pull request as read, and whether you opened it.
#[derive(Clone)]
struct Found {
    pull: PullRequest,
    mine: bool,
}

/// What has been asked of Azure DevOps during one read, so each project's
/// list and each tracker's owner is asked for once.
#[derive(Default)]
struct Azure {
    /// Active pull requests by `org \0 project`, or why they could not be read.
    lists: BTreeMap<String, Result<Vec<Value>, String>>,
    me: BTreeMap<String, Option<AzureMe>>,
    /// Trackers a list could not be read with.
    failed: Vec<String>,
}

impl Azure {
    /// The pull request a link names, read with the tracker for its
    /// organisation. `None` when it is no longer active.
    fn pull(&mut self, trackers: &[Stored], link: &AzureLink) -> Result<Option<Found>, String> {
        let stored = trackers
            .iter()
            .find(|t| {
                t.source.kind == Kind::AzureDevOps
                    && t.source
                        .org
                        .as_deref()
                        .is_some_and(|o| o.eq_ignore_ascii_case(&link.org))
                    && t.token.as_deref().is_some_and(|t| !t.trim().is_empty())
            })
            .ok_or_else(|| {
                format!(
                    "links a pull request in {}, and no Azure DevOps tracker with a token reads that organisation",
                    link.org
                )
            })?;
        let source = &stored.source;
        let token = stored.token.as_deref().unwrap_or_default();
        let key = format!(
            "{}\0{}",
            link.org.to_lowercase(),
            link.project.to_lowercase()
        );
        if !self.lists.contains_key(&key) {
            let list = active(token, link);
            if list.is_err() && !self.failed.contains(&source.name) {
                self.failed.push(source.name.clone());
            }
            self.lists.insert(key.clone(), list);
        }
        let list = self.lists[&key]
            .as_ref()
            .map_err(|e| pulls::azure_refusal(e))?;
        let Some(p) = list.iter().find(|p| {
            p.get("pullRequestId").and_then(Value::as_u64) == Some(link.id)
                && p.get("repository")
                    .is_some_and(|r| string(r, "name").eq_ignore_ascii_case(&link.repo))
        }) else {
            return Ok(None);
        };
        let me = self
            .me
            .entry(source.name.clone())
            .or_insert_with(|| azure_me(source, token).ok());
        let mine = me
            .as_ref()
            .is_some_and(|me| p.get("createdBy").is_some_and(|c| me.is(c)));
        // The project in the link, which a tracker for another project of the
        // same organisation would otherwise put in the address.
        let source = Source {
            project: Some(link.project.clone()),
            ..source.clone()
        };
        Ok(pulls::azure_pull(p, &source, Relation::Matched).map(|pull| Found { pull, mine }))
    }
}

/// Every linked GitHub pull request, read before any is placed: one GraphQL
/// request per tracker for all of them, rather than one per link.
#[derive(Default)]
struct GitHub {
    found: BTreeMap<GitHubLink, Result<Option<Found>, String>>,
    /// Trackers whose request failed as a whole.
    failed: Vec<String>,
}

/// How many pull requests one request asks about. GitHub limits a query by
/// the nodes it could answer with, and fifty rows is well inside it.
const GITHUB_BATCH: usize = 50;

impl GitHub {
    fn read(trackers: &[Stored], wanted: &[&GitHubLink]) -> GitHub {
        let mut out = GitHub::default();
        // By tracker, in the order the trackers are listed.
        let mut by: Vec<(&Stored, Vec<&GitHubLink>)> = Vec::new();
        for link in wanted {
            if out.found.contains_key(*link) || by.iter().any(|(_, l)| l.contains(link)) {
                continue;
            }
            let Some(stored) = github_tracker(trackers, link) else {
                // A link to github.com that no tracker reads is worth saying;
                // one to some other host may not be GitHub at all.
                if link.host == "github.com" {
                    out.found.insert(
                        (*link).clone(),
                        Err("links a pull request on github.com, and no GitHub tracker with a token reads it".into()),
                    );
                } else {
                    out.found.insert((*link).clone(), Ok(None));
                }
                continue;
            };
            match by.iter_mut().find(|(s, _)| std::ptr::eq(*s, stored)) {
                Some((_, links)) => links.push(link),
                None => by.push((stored, vec![link])),
            }
        }
        for (stored, links) in by {
            let source = &stored.source;
            let token = stored.token.as_deref().unwrap_or_default();
            for chunk in links.chunks(GITHUB_BATCH) {
                let (query, variables) = github_lookup(chunk);
                let body = json!({ "query": query, "variables": variables });
                let answer = post(
                    &github_graphql(source),
                    &format!("Bearer {token}"),
                    &body.to_string(),
                    JSON,
                );
                match answer {
                    Ok(answer) => {
                        for (link, found) in chunk.iter().zip(parse_lookup(&answer, chunk, source))
                        {
                            out.found.insert((*link).clone(), found);
                        }
                    }
                    Err(e) => {
                        if !out.failed.contains(&source.name) {
                            out.failed.push(source.name.clone());
                        }
                        for link in chunk {
                            out.found.insert((*link).clone(), Err(e.clone()));
                        }
                    }
                }
            }
        }
        out
    }

    fn pull(&mut self, link: &GitHubLink) -> Result<Option<Found>, String> {
        self.found.get(link).cloned().unwrap_or(Ok(None))
    }
}

/// The GitHub tracker for a link's host: the one that names its repository
/// if there is one, since that is the token meant for it, and otherwise the
/// first with a token.
fn github_tracker<'a>(trackers: &'a [Stored], link: &GitHubLink) -> Option<&'a Stored> {
    let on_host: Vec<&Stored> = trackers
        .iter()
        .filter(|t| {
            t.source.kind == Kind::GitHub
                && t.source.problem().is_none()
                && t.token.as_deref().is_some_and(|t| !t.trim().is_empty())
                && github_web(&t.source)
                    .split("://")
                    .nth(1)
                    .is_some_and(|h| h.eq_ignore_ascii_case(&link.host))
        })
        .collect();
    let full = format!("{}/{}", link.owner, link.repo);
    on_host
        .iter()
        .find(|t| {
            t.source
                .repo
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(&full))
        })
        .or(on_host.first())
        .copied()
}

/// One query for several pull requests, each under an alias of its own, with
/// the owner, name and number as variables rather than written into it.
fn github_lookup(links: &[&GitHubLink]) -> (String, Value) {
    let mut params = Vec::new();
    let mut fields = String::new();
    let mut variables = serde_json::Map::new();
    for (i, l) in links.iter().enumerate() {
        params.push(format!("$o{i}: String!, $r{i}: String!, $n{i}: Int!"));
        fields.push_str(&format!(
            "  p{i}: repository(owner: $o{i}, name: $r{i}) {{ pullRequest(number: $n{i}) {{ state ...pull }} }}\n"
        ));
        variables.insert(format!("o{i}"), json!(l.owner));
        variables.insert(format!("r{i}"), json!(l.repo));
        variables.insert(format!("n{i}"), json!(l.number));
    }
    let query = format!(
        "query({}) {{\n  viewer {{ login }}\n{fields}}}\n{GITHUB_PULL_FRAGMENT}",
        params.join(", ")
    );
    (query, Value::Object(variables))
}

/// The answer to [`github_lookup`], one result per link in its order: the
/// pull request while it is open, `None` once it is not, or what GitHub said
/// about the one it could not show (one the token cannot see, say).
fn parse_lookup(
    answer: &Value,
    links: &[&GitHubLink],
    source: &Source,
) -> Vec<Result<Option<Found>, String>> {
    let data = answer.get("data").cloned().unwrap_or_default();
    let viewer = data
        .get("viewer")
        .map(|v| string(v, "login"))
        .unwrap_or_default();
    // GraphQL answers what it could, and says by path what it could not.
    let refused = |alias: &str| -> Option<String> {
        answer
            .get("errors")?
            .as_array()?
            .iter()
            .find(|e| e.get("path").and_then(|p| p.get(0)).and_then(Value::as_str) == Some(alias))
            .map(|e| format!("github: {}", string(e, "message")))
    };
    (0..links.len())
        .map(|i| {
            let alias = format!("p{i}");
            let node = data.get(&alias).and_then(|r| r.get("pullRequest"));
            let Some(p) = node.filter(|p| !p.is_null()) else {
                return match refused(&alias) {
                    Some(e) => Err(e),
                    None if data.is_null() => Err(github_errors(answer)),
                    None => Ok(None),
                };
            };
            if string(p, "state") != "OPEN" {
                return Ok(None);
            }
            let mine = !viewer.is_empty()
                && p.get("author")
                    .is_some_and(|a| string(a, "login").eq_ignore_ascii_case(&viewer));
            Ok(pulls::github(p, source, Relation::Matched, false).map(|pull| Found { pull, mine }))
        })
        .collect()
}

/// What GitHub said, when it answered with no data at all.
fn github_errors(answer: &Value) -> String {
    let said: Vec<String> = answer
        .get("errors")
        .and_then(Value::as_array)
        .map(|e| {
            e.iter()
                .map(|e| string(e, "message"))
                .filter(|m| !m.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if said.is_empty() {
        "github answered with no data".into()
    } else {
        format!("github: {}", said.join("; "))
    }
}

/// A project's active pull requests: one request, however many tickets link
/// into it, and the answer for whether a linked one is still open.
fn active(token: &str, link: &AzureLink) -> Result<Vec<Value>, String> {
    let url = format!(
        "https://dev.azure.com/{}/{}/_apis/git/pullrequests?searchCriteria.status=active&$top=1000&api-version=7.1",
        urlencode(&link.org),
        urlencode(&link.project)
    );
    let body = get(&url, &azure_auth(token), &[])?;
    body.get("value")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| "azure devops did not answer with pull requests".to_string())
}

// ------------------------------------------------------------------ picking

/// Pick a ticket's review, as the board has it done by hand: put yourself in
/// the reviewer field and move it from the ready status to the picked one.
///
/// Checked first, so two people picking at once do not both end up thinking
/// it is theirs: a ticket somebody else has picked, or that is in neither
/// status, is refused with who or where. Picking one that is already yours
/// does nothing. A move Jira refuses takes the field back to what it was, so
/// a refusal leaves the ticket as it was found.
pub fn review_pick(stored: &Stored, key: &str) -> Result<(), String> {
    let source = &stored.source;
    let queue = source
        .review
        .as_ref()
        .ok_or_else(|| format!("{} has no review queue", source.name))?;
    if source.kind != Kind::Jira {
        return Err(format!("{} is not a Jira tracker", source.name));
    }
    if let Some(problem) = source.problem() {
        return Err(problem);
    }
    if !super::issue::is_key(key) {
        return Err(format!("`{key}` is not a Jira issue key"));
    }
    let token = stored
        .token
        .as_deref()
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| format!("{}: no token yet", source.name))?;
    let api = jira_api(source);
    let auth = jira_auth(source, token);

    let fields = get(&format!("{api}/rest/api/3/field"), &auth, &[])?;
    let field = reviewer_field(&fields, &queue.reviewer)?;
    let me = jira_me(source, token)?.ok_or("jira did not say who the token belongs to")?;

    let issue = get(
        &format!("{api}/rest/api/3/issue/{key}?fields=status,{}", field.id),
        &auth,
        &[],
    )?;
    let fields = issue.get("fields").cloned().unwrap_or_default();
    let status = fields
        .get("status")
        .map(|s| string(s, "name"))
        .unwrap_or_default();
    let had = fields.get(&field.id).cloned().unwrap_or(Value::Null);
    match standing(&status, &had, queue, &me) {
        Standing::Ready => {}
        Standing::Yours => return Ok(()),
        Standing::Refused(why) => return Err(format!("{key} {why}")),
    }

    let transitions = get(
        &format!("{api}/rest/api/3/issue/{key}/transitions"),
        &auth,
        &[],
    )?;
    let to = transition_to(&transitions, &queue.picked).ok_or_else(|| {
        format!(
            "{key} cannot be moved from {status} to {} by this account",
            queue.picked
        )
    })?;

    let issue_url = format!("{api}/rest/api/3/issue/{key}");
    let mine = if field.multi {
        json!([{ "accountId": me }])
    } else {
        json!({ "accountId": me })
    };
    send(
        "PUT",
        &issue_url,
        &auth,
        Some(&json!({ "fields": { &field.id: mine } })),
    )
    .map_err(|e| format!("{key}: setting {}: {e}", queue.reviewer))?;
    if let Err(e) = send(
        "POST",
        &format!("{issue_url}/transitions"),
        &auth,
        Some(&json!({ "transition": { "id": to } })),
    ) {
        let back = json!({ "fields": { &field.id: put_back(&had) } });
        let undone = send("PUT", &issue_url, &auth, Some(&back));
        return Err(match undone {
            Ok(_) => format!("{key}: moving it to {}: {e}", queue.picked),
            Err(u) => format!(
                "{key}: moving it to {}: {e}; and {} could not be put back: {u}",
                queue.picked, queue.reviewer
            ),
        });
    }
    Ok(())
}

/// The reviewer field, found by its name: its id is different on every site.
#[derive(Debug, PartialEq, Eq)]
struct Field {
    id: String,
    /// A multi-user picker, which takes a list.
    multi: bool,
}

fn reviewer_field(fields: &Value, name: &str) -> Result<Field, String> {
    let all = fields
        .as_array()
        .ok_or("jira did not answer with its fields")?;
    let named: Vec<&Value> = all
        .iter()
        .filter(|f| string(f, "name").eq_ignore_ascii_case(name))
        .collect();
    let f = match named.as_slice() {
        [] => return Err(format!("jira has no field called {name}")),
        [one] => *one,
        // Two fields with one name: the person field is the one meant.
        many => many.iter().find(|f| person(f)).copied().ok_or_else(|| {
            format!("jira has several fields called {name}, none of them a person")
        })?,
    };
    if !person(f) {
        return Err(format!("{name} is not a person field"));
    }
    let schema = f.get("schema").cloned().unwrap_or_default();
    Ok(Field {
        id: string(f, "id"),
        multi: string(&schema, "type") == "array",
    })
}

fn person(f: &Value) -> bool {
    let schema = f.get("schema").cloned().unwrap_or_default();
    string(&schema, "type") == "user"
        || (string(&schema, "type") == "array" && string(&schema, "items") == "user")
}

/// Where a ticket stands for picking.
#[derive(Debug, PartialEq, Eq)]
enum Standing {
    Ready,
    Yours,
    Refused(String),
}

fn standing(status: &str, reviewer: &Value, queue: &ReviewQueue, me: &str) -> Standing {
    let people: Vec<&Value> = match reviewer {
        Value::Array(a) => a.iter().collect(),
        Value::Null => Vec::new(),
        one => vec![one],
    };
    let mine = people.iter().any(|p| string(p, "accountId") == me);
    let other = people
        .iter()
        .find(|p| string(p, "accountId") != me)
        .map(|p| string(p, "displayName"))
        .filter(|n| !n.is_empty());
    if status.eq_ignore_ascii_case(&queue.picked) {
        return match (mine, other) {
            (true, _) => Standing::Yours,
            (false, Some(who)) => Standing::Refused(format!("was picked by {who}")),
            (false, None) => Standing::Refused(format!("is in {status} already")),
        };
    }
    if !status.eq_ignore_ascii_case(&queue.ready) {
        return Standing::Refused(format!("is in {status}, not {}", queue.ready));
    }
    match other {
        Some(who) => Standing::Refused(format!("has {who} as its {} already", queue.reviewer)),
        None => Standing::Ready,
    }
}

/// The id of the transition that leads to `status`.
fn transition_to(body: &Value, status: &str) -> Option<String> {
    body.get("transitions")?
        .as_array()?
        .iter()
        .filter(|t| t.get("isAvailable").and_then(Value::as_bool) != Some(false))
        .find(|t| {
            t.get("to")
                .is_some_and(|to| string(to, "name").eq_ignore_ascii_case(status))
        })
        .map(|t| string(t, "id"))
        .filter(|id| !id.is_empty())
}

/// A person field's value as it was read, in the shape a write takes.
fn put_back(had: &Value) -> Value {
    match had {
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|p| json!({ "accountId": string(p, "accountId") }))
                .collect(),
        ),
        Value::Null => Value::Null,
        one => json!({ "accountId": string(one, "accountId") }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> ReviewQueue {
        ReviewQueue::default()
    }

    #[test]
    fn the_searches_quote_the_names_and_keep_the_scope_apart() {
        let mut q = queue();
        assert_eq!(
            ready_jql(&q),
            r#"status = "Ready for Review" ORDER BY updated DESC"#
        );
        q.scope = "project = WEB OR project = APP".into();
        assert_eq!(
            picked_jql(&q),
            r#"status = "Review" AND "Responsible Reviewer" = currentUser() AND (project = WEB OR project = APP) ORDER BY updated DESC"#
        );
        assert_eq!(jql_string(r#"a "b""#), r#""a \"b\"""#);
    }

    fn azure(org: &str, project: &str, repo: &str, id: u64) -> Link {
        Link::Azure(AzureLink {
            org: org.into(),
            project: project.into(),
            repo: repo.into(),
            id,
        })
    }

    fn gh(host: &str, owner: &str, repo: &str, number: u64) -> GitHubLink {
        GitHubLink {
            host: host.into(),
            owner: owner.into(),
            repo: repo.into(),
            number,
        }
    }

    #[test]
    fn links_are_read_in_every_address_form() {
        let text = "PR: https://dev.azure.com/contoso/My%20Project/_git/Inet.Server/pullrequest/26056?_a=files, \
                    old one (https://contoso.visualstudio.com/tools/_git/web/pullrequest/12#x) \
                    and not https://dev.azure.com/contoso/tools/_git/web/commit/abc \
                    but https://github.com/o/r/pull/3/files and \
                    https://GitHub.Example.com/team/api.server/pull/41#discussion_r9 \
                    not https://github.com/o/r/issues/4 nor https://github.com/o/r/pull/x";
        assert_eq!(
            links(text),
            [
                azure("contoso", "My Project", "Inet.Server", 26056),
                azure("contoso", "tools", "web", 12),
                Link::GitHub(gh("github.com", "o", "r", 3)),
                Link::GitHub(gh("github.example.com", "team", "api.server", 41)),
            ]
        );
        assert!(
            links("https://dev.azure.com/contoso/_git/web/pullrequest/1").is_empty(),
            "no project"
        );
        assert!(links("https://dev.azure.com/contoso/p/_git/web/pullrequest/").is_empty());
        assert!(links("https://github.com/../r/pull/1").is_empty());
    }

    /// A ticket as `/search/jql` answers with it: comments in Atlassian's
    /// document format, a pasted link both as text and as a link mark.
    fn issue(key: &str, comments: Value, description: Value) -> Value {
        json!({
            "key": key,
            "fields": {
                "summary": "A thing",
                "comment": { "total": 2, "comments": comments },
                "description": description
            }
        })
    }

    fn adf_link(url: &str) -> Value {
        json!({ "type": "doc", "content": [{ "type": "paragraph", "content": [
            { "type": "text", "text": "Ready: " },
            { "type": "inlineCard", "attrs": { "url": url } }
        ]}]})
    }

    #[test]
    fn a_tickets_links_come_newest_comment_first_then_the_description() {
        let older = "https://dev.azure.com/contoso/tools/_git/web/pullrequest/1";
        let newer = "https://dev.azure.com/contoso/tools/_git/web/pullrequest/2";
        let described = "https://dev.azure.com/contoso/tools/_git/api/pullrequest/3";
        let body = json!({ "issues": [issue(
            "WEB-7",
            json!([
                { "created": "2026-12-01T10:00:00.000+0100", "body": adf_link(older) },
                { "created": "2026-12-03T10:00:00.000+0100", "body": adf_link(newer) },
                { "created": "2026-12-02T10:00:00.000+0100", "body": adf_link(older) },
            ]),
            adf_link(described),
        )]});
        let source = Source {
            kind: Kind::Jira,
            name: "jira".into(),
            site: Some("https://acme.atlassian.net/".into()),
            ..Default::default()
        };
        let q = parse_search(&body, &source).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].ticket.key, "WEB-7");
        assert_eq!(q[0].ticket.url, "https://acme.atlassian.net/browse/WEB-7");
        assert_eq!(
            q[0].links,
            [
                azure("contoso", "tools", "web", 2),
                azure("contoso", "tools", "web", 1),
                azure("contoso", "tools", "api", 3),
            ]
        );
    }

    fn github_at(name: &str, site: Option<&str>, repo: Option<&str>) -> Stored {
        Stored {
            source: Source {
                kind: Kind::GitHub,
                name: name.into(),
                site: site.map(str::to_string),
                repo: repo.map(str::to_string),
                ..Default::default()
            },
            token: Some("t".into()),
        }
    }

    #[test]
    fn a_github_link_goes_to_the_tracker_for_its_host() {
        let trackers = [
            github_at("cloud", None, None),
            github_at("server", Some("https://github.example.com/"), None),
            github_at("api", Some("https://github.example.com"), Some("team/API")),
        ];
        let named = |l: &GitHubLink| github_tracker(&trackers, l).map(|t| t.source.name.as_str());
        assert_eq!(named(&gh("github.com", "o", "r", 1)), Some("cloud"));
        assert_eq!(
            named(&gh("github.example.com", "team", "web", 1)),
            Some("server")
        );
        assert_eq!(
            named(&gh("github.example.com", "team", "api", 1)),
            Some("api"),
            "the one for its repository"
        );
        assert_eq!(named(&gh("gitlab.example.com", "o", "r", 1)), None);
    }

    #[test]
    fn linked_github_pull_requests_are_asked_for_in_one_query() {
        let a = gh("github.com", "o", "r", 3);
        let b = gh("github.com", "o", "other", 9);
        let (query, variables) = github_lookup(&[&a, &b]);
        assert!(
            query.starts_with("query($o0: String!, $r0: String!, $n0: Int!, $o1: String!"),
            "{query}"
        );
        assert!(query.contains(
            "p1: repository(owner: $o1, name: $r1) { pullRequest(number: $n1) { state ...pull } }"
        ));
        assert!(query.contains("fragment pull on PullRequest"));
        assert_eq!(
            variables,
            json!({ "o0": "o", "r0": "r", "n0": 3, "o1": "o", "r1": "other", "n1": 9 })
        );
    }

    #[test]
    fn only_open_github_pull_requests_by_somebody_else_are_queued() {
        let links = [
            gh("github.example.com", "t", "web", 1),
            gh("github.example.com", "t", "web", 2),
            gh("github.example.com", "t", "web", 3),
            gh("github.example.com", "t", "web", 4),
            gh("github.example.com", "t", "web", 5),
        ];
        let refs: Vec<&GitHubLink> = links.iter().collect();
        let node = |n: u64, state: &str, author: &str| {
            json!({ "pullRequest": {
                "number": n, "state": state, "title": "T", "url": format!("https://github.example.com/t/web/pull/{n}"),
                "isDraft": false, "headRefName": "b", "baseRefName": "main", "author": { "login": author },
                "repository": { "nameWithOwner": "t/web" }
            }})
        };
        let answer = json!({
            "data": {
                "viewer": { "login": "Me" },
                "p0": node(1, "OPEN", "ada"),
                "p1": node(2, "MERGED", "ada"),
                "p2": node(3, "OPEN", "me"),
                "p3": null,
                "p4": { "pullRequest": null }
            },
            "errors": [{ "path": ["p3"], "message": "Could not resolve to a Repository" }]
        });
        let source = github_at("server", Some("https://github.example.com"), None).source;
        let got = parse_lookup(&answer, &refs, &source);
        let first = got[0].as_ref().unwrap().as_ref().unwrap();
        assert!(!first.mine);
        assert_eq!(first.pull.tracker, "server");
        assert_eq!(first.pull.repo_url, "https://github.example.com/t/web");
        assert!(matches!(got[1], Ok(None)), "merged");
        assert!(
            got[2].as_ref().unwrap().as_ref().unwrap().mine,
            "logins compare without case"
        );
        assert_eq!(
            got[3].as_ref().err().map(String::as_str),
            Some("github: Could not resolve to a Repository")
        );
        assert!(matches!(got[4], Ok(None)), "no such number");

        let refused = parse_lookup(
            &json!({ "errors": [{ "message": "Bad credentials" }] }),
            &refs[..1],
            &source,
        );
        assert_eq!(
            refused[0].as_ref().err().map(String::as_str),
            Some("github: Bad credentials")
        );
    }

    fn pull(id: &str, relation: Relation) -> PullRequest {
        PullRequest {
            tracker: "ado".into(),
            kind: Kind::AzureDevOps,
            id: id.into(),
            key: format!("!{id}"),
            title: "T".into(),
            url: String::new(),
            repo: "web".into(),
            repo_url: String::new(),
            relation,
            review_requested: false,
            author: "Someone".into(),
            author_avatar: None,
            branch: "b".into(),
            base: "main".into(),
            draft: false,
            fork: false,
            conflicts: false,
            checks: None,
            review: None,
            comments: None,
            updated: None,
            ticket: None,
        }
    }

    fn ticket(key: &str) -> Ticket {
        Ticket {
            tracker: "jira".into(),
            kind: Kind::Jira,
            id: key.into(),
            key: key.into(),
            url: String::new(),
            repo: None,
        }
    }

    #[test]
    fn a_queued_pull_request_joins_the_inbox_once() {
        let mut out = Inbox {
            pulls: vec![pull("1", Relation::Created)],
            ..Default::default()
        };
        // Already there as yours: it gets the ticket and stays yours.
        place(
            &mut out,
            Found {
                pull: pull("1", Relation::Matched),
                mine: true,
            },
            Relation::Matched,
            &ticket("WEB-1"),
        );
        // Waiting for anybody.
        place(
            &mut out,
            Found {
                pull: pull("2", Relation::Matched),
                mine: false,
            },
            Relation::Matched,
            &ticket("WEB-2"),
        );
        // Yours, not already read: not a review.
        place(
            &mut out,
            Found {
                pull: pull("3", Relation::Matched),
                mine: true,
            },
            Relation::Matched,
            &ticket("WEB-3"),
        );
        // Picked by you.
        place(
            &mut out,
            Found {
                pull: pull("4", Relation::Matched),
                mine: false,
            },
            Relation::Assigned,
            &ticket("WEB-4"),
        );
        let got: Vec<(&str, Relation, bool, Option<&str>)> = out
            .pulls
            .iter()
            .map(|p| {
                (
                    p.id.as_str(),
                    p.relation,
                    p.review_requested,
                    p.ticket.as_ref().map(|t| t.key.as_str()),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("1", Relation::Created, false, Some("WEB-1")),
                ("2", Relation::Matched, false, Some("WEB-2")),
                ("4", Relation::Assigned, true, Some("WEB-4")),
            ]
        );
    }

    #[test]
    fn the_reviewer_field_is_found_by_name_and_must_be_a_person() {
        let fields = json!([
            { "id": "summary", "name": "Summary", "schema": { "type": "string" } },
            { "id": "customfield_10200", "name": "Responsible Reviewer", "schema": { "type": "string" } },
            { "id": "customfield_10201", "name": "Responsible reviewer", "schema": { "type": "user" } },
            { "id": "customfield_10300", "name": "Testers", "schema": { "type": "array", "items": "user" } },
        ]);
        assert_eq!(
            reviewer_field(&fields, "Responsible Reviewer").unwrap(),
            Field {
                id: "customfield_10201".into(),
                multi: false
            }
        );
        assert_eq!(
            reviewer_field(&fields, "testers").unwrap(),
            Field {
                id: "customfield_10300".into(),
                multi: true
            }
        );
        assert!(
            reviewer_field(&fields, "Summary")
                .unwrap_err()
                .contains("not a person")
        );
        assert!(
            reviewer_field(&fields, "Nope")
                .unwrap_err()
                .contains("no field")
        );
    }

    #[test]
    fn a_ticket_is_picked_once_and_only_from_the_ready_status() {
        let q = queue();
        let me = "acc-me";
        let them = json!({ "accountId": "acc-2", "displayName": "Ada" });
        assert_eq!(
            standing("Ready for Review", &Value::Null, &q, me),
            Standing::Ready
        );
        assert_eq!(
            standing("ready for review", &json!([]), &q, me),
            Standing::Ready
        );
        assert_eq!(
            standing("Review", &json!({ "accountId": me }), &q, me),
            Standing::Yours
        );
        assert_eq!(
            standing("Review", &them, &q, me),
            Standing::Refused("was picked by Ada".into())
        );
        assert_eq!(
            standing("Ready for Review", &json!([them]), &q, me),
            Standing::Refused("has Ada as its Responsible Reviewer already".into())
        );
        assert_eq!(
            standing("In Progress", &Value::Null, &q, me),
            Standing::Refused("is in In Progress, not Ready for Review".into())
        );
    }

    #[test]
    fn the_move_is_found_by_where_it_goes() {
        let body = json!({ "transitions": [
            { "id": "11", "name": "Back", "to": { "name": "In Progress" } },
            { "id": "21", "name": "Start review", "to": { "name": "Review" }, "isAvailable": false },
            { "id": "31", "name": "Pick", "to": { "name": "Review" } },
        ]});
        assert_eq!(transition_to(&body, "review").as_deref(), Some("31"));
        assert_eq!(transition_to(&body, "Done"), None);
    }

    #[test]
    fn a_field_is_put_back_as_it_was() {
        assert_eq!(put_back(&Value::Null), Value::Null);
        assert_eq!(
            put_back(&json!({ "accountId": "a", "displayName": "A" })),
            json!({ "accountId": "a" })
        );
        assert_eq!(
            put_back(&json!([{ "accountId": "a", "active": true }])),
            json!([{ "accountId": "a" }])
        );
    }
}
