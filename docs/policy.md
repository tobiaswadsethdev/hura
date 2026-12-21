# Policy

The isolation is the point, so it is visible rather than buried in a file. In
the desktop app a sandbox session's **Sandbox** panel has two views: **Rules**,
the rules the sandbox runtime is actually enforcing for the session, and
**Activity**, the allow/deny feed behind them. `hurad policy <name>` and
`hurad events <name>` print the same in a terminal.

![The Sandbox tab's Activity for relay-tls, by endpoint: pastebin.com:443 denied by a deny rule, fonts.googleapis.com:443 and archive.ubuntu.com:80 denied as not in the policy, each with Paths and Allow; and api.anthropic.com:443, registry.npmjs.org:443 and github.com:443 allowed, github.com with one refused GET on /settings/tokens beside six allowed requests](images/events.png)

## What a rule is

Every session runs in its own microVM, and everything that leaves it goes
through the runtime's proxy on this machine. The **Rules** view shows a
session's rules a card per host: the session's own, then the ones every
sandbox has:

![The Sandbox tab's Rules for relay-tls: the feature-work template's seven rules, such as github.com:443 with its three git paths and api.anthropic.com:443 open to every request, and under Every sandbox, pastebin.com:443 denied](images/policy.png)

A rule is about a destination:

* **hosts**: a host, a glob or an IP, with an optional port. A bare host is any
  port and not its subdomains; `*.example.com` is one label, `**.example.com`
  any number, and `**` is everything.
* **any request**, or only some **methods on a path**: `POST /**/git-receive-pack`.
  A rule like that makes the proxy inspect every request to the host, and
  anything on it the rules do not name is refused.
* **allow** or **deny**. A deny outranks every allow, so blocking an endpoint
  really closes it, whatever opened it.

In a file those are a rule's four keys: `hosts`, `methods` (any of `GET`,
`HEAD`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS`, `CONNECT`, `TRACE`, or
`ANY`), `path`, which needs `methods` and starts with `/`, and
`decision = "deny"` for a deny; a rule is an allow without it. Any other key
is an error rather than ignored, since a misspelt key is a rule that silently
is not there.

Rules are for the whole sandbox, **not for one program in it**. Under OpenShell a
rule named the binaries it let out (`git` to github.com, `claude` to the model
API, nothing else); the sandbox runtime has no way to say that, and the agent has
sudo inside its VM, so it could not be enforced anyway. What keeps a session
narrow is which hosts it may reach and, for the ones that matter, which requests.

The runtime itself refuses what no rule allows, which is its `deny-all` preset.
`hurad doctor` checks that: it warns when the runtime's own global policy
allows some hosts to every sandbox, beyond each session's rules, and fails when
it allows every host, since then no session's rules decide anything.

## Templates

A session starts from a template: a list of rules in TOML, in `hurad/policies/`.
`feature-work` is the default, and `hurad policies` lists them all, yours
included.

| | |
| --- | --- |
| `readonly-explore` | clone from GitHub or Azure DevOps; no push, no model API |
| `feature-work` | the model API, clone and push to both forges, Azure DevOps' REST API for pull requests, and api.github.com |
| `net-open` | `feature-work`, plus npm and PyPI for reading |

```toml
# git over smart HTTP, read and write
[[rule]]
hosts = ["github.com:443"]
methods = ["POST"]
path = "/**/git-receive-pack"
```

`--policy` takes a template name or a path to a file of your own in that shape.
An OpenShell YAML policy is refused by name: its binaries and filesystem
sections have nothing to apply to.

The model API in these is Anthropic's. A worktree running Codex is also given
`api.openai.com` and `chatgpt.com` when its template opens the model API, on
its own sandbox and no other; see [codex.md](codex.md#the-network).

### Templates of your own

A policy for one repository's work belongs to whoever does it, not to hura.
Put it in `~/.config/hura/policies/NAME.toml` (`%APPDATA%\hura\policies` on
Windows) and it is a template like the
shipped ones: `--policy NAME`, `policy = "NAME"` in the config file, and an
entry in every create form, the iOS app's included, after the shipped ones.
Its first comment line is its summary, as in the shipped files
(`# webapp: feature-work plus what the web app needs`). The directory is read each
time, so a file added while `hurad` runs is offered by the next form. A file
named like a shipped template is ignored, and the name keeps meaning the
shipped one: a policy is not something to redefine without anyone seeing.

A file of your own usually starts from `feature-work`'s rules, copied in, and
adds what the repository reaches. Two shapes come up for anything Azure:

```toml
# A private NuGet feed on Azure Artifacts, read-only. Its index hands out
# project and feed IDs rather than names, so the path is a glob.
[[rule]]
hosts = ["pkgs.dev.azure.com:443"]
methods = ["GET", "HEAD"]
path = "/my-org/**/_packaging/**"

# Its packages: every download is a redirect to a different storage account
# (measured: fifteen packages, fifteen accounts), always the same container.
# A rule narrowed to paths takes no glob in the middle of a host name, so the
# container is what narrows it.
[[rule]]
hosts = ["*.blob.core.windows.net:443"]
methods = ["GET"]
path = "/b-<the container your feed redirects to>/**"
```

A private container registry, for the sandbox's own Docker Engine. The API
and the token service are on the registry's own host; the token request is a
`POST` that is refused and then a `GET` that carries the login (see
[configuration.md](configuration.md#a-private-container-registry-docker-registry)),
so both are allowed. Layers are redirects to blob storage, measured as one
container named after the registry's id, whatever the account:

```toml
[[rule]]
hosts = ["myregistry.azurecr.io:443"]
methods = ["GET", "HEAD"]
path = "/v2/**"

[[rule]]
hosts = ["myregistry.azurecr.io:443"]
methods = ["GET", "POST"]
path = "/oauth2/token"

[[rule]]
hosts = ["*.blob.core.windows.net:443"]
methods = ["GET", "HEAD"]
path = "/<the registry's id>-*/**"
```

A database on a private network is a host and a port opened to any request,
since its protocol is not HTTP; the runtime resolves the name on this machine
once a rule allows it, so an internal name reachable from here (over a VPN, say)
works in the sandbox too. The credentials such a policy's hosts take are not
rules: see [configuration.md](configuration.md#credentials) for `azure-cli`,
`nuget-feed` and `docker-registry`.

### A GitHub Enterprise Cloud host

No shipped template opens a GHE.com host: an enterprise's host is its own, and
the templates are the same for everyone. A policy for working there opens git
on the host on github.com's paths, and the API host whole, as `feature-work`
opens `api.github.com`:

```toml
[[rule]]
hosts = ["contoso.ghe.com:443"]
methods = ["GET"]
path = "/**/info/refs*"

[[rule]]
hosts = ["contoso.ghe.com:443"]
methods = ["POST"]
path = "/**/git-upload-pack"

[[rule]]
hosts = ["contoso.ghe.com:443"]
methods = ["POST"]
path = "/**/git-receive-pack"

# The REST and GraphQL API, for gh.
[[rule]]
hosts = ["api.contoso.ghe.com:443"]
```

Leave out `git-receive-pack` for a policy that only reads. Measured in a
session on 2026-12-17: a clone, a fetch, `git push --dry-run`, `gh pr list`,
`gh pr checks` and `gh api` reached those two hosts and nothing else. A dry
run stops before the `git-receive-pack` POST a real push makes, which is the
path github.com's push takes. A repository using Git LFS also needs its LFS
endpoints, which were not measured.

A session created for a repository on a GHE.com host under a policy that does
not open these is warned about at create, naming the policy and what it
leaves closed, and the same words are in the reason its clone failed. `hurad
doctor` says, for each `github` credential with a `host`, which policies open
that host, or that none does. The credential is
[configuration.md](configuration.md#credentials)'s.

A host with method rules is only reachable through the proxy, which every tool in
the image uses by its `HTTPS_PROXY` variable. A client that ignores the variable
is still proxied, transparently, for a host opened to any request, but refused
for one narrowed to paths, since a transparent connection cannot be inspected.
That includes containers the session starts with its own Docker Engine, which
are not given the variable: pass `-e HTTPS_PROXY` to one that needs a path-ruled
host.

## Widening and tightening

`hurad policy <name> --widen` opens the package registries for reading (npm,
PyPI and Docker Hub, for a session pulling images) and `--tighten` closes them
again, without restarting the agent: for the task that turns out to need a
dependency installed. Read-only means GET, HEAD and OPTIONS on any path.

A toolchain brings its own registry: `hurad new --toolchain rust` runs the
session on an image carrying cargo and opens crates.io for reading. See
[toolchains.md](toolchains.md).

## Acting on a denial

The events feed is where the specific answer lives: `hurad events <name>` names
the endpoint of each denial and, for a request the proxy judged by its path, the
method and path it refused. The runtime counts rather than lists, so one line
stands for every time the same thing happened since its daemon started, `x3`.

Three denials are in every session's feed from its first seconds, and they are
not the agent: while making a sandbox the runtime runs an `apt-get update`,
which reaches for `archive.ubuntu.com:80`, `security.ubuntu.com:80` and
`download.docker.com:443` and is refused like anything else. Nothing in the
session needs them; `sudo apt-get install` does, and `--widen` does not open
them.

**From the desktop**, a denied endpoint in the **Activity** view has an
**Allow** button, which opens a panel under the row: *The whole host* or *Only
these paths*, and an *Every new session too* tick. Right-clicking an endpoint
has the same changes in a menu: *Allow in This Session*, *Allow in Every New
Session Too*, *Allow Only Some Paths…*, and *Block…* for one the policy opens.
Each changes the session's rules at once and answers with the policy re-read.
See [desktop.md](desktop.md#the-traffic-pane).

![The menu on the denied fonts.googleapis.com:443: Allow in This Session, Allow in Every New Session Too, Allow Only Some Paths…, Show the Paths It Asks For, and Copy Endpoint](images/events-menu.png)

* An **allow** opens the whole host, or only the methods and paths you name. A
  deny the session has for the endpoint goes first, since it would otherwise
  outrank the allow.
* A **block** is a deny. The session's own allows of the endpoint go with it,
  because the runtime refuses a deny that names exactly what an allow names.
* Any rule can be **removed** from the **Rules** view (*Remove This Rule*),
  which is how a change made here is taken back.

**Every new session too** writes the global lists, `~/.config/hura/endpoints.json`
(`%APPDATA%\hura\endpoints.json` on Windows),
which are applied to a sandbox at create, before anything runs in it. A block
on the list is applied after taking the template's allows of that endpoint away,
and a block that fails to apply **fails the create**; an allow that fails is a
warning. The two are not symmetric: a missing allow announces itself the moment
the agent tries, and a missing block never mentions itself again.

```sh
hurad endpoints                                     # what is on them
hurad endpoints --allow crates.io:443
hurad endpoints --allow pkgs.example.com:443 --path "GET /contoso/_packaging/feed/nuget/v3/**"
hurad endpoints --block pastebin.com:443
```

The **Rules** view lists them under *Every new session* and says, for each
entry, whether the session in front of you has it (*in this session*, *not in
this one*; a block reads *denied here* or *not denied in this one*), since a
list entry describes what a *new* session gets and this one may predate it.
`hurad policy <name>` prints the same:

```text
global lists - applied to every new session
  allow       docs.rs:443  in this session
  allow       crates.io:443  NOT in this session
  block       pastebin.com:443  in this session
```

There is no flag for taking an entry off a list: removing it means *Remove
from the List* on the entry in the **Rules** view, or editing the file, which
is plain JSON. Either changes what new sessions get; one already running keeps
what the entry gave it.

## Only some paths

An allow does not have to be the whole host. *Only these paths* in the panel
under a denial takes a method and a path glob per row (`GET /contoso/tools/_packaging/feed/nuget/v3/**`),
and the session gets those and nothing else on the host. `*` matches one path
segment and `**` any number. A path starts with `/` and has no query, fragment,
percent-encoding or `..`.

A denial of the host names no path, because the connection was refused before
any request was made. *Show the Paths It Asks For* (**Paths** on the row) fixes
that: the runtime then lets the connection through and judges each request
instead, so the agent's next try is refused by its method and path
(`GET pkgs.example.com:443/raw/report.json`) and the feed shows it. Nothing gets
through that did not before. It is an allow of a request nothing will make (a
`HEAD /` carrying a random `hura-watch` query parameter), because Docker
Sandboxes only reads a host's requests once an allow narrowed to paths names it.
*Stop Reading Its Requests* removes it, and allowing the whole host removes it
too.

*Allow This Path…* then opens the panel on the refused request, and the row's
**Allow** does the same. **Wider** beside a path widens it a level at a time
(`/raw/a/report.json`, `/raw/a/**`, `/raw/**`, `/**`), and *The whole host* is
the domain. Paths can also be typed,
or pasted as a URL. Once a host is narrowed to paths, anything outside them is
refused with its request in the feed, so the next path can be read off the
denial.

The method and path come from the runtime's pending approvals
(`sbx policy approval ls`), since its log names only the host from v0.48 on.

---

[← Documentation](README.md) · [README](../README.md)
