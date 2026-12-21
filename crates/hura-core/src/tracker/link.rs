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
    resolve_all(trackers, url).into_iter().next()
}

/// Every one of `trackers` that may read what `url` links to, the likeliest
/// first: the first is [`resolve`]'s. Two trackers on one GitHub host, with
/// tokens that see different repositories, both match a link there, and only
/// asking says which can read it, so the window asks each in turn. Empty for
/// any other link.
pub fn resolve_all(trackers: &[Source], url: &str) -> Vec<Target> {
    let url = url.trim();
    let Some(host) = host(url) else {
        return Vec::new();
    };
    let pulls = github(trackers, url);
    if !pulls.is_empty() {
        return pulls;
    }
    let pulls = azure(trackers, url);
    if !pulls.is_empty() {
        return pulls;
    }
    ticket(trackers, url, &host)
}

/// `of` with the ones `first` holds for moved to the front, each part in the
/// order it was in.
fn first_where(of: Vec<&Source>, first: impl Fn(&Source) -> bool) -> Vec<&Source> {
    let (mut front, back): (Vec<_>, Vec<_>) = of.into_iter().partition(|t| first(t));
    front.extend(back);
    front
}

/// A pull request on github.com or a server one of the GitHub trackers is on.
fn github(trackers: &[Source], url: &str) -> Vec<Target> {
    let Some(link) = github_link(url) else {
        return Vec::new();
    };
    let on_host: Vec<&Source> = trackers
        .iter()
        .filter(|t| t.kind == Kind::GitHub && host_of(&github_web(t)).as_ref() == Some(&link.host))
        .collect();
    let full = format!("{}/{}", link.owner, link.repo);
    // The one that names its repository first, since that is the token meant
    // for it; then the rest on the host.
    let names = |t: &Source| {
        t.repo
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(&full))
    };
    first_where(on_host, names)
        .into_iter()
        .map(|t| Target::Pull {
            tracker: t.name.clone(),
            kind: Kind::GitHub,
            repo: full.clone(),
            id: link.number.to_string(),
        })
        .collect()
}

/// A pull request in an organisation one of the Azure DevOps trackers reads.
fn azure(trackers: &[Source], url: &str) -> Vec<Target> {
    let Some(link) = azure_link(url) else {
        return Vec::new();
    };
    let in_org: Vec<&Source> = trackers
        .iter()
        .filter(|t| {
            t.kind == Kind::AzureDevOps
                && t.org
                    .as_deref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(&link.org))
        })
        .collect();
    // A tracker reads one project's pull requests: the one for the link's
    // first, then the rest in its organisation, whose answers say.
    let names = |t: &Source| {
        t.project
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&link.project))
    };
    first_where(in_org, names)
        .into_iter()
        .map(|t| Target::Pull {
            tracker: t.name.clone(),
            kind: Kind::AzureDevOps,
            repo: link.repo.clone(),
            id: link.id.to_string(),
        })
        .collect()
}

