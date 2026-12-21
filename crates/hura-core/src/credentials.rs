//! The credentials a session can be given, and how each one reaches it.
//!
//! A credential is configured once, in `[credentials.NAME]`, as a *kind* and a
//! place the value comes from: a host command that prints it, or a 1Password
//! or AWS Secrets Manager reference. hura never reads the value. When a session
//! is created with a credential ticked, its sandbox gets a secret scoped to it
//! alone, made from that same reference, and the sandbox runtime resolves it
//! on the host.
//!
//! Inside the sandbox the credential is a placeholder: a random string in the
//! variable the tool reads (`CLAUDE_CODE_OAUTH_TOKEN`, `AZURE_DEVOPS_PAT`,
//! `GITHUB_TOKEN`). The runtime's proxy swaps it for the real value in the
//! headers of requests to that kind's hosts, and nowhere else. A session
//! created without the credential has neither the placeholder nor a secret
//! behind it, so ticking the box per session still decides something.
//!
//! A GitHub token is two secrets, because GitHub takes it in two forms and the
//! proxy only swaps an exact match. Its REST API, which `gh` talks to, takes
//! `Authorization: Bearer <token>`, so `GITHUB_TOKEN` stands for the token as
//! it is, on `api.github.com`. Its git endpoints on `github.com` answer a
//! bearer token with a 401 (measured with a fine-grained token and with `gh`'s
//! own OAuth token, the latter also as `token <token>`) and take HTTP Basic. So
//! `HURA_GITHUB_BASIC` stands for `base64("x-access-token:" + token)`, on
//! `github.com`, which is what the clone's `http.extraHeader` sends.
//! `GH_TOKEN` gets the API placeholder too: the runtime sets one of its own for
//! a GitHub service hura does not use, `gh` reads it before `GITHUB_TOKEN`,
//! and with no secret behind it `gh` went out unauthenticated.
//!
//! A GitHub credential is for one host, github.com unless its config names a
//! GitHub Enterprise Cloud one (`host = "octo.ghe.com"`). The Basic form goes
//! to that host and the token as it is to its API host, `api.octo.ghe.com`.
//! `gh` reads `GH_TOKEN` for any `ghe.com` host, but only recognises a
//! repository's remote there when `GH_HOST` names it (measured: with the token
//! alone it said no remote pointed to a known GitHub host), so a credential
//! for another host than github.com sets that too.
//!
//! Three kinds have no fixed hosts, because what they reach is the repository's
//! business rather than hura's, and the config file names it:
//!
//! * **`azure-cli`** mints Entra access tokens with the host's own `az`, one
//!   secret per resource (`https://vault.azure.net`, ...), each sent only to
//!   the hosts listed for it. The sandbox has no Azure CLI and no login, only
//!   the image's stand-in `az`, which answers `az account get-access-token`
//!   with the resource's placeholder (see `hurad/images/hura-base/az`). Azure.Identity's
//!   `AzureCliCredential` asks exactly that, so code written for a developer's
//!   laptop runs unchanged.
//! * **`nuget-feed`** is a private NuGet feed's password. NuGet builds its own
//!   `Authorization: Basic base64(user:password)`, so a plain placeholder would
//!   be encoded before the proxy could see it. Instead the sandbox's NuGet is
//!   given a user and a random password whose encoding *is* the placeholder,
//!   and the value stored behind it is the encoding of the real password.
//! * **`docker-registry`** is a login to a private container registry, for the
//!   sandbox's own Docker Engine. The same trick as a feed, since Docker also
//!   builds `Basic base64(user:password)` itself: the sandbox's Docker CLI is
//!   given, in `DOCKER_AUTH_CONFIG`, a login whose encoding is the placeholder,
//!   and the value behind it is `base64(username:password)` of the real one.
//!   Every registry a session logs in to goes in that one variable.
//!
//! A token from `az` lives about an hour, so those secrets are re-resolved on
//! a timer (`refresh`), which the runtime does without the sandbox noticing.

use std::io::Read as _;

use sbx_client::{SecretSource, SecretSpec};

use crate::seed::sh_quote;

