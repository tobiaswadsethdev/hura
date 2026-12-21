# Configuration

Every default `hurad` takes is a flag, and `hurad config --init` writes a file that
stops them being typed. `~/.config/hura/config.toml`, beside the session cache,
all keys optional:

```toml
repo       = "https://github.com/octocat/Hello-World" # `hurad new` with no --repo
base       = "develop"                                # unset: the remote's default
policy     = "feature-work"                           # a template, or a path to a TOML file
providers  = ["claude", "azure-devops"]               # credentials for a new session, by name
repo_roots = ["~/dev", "~/work"]                      # where the picker looks
branch_prefix = "tobias"                              # <prefix>/<name> for a work branch
refresh    = "1s"                                     # unused since v0.4.0; still parsed
auto_update = true                                    # download new releases ahead of a restart
interface  = "chat"                                   # a new session's agent: "chat" or "terminal"
names      = "ai"                                     # name unnamed sessions by a model, or "rules"
queue_limit = 2                                       # sessions running before the queue holds one back
image_registry = "ghcr.io/tobiaswadsethdev/hura-sandbox" # "": build every image here, never pull
worktrees  = true                                     # allow worktree sessions; off unless set
worktree_root = "~/.local/share/hura/worktrees"       # where their working copies go

sbx            = "/opt/sbx/bin/sbx"                   # unset: PATH, then ~/.docker/sbx/bin/sbx
sandbox_cpus   = 4                                    # unset: every host CPU
sandbox_memory = "8g"                                 # unset: half the host's memory

skills     = ["ship-pr"]                               # copied into every session

[credentials.claude]                                  # one table per credential
kind    = "claude-code-oauth"                         # see below
command = "tr -d '\r\n' < /home/me/.config/hura/tokens/claude"

[credentials.azure-devops]
kind = "azure-devops-pat"
ref  = "op://Work/ado-pat-encoded/credential"         # or a reference, not a command

[[mcp]]                                               # one table per MCP server
name = "jira"                                         # see docs/mcp.md
url  = "http://host.docker.internal:9001/mcp"         # ... a server you run

[[mcp]]
name    = "sentry"                                    # ... or one hurad runs
image   = "ghcr.io/example/mcp-sentry:1.4"
port    = 9000
secrets = ["SENTRY_TOKEN"]                            # names; values live on the server
```

Trackers are not in this file. They are kept in your [hura cloud](cloud.md)
account, tokens included, and read from there -- see
[tickets.md](tickets.md). A `[[tracker]]` table left from an older version is
accepted and ignored.

Everything in it is a *default*: a flag on the command line wins, and so does an
explicit choice in the create form. `hurad config` prints what is in force with
`*` for the file's answers and `-` for the built-in ones.

## Editing it from the window