/// A Jira ticket or a Fizzy card, on the site one of those trackers is on.
fn ticket(trackers: &[Source], url: &str, host: &str) -> Vec<Target> {
    let path = path(url);
    trackers
        .iter()
        .filter_map(|t| {
            let key = match t.kind {
                Kind::Jira if host_of(jira_site(t)).as_deref() == Some(host) => {
                    jira_key(url, &path)?
                }
                Kind::Fizzy if host_of(&fizzy::site(t)).as_deref() == Some(host) => {
                    match path.as_slice() {
                        [account, "cards", number, ..]
                            if is_number(account) && is_number(number) =>
                        {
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
        .collect()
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

// ------------------------------------------------------ pull request links

/// `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct AzureLink {
    pub org: String,
    pub project: String,
    pub repo: String,
    pub id: u64,
}

/// `https://{host}/{owner}/{repo}/pull/{number}`, on github.com or a server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct GitHubLink {
    /// Lowercased, without a port's worth of anything else.
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

/// One link, `https://{host}/{owner}/{repo}/pull/{number}`, and anything
/// after the number (`/files`, `#discussion_r1`). Any host: which ones are
/// GitHub is for the trackers to say.
fn github_link(word: &str) -> Option<GitHubLink> {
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
fn azure_link(word: &str) -> Option<AzureLink> {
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

    fn github(name: &str, site: Option<&str>, repo: Option<&str>) -> Source {
        serde_json::from_value(serde_json::json!({
            "kind": "git-hub", "name": name, "site": site, "repo": repo,
        }))
        .unwrap()
    }

    fn trackers_of(targets: Vec<Target>) -> Vec<String> {
        targets
            .into_iter()
            .map(|t| match t {
                Target::Pull { tracker, .. } | Target::Ticket { tracker, .. } => tracker,
            })
            .collect()
    }

    /// Two tokens on one GHE.com host, one for a team's repositories and one
    /// for the organisation: a link there is asked of each, so one the first
    /// cannot see still opens with the other.
    #[test]
    fn every_tracker_on_a_github_host_is_asked_the_one_naming_the_repository_first() {
        let trackers = vec![
            github("github", None, None),
            github(
                "octo-team",
                Some("https://octo.ghe.com"),
                Some("octo/team-site"),
            ),
            github("octo", Some("https://octo.ghe.com"), None),
            github(
                "octo-shop",
                Some("https://octo.ghe.com/"),
                Some("octo/Shop"),
            ),
        ];
        let url = "https://octo.ghe.com/octo/shop/pull/11474/files";
        assert_eq!(
            trackers_of(resolve_all(&trackers, url)),
            ["octo-shop", "octo-team", "octo"]
        );
        assert_eq!(
            resolve(&trackers, url),
            Some(Target::Pull {
                tracker: "octo-shop".into(),
                kind: Kind::GitHub,
                repo: "octo/shop".into(),
                id: "11474".into(),
            })
        );
        let elsewhere = "https://octo.ghe.com/octo/api/pull/2";
        assert_eq!(
            trackers_of(resolve_all(&trackers, elsewhere)),
            ["octo-team", "octo", "octo-shop"]
        );
        assert_eq!(
            trackers_of(resolve_all(&trackers, "https://github.com/o/r/pull/1")),
            ["github"]
        );
        assert!(resolve_all(&trackers, "https://other.ghe.com/octo/shop/pull/1").is_empty());
    }

    /// An organisation's trackers, the link's project first.
    #[test]
    fn every_azure_tracker_in_the_organisation_is_asked_the_links_project_first() {
        let cases: Value = serde_json::from_str(include_str!("link-cases.json")).unwrap();
        let trackers: Vec<Source> = serde_json::from_value(cases["trackers"].clone()).unwrap();
        let url = "https://dev.azure.com/contoso/Shop/_git/storefront/pullrequest/26056";
        assert_eq!(trackers_of(resolve_all(&trackers, url)), ["shop", "web"]);
        assert!(resolve_all(&trackers, "https://example.com/x").is_empty());
        assert!(resolve_all(&trackers, "not a link").is_empty());
    }

    #[test]
    fn pull_request_links_are_read_in_every_address_form() {
        let azure = |url| azure_link(url).map(|l| (l.org, l.project, l.repo, l.id));
        let github = |url| github_link(url).map(|l| (l.host, l.owner, l.repo, l.number));
        let az = |o: &str, p: &str, r: &str, id| Some((o.into(), p.into(), r.into(), id));
        let gh = |h: &str, o: &str, r: &str, n| Some((h.into(), o.into(), r.into(), n));
        assert_eq!(
            azure(
                "https://dev.azure.com/contoso/My%20Project/_git/Web.Server/pullrequest/26056?_a=files"
            ),
            az("contoso", "My Project", "Web.Server", 26056)
        );
        assert_eq!(
            azure("https://contoso.visualstudio.com/tools/_git/web/pullrequest/12#x"),
            az("contoso", "tools", "web", 12)
        );
        assert_eq!(
            azure("https://dev.azure.com/contoso/tools/_git/web/commit/abc"),
            None
        );
        assert_eq!(
            azure("https://dev.azure.com/contoso/_git/web/pullrequest/1"),
            None,
            "no project"
        );
        assert_eq!(
            azure("https://dev.azure.com/contoso/p/_git/web/pullrequest/"),
            None
        );
        assert_eq!(
            github("https://github.com/o/r/pull/3/files"),
            gh("github.com", "o", "r", 3)
        );
        assert_eq!(
            github("https://GitHub.Example.com/team/api.server/pull/41#discussion_r9"),
            gh("github.example.com", "team", "api.server", 41)
        );
        assert_eq!(github("https://github.com/o/r/issues/4"), None);
        assert_eq!(github("https://github.com/o/r/pull/x"), None);
        assert_eq!(github("https://github.com/../r/pull/1"), None);
    }
}