/// What a credential is for, which decides where it is sent and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The long-lived token `claude setup-token` makes, backed by the Claude
    /// subscription rather than billed per token.
    ClaudeOauth,
    /// An Azure DevOps personal access token: git and the REST API.
    AzureDevOpsPat,
    /// A GitHub token: git over HTTPS and `gh`.
    GitHub,
    /// Entra access tokens from the host's Azure CLI, per resource.
    AzureCli,
    /// The password of a private NuGet feed.
    NugetFeed,
    /// A login to a private container registry, for `docker pull`.
    DockerRegistry,
    /// An OpenAI API key, for Codex billed per token.
    OpenAiApiKey,
    /// A ChatGPT plan's access token, for Codex through the ChatGPT backend.
    /// What a Codex account signed in on the server is; see
    /// [`crate::agent_auth`].
    CodexChatGpt,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::ClaudeOauth,
        Kind::OpenAiApiKey,
        Kind::CodexChatGpt,
        Kind::AzureDevOpsPat,
        Kind::GitHub,
        Kind::AzureCli,
        Kind::NugetFeed,
        Kind::DockerRegistry,
    ];

    /// The name the config file and the create form use. The same names the
    /// OpenShell provider profiles had, so a `providers` list and the form's
    /// preselection keep meaning the same thing.
    pub fn name(self) -> &'static str {
        match self {
            Kind::ClaudeOauth => "claude-code-oauth",
            Kind::AzureDevOpsPat => "azure-devops-pat",
            Kind::GitHub => "github",
            Kind::AzureCli => "azure-cli",
            Kind::NugetFeed => "nuget-feed",
            Kind::DockerRegistry => "docker-registry",
            Kind::OpenAiApiKey => "openai-api-key",
            Kind::CodexChatGpt => "codex-chatgpt",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// The hosts whose requests carry the value behind [`Kind::env`]. Empty
    /// for the kinds whose hosts the config file names, and for GitHub, whose
    /// hosts are the credential's own (see [`Delivery::GitHub`]).
    pub fn hosts(self) -> &'static [&'static str] {
        match self {
            Kind::ClaudeOauth => &["api.anthropic.com", "platform.claude.com"],
            Kind::AzureDevOpsPat => &["dev.azure.com"],
            Kind::OpenAiApiKey => &["api.openai.com"],
            Kind::CodexChatGpt => &["chatgpt.com"],
            Kind::GitHub | Kind::AzureCli | Kind::NugetFeed | Kind::DockerRegistry => &[],
        }
    }

    /// The variable the placeholder is put in: the one the tool reads. For
    /// the two kinds that set one per resource or feed, what each starts
    /// with; for a registry, the one variable every login shares.
    pub fn env(self) -> &'static str {
        match self {
            Kind::ClaudeOauth => "CLAUDE_CODE_OAUTH_TOKEN",
            Kind::AzureDevOpsPat => "AZURE_DEVOPS_PAT",
            Kind::GitHub => "GITHUB_TOKEN",
            Kind::AzureCli => AZURE_TOKEN_ENV,
            Kind::NugetFeed => NUGET_CREDENTIALS_ENV,
            Kind::DockerRegistry => DOCKER_AUTH_CONFIG_ENV,
            Kind::OpenAiApiKey => "OPENAI_API_KEY",
            Kind::CodexChatGpt => CODEX_TOKEN_ENV,
        }
    }

    /// How a placeholder for this kind starts. Shaped like the real thing for
    /// Claude, so a client that checks a token's prefix before sending it
    /// sends the placeholder rather than refusing it.
    fn prefix(self) -> &'static str {
        match self {
            Kind::ClaudeOauth => "sk-ant-oat01-hura",
            Kind::OpenAiApiKey => "sk-proj-hura",
            Kind::CodexChatGpt => "hura-codex-",
            Kind::AzureDevOpsPat | Kind::GitHub | Kind::NugetFeed | Kind::DockerRegistry => {
                "hura-cred-"
            }
            Kind::AzureCli => "hura-az-",
        }
    }
}

/// The variable a ChatGPT access token's placeholder is in. Codex reads it as
/// the bearer of the model provider the seeder configures, whose requests go
/// to `chatgpt.com`; see `seed::codex_config`.
pub const CODEX_TOKEN_ENV: &str = "HURA_CODEX_TOKEN";

/// The variable a GitHub credential's git placeholder is in: the whole Basic
/// credential, so `Authorization: Basic $HURA_GITHUB_BASIC` is the header git
/// sends. The seeding script writes that into the clone's `http.extraHeader`.
pub const GITHUB_BASIC_ENV: &str = "HURA_GITHUB_BASIC";

/// The variable `gh` reads first, before `GITHUB_TOKEN`. The runtime sets it
/// in every sandbox to a placeholder of its own (`gho_sbxproxymana...`), for
/// its built-in GitHub service, which hura does not use: with no secret behind
/// that placeholder, `gh` was refused as an invalid token and its API calls
/// went out unauthenticated, at 60 an hour per address (measured). A value
/// given at create replaces the runtime's (measured), so a GitHub credential
/// puts its API placeholder here as well.
const GH_TOKEN_ENV: &str = "GH_TOKEN";

/// The variable that tells `gh` which host it works against. Set for a
/// credential for a GHE.com host: without it `gh` takes a remote there for an
/// unknown host and refuses to work in the clone (measured, gh 2.102), and
/// with it, it reads the token from `GH_TOKEN` and calls `api.NAME.ghe.com`.
const GH_HOST_ENV: &str = "GH_HOST";

/// The user GitHub's git endpoints are given the token with. Any user works
/// with a personal access token (measured: this, an empty one, and the
/// account's own login); this one is also the user GitHub documents for an
/// app's installation token, so it is right for every token a user could pick.
const GITHUB_GIT_USER: &str = "x-access-token";

/// What the image's `az` reads a resource's placeholder from, followed by
/// [`resource_slug`]. The two have to agree; a test runs the script to check.
const AZURE_TOKEN_ENV: &str = "HURA_AZURE_TOKEN_";

/// The variable NuGet reads a source's credentials from, followed by the
/// source's key in `NuGet.config`. NuGet's own convention, so nothing in the
/// repository has to change for a sandbox to restore from the feed.
const NUGET_CREDENTIALS_ENV: &str = "NuGetPackageSourceCredentials_";

/// The user the sandbox's NuGet is given for a feed. Azure DevOps ignores the
/// user of a PAT or a token; it only has to be the same on both sides.
const NUGET_USER: &str = "hura";

/// The variable the Docker CLI reads logins from when it is set, in the shape
/// of `~/.docker/config.json`: `{"auths": {"<registry>": {"auth": "..."}}}`.
/// A variable rather than the file, so a registry login is given to a sandbox
/// the way every other credential is, at create, with nothing to seed.
/// Measured: Docker 29's CLI pulls with it set and is refused without it.
const DOCKER_AUTH_CONFIG_ENV: &str = "DOCKER_AUTH_CONFIG";

/// What a registry's placeholder is also put in, followed by the registry
/// as [`slug`] spells it: the whole Basic credential, for a `curl` to the
/// registry's API, and the variable the runtime's secret is named by.
const DOCKER_REGISTRY_ENV: &str = "HURA_DOCKER_REGISTRY_";

/// The user the sandbox's Docker is given for a registry. Only the encoding
/// of `user:password` reaches the proxy, so it only has to agree with itself.
const DOCKER_USER: &str = "hura";

/// How long an `az` token secret is kept before `az` is asked again. Entra
/// access tokens live an hour or more, so half an hour never sends a stale one.
pub const AZURE_REFRESH_DEFAULT: &str = "30m";

