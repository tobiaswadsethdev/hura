//! Which git host a session is working against, and what that implies.
//!
//! Two things differ between hosts and nothing else does: the policy rules that
//! let git reach them, and how git authenticates to them. Both are derived from
//! the repo URL rather than configured, because the URL is the one thing a
//! session always has and cannot be wrong about.
//!
//! GitHub is github.com and GitHub Enterprise Cloud with data residency, where
//! an enterprise has a host of its own under `ghe.com` (`NAME.ghe.com`). The
//! git endpoints there have github.com's paths, and the API is a host of its
//! own, `api.NAME.ghe.com`, as `api.github.com` is github.com's (measured with
//! `gh` against one on 2026-12-17). A GitHub Enterprise Server's host cannot
//! be told from its URL, so it is not recognised here.
//!
//! Azure DevOps is the awkward one. `dev.azure.com` serves the git endpoints
//! and the REST API from a single host, its paths carry a *project* between the
//! organisation and the repository, and the URL the web UI hands you has the
//! organisation in the userinfo position -- which changes how git authenticates.
//! See [`Remote::parse`].

/// A git host `hura` knows how to authenticate git to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forge {
    GitHub,
    AzureDevOps,
}

impl Forge {
    /// The policy rule that grants this forge's git traffic, as named in the
    /// shipped templates, so a message about a denied push can name the block
    /// to look at rather than saying "check your policy".
    pub fn policy_rule(self) -> &'static str {
        match self {
            Forge::GitHub => "github_git",
            Forge::AzureDevOps => "azure_git",
        }
    }

    /// The kind of credential that authenticates git to it.
    pub fn credential(self) -> crate::credentials::Kind {
        match self {
            Forge::GitHub => crate::credentials::Kind::GitHub,
            Forge::AzureDevOps => crate::credentials::Kind::AzureDevOpsPat,
        }
    }

    /// The credential kind's name, which is what the create form preselects by.
    pub fn provider_profile(self) -> &'static str {
        self.credential().name()
    }

    /// Environment variable the placeholder for git's credential is in.
    ///
    /// Not the credential. The sandbox runtime's proxy writes the real value
    /// over the placeholder in the headers of requests to the forge's hosts,
    /// so the value is safe to write into a git config, and the secret never
    /// exists inside the sandbox at all. See [`crate::credentials`]. On GitHub
    /// it is not `GITHUB_TOKEN`, which stands for the token in the form the
    /// API takes, but the Basic credential git needs.
    pub fn git_credential_env(self) -> &'static str {
        match self {
            Forge::GitHub => crate::credentials::GITHUB_BASIC_ENV,
            Forge::AzureDevOps => self.credential().env(),
        }
    }

    /// Shell expression evaluating to an `Authorization` header value.
    ///
    /// HTTP Basic on both forges, with the placeholder as it is, because the
    /// proxy swaps only an exact match: the stored value is already the whole
    /// Basic credential, which is how [`crate::credentials::Credential::grant`]
    /// stores it. A bearer token fails on both, in their own ways. Azure DevOps
    /// answers a PAT sent as one with a 302 to an Entra sign-in page rather
    /// than a 401, which is a singularly unhelpful way to fail; GitHub's git
    /// endpoints answer with a 401, which git turns into "could not read
    /// Username".
    pub fn auth_header_expr(self) -> String {
        format!(r#"Authorization: Basic ${}"#, self.git_credential_env())
    }
}

/// Shell that leaves a ready-to-use `git -c` argument in `$git_auth`, and the
/// bare header in `$auth_header` for curl.
///
/// Both are empty when the credential variable is unset, and every git call
/// below is written to work either way -- because a public repository needs no
/// credential and requiring a provider to clone one would be a regression.
///
/// `http.extraHeader` rather than a credential helper or a URL with userinfo.
/// A helper would have to be written and installed in the image; userinfo makes
/// git demand a password for that username *before* it sends anything, so it
/// fails with "could not read Username" while the proxy waits to swap in a
/// credential for a request git never makes.
pub fn git_auth_prelude(forge: Forge) -> String {
    format!(
        r#"git_auth=''
auth_header=''
if [ -n "${{{var}:-}}" ]; then
  auth_header="{header}"
  git_auth="http.extraHeader=$auth_header"
fi
# Wrapper so every later call is credential-agnostic: with no token this is a
# plain `git`, and the -c argument is never passed as an empty string (which
# git rejects rather than ignores).
gitc() {{
  if [ -n "$git_auth" ]; then git -c "$git_auth" "$@"; else git "$@"; fi
}}
"#,
        var = forge.git_credential_env(),
        header = forge.auth_header_expr(),
    )
}

