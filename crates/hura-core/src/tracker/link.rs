//! A link to a ticket or a pull request, as the tracker that can read it.
//!
//! Somebody pastes a Jira ticket into a chat, an agent answers with the pull
//! request it opened, a ticket's description points at another one. Each is a
//! link to something one of the account's trackers already reads, and opening
//! it beside the sidebar keeps it where the rest of the work is, rather than
//! in a browser tab. So a link is matched against the trackers before it goes
//! to the browser: by the host the tracker is on, then by the path of the
//! tracker's own pages.
//!
//! Only what the apps read in full is matched: a Jira ticket, a Fizzy card,
//! and a pull request on GitHub or Azure DevOps. A GitHub issue or an Azure
//! DevOps work item is read in the browser, as from the sidebar, so its link
//! goes on there. Matching says nothing about whether the tracker *can* read
//! it -- a repository the token cannot see, a card since deleted -- which is
//! for the app to find out by asking, and to send the link on to the browser
//! when it cannot.
//!
//! The phone matches with its own copy of this, in Swift, against the same
//! cases: `link-cases.json` beside this file.

use serde::{Deserialize, Serialize};

use super::review::{azure_link, github_link};
use super::{Kind, Source, fizzy, github_web, jira_site};

/// What a link opens in the app.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, rename = "TrackerLink"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "kebab-case")]
pub enum Target {
    /// A ticket, by the key [`issue`](super::issue) reads it with: `WEB-12`,
    /// or a Fizzy card as `{account}#{number}`, the account by the number in
    /// its address.
    Ticket {
        tracker: String,
        kind: Kind,
        key: String,
    },
    /// A pull request, as [`pull`](super::pull) reads it: `owner/name` on
    /// GitHub, the repository's name on Azure DevOps.
    Pull {
        tracker: String,
        kind: Kind,
        repo: String,
        id: String,
    },
}

/// Which of `trackers` reads what `url` links to, and as what. `None` for
/// any other link, which is the browser's.
pub fn resolve(trackers: &[Source], url: &str) -> Option<Target> {
    let url = url.trim();
    let host = host(url)?;
    github(trackers, url)
        .or_else(|| azure(trackers, url))
        .or_else(|| ticket(trackers, url, &host))
}

/// A pull request on github.com or a server one of the GitHub trackers is on.
fn github(trackers: &[Source], url: &str) -> Option<Target> {
    let link = github_link(url)?;
    let on_host: Vec<&Source> = trackers
        .iter()
        .filter(|t| t.kind == Kind::GitHub && host_of(&github_web(t)).as_ref() == Some(&link.host))
        .collect();
    let full = format!("{}/{}", link.owner, link.repo);
    // The one that names its repository, since that is the token meant for
    // it; otherwise the first on the host.
    let t = on_host
        .iter()
        .find(|t| {
            t.repo
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(&full))
        })
        .or(on_host.first())?;
    Some(Target::Pull {
        tracker: t.name.clone(),
        kind: Kind::GitHub,
        repo: full,
        id: link.number.to_string(),
    })
}

/// A pull request in an organisation one of the Azure DevOps trackers reads.
fn azure(trackers: &[Source], url: &str) -> Option<Target> {
    let link = azure_link(url)?;
    let in_org: Vec<&Source> = trackers
        .iter()
        .filter(|t| {
            t.kind == Kind::AzureDevOps
                && t.org
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(&link.org))
        })
        .collect();
    // A tracker reads one project's pull requests: the one for the link's,
    // or else one in its organisation, whose answer says.
    let t = in_org
        .iter()
        .find(|t| {
            t.project
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&link.project))
        })
        .or(in_org.first())?;
    Some(Target::Pull {
        tracker: t.name.clone(),
        kind: Kind::AzureDevOps,
        repo: link.repo,
        id: link.id.to_string(),
    })
}

/// A Jira ticket or a Fizzy card, on the site one of those trackers is on.
fn ticket(trackers: &[Source], url: &str, host: &str) -> Option<Target> {
    let path = path(url);
    trackers.iter().find_map(|t| {
        let key = match t.kind {
            Kind::Jira if host_of(jira_site(t)).as_deref() == Some(host) => jira_key(url, &path)?,
            Kind::Fizzy if host_of(&fizzy::site(t)).as_deref() == Some(host) => {
                match path.as_slice() {
                    [account, "cards", number, ..] if is_number(account) && is_number(number) => {
                        format!("{account}#{number}")
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(Target::Ticket {
            tracker: t.name.clone(),
            kind: t.kind,
            key,
        })
    })
}

/// `https://Acme.atlassian.net:443/browse/X` → `acme.atlassian.net:443`: what
/// two addresses are compared by. A bare host is one.
fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The host of a web address; anything else has none.
fn host(url: &str) -> Option<String> {
    let lower = url.get(..8)?.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return None;
    }
    host_of(url)
}

/// The path's segments, without the host, the query or the fragment.
fn path(url: &str) -> Vec<&str> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    rest.split('/').skip(1).filter(|s| !s.is_empty()).collect()
}

/// The ticket a Jira page is about: `/browse/WEB-12`, a project's issue
/// list at `…/issues/WEB-12`, or a board with one open, `?selectedIssue=`.
fn jira_key(url: &str, path: &[&str]) -> Option<String> {
    let after = |word: &str| {
        path.iter()
            .position(|s| s.eq_ignore_ascii_case(word))
            .and_then(|i| path.get(i + 1))
            .filter(|k| is_jira_key(k))
    };
    if let Some(k) = after("browse").or_else(|| after("issues")) {
        return Some(k.to_ascii_uppercase());
    }
    let query = url.split_once('?')?.1.split('#').next()?;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(name, _)| *name == "selectedIssue")
        .map(|(_, k)| k)
        .filter(|k| is_jira_key(k))
        .map(str::to_ascii_uppercase)
}

/// `WEB-12`: a project key, a letter then letters, digits or underscores,
/// and a number.
fn is_jira_key(s: &str) -> bool {
    let Some((project, number)) = s.rsplit_once('-') else {
        return false;
    };
    project
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && project
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && is_number(number)
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The cases the phone's copy is held to as well.
    #[test]
    fn every_shared_case_resolves_as_written() {
        let cases: Value = serde_json::from_str(include_str!("link-cases.json")).unwrap();
        let trackers: Vec<Source> = serde_json::from_value(cases["trackers"].clone()).unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let url = case["url"].as_str().unwrap();
            let want: Option<Target> = serde_json::from_value(case["opens"].clone()).unwrap();
            assert_eq!(resolve(&trackers, url), want, "{url}");
        }
    }
}