/// Where a credential's value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A command run on the host, in a shell, whose stdout is the value.
    Command(String),
    /// A 1Password `op://` reference or an AWS Secrets Manager ARN.
    Ref(String),
}

/// One Entra resource an `azure-cli` credential mints tokens for, and the
/// hosts its token is sent to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// As `az account get-access-token --resource` takes it:
    /// `https://vault.azure.net`.
    pub resource: String,
    pub hosts: Vec<String>,
}

/// How a credential's value reaches a sandbox, which is what differs between
/// the kinds beyond their names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// One value, to the kind's own hosts: the agent's and Azure DevOps'.
    Value(Source),
    /// A GitHub token, for git on `host` and for its API.
    GitHub {
        source: Source,
        /// Where its git is: `github.com`, or a GitHub Enterprise Cloud host,
        /// `octo.ghe.com`. Its API host follows from it
        /// ([`crate::forge::github_api_host`]).
        host: String,
    },
    /// A NuGet feed's password, to the hosts the feed is served from.
    Feed {
        source: Source,
        /// The source's key in `NuGet.config`, such as `MyPackages`.
        feed: String,
        hosts: Vec<String>,
    },
    /// Tokens the host's `az` mints, one secret per resource.
    Azure {
        /// The Azure CLI on the host. `az` unless the config says where.
        az: String,
        resources: Vec<Resource>,
    },
    /// A password for a container registry, logged in as `username`.
    Registry {
        source: Source,
        /// As Docker names it in an image reference and in its config:
        /// `myregistry.azurecr.io`.
        registry: String,
        /// The user the registry takes this password with. For a token from
        /// `az acr login --expose-token`, the all-zero GUID it prints.
        username: String,
        /// Where Docker sends the login: the registry's token service, which
        /// is the registry itself unless the config says otherwise.
        hosts: Vec<String>,
    },
}

/// One `[credentials.NAME]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credential {
    pub name: String,
    pub kind: Kind,
    pub delivery: Delivery,
    /// How long the runtime keeps the value before resolving it again, as it
    /// reads durations (`30m`). `None` leaves its default, which resolves it
    /// when a request needs it; `azure-cli` defaults to
    /// [`AZURE_REFRESH_DEFAULT`] instead, since every value it has expires.
    pub refresh: Option<String>,
}

/// What a sandbox is given for one credential: variables set when it is
/// made, and the secrets added to it right after, each standing behind a
/// placeholder in one of those variables.
///
/// Both halves are decided together because they have to agree, and the
/// variables cannot come later: the runtime only sets a sandbox's variables
/// when it creates it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Grant {
    pub env: Vec<(String, String)>,
    pub secrets: Vec<SecretSpec>,
    /// Container registries Docker is given a login for, as (registry,
    /// placeholder). Not in `env`, because every credential's logins go in
    /// one variable; [`docker_auth_config`] writes it.
    pub registries: Vec<(String, String)>,
}

/// The `DOCKER_AUTH_CONFIG` variable carrying every registry login in
/// `grants`, or `None` when there are none.
pub fn docker_auth_config<'a>(
    grants: impl IntoIterator<Item = &'a Grant>,
) -> Option<(String, String)> {
    let auths: serde_json::Map<String, serde_json::Value> = grants
        .into_iter()
        .flat_map(|g| g.registries.iter())
        .map(|(registry, placeholder)| {
            (registry.clone(), serde_json::json!({ "auth": placeholder }))
        })
        .collect();
    if auths.is_empty() {
        return None;
    }
    Some((
        DOCKER_AUTH_CONFIG_ENV.to_string(),
        serde_json::json!({ "auths": auths }).to_string(),
    ))
}

impl Credential {
    /// A credential of one of the kinds that carry a single value to their
    /// own hosts. A GitHub one is for github.com; [`Self::github`] names
    /// another host.
    pub fn value(name: &str, kind: Kind, source: Source) -> Credential {
        if kind == Kind::GitHub {
            return Credential::github(name, source, crate::forge::GITHUB_HOST);
        }
        Credential {
            name: name.to_string(),
            kind,
            delivery: Delivery::Value(source),
            refresh: None,
        }
    }

    /// A GitHub credential for git on `host`.
    pub fn github(name: &str, source: Source, host: &str) -> Credential {
        Credential {
            name: name.to_string(),
            kind: Kind::GitHub,
            delivery: Delivery::GitHub {
                source,
                host: host.to_ascii_lowercase(),
            },
            refresh: None,
        }
    }

    /// The git host a GitHub credential is for, and `None` for every other
    /// kind.
    pub fn github_host(&self) -> Option<&str> {
        match &self.delivery {
            Delivery::GitHub { host, .. } => Some(host),
            _ => None,
        }
    }

    /// What the sandbox `sandbox` gets for this credential, under fresh
    /// placeholders.
    pub fn grant(&self, sandbox: &str) -> Grant {
        self.grant_with(sandbox, &mut random_hex)
    }