impl std::fmt::Display for Forge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(match self {
            Forge::GitHub => "github",
            Forge::AzureDevOps => "azure-devops",
        })
    }
}

/// Where GitHub serves git for everyone: the host a `github` credential is for
/// unless its config says otherwise.
pub const GITHUB_HOST: &str = "github.com";

/// Whether `host` is a GitHub Enterprise Cloud host with data residency:
/// exactly one label under `ghe.com`, such as `octo.ghe.com`. `ghe.com`
/// itself is GitHub's site about the product, and a deeper name, such as
/// `api.octo.ghe.com`, is a service of one, not a place git is served from.
pub fn is_ghe_com(host: &str) -> bool {
    host.to_ascii_lowercase()
        .strip_suffix(".ghe.com")
        .is_some_and(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// Whether git on `host` is GitHub's: github.com, or a GHE.com host.
pub fn is_github_host(host: &str) -> bool {
    host.eq_ignore_ascii_case(GITHUB_HOST) || is_ghe_com(host)
}

/// The host GitHub's REST and GraphQL APIs answer on for git on `host`:
/// `api.github.com` for github.com, and `api.NAME.ghe.com` for `NAME.ghe.com`.
/// What `gh` talks to, so what a token for the API is sent to.
pub fn github_api_host(host: &str) -> String {
    format!("api.{}", host.to_ascii_lowercase())
}

/// A parsed remote: enough to clone it, push to it, and open a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub forge: Forge,
    pub host: String,
    /// GitHub owner, or Azure DevOps organisation.
    pub org: String,
    /// Azure DevOps project. GitHub has no equivalent level.
    pub project: Option<String>,
    pub repo: String,
    /// The URL to hand to `git clone`, with any userinfo removed.
    pub clone_url: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error(
        "`{0}` is an SSH remote; hura clones over HTTPS so the sandbox needs no key.\n\
         Use the HTTPS URL for the same repository instead."
    )]
    Ssh(String),
    #[error(
        "could not tell which git host `{0}` is; hura knows github.com, NAME.ghe.com and \
         dev.azure.com"
    )]
    UnknownHost(String),
    #[error("`{url}` is missing the {missing} part of a {forge} repository path")]
    Incomplete {
        url: String,
        missing: &'static str,
        forge: Forge,
    },
}

/// Whether `url` is git's scp-like SSH form, `user@host:path`: no scheme, and
/// a user and a colon before the first slash.
fn is_scp_like(url: &str) -> bool {
    if url.contains("://") {
        return false;
    }
    let head = url.split('/').next().unwrap_or(url);
    head.split_once('@')
        .is_some_and(|(_, rest)| rest.contains(':'))
}