**settings** in the desktop application's header writes the keys that are
about what a new session starts with, and two about the server: `branch_prefix`,
`base`, `policy`, `providers`, `interface`, `names`, `queue_limit` and
`auto_update`. The server's file, not the client's: a work
branch is named the same way whether the session was started from the window or
from `hurad new`, and a window keeping its own prefix would be a second
convention that disagrees with the first. See [desktop.md](desktop.md#settings).

The rest of the file is not editable from there, and the omissions are the
point. `repo_roots`, `skills`, `sbx` and `worktree_root` are paths on the server,
and `worktrees` decides whether an agent may run with the server's own rights;
`[credentials.*]` and `[[mcp]]` are tables, each one a decision about what an
agent of yours can reach, and the integrations screen already says so about the
MCP half.

**The file is edited, not regenerated.** Each key is found and replaced where it
stands, so every comment `hurad config --init` wrote is still there afterwards --
which matters because the comments are most of what the file is for. Clearing a
field removes the key rather than writing an empty one, because an absent key is
what gets the built-in default and `policy = ""` would say something the parser
does not mean. And the new text is parsed *before* it is written: every command
except `hurad doctor` refuses to run against a config it cannot read, so a
settings screen that could save an invalid one would be able to break the server
from inside its own UI.

**A file that cannot be read stops the command**, rather than being quietly
replaced by the defaults -- a key that does nothing is indistinguishable from a
key that is not working, so a misspelled one is named back at you:

```
hurad: /home/me/.config/hura/config.toml: TOML parse error at line 1, column 1
  |
1 | polciy = "feature-work"
  | ^^^^^^
unknown field `polciy`, expected one of `gateway`, `repo`, `base`, `policy`, ...
```

The one exception is `hurad doctor`, which is the command you reach for when
something is wrong: it reports the error as a failed check and carries on with
the defaults. It also checks that every name in `providers` is a
`[credentials.NAME]` table in the same file, since a stale name is the quietest
failure here: the form does not tick it, the sandbox comes up without the
credential, and the clone fails for what looks like an authentication problem
several steps later.

## Credentials

One `[credentials.NAME]` table per credential a session may be given. The name
is yours, and it is what `providers`, `--provider` and the create form's boxes
use. Each table has a `kind`, and (but for `azure-cli`) exactly one of
`command` or `ref`:

| `kind` | what it is | sent to | the sandbox sees |
| --- | --- | --- | --- |
| `claude-code-oauth` | the token `claude setup-token` prints | `api.anthropic.com`, `platform.claude.com` | `CLAUDE_CODE_OAUTH_TOKEN` |
| `openai-api-key` | an OpenAI API key, for Codex | `api.openai.com` | `OPENAI_API_KEY` |
| `codex-chatgpt` | a ChatGPT plan's access token, for Codex | `chatgpt.com` | `HURA_CODEX_TOKEN` |
| `azure-devops-pat` | an Azure DevOps personal access token | `dev.azure.com` | `AZURE_DEVOPS_PAT` |
| `github` | a GitHub token | `api.github.com` as it is, `github.com` encoded for git; with `host`, that host and its API host | `GITHUB_TOKEN` and `GH_TOKEN`, and `HURA_GITHUB_BASIC` for git; `GH_HOST` with `host` |
| `azure-cli` | Entra tokens, minted by this machine's `az` | the hosts listed per resource | an `az` that answers with them |
| `nuget-feed` | a private NuGet feed's password | the `hosts` you list | NuGet's own credential variable |
| `docker-registry` | a private container registry's password | the `registry`, or the `hosts` you list | `DOCKER_AUTH_CONFIG` |

`command` is run on this machine, in a shell, and what it prints is the value.
`ref` is a 1Password `op://` reference or an AWS Secrets Manager ARN, which the
runtime resolves on this machine. **hura never reads the value.** Creating a session
with a credential ticked gives that session's sandbox a secret of its own, made
from the same `command` or `ref`, and puts a random placeholder in the variable
in the last column. The runtime's proxy writes the real value over the
placeholder in the headers of requests to the kind's hosts, and nowhere else:
not in a query string or a body, and not on any other host. A token printed
inside the sandbox, or sent to a host the agent was talked into, is the
placeholder.

**Claude needs no table.** Accounts signed in from Settings → Claude accounts
in the desktop app or on the phone are credentials too, named `claude:<name>`
(a name no table can have), and go wherever a name does: `providers`, a
project's defaults, `--provider`, the create form. A session given none of
Claude's credentials gets the default account, and its record names the one
it got; which account a session runs on is decided when it starts. The sign-in
runs `claude setup-token` on the server and keeps each token in the state
directory, beside the server's other secrets (`agent-auth/claude/<name>`);
nothing a client can ask for returns one. ChatGPT accounts, for Codex, are the
same, named `codex:<name>`, from Settings → ChatGPT accounts; see
[codex.md](codex.md#signing-it-in).

The runtime runs a `command` from a temporary directory of its own, so give
paths in full; `~` and a relative path are not guaranteed to mean what they do
in your shell. Strip the trailing newline (the `tr -d '\r\n'` above), which
would otherwise end up in a header.

An Azure DevOps PAT is HTTP Basic with an empty user, so what belongs in the
header is `base64(":" + PAT)`. A `command` prints the PAT itself and hura wraps
it so the runtime stores the encoded form. A `ref` cannot be wrapped, so for
Azure DevOps it has to name a secret that already holds the encoded form.

A GitHub token is wanted in two forms: as it is by the API, and as Basic,
`base64("x-access-token:" + token)`, by git on `github.com`, which refuses a
bearer token. From a `command` a session gets both, as two secrets. A `ref`
cannot be both, so it is the API's only, and nothing can be pushed with it;
`hurad doctor` warns about one. [git-hosts.md](git-hosts.md) has the details.

A `github` credential is for github.com unless `host` names a GitHub
Enterprise Cloud host, `host = "contoso.ghe.com"` (an address,
`https://contoso.ghe.com`, is taken too). git's form then goes to that host and
the token as it is to `api.contoso.ghe.com`, and `GH_HOST` tells `gh` which
host it works against. A GitHub Enterprise Server's host is refused for now:
a session cannot tell its repositories from their address, so the credential
would never be used. Its host needs opening in a policy of your own
([policy.md](policy.md#a-github-enterprise-cloud-host)); `hurad doctor` says
which policies do. See [git-hosts.md](git-hosts.md#github-enterprise-cloud-ghecom).

A session cannot be given two credentials that set the same variable: two of
the first three kinds, two feeds with one key, one Azure resource twice, or
two logins to one registry. A create naming them is refused. Removing the session's sandbox removes its
secrets. [git-hosts.md](git-hosts.md) is how the git side uses them.

`refresh`, on any kind, is how long the runtime keeps a resolved value before
running the `command` again, in its own notation (`"30m"`, `"1h"`). Unset, or
`"on-demand"`, it resolves the value when a request needs it. A value that expires on its own,
like a token from `az`, wants one well inside its lifetime.

### Azure: `azure-cli`

Code written for a developer's laptop reaches Key Vault, Storage and the rest
of Azure through `AzureCliCredential`, which runs `az account get-access-token`.
A sandbox has no Azure CLI and no login, and should not have either: a login is
your whole Entra identity. An `azure-cli` credential instead names each
*resource* a session may have a token for, and the hosts that token may be
sent to:

```toml
[credentials.azure]
kind = "azure-cli"
# az = "/usr/bin/az"       # if the runtime would not find it on PATH

[credentials.azure.resources]
"https://vault.azure.net" = ["my-vault.vault.azure.net"]
"https://storage.azure.com" = ["myaccount.blob.core.windows.net"]
```

Each resource becomes a secret of its own, whose value is
`az account get-access-token --resource <resource>` run on this machine (so
`az` has to be signed in here), refreshed every 30 minutes unless `refresh`
says otherwise. Inside, the image's `az` is a stand-in that answers only
`az account get-access-token`, with the placeholder for the resource it is
asked about, and refuses any resource the credential does not list. The proxy
swaps the placeholder for the real token on requests to that resource's hosts.
A token for `vault.azure.net` sent to a vault the list does not name is the
placeholder, and the vault refuses it (measured: `MalformedToken`).

What this does not hide is the *answers*. A secret read from Key Vault, or a
blob downloaded from Storage, is in the sandbox like anything else the code
fetched, so list the vaults and accounts whose contents the session may have,
not every one your login can reach. A session needs an image carrying the
stand-in, which images built since it was added do; an older one is rebuilt,
or pulled, the first time a session with an `azure-cli` credential is created.

### A private NuGet feed: `nuget-feed`

```toml
[credentials.feed]
kind = "nuget-feed"
feed = "MyPackages"                 # the source's key in the repository's NuGet.config
hosts = ["pkgs.dev.azure.com"]
command = "tr -d '\r\n' < /home/me/.config/hura/tokens/feed-pat"
```

NuGet builds `Authorization: Basic base64(user:password)` itself, so a
placeholder in a variable would be encoded before the proxy could see it.
Instead the sandbox's NuGet is given, in `NuGetPackageSourceCredentials_MyPackages`,
a user and a random password whose Basic encoding *is* the placeholder, and the
secret behind it stores `base64(":" + value)`, the same form as an Azure DevOps
PAT. Nothing in the repository changes: its `NuGet.config` still names the
feed, and NuGet finds the credentials by the source's key. The key can only be
letters, digits and `_`, because NuGet reads it from a variable name.

Azure Artifacts takes an Entra token as the password as well as a PAT, so the
`command` can be `az account get-access-token --resource
499b84ac-1321-427f-aa17-267ca6975798 --query accessToken -o tsv` (Azure DevOps'
own resource) with `refresh = "30m"`, and there is no PAT to keep. A feed's
packages are downloaded from blob storage it redirects to, which the policy
has to allow; see [policy.md](policy.md).

### A private container registry: `docker-registry`

```toml
[credentials.registry]
kind = "docker-registry"
registry = "myregistry.azurecr.io"     # as an image reference names it
username = "00000000-0000-0000-0000-000000000000"
command = "az acr login --name myregistry --expose-token --query accessToken -o tsv"
refresh = "1h"
# hosts = ["auth.example.com"]         # the token service, if not the registry
```

For the sandbox's own Docker Engine: `docker pull`, a `FROM` in a build, and
test containers started through the Docker API, from a registry that wants a
login. Docker builds `Authorization: Basic base64(user:password)` itself, so
this is the feed's trick again: the sandbox's Docker CLI is given a login in
`DOCKER_AUTH_CONFIG`, which it reads in place of `~/.docker/config.json`
(measured: with only the variable set a pull of a private image works, without
it the registry refuses), whose Basic encoding is the placeholder, and the
secret behind it stores `base64(username:password)`. The same placeholder is
in `HURA_DOCKER_REGISTRY_<REGISTRY>`, for a `curl` to the registry's API.
Every registry a session has goes in the one variable.

The login goes to `hosts`, which is the registry itself unless the config
names others: what receives it is the registry's *token service*, which for
Azure Container Registry is the registry (`/oauth2/token`); a registry whose
token service is another host names that host. `registry` is a host, so Docker
Hub, whose logins Docker keys by a URL, is not one this takes, and only Azure
Container Registry has been measured. It takes a refresh token from
`az acr login --expose-token`, which Microsoft documents as lasting three
hours, as the password of the all-zero user that command prints, so a
`refresh` under that keeps it current with no service principal or admin user
to manage.

The engine asks for its token with a `POST` first, the password in the body,
where the proxy writes nothing; the registry refuses that, and the engine
asks again with a `GET` and the Basic header, which is the request the
placeholder is swapped in. So the policy has to allow both, and the storage
the registry redirects layer downloads to; see [policy.md](policy.md).

What this does not hide is the registry's answer, as with `azure-cli`: the
token service hands back a token for pulling, and Azure Container Registry a
refresh token beside it (measured), and those are in the sandbox for as long
as they live. They are good for that one registry, which is the reason to
give a session a login only to the registries it needs.

## Other keys

`policy` is a template name (shipped, or one of your own in
`~/.config/hura/policies`), or a path to a template file in the same TOML
shape as the built-in ones (`hurad policies` lists them). An
OpenShell policy (`.yaml`) is refused with an explanation, because its shape
does not carry over; [policy.md](policy.md) has the rules.

`sbx` is the Docker Sandboxes CLI, for when it is neither on `PATH` nor where
its installer puts it. `sandbox_cpus` and `sandbox_memory` (`"8g"`, `"512m"`)
size each session's sandbox. Unset, the runtime gives every sandbox every host
CPU and half the host's memory, which is generous for one session and too much
for several at once.

`names` is how a session started without a name gets one. A session has two:
the slug its sandbox, worktree directory and branch are keyed by, which never
changes, and a title, which is what the window and the phone show and what
renaming a session changes. `"ai"`, the default, asks Claude Haiku for both from
the task, through the `claude` command on the server (on `hurad`'s `PATH`, or in
`~/.local/bin`, where Claude Code installs itself and where a service manager's
`PATH` does not look), run as the Claude
account the session is created on: the signed-in account it names, else the
default one. A session given a config file's Claude credential, whose value hura
never reads, or a server with no account signed in, asks as whoever runs
`hurad`. There is no API key to set. That is a second or three before a create
starts, one small call on the account's subscription, and the task's text goes
to Anthropic. Anything that goes wrong -- no `claude`, no login, ten
seconds without an answer -- names it by `"rules"` instead: the slug from the
task's first meaningful words, the title from its first sentence. `"rules"` on
its own never sends anything anywhere.

`gateway` named the OpenShell gateway sessions ran on. Nothing reads it now; it
is still accepted, and ignored, so an existing file keeps loading.

`refresh` is one number rather than six because the intervals underneath it are
measured and related to each other; it scales all of them, so `"4s"` polls a
quarter as often (41 execs in a 30 second window became 13) and `"500ms"` twice
as often. 250ms to 60s -- below that the terminal interface's 100ms input tick became the
limit and the extra `git status` inside every sandbox buys nothing. Nothing has
read it since that interface went in v0.4.0; the key is still parsed so a file
written before then still loads.

`auto_update` is on unless it is turned off. What it permits is a *download*:
`hurad serve` checks every six hours and leaves a verified binary beside the
running one, and the swap happens at the next start rather than under a live
session -- [install.md](install.md#updating-without-being-asked) is the whole
of it. It also keeps the sandbox images current on the same six hours: the base
image is pulled at its newest published build, the images with toolchains this
machine has are built again on it, and the ones replaced are removed once
nothing uses them; see
[sandbox-image.md](sandbox-image.md#published-images). `false` for a machine
that would rather not reach github at all, which also turns the checks off,
not just the install.

`interface` is what a new session's agent is: `"chat"`, the default, runs
Claude Code through the Agent SDK and the window and the phone draw the
conversation; `"terminal"` is Claude Code's own interface in tmux. The create
form and `hurad new --interface` choose for one session.

`queue_limit` is how many sessions may be creating, seeding or running before a
queued one waits for room; 2 unless it says otherwise, and at least 1. A
session scheduled for a time starts then whatever it says. See
[server.md](server.md#queued-and-scheduled-sessions).

`image_registry` is where a missing sandbox image is pulled from, and what
`hurad image pull` and the six-hourly refresh pull: `ghcr.io/tobiaswadsethdev/hura-sandbox`
unless it says otherwise. Only the base image is published; images with
toolchains are built on this machine, on the base. An empty string pulls
nothing and builds every image here. See [sandbox-image.md](sandbox-image.md).

Where a default meets something hura already works out for itself, the more
specific answer wins:

* `providers` **replaces** the create form's guesswork, because an explicit list
  beats a heuristic and merging the two would attach a credential nobody asked
  for.
* `base` only fills a **detached HEAD**: the branch a checkout is sitting on is
  evidence about that repository, and a config entry is a guess about all of them.
* `repo` moves the picker's **cursor**, not its filter, so every other repository
  is still one keystroke away -- and typing drops the preference for good.
* `repo_roots` **replaces** the conventional places rather than adding to them,
  and `HURA_REPO_ROOTS` still wins over it.

`repo_roots` is about the machine that *runs* the sessions, which with a server
is not the machine with the window on it.

`worktrees = true` lets a session be a plain git worktree on the server instead
of a sandbox, running with the server's own rights; `worktree_root` says where
their working copies go. Both are about the machine that runs the sessions. See
[worktrees.md](worktrees.md).

Two things are deliberately *not* in this file. **Secret values** are not: a
credential is a command or a reference, and a managed MCP server's secrets are
named here and stored in `$XDG_STATE_HOME/hura/secrets.json`, because a config
file is the kind of thing people copy between machines and paste into an
issue. And **uploaded
skills** are not listed at all: what a client has pushed into the server's
library is a directory listing rather than a decision, and a second list to keep
in step with it would only ever be wrong. See [mcp.md](mcp.md) and
[skills.md](skills.md).


---

[← Documentation](README.md) · [README](../README.md)