    /// [`Self::grant`], with the random part of each placeholder drawn from
    /// `fresh`, so a test can see what goes where.
    fn grant_with(&self, sandbox: &str, fresh: &mut dyn FnMut() -> String) -> Grant {
        match &self.delivery {
            Delivery::Value(source) => {
                let placeholder = format!("{}{}", self.kind.prefix(), fresh());
                Grant {
                    env: vec![(self.kind.env().to_string(), placeholder.clone())],
                    secrets: vec![self.value_secret(sandbox, source, &placeholder)],
                    registries: Vec::new(),
                }
            }
            Delivery::GitHub { source, host } => {
                let placeholder = format!("{}{}", self.kind.prefix(), fresh());
                let mut grant = Grant {
                    env: vec![
                        (self.kind.env().to_string(), placeholder.clone()),
                        (GH_TOKEN_ENV.to_string(), placeholder.clone()),
                    ],
                    // The token as it is, for the API, which `gh` sends as a
                    // bearer.
                    secrets: vec![SecretSpec {
                        sandbox: sandbox.to_string(),
                        hosts: vec![crate::forge::github_api_host(host)],
                        env: self.kind.env().to_string(),
                        source: match source {
                            Source::Command(cmd) => SecretSource::Command(cmd.clone()),
                            Source::Ref(r) => SecretSource::Ref(r.clone()),
                        },
                        placeholder: Some(placeholder),
                        refresh: self.refresh.clone(),
                    }],
                    registries: Vec::new(),
                };
                if host != crate::forge::GITHUB_HOST {
                    grant.env.push((GH_HOST_ENV.to_string(), host.clone()));
                }
                // Git's form of a GitHub token. Only from a command, which can
                // be wrapped to store the encoding: a reference names one
                // stored value, and that is already the API's. Without it git
                // sends no header at all, which still clones a public
                // repository; `hurad doctor` says what to write instead.
                if let Source::Command(_) = source {
                    let basic = format!("{}{}", self.kind.prefix(), fresh());
                    grant
                        .env
                        .push((GITHUB_BASIC_ENV.to_string(), basic.clone()));
                    grant.secrets.push(SecretSpec {
                        sandbox: sandbox.to_string(),
                        hosts: vec![host.clone()],
                        env: GITHUB_BASIC_ENV.to_string(),
                        source: login_source(source, GITHUB_GIT_USER),
                        placeholder: Some(basic),
                        refresh: self.refresh.clone(),
                    });
                }
                grant
            }
            Delivery::Feed {
                source,
                feed,
                hosts,
            } => {
                let password = fresh();
                let placeholder = base64(format!("{NUGET_USER}:{password}").as_bytes());
                let header_env = format!("HURA_NUGET_FEED_{}", slug(feed));
                Grant {
                    env: vec![
                        (
                            format!("{NUGET_CREDENTIALS_ENV}{feed}"),
                            format!("Username={NUGET_USER};Password={password}"),
                        ),
                        // The placeholder itself, which is the whole Basic
                        // credential: `Authorization: Basic $HURA_NUGET_FEED_X`
                        // works for curl or a `dotnet nuget push`.
                        (header_env.clone(), placeholder.clone()),
                    ],
                    secrets: vec![SecretSpec {
                        sandbox: sandbox.to_string(),
                        hosts: hosts.clone(),
                        env: header_env,
                        source: basic_source(source),
                        placeholder: Some(placeholder),
                        refresh: self.refresh.clone(),
                    }],
                    registries: Vec::new(),
                }
            }
            Delivery::Registry {
                source,
                registry,
                username,
                hosts,
            } => {
                // Docker hands the user and password to its engine, which
                // builds `Basic base64(user:password)` for the registry's
                // token service: a placeholder in the password alone would be
                // encoded before the proxy saw it, so the whole encoding is.
                let password = fresh();
                let placeholder = base64(format!("{DOCKER_USER}:{password}").as_bytes());
                let header_env = format!("{DOCKER_REGISTRY_ENV}{}", slug(registry));
                Grant {
                    env: vec![(header_env.clone(), placeholder.clone())],
                    secrets: vec![SecretSpec {
                        sandbox: sandbox.to_string(),
                        hosts: hosts.clone(),
                        env: header_env,
                        source: login_source(source, username),
                        placeholder: Some(placeholder.clone()),
                        refresh: self.refresh.clone(),
                    }],
                    registries: vec![(registry.clone(), placeholder)],
                }
            }
            Delivery::Azure { az, resources } => {
                let mut grant = Grant::default();
                for r in resources {
                    let env = azure_token_env(&r.resource);
                    let placeholder = format!("{}{}", self.kind.prefix(), fresh());
                    grant.env.push((env.clone(), placeholder.clone()));
                    grant.secrets.push(SecretSpec {
                        sandbox: sandbox.to_string(),
                        hosts: r.hosts.clone(),
                        env,
                        source: SecretSource::Command(format!(
                            "{az} account get-access-token --resource {} --query accessToken -o tsv",
                            sh_quote(&r.resource)
                        )),
                        placeholder: Some(placeholder),
                        refresh: Some(
                            self.refresh
                                .clone()
                                .unwrap_or_else(|| AZURE_REFRESH_DEFAULT.to_string()),
                        ),
                    });
                }
                grant
            }
        }
    }

    /// The secret for a single-value kind, under `placeholder`.
    ///
    /// The value is what the proxy writes over the placeholder, so it has to
    /// be what belongs in the header. A Claude token goes in as it is. An
    /// Azure DevOps PAT is HTTP Basic with the token as the password
    /// and an empty user, `base64(":" + pat)`: from a command, the command is
    /// wrapped so the runtime stores that form, and the sandbox sends
    /// `Authorization: Basic <placeholder>`. A reference cannot be wrapped,
    /// so for Azure DevOps it has to name the encoded form itself.
    fn value_secret(&self, sandbox: &str, source: &Source, placeholder: &str) -> SecretSpec {
        let source = match self.kind {
            Kind::AzureDevOpsPat => basic_source(source),
            _ => match source {
                Source::Command(cmd) => SecretSource::Command(cmd.clone()),
                Source::Ref(r) => SecretSource::Ref(r.clone()),
            },
        };
        SecretSpec {
            sandbox: sandbox.to_string(),
            hosts: self.kind.hosts().iter().map(|h| (*h).to_string()).collect(),
            env: self.kind.env().to_string(),
            source,
            placeholder: Some(placeholder.to_string()),
            refresh: self.refresh.clone(),
        }
    }
}