impl Remote {
    /// Parse a repository URL.
    ///
    /// Accepts the forms each host's UI actually hands out, which for Azure
    /// DevOps includes `https://org@dev.azure.com/org/project/_git/repo` -- the
    /// default offered by the "Clone" button. The userinfo is stripped rather
    /// than kept: with a username in the URL git demands a password for it
    /// before sending anything, and fails with "could not read Username" even
    /// though the proxy would have swapped a working credential into the
    /// request. Without it git sends the placeholder's header, the proxy swaps
    /// in the real one, and there is nothing to prompt for.
    pub fn parse(url: &str) -> Result<Self, Error> {
        let url = url.trim();

        // scp-like SSH remotes have no scheme and a colon before the path. The
        // user is `git` on github.com and Azure DevOps, and the enterprise's
        // own name on GHE.com (`octo@octo.ghe.com:owner/repo`), so any user.
        if url.starts_with("ssh://") || is_scp_like(url) {
            return Err(Error::Ssh(url.to_string()));
        }

        let (scheme, rest) = url
            .split_once("://")
            .map_or(("https", url), |(s, r)| (s, r));
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        // Drop userinfo, and any port, to get the bare host.
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host_port.split(':').next().unwrap_or(host_port);

        let segments: Vec<&str> = path
            .trim_end_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();

        let clone_url = format!("{scheme}://{host_port}/{}", segments.join("/"));
        let strip_git = |s: &str| s.trim_end_matches(".git").to_string();

        // Legacy Azure DevOps organisations still answer on
        // `<org>.visualstudio.com`, and plenty of long-lived remotes use it.
        let is_azure = host == "dev.azure.com"
            || host.ends_with(".visualstudio.com")
            || host == "ssh.dev.azure.com";

        if is_azure {
            // `_git` separates the project from the repository, and is the only
            // reliable landmark: an organisation, a project or a repository can
            // all contain characters that make positional parsing wrong.
            let split = segments.iter().position(|s| *s == "_git");
            let Some(i) = split else {
                return Err(Error::Incomplete {
                    url: url.to_string(),
                    missing: "`_git/`",
                    forge: Forge::AzureDevOps,
                });
            };
            let repo = match segments.get(i + 1) {
                Some(r) => strip_git(r),
                None => {
                    return Err(Error::Incomplete {
                        url: url.to_string(),
                        missing: "repository",
                        forge: Forge::AzureDevOps,
                    });
                }
            };
            // On `<org>.visualstudio.com` the organisation is in the hostname
            // and absent from the path, so the path segments before `_git` are
            // the project alone.
            let before: Vec<&str> = segments[..i].to_vec();
            let (org, project) = if host.ends_with(".visualstudio.com") {
                let org = host.trim_end_matches(".visualstudio.com").to_string();
                (org, before.first().map(|s| (*s).to_string()))
            } else {
                match before.split_first() {
                    Some((org, tail)) => {
                        ((*org).to_string(), tail.first().map(|s| (*s).to_string()))
                    }
                    None => {
                        return Err(Error::Incomplete {
                            url: url.to_string(),
                            missing: "organisation",
                            forge: Forge::AzureDevOps,
                        });
                    }
                }
            };
            // A repository with the same name as its project is addressable
            // without repeating it, so the project falls back to the repo name
            // -- which is what the REST API needs in the path either way.
            let project = project.or_else(|| Some(repo.clone()));
            return Ok(Remote {
                forge: Forge::AzureDevOps,
                host: host.to_string(),
                org,
                project,
                repo,
                clone_url,
            });
        }

        let host = host.to_ascii_lowercase();
        let github = if host == GITHUB_HOST || host == "www.github.com" {
            Some(GITHUB_HOST.to_string())
        } else if is_ghe_com(&host) {
            Some(host.clone())
        } else {
            None
        };
        if let Some(host) = github {
            let mut it = segments.iter();
            let owner = it.next().ok_or_else(|| Error::Incomplete {
                url: url.to_string(),
                missing: "owner",
                forge: Forge::GitHub,
            })?;
            let repo = it.next().ok_or_else(|| Error::Incomplete {
                url: url.to_string(),
                missing: "repository",
                forge: Forge::GitHub,
            })?;
            // A GHE.com host lower-cased in the URL git is given too, since it
            // is what the credential's secret is bound to. github.com's is
            // left as it was written.
            let clone_url = if is_ghe_com(&host) {
                let port = host_port.split_once(':').map_or("", |(_, p)| p);
                let port = if port.is_empty() {
                    String::new()
                } else {
                    format!(":{port}")
                };
                format!("{scheme}://{host}{port}/{}", segments.join("/"))
            } else {
                clone_url
            };
            return Ok(Remote {
                forge: Forge::GitHub,
                host,
                org: (*owner).to_string(),
                project: None,
                repo: strip_git(repo),
                clone_url,
            });
        }

        Err(Error::UnknownHost(url.to_string()))
    }

    /// Human-readable identity, for the preview pane and messages.
    pub fn slug(&self) -> String {
        match &self.project {
            Some(p) => format!("{}/{}/{}", self.org, p, self.repo),
            None => format!("{}/{}", self.org, self.repo),
        }
    }

