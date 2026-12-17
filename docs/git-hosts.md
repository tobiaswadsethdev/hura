# Git hosts

GitHub and Azure DevOps, detected from the repo URL rather than configured.
GitHub is github.com and GitHub Enterprise Cloud with data residency, where an
enterprise has a host of its own under `ghe.com` (see
[below](#github-enterprise-cloud-ghecom)).
Cloning, and pushing the work branch (the agent's own `git push`, or the push
button in the window's git pane), happen *inside* the sandbox, so the host
never holds the credential:

```sh
hurad new --repo 'https://dev.azure.com/org/project/_git/repo' \
        --task "..." --provider azure-devops --provider claude
```

`--provider` names a `[credentials.NAME]` table in the config file, and the
sandbox never sees the value behind it. The session gets a random placeholder in
`AZURE_DEVOPS_PAT`, or in `GITHUB_TOKEN` and `HURA_GITHUB_BASIC`, and the
sandbox runtime's proxy writes the real token over it in requests to that
forge's hosts (`dev.azure.com`; `api.github.com` and `github.com`) and to
nothing else. The clone writes the header into the repository's
`http.extraHeader`, so a later `git push` needs no special casing; what is
written there is the placeholder, which means nothing outside that sandbox.

```toml
[credentials.azure-devops]
kind = "azure-devops-pat"                 # Code (Read & Write)
command = "tr -d '\r\n' < /home/me/.config/hura/tokens/azure-devops"

[credentials.github]
kind = "github"
command = "tr -d '\r\n' < /home/me/.config/hura/tokens/github"
```

git sends HTTP Basic to both forges: `Authorization: Basic $AZURE_DEVOPS_PAT`
on Azure DevOps and `Authorization: Basic $HURA_GITHUB_BASIC` on GitHub. A
token is a Basic *password*, so what the runtime stores is the encoded
credential: `base64(":" + PAT)` for Azure DevOps, and
`base64("x-access-token:" + token)` for GitHub. A `command` prints the token as
it is and hura wraps it to store the encoded form. Sent as a bearer token
instead, an Azure DevOps PAT gets a redirect to a sign-in page rather than a
401, and GitHub's git endpoints answer 401, which git reports as "could not
read Username".

GitHub's REST API, which `gh` talks to, takes the same token as a bearer
instead, so a GitHub credential is two secrets behind two placeholders:
`GITHUB_TOKEN`, the token as it is, for `api.github.com`, and
`HURA_GITHUB_BASIC`, the encoded form, for `github.com`. `GH_TOKEN`, which `gh`
reads first, holds the same placeholder as `GITHUB_TOKEN`; the sandbox runtime
otherwise sets it to one of its own with nothing behind it, and `gh` runs
unauthenticated. A `ref` names one
stored value and cannot be wrapped, so from a `ref` a GitHub credential is the
API's alone: `gh` works and a public repository clones, but nothing can be
pushed, and `hurad doctor` warns about it. Give it a `command` instead, such as
`op read 'op://Private/github/token'`. For Azure DevOps a `ref` has to name a
secret already holding the encoded form.
[configuration.md](configuration.md#credentials) has the rest of how
credentials are configured.

## GitHub Enterprise Cloud (GHE.com)

An enterprise on GitHub Enterprise Cloud with data residency has its own host,
`NAME.ghe.com`, and any repository URL on one is GitHub's: git there has
github.com's paths, and the API is a host of its own, `api.NAME.ghe.com`, as
`api.github.com` is github.com's. A github.com token is not one for it, so the
credential names the host:

```toml
[credentials.work-github]
kind = "github"
host = "contoso.ghe.com"
command = "gh auth token --hostname contoso.ghe.com"
```

A session given it has the same variables, with the secrets sent to that host
instead: `HURA_GITHUB_BASIC` to `contoso.ghe.com` for git, and `GITHUB_TOKEN`
to `api.contoso.ghe.com` for `gh`. `GH_TOKEN` holds the API's placeholder,
which `gh` reads for any `ghe.com` host, and `GH_HOST` names the host: without
it `gh` takes the clone's remote for an unknown host and refuses to work there
(measured). The create form ticks the credential whose host is the
repository's, so a github.com one and a GHE.com one can sit side by side; a
session can have one of them. One for another host than the repository's is
sent nowhere the repository is, and the create says so.

**No shipped template opens a GHE.com host.** The templates are the same for
everyone, and an enterprise's host is its own; a policy of your own opens it
([policy.md](policy.md#a-github-enterprise-cloud-host)). A create under a
policy that does not is warned about by name, and so is the clone it then
fails; `hurad doctor` names the policies that open each such credential's host,
or says that none does.

The SSH form there has the enterprise's name as its user
(`contoso@contoso.ghe.com:owner/repo`), and is refused like every SSH remote.
A GitHub Enterprise *Server* cannot be told from its URL and is not yet a git
host here: a sandbox session clones from one without a credential. Worktree
sessions use your own `git` and `gh`, and reach either.

**An Azure DevOps PAT is scoped to one organisation.** One minted for one org
gets a 401 from another (measured), so mint one per org, give each its own
`[credentials.NAME]` table, and tick the right one per session. A session takes
one credential of each kind, so one session reaches one organisation.

Pull requests are the agent's to open (`gh` on GitHub, an MCP server or the
REST API on Azure DevOps, both of which the `feature-work` policy grants: the
git paths, `_apis` on `dev.azure.com`, and `api.github.com`; on a GHE.com host,
your policy's rules for it), or yours, from
the host's own web UI. `readonly-explore` reaches neither `git-receive-pack` nor
`_apis`, so a session under it can read a repository and provably cannot push
to it.

The image the agent runs in, and the settings baked into it, are
[sandbox-image.md](sandbox-image.md).

---

[← Documentation](README.md) · [README](../README.md)