/// A secret's source as the runtime on this machine will run it.
///
/// Every command here is POSIX shell: a user's own, and the wrappers put around
/// one. The runtime runs a command with the host's shell, which on Windows is
/// `cmd` (measured, sbx v0.54.0: a probe's `echo` wrote the rest of its line
/// out and the value came back empty). So on Windows each command is written to
/// a script in the state directory, and the runtime is given Git Bash and that
/// script, two quoted paths that `cmd` reads as they are, where a command in
/// `cmd`'s quoting would need escaping that POSIX quoting cannot survive. The
/// script is named for its contents, so one command is one file however many
/// sessions are given it. Elsewhere, and for a reference, the source as it is.
pub fn for_this_host(source: &SecretSource) -> Result<SecretSource, String> {
    if !cfg!(windows) || !matches!(source, SecretSource::Command(_)) {
        return Ok(source.clone());
    }
    let bash = crate::host::posix_shell().ok_or(
        "a credential's command is POSIX shell, and on Windows it is run by Git for \
         Windows' bash, which is not installed",
    )?;
    through_git_bash(
        source,
        &bash,
        &crate::state::dir().join("credential-commands"),
    )
}

/// [`for_this_host`]'s Windows half, with the shell and the directory handed
/// in so it can be tested anywhere.
fn through_git_bash(
    source: &SecretSource,
    bash: &std::path::Path,
    dir: &std::path::Path,
) -> Result<SecretSource, String> {
    let SecretSource::Command(command) = source else {
        return Ok(source.clone());
    };
    crate::state::private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let script = dir.join(format!("{:016x}.sh", {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        command.hash(&mut h);
        h.finish()
    }));
    if std::fs::read_to_string(&script).ok().as_deref() != Some(command.as_str()) {
        crate::state::write_private(&script, command)
            .map_err(|e| format!("{}: {e}", script.display()))?;
    }
    Ok(SecretSource::Command(format!(
        "\"{}\" \"{}\"",
        crate::host::script_path(bash),
        crate::host::script_path(&script)
    )))
}

/// A password's source, made to store `base64(":" + password)`: what an
/// `Authorization: Basic` header carries for a token with an empty user,
/// which is how Azure DevOps takes a PAT and an Entra token alike.
fn basic_source(source: &Source) -> SecretSource {
    match source {
        Source::Command(cmd) => SecretSource::Command(format!(
            "printf ':%s' \"$(sh -c {})\" | base64 -w0",
            sh_quote(cmd)
        )),
        Source::Ref(r) => SecretSource::Ref(r.clone()),
    }
}

/// A password's source, made to store `base64(username:password)`: the Basic
/// credential Docker's engine sends a registry's token service, and the one
/// git sends GitHub. A reference cannot be wrapped, so it has to name a secret
/// that already holds the encoded form.
fn login_source(source: &Source, username: &str) -> SecretSource {
    match source {
        Source::Command(cmd) => SecretSource::Command(format!(
            "printf '%s:%s' {} \"$(sh -c {})\" | base64 -w0",
            sh_quote(username),
            sh_quote(cmd)
        )),
        Source::Ref(r) => SecretSource::Ref(r.clone()),
    }
}

/// The variable a resource's placeholder is in.
pub fn azure_token_env(resource: &str) -> String {
    format!("{AZURE_TOKEN_ENV}{}", resource_slug(resource))
}

/// A resource as the tail of a variable name: no scheme, no `/.default`
/// scope suffix, upper case, and `_` for anything that is not a letter or a
/// digit. `https://vault.azure.net` is `VAULT_AZURE_NET`. The image's `az`
/// derives the same, from the `--resource` or `--scope` it is asked for.
pub fn resource_slug(resource: &str) -> String {
    let r = resource.trim();
    let r = r.split_once("://").map_or(r, |(_, rest)| rest);
    let r = r.strip_suffix("/.default").unwrap_or(r);
    slug(r.trim_end_matches('/'))
}