    /// The REST endpoint that opens a pull request.
    ///
    /// Azure DevOps only. GitHub's is not built here because `gh` is in the
    /// image and knows its own API; Azure DevOps has no equivalent CLI short of
    /// installing the Azure CLI plus its devops extension, which is a Python
    /// runtime and change to the image for a single POST.
    pub fn pull_request_url(&self) -> Option<String> {
        if self.forge != Forge::AzureDevOps {
            return None;
        }
        let project = self.project.as_deref()?;
        Some(format!(
            "https://{host}/{org}/{project}/_apis/git/repositories/{repo}/pullrequests?api-version=7.1",
            host = self.host,
            org = self.org,
            project = project,
            repo = self.repo,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_url_the_azure_devops_clone_button_gives_you() {
        // Note the organisation in the userinfo position: this is the default
        // the web UI offers, and the form most likely to be pasted in.
        let r =
            Remote::parse("https://contoso@dev.azure.com/contoso/MyProject/_git/MyRepo").unwrap();
        assert_eq!(r.forge, Forge::AzureDevOps);
        assert_eq!(r.host, "dev.azure.com");
        assert_eq!(r.org, "contoso");
        assert_eq!(r.project.as_deref(), Some("MyProject"));
        assert_eq!(r.repo, "MyRepo");
        assert_eq!(r.slug(), "contoso/MyProject/MyRepo");
    }

    /// The userinfo has to go. With a username in the URL git asks for that
    /// user's password before it sends anything, and fails with "could not read
    /// Username" while the proxy sits ready to swap a credential into a
    /// request git never makes.
    #[test]
    fn userinfo_is_stripped_from_the_clone_url() {
        for url in [
            "https://contoso@dev.azure.com/contoso/P/_git/R",
            "https://anything@dev.azure.com/contoso/P/_git/R",
        ] {
            let r = Remote::parse(url).unwrap();
            assert_eq!(r.clone_url, "https://dev.azure.com/contoso/P/_git/R");
            assert!(!r.clone_url.contains('@'), "{url}");
        }
        // A URL that never had userinfo must come back unchanged.
        let r = Remote::parse("https://dev.azure.com/contoso/P/_git/R").unwrap();
        assert_eq!(r.clone_url, "https://dev.azure.com/contoso/P/_git/R");
    }

    #[test]
    fn parses_azure_devops_without_a_project() {
        // A repo named the same as its project is addressable without it.
        let r = Remote::parse("https://dev.azure.com/contoso/_git/Shared").unwrap();
        assert_eq!(r.org, "contoso");
        assert_eq!(r.repo, "Shared");
        assert_eq!(
            r.project.as_deref(),
            Some("Shared"),
            "the REST path needs a project, and the repo name is the one it means"
        );
    }

    /// Long-lived remotes still point at the pre-2018 hostname, where the
    /// organisation is in the host rather than the path.
    #[test]
    fn parses_the_legacy_visualstudio_com_host() {
        let r = Remote::parse("https://contoso.visualstudio.com/MyProject/_git/MyRepo").unwrap();
        assert_eq!(r.forge, Forge::AzureDevOps);
        assert_eq!(r.org, "contoso");
        assert_eq!(r.project.as_deref(), Some("MyProject"));
        assert_eq!(r.repo, "MyRepo");
    }

    #[test]
    fn parses_github() {
        for url in [
            "https://github.com/octocat/Hello-World.git",
            "https://github.com/octocat/Hello-World",
            "https://github.com/octocat/Hello-World/",
        ] {
            let r = Remote::parse(url).unwrap();
            assert_eq!(r.forge, Forge::GitHub, "{url}");
            assert_eq!(r.org, "octocat");
            assert_eq!(r.repo, "Hello-World", "{url}");
            assert_eq!(r.project, None, "github has no project level");
            assert_eq!(r.slug(), "octocat/Hello-World");
        }
    }

    /// GitHub Enterprise Cloud with data residency: an enterprise's own host
    /// under `ghe.com`, with github.com's paths. The host is kept, since it is
    /// where git is sent and what picks the credential.
    #[test]
    fn parses_a_ghe_com_host_as_github() {
        for url in [
            "https://contoso.ghe.com/contoso/webapp.git",
            "https://contoso.ghe.com/contoso/webapp",
            "https://CONTOSO.ghe.com/contoso/webapp/",
            "https://someone@contoso.ghe.com/contoso/webapp.git",
        ] {
            let r = Remote::parse(url).unwrap();
            assert_eq!(r.forge, Forge::GitHub, "{url}");
            assert_eq!(r.host, "contoso.ghe.com", "{url}");
            assert_eq!(r.org, "contoso");
            assert_eq!(r.repo, "webapp", "{url}");
            assert_eq!(r.project, None);
            assert!(
                r.clone_url
                    .starts_with("https://contoso.ghe.com/contoso/webapp"),
                "{url}: {}",
                r.clone_url
            );
        }
        assert_eq!(github_api_host("contoso.ghe.com"), "api.contoso.ghe.com");
        assert_eq!(github_api_host(GITHUB_HOST), "api.github.com");
        // github.com's host is still github.com, however it was written.
        let r = Remote::parse("https://www.github.com/o/r").unwrap();
        assert_eq!(r.host, "github.com");
    }

    /// One label under `ghe.com` and nothing else: not GitHub's own site, not
    /// a service host of an enterprise's, and not a look-alike that merely
    /// contains the name.
    #[test]
    fn only_one_label_under_ghe_com_is_an_enterprise_host() {
        for host in ["contoso.ghe.com", "CONTOSO.GHE.COM", "my-org2.ghe.com"] {
            assert!(is_ghe_com(host), "{host}");
            assert!(is_github_host(host), "{host}");
        }
        for host in [
            "ghe.com",
            ".ghe.com",
            "api.contoso.ghe.com",
            "contoso.ghe.com.example.io",
            "contosoghe.com",
            "-contoso.ghe.com",
            "github.example.com",
        ] {
            assert!(!is_ghe_com(host), "{host}");
            assert!(!is_github_host(host), "{host}");
        }
        assert!(is_github_host("github.com"));
        assert!(is_github_host("GitHub.com"));
    }

    /// `_git` is the landmark, not a position. An organisation, project or repo
    /// can be named anything, including `_git`-adjacent things, and counting
    /// segments from the left breaks on the no-project form.
    #[test]
    fn azure_parsing_keys_off_the_git_landmark() {
        let r =
            Remote::parse("https://dev.azure.com/org/Project.With.Dots/_git/repo.name").unwrap();
        assert_eq!(r.project.as_deref(), Some("Project.With.Dots"));
        assert_eq!(r.repo, "repo.name");

        // `.git` is stripped from the repository, but a repo legitimately
        // containing "git" in its name keeps it.
        let r = Remote::parse("https://dev.azure.com/o/p/_git/gitignore.git").unwrap();
        assert_eq!(r.repo, "gitignore");
    }

    #[test]
    fn builds_the_pull_request_endpoint() {
        let r = Remote::parse("https://dev.azure.com/contoso/MyProject/_git/MyRepo").unwrap();
        assert_eq!(
            r.pull_request_url().unwrap(),
            "https://dev.azure.com/contoso/MyProject/_apis/git/repositories/MyRepo/pullrequests?api-version=7.1"
        );
        // GitHub goes through `gh`, so there is no URL to build.
        let gh = Remote::parse("https://github.com/o/r").unwrap();
        assert_eq!(gh.pull_request_url(), None);
    }

    /// An SSH remote cannot work: the policy allows HTTPS to a named host, and
    /// the sandbox has no key. Saying so beats a confusing network denial.
    #[test]
    fn ssh_remotes_are_rejected_with_an_explanation() {
        for url in [
            "git@github.com:octocat/Hello-World.git",
            "git@ssh.dev.azure.com:v3/contoso/MyProject/MyRepo",
            "ssh://git@ssh.dev.azure.com/v3/contoso/P/R",
            // GHE.com's SSH user is the enterprise's name, not `git`.
            "contoso@contoso.ghe.com:contoso/webapp.git",
        ] {
            let e = Remote::parse(url).unwrap_err();
            assert!(matches!(e, Error::Ssh(_)), "{url} -> {e:?}");
            assert!(e.to_string().contains("HTTPS"), "{url}");
        }
    }

    #[test]
    fn unknown_hosts_and_incomplete_paths_are_rejected() {
        for url in [
            "https://gitlab.com/o/r",
            // A GitHub Enterprise Server cannot be told from its URL.
            "https://github.example.com/o/r",
        ] {
            assert!(
                matches!(Remote::parse(url), Err(Error::UnknownHost(_))),
                "{url}"
            );
        }
        assert!(matches!(
            Remote::parse("https://contoso.ghe.com/onlyowner"),
            Err(Error::Incomplete { .. })
        ));
        assert!(matches!(
            Remote::parse("https://github.com/onlyowner"),
            Err(Error::Incomplete { .. })
        ));
        // Azure DevOps without the `_git` landmark is not a repository URL --
        // this is what a project's overview page looks like.
        assert!(matches!(
            Remote::parse("https://dev.azure.com/contoso/MyProject"),
            Err(Error::Incomplete { .. })
        ));
        let e = Remote::parse("https://dev.azure.com/contoso/MyProject").unwrap_err();
        assert!(e.to_string().contains("_git"), "{e}");
    }

    /// The exact URL the personal-org Clone button produced, kept because it is
    /// the form a user is most likely to paste and exercises userinfo, an org
    /// that repeats as the project, and a repo of the same name again.
    #[test]
    fn parses_the_personal_org_url() {
        let r = Remote::parse(
            "https://tobiaswadseth0266@dev.azure.com/tobiaswadseth0266/test/_git/test",
        )
        .unwrap();
        assert_eq!(r.org, "tobiaswadseth0266");
        assert_eq!(r.project.as_deref(), Some("test"));
        assert_eq!(r.repo, "test");
        assert_eq!(
            r.clone_url,
            "https://dev.azure.com/tobiaswadseth0266/test/_git/test"
        );
        assert_eq!(
            r.pull_request_url().unwrap(),
            "https://dev.azure.com/tobiaswadseth0266/test/_apis/git/repositories/test/pullrequests?api-version=7.1"
        );
    }

    /// Both forges want the token as a Basic *password*. Measured: sent as a
    /// bearer token, Azure DevOps answers 302 to an Entra sign-in page, so
    /// getting this wrong does not even look like an auth failure, and GitHub's
    /// git endpoints answer 401. The placeholder goes in bare, since the proxy
    /// only replaces an exact match, and the encoding is done on the host when
    /// the secret is stored. On GitHub it is not `GITHUB_TOKEN`, which is the
    /// token as the API takes it.
    #[test]
    fn both_forges_authenticate_git_as_basic() {
        let az = Forge::AzureDevOps.auth_header_expr();
        assert_eq!(az, "Authorization: Basic $AZURE_DEVOPS_PAT");

        let gh = Forge::GitHub.auth_header_expr();
        assert_eq!(gh, "Authorization: Basic $HURA_GITHUB_BASIC");
    }

    /// A public repository must still clone with no provider attached, so the
    /// prelude has to degrade to a plain `git` rather than passing an empty
    /// `-c` argument -- which git rejects rather than ignoring.
    #[test]
    fn the_auth_prelude_degrades_without_a_credential() {
        for forge in [Forge::AzureDevOps, Forge::GitHub] {
            let p = git_auth_prelude(forge);
            assert!(
                p.contains(&format!("${{{}:-}}", forge.git_credential_env())),
                "{p}"
            );
            assert!(p.contains(r#"else git "$@""#), "plain git fallback: {p}");
            assert!(p.contains("http.extraHeader="), "{p}");
            // curl needs the bare header as well as git needing the -c form.
            assert!(p.contains("auth_header="), "{p}");
        }
    }

    /// Each forge names the policy block that grants it, so a denied push can
    /// point at the thing to look at.
    #[test]
    fn each_forge_names_its_policy_rule_and_provider() {
        assert_eq!(Forge::AzureDevOps.policy_rule(), "azure_git");
        assert_eq!(Forge::AzureDevOps.provider_profile(), "azure-devops-pat");
        assert_eq!(Forge::GitHub.policy_rule(), "github_git");
        assert_eq!(Forge::GitHub.provider_profile(), "github");
        // Padded, so it can share a column with the other fields.
        assert_eq!(format!("{:<13}|", Forge::AzureDevOps), "azure-devops |");
    }
}