fn slug(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Standard base64, padded: the alphabet `base64 -w0` and HTTP Basic use.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A fresh placeholder for a credential of this kind.
///
/// Random rather than derived, so nothing outside the sandbox can work one
/// out, and long enough that it never turns up in a request by accident.
pub fn placeholder(kind: Kind) -> String {
    format!("{}{}", kind.prefix(), random_hex())
}

/// Twelve random bytes as hex, for a value nothing outside hura can guess.
pub(crate) fn random_hex() -> String {
    let mut bytes = [0u8; 12];
    // /dev/urandom does not fail on Linux once the system is up. If it ever
    // did, a placeholder made from the clock and the pid is still unique per
    // sandbox, which is what the runtime needs; the secret behind it is
    // scoped to the one sandbox either way.
    let random = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !random {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let seed = now ^ u128::from(std::process::id());
        bytes.copy_from_slice(&seed.to_le_bytes()[..12]);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows the runtime runs a command with `cmd`, so it is given Git
    /// Bash and a script holding the command, as two quoted paths.
    #[test]
    fn a_command_reaches_cmd_as_git_bash_and_a_script() {
        let dir = std::env::temp_dir().join(format!("hura-cred-cmd-{}", random_hex()));
        let bash = std::path::Path::new("C:/Program Files/Git/bin/bash.exe");
        let command = "printf '%s' \"$(tr -d '\\r\\n' < C:/tokens/claude)\" | base64 -w0";
        let SecretSource::Command(given) =
            through_git_bash(&SecretSource::Command(command.into()), bash, &dir).unwrap()
        else {
            panic!("a command stays a command")
        };
        assert!(
            given.starts_with("\"C:/Program Files/Git/bin/bash.exe\" \""),
            "{given}"
        );
        let script = given.rsplit('"').nth(1).unwrap();
        assert!(script.ends_with(".sh"), "{given}");
        assert!(!given.contains('|'), "nothing for `cmd` to read: {given}");
        assert_eq!(std::fs::read_to_string(script).unwrap(), command);
        // The same command is the same file.
        let again = through_git_bash(&SecretSource::Command(command.into()), bash, &dir).unwrap();
        assert_eq!(again, SecretSource::Command(given));
        // A reference is the runtime's to resolve, and is left alone.
        let r = SecretSource::Ref("op://vault/item/field".into());
        assert_eq!(through_git_bash(&r, bash, &dir).unwrap(), r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Placeholders numbered in the order they are drawn.
    fn counter() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("r{n}")
        }
    }

    fn sh(script: &str) -> String {
        let out = crate::host::sh().args(["-c", script]).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn kinds_round_trip_through_their_names() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.name()), Some(k));
        }
        assert_eq!(Kind::parse("nope"), None);
    }

    #[test]
    fn placeholders_are_fresh_and_shaped_by_kind() {
        let a = placeholder(Kind::ClaudeOauth);
        let b = placeholder(Kind::ClaudeOauth);
        assert_ne!(a, b);
        assert!(a.starts_with("sk-ant-oat01-hura"));
        assert_eq!(a.len(), "sk-ant-oat01-hura".len() + 24);
        assert!(placeholder(Kind::GitHub).starts_with("hura-cred-"));
    }

    /// An Azure DevOps PAT from a command is stored already encoded, so the
    /// header the sandbox sends is the placeholder and nothing around it.
    #[test]
    fn an_azure_devops_command_is_wrapped_to_store_the_basic_form() {
        let c = Credential::value(
            "ado",
            Kind::AzureDevOpsPat,
            Source::Command("cat ~/.config/hura/ado-pat".into()),
        );
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [("AZURE_DEVOPS_PAT".to_string(), "hura-cred-r1".to_string())]
        );
        let [spec] = grant.secrets.as_slice() else {
            panic!("one secret: {grant:?}");
        };
        assert_eq!(spec.hosts, ["dev.azure.com"]);
        assert_eq!(spec.env, "AZURE_DEVOPS_PAT");
        assert_eq!(spec.placeholder.as_deref(), Some("hura-cred-r1"));
        assert_eq!(spec.refresh, None);
        assert_eq!(
            spec.source,
            SecretSource::Command(
                "printf ':%s' \"$(sh -c 'cat ~/.config/hura/ado-pat')\" | base64 -w0".into()
            )
        );

        let claude = Credential::value(
            "claude",
            Kind::ClaudeOauth,
            Source::Ref("op://Private/claude/token".into()),
        );
        assert_eq!(
            claude.grant("hura-a").secrets[0].source,
            SecretSource::Ref("op://Private/claude/token".into())
        );
    }

    /// The wrapper runs the user's command through `sh -c` exactly as written,
    /// whatever quotes it has, and encodes what it printed.
    #[test]
    fn the_wrapped_command_produces_the_basic_credential() {
        let c = Credential::value(
            "ado",
            Kind::AzureDevOpsPat,
            Source::Command("echo 'it'\"'\"'s-a-pat' | tr -d '\\n'".into()),
        );
        let SecretSource::Command(wrapped) = c.grant("s").secrets[0].source.clone() else {
            panic!("a command stays a command");
        };
        let encoded = sh(&wrapped);
        let decoded = sh(&format!("printf %s {} | base64 -d", sh_quote(&encoded)));
        assert_eq!(decoded, ":it's-a-pat");
    }

    /// A GitHub token is two secrets: as it is for the API, which `gh` sends
    /// as a bearer, and encoded as Basic for git on github.com, which answers
    /// a bearer with a 401. Each placeholder is swapped on its own host only,
    /// and `gh`'s own variable holds the API's rather than the runtime's.
    #[test]
    fn a_github_command_is_a_bearer_for_the_api_and_basic_for_git() {
        let cmd = "echo 'github_pat_it'\"'\"'s' | tr -d '\\n'";
        let c = Credential::value("gh", Kind::GitHub, Source::Command(cmd.into()));
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [
                ("GITHUB_TOKEN".to_string(), "hura-cred-r1".to_string()),
                ("GH_TOKEN".to_string(), "hura-cred-r1".to_string()),
                ("HURA_GITHUB_BASIC".to_string(), "hura-cred-r2".to_string()),
            ]
        );
        let [api, git] = grant.secrets.as_slice() else {
            panic!("two secrets: {grant:?}");
        };
        assert_eq!(api.hosts, ["api.github.com"]);
        assert_eq!(api.env, "GITHUB_TOKEN");
        assert_eq!(api.placeholder.as_deref(), Some("hura-cred-r1"));
        assert_eq!(api.source, SecretSource::Command(cmd.into()));

        assert_eq!(git.sandbox, "hura-a");
        assert_eq!(git.hosts, ["github.com"]);
        assert_eq!(git.env, "HURA_GITHUB_BASIC");
        assert_eq!(git.placeholder.as_deref(), Some("hura-cred-r2"));
        assert_eq!(git.refresh, None);
        let SecretSource::Command(wrapped) = &git.source else {
            panic!("a command stays a command");
        };
        let encoded = sh(wrapped);
        let decoded = sh(&format!("printf %s {} | base64 -d", sh_quote(&encoded)));
        assert_eq!(decoded, "x-access-token:github_pat_it's");
    }

    /// A credential for a GHE.com host is the same two secrets, sent to that
    /// host and to its own API host instead of github.com's, and it tells
    /// `gh` which host it works against.
    #[test]
    fn a_ghe_com_credential_goes_to_its_host_and_its_api_host() {
        let c = Credential::github(
            "work",
            Source::Command("gh auth token --hostname contoso.ghe.com".into()),
            "Contoso.ghe.com",
        );
        assert_eq!(c.github_host(), Some("contoso.ghe.com"));
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [
                ("GITHUB_TOKEN".to_string(), "hura-cred-r1".to_string()),
                ("GH_TOKEN".to_string(), "hura-cred-r1".to_string()),
                ("GH_HOST".to_string(), "contoso.ghe.com".to_string()),
                ("HURA_GITHUB_BASIC".to_string(), "hura-cred-r2".to_string()),
            ]
        );
        let [api, git] = grant.secrets.as_slice() else {
            panic!("two secrets: {grant:?}");
        };
        assert_eq!(api.hosts, ["api.contoso.ghe.com"]);
        assert_eq!(api.env, "GITHUB_TOKEN");
        assert_eq!(api.placeholder.as_deref(), Some("hura-cred-r1"));
        assert_eq!(git.hosts, ["contoso.ghe.com"]);
        assert_eq!(git.env, "HURA_GITHUB_BASIC");
        assert_eq!(git.placeholder.as_deref(), Some("hura-cred-r2"));
        let SecretSource::Command(wrapped) = &git.source else {
            panic!("a command stays a command");
        };
        assert!(
            wrapped.starts_with("printf '%s:%s' 'x-access-token' "),
            "{wrapped}"
        );

        // github.com's own is what it always was: no GH_HOST, and the
        // credential a plain `value` makes.
        let plain = Credential::value("gh", Kind::GitHub, Source::Command("true".into()));
        assert_eq!(plain.github_host(), Some("github.com"));
        assert!(
            !plain
                .grant_with("s", &mut counter())
                .env
                .iter()
                .any(|(k, _)| k == "GH_HOST")
        );
        assert_eq!(
            Credential::value("ado", Kind::AzureDevOpsPat, Source::Command("true".into()))
                .github_host(),
            None
        );
    }

    /// A reference names one stored value, which cannot be both forms, so it
    /// stays the API's; git then sends no header rather than a wrong one.
    #[test]
    fn a_github_reference_reaches_the_api_only() {
        let c = Credential::value(
            "gh",
            Kind::GitHub,
            Source::Ref("op://Private/github/token".into()),
        );
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [
                ("GITHUB_TOKEN".to_string(), "hura-cred-r1".to_string()),
                ("GH_TOKEN".to_string(), "hura-cred-r1".to_string()),
            ]
        );
        let [api] = grant.secrets.as_slice() else {
            panic!("one secret: {grant:?}");
        };
        assert_eq!(api.hosts, ["api.github.com"]);
        assert_eq!(
            api.source,
            SecretSource::Ref("op://Private/github/token".into())
        );
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("hura:a1b2c3", "aHVyYTphMWIyYzM="),
        ] {
            assert_eq!(base64(plain.as_bytes()), encoded, "{plain}");
        }
        assert_eq!(
            base64(b"hura:0123456789abcdef01234567"),
            // Not `base64 -w0`: macOS's has no `-w`, and both end with a
            // newline either way. Forty characters is under every wrap width.
            sh("printf %s hura:0123456789abcdef01234567 | base64 | tr -d '\\n'")
        );
    }

    /// NuGet is handed a user and password whose Basic encoding is exactly
    /// the placeholder, so the header it builds itself is what the proxy swaps.
    #[test]
    fn a_nuget_feed_is_given_a_password_whose_encoding_is_the_placeholder() {
        let c = Credential {
            name: "feed".into(),
            kind: Kind::NugetFeed,
            delivery: Delivery::Feed {
                source: Source::Command("tr -d '\\n' < /tokens/feed".into()),
                feed: "MyPackages".into(),
                hosts: vec!["pkgs.dev.azure.com".into()],
            },
            refresh: Some("30m".into()),
        };
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [
                (
                    "NuGetPackageSourceCredentials_MyPackages".to_string(),
                    "Username=hura;Password=r1".to_string()
                ),
                ("HURA_NUGET_FEED_MYPACKAGES".to_string(), base64(b"hura:r1")),
            ]
        );
        let [spec] = grant.secrets.as_slice() else {
            panic!("one secret: {grant:?}");
        };
        assert_eq!(
            spec.placeholder.as_deref(),
            Some(base64(b"hura:r1").as_str())
        );
        assert_eq!(spec.hosts, ["pkgs.dev.azure.com"]);
        assert_eq!(spec.env, "HURA_NUGET_FEED_MYPACKAGES");
        assert_eq!(spec.refresh.as_deref(), Some("30m"));
        let SecretSource::Command(wrapped) = &spec.source else {
            panic!("a command stays a command");
        };
        assert!(wrapped.starts_with("printf ':%s'"), "{wrapped}");
    }

    fn registry(name: &str, registry: &str, cmd: &str) -> Credential {
        Credential {
            name: name.into(),
            kind: Kind::DockerRegistry,
            delivery: Delivery::Registry {
                source: Source::Command(cmd.into()),
                registry: registry.into(),
                username: "00000000-0000-0000-0000-000000000000".into(),
                hosts: vec![registry.into()],
            },
            refresh: Some("1h".into()),
        }
    }

    /// Docker is handed a login whose Basic encoding is exactly the
    /// placeholder, and the secret behind it is the real user and password,
    /// encoded the same way, for the registry's hosts alone.
    #[test]
    fn a_registry_is_given_a_login_whose_encoding_is_the_placeholder() {
        let c = registry("acr", "myregistry.azurecr.io", "cat /tokens/acr");
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [(
                "HURA_DOCKER_REGISTRY_MYREGISTRY_AZURECR_IO".to_string(),
                base64(b"hura:r1")
            )]
        );
        assert_eq!(
            grant.registries,
            [("myregistry.azurecr.io".to_string(), base64(b"hura:r1"))]
        );
        let [spec] = grant.secrets.as_slice() else {
            panic!("one secret: {grant:?}");
        };
        assert_eq!(
            spec.placeholder.as_deref(),
            Some(base64(b"hura:r1").as_str())
        );
        assert_eq!(spec.hosts, ["myregistry.azurecr.io"]);
        assert_eq!(spec.env, "HURA_DOCKER_REGISTRY_MYREGISTRY_AZURECR_IO");
        assert_eq!(spec.refresh.as_deref(), Some("1h"));
    }

    /// The wrapper puts the configured user in front of what the command
    /// printed and encodes both, which is what the engine's header carries.
    #[test]
    fn the_wrapped_registry_command_produces_the_login() {
        let c = registry(
            "acr",
            "myregistry.azurecr.io",
            "echo 'a-refresh-token' | tr -d '\\n'",
        );
        let SecretSource::Command(wrapped) = c.grant("s").secrets[0].source.clone() else {
            panic!("a command stays a command");
        };
        let encoded = sh(&wrapped);
        let decoded = sh(&format!("printf %s {} | base64 -d", sh_quote(&encoded)));
        assert_eq!(
            decoded,
            "00000000-0000-0000-0000-000000000000:a-refresh-token"
        );
    }

    /// Every registry login a session has goes in one `DOCKER_AUTH_CONFIG`,
    /// in the shape of Docker's own config file.
    #[test]
    fn registry_logins_share_one_docker_auth_config() {
        let a = registry("a", "a.example.io", "true").grant_with("s", &mut counter());
        let b = registry("b", "b.example.io", "true").grant_with("s", &mut || "x".into());
        let none = Credential::value("gh", Kind::GitHub, Source::Command("true".into()))
            .grant_with("s", &mut counter());
        assert_eq!(docker_auth_config([&none]), None);
        let (var, value) = docker_auth_config([&a, &none, &b]).unwrap();
        assert_eq!(var, "DOCKER_AUTH_CONFIG");
        let json: serde_json::Value = serde_json::from_str(&value).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "auths": {
                "a.example.io": { "auth": base64(b"hura:r1") },
                "b.example.io": { "auth": base64(b"hura:x") },
            }})
        );
    }

    /// One secret per resource, each to its own hosts, each minted by `az` on
    /// a timer, under a placeholder in the variable the image's `az` reads.
    #[test]
    fn an_azure_cli_credential_is_a_secret_per_resource() {
        let c = Credential {
            name: "azure".into(),
            kind: Kind::AzureCli,
            delivery: Delivery::Azure {
                az: "/usr/bin/az".into(),
                resources: vec![
                    Resource {
                        resource: "https://vault.azure.net".into(),
                        hosts: vec!["kv.vault.azure.net".into()],
                    },
                    Resource {
                        resource: "https://storage.azure.com/".into(),
                        hosts: vec!["acct.blob.core.windows.net".into()],
                    },
                ],
            },
            refresh: None,
        };
        let grant = c.grant_with("hura-a", &mut counter());
        assert_eq!(
            grant.env,
            [
                (
                    "HURA_AZURE_TOKEN_VAULT_AZURE_NET".to_string(),
                    "hura-az-r1".to_string()
                ),
                (
                    "HURA_AZURE_TOKEN_STORAGE_AZURE_COM".to_string(),
                    "hura-az-r2".to_string()
                ),
            ]
        );
        assert_eq!(grant.secrets.len(), 2);
        let vault = &grant.secrets[0];
        assert_eq!(vault.hosts, ["kv.vault.azure.net"]);
        assert_eq!(vault.placeholder.as_deref(), Some("hura-az-r1"));
        assert_eq!(vault.refresh.as_deref(), Some(AZURE_REFRESH_DEFAULT));
        assert_eq!(
            vault.source,
            SecretSource::Command(
                "/usr/bin/az account get-access-token --resource 'https://vault.azure.net' \
                 --query accessToken -o tsv"
                    .into()
            )
        );
        assert_eq!(grant.secrets[1].hosts, ["acct.blob.core.windows.net"]);
    }

    #[test]
    fn resources_become_variable_names() {
        for (resource, slug) in [
            ("https://vault.azure.net", "VAULT_AZURE_NET"),
            ("https://vault.azure.net/", "VAULT_AZURE_NET"),
            ("https://vault.azure.net/.default", "VAULT_AZURE_NET"),
            ("https://storage.azure.com", "STORAGE_AZURE_COM"),
            (
                "499b84ac-1321-427f-aa17-267ca6975798",
                "499B84AC_1321_427F_AA17_267CA6975798",
            ),
            ("api://my-app/.default", "MY_APP"),
        ] {
            assert_eq!(resource_slug(resource), slug, "{resource}");
        }
    }

    /// The image's `az` and [`resource_slug`] have to name the same variable,
    /// or every token request in a sandbox misses. Run the script itself, for
    /// both ways Azure.Identity asks (`--resource` and `--scope`).
    #[test]
    fn the_image_az_answers_with_the_resource_placeholder() {
        let stub = include_str!("../../../hurad/images/hura-base/az");
        let dir = std::env::temp_dir().join(format!("hura-az-test-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let az = dir.join("az");
        std::fs::write(&az, stub).unwrap();
        let run = |args: &str| {
            let out = crate::host::sh()
                .arg("-c")
                .arg(format!("sh {} {args}", sh_quote(&az.display().to_string())))
                .env(azure_token_env("https://vault.azure.net"), "hura-az-vault")
                .env(azure_token_env("https://storage.azure.com"), "hura-az-st")
                .output()
                .unwrap();
            (
                out.status.success(),
                String::from_utf8_lossy(&out.stdout).to_string(),
                String::from_utf8_lossy(&out.stderr).to_string(),
            )
        };

        let (ok, out, _) =
            run("account get-access-token --output json --resource https://vault.azure.net");
        assert!(ok);
        let json: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(json["accessToken"], "hura-az-vault");
        assert_eq!(json["tokenType"], "Bearer");
        assert!(json["expires_on"].as_i64().unwrap() > 0, "{out}");
        assert!(json["expiresOn"].as_str().unwrap().contains(':'), "{out}");

        let (ok, out, _) = run(
            "account get-access-token --output json --scope https://storage.azure.com/.default",
        );
        assert!(ok);
        assert!(out.contains("\"hura-az-st\""), "{out}");

        let (ok, _, err) =
            run("account get-access-token --output json --resource https://graph.microsoft.com");
        assert!(!ok, "a resource with no credential is refused");
        assert!(err.contains("https://graph.microsoft.com"), "{err}");

        let (ok, _, err) = run("login");
        assert!(!ok);
        assert!(err.contains("get-access-token"), "{err}");

        std::fs::remove_dir_all(&dir).ok();
    }
}
