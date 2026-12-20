# Toolchains

A sandbox that can only clone and read is a sandbox that can only write code
nobody has compiled. The base image carries node and python, because the
template it is built on does, at whatever versions its Ubuntu froze. Anything
else (the .NET SDK, a Rust toolchain, a current node, Go, Java, whatever your
repositories are written in) is asked for per session:

```sh
hurad new --repo <url> --task "fix the failing test" --toolchain dotnet
hurad new --repo <url> --task "..."                  --toolchain dotnet,rust
hurad toolchains                                     # what is available
```

In the desktop app it is the **Toolchains** row of the New Worktree form, one
pill per toolchain, and it usually arrives filled in: a checkout with a
`Cargo.toml` in it comes up with `rust` ticked, one with a `.csproj` a level
down comes up with `dotnet`. A click toggles one. A project whose own defaults
(Settings, Projects) name toolchains comes up with those instead.

hura owns how a toolchain gets into a sandbox, not which toolchains there are. A
toolchain is a *definition*: a short TOML file saying how to install it, which
package registries it reads, which files in a checkout mean it is wanted, and
which files pin its version. Four ship with hura, and you can write your own.

## The ones that ship

| Toolchain | What it installs | What it may reach |
| --- | --- | --- |
| `dotnet` | the newest .NET SDK, plus any SDK the checkout's `global.json` pins, in `/usr/local/dotnet` | `api.nuget.org`, read-only |
| `node` | the node release the checkout pins in `.nvmrc`, `.node-version` or `.tool-versions`, or the newest LTS, and its npm, in `/usr/local/node` | `registry.npmjs.org`, read-only |
| `rust` | rustc, cargo, rustfmt and clippy, at the channel the checkout pins in `rust-toolchain.toml`, `rust-toolchain` or `.tool-versions`, or stable, in `/usr/local/rust` | `index.crates.io` and `static.crates.io`, read-only |
| `playwright` | the system libraries Playwright's Chromium links, and no browser | `cdn.playwright.dev`, its mirror `playwright.download.prss.microsoft.com`, and the Chrome for Testing bucket on `storage.googleapis.com`, read-only |

Their definitions are in [`hurad/toolchains/`](../hurad/toolchains), each in a
directory with the scripts its install runs, and they are written in exactly
the format your own are. Read them for examples; the comments in them say why
each line is there.

"Newest" is resolved when the image is built: for .NET the newest SDK of the
newest channel in active support, for node the newest LTS, for Rust the newest
stable. The base image's own node, Ubuntu's 22, stays at `/usr/bin/node`; the
node toolchain's goes ahead of it on `PATH`.

`playwright` is the odd one out: it installs no Playwright and no browser. The
browser build Playwright wants is pinned by the Playwright version a project
depends on, so `npx playwright install chromium` in the session fetches the
right one into the agent's home, from the hosts the toolchain opens. What a
session cannot fetch is the twenty-odd system libraries that browser links
(glib, the X11 client libraries, gbm and so on; measured, without them it
does not start), because installing them is `apt` from a host no session
reaches. It is about 200 MB, most of it Mesa behind `libgbm1`, which is why it
is a toolchain to ask for and not part of the base. Firefox and WebKit need
other libraries and are not covered.

## Your own

A definition of your own goes beside the config file, in
`~/.config/hura/toolchains/` (`%APPDATA%\hura\toolchains` on Windows), on the
machine `hurad` runs on, as either

- `NAME.toml`, when the install needs nothing but itself, or
- `NAME/toolchain.toml`, with the files its install copies in beside it.

It is read every time it is used, so a file dropped in or edited while `hurad`
runs is what the next create form offers and the next session builds.
`hurad toolchains` lists it with the path it came from, and one that cannot be
used is listed with what is wrong with it, as `hurad doctor` lists it.

```toml
# ~/.config/hura/toolchains/go.toml
summary    = "Go, at the version go.mod names, and its module proxy"
markers    = ["go.mod"]
pins       = ["go.mod"]
registries = ["proxy.golang.org", "sum.golang.org"]

install = '''
COPY go/pins/ /tmp/hura-pins/
RUN set -eu; \
    want="$(awk '/^go /{print $2; exit}' /tmp/hura-pins/go.mod 2>/dev/null || true)"; \
    version="$(curl -fsSL 'https://go.dev/dl/?mode=json&include=all' \
        | jq -r --arg v "${want:-}" '[.[] | select(.stable) | .version
            | select($v == "" or startswith("go" + $v))][0]')"; \
    arch="$(dpkg --print-architecture)"; \
    curl -fsSL "https://go.dev/dl/$version.linux-$arch.tar.gz" | tar -xz -C /usr/local; \
    ln -sf /usr/local/go/bin/go /usr/local/go/bin/gofmt /usr/local/bin/; \
    rm -rf /tmp/hura-pins; \
    printf 'go %s\n' "${version#go}" >> /usr/local/share/hura/toolchains
'''

[env]
GOPATH = "/home/agent/go"
GOFLAGS = "-modcacherw"
```

| Key | |
| --- | --- |
| `summary` | One line, for `hurad toolchains` and the create form. Required. |
| `install` | A Dockerfile fragment, layered onto the base image. Required. |
| `markers` | File names that mean a checkout wants this toolchain: exact, or `*.ext`. The create form ticks it when one is at the checkout's root or one level under it. |
| `pins` | File names, matched the same way, that say which version a checkout wants. Handed to the install; see below. |
| `registries` | What it reads at run time, opened read-only on its sessions. A host (`pypi.org`), optionally with a port (`registry.example.com:8443`), and a path when the host is shared with everything else (`storage.googleapis.com/some-bucket/**`). |
| `requires` | Toolchains this one is installed after, and brings with it: `requires = ["node"]` for something installed with npm. |
| `[env]` | Environment the toolchain needs. hura sets it in the image and in the tmux.conf the agent's session reads. |

An unknown key is an error rather than ignored, since a misspelt `registries` is
a registry that silently is not opened. Names are lowercase letters, digits,
`_` and `.`, starting with a letter or digit, at most 40 characters: they end
up in an image tag, joined with `-`. A shipped name always
means the shipped toolchain, so a file cannot quietly redefine `dotnet`; call
yours something else and untick the built-in one.

### What an install may do

The fragment runs as root, on the base image, after the toolchains it
requires and before any others. Anything a Dockerfile can do is allowed except
`FROM`, since a stage of its own would leave the toolchain out of the image a
session runs; `COPY --from=some/image` is fine.

- **Files beside the definition** are in the build context under its name:
  `COPY go/install.sh /usr/local/lib/hura/go-install`. hura checks every
  `COPY` names a file that is there, before anything is built. A script
  starting with `#!` keeps its executable bit.
- **The checkout's pin files** are in the build context under `NAME/pins/`, at
  their paths in the checkout, and the directory is there even when the
  checkout pins nothing, so `COPY NAME/pins/ /tmp/hura-pins/` always works.
  Copy them in *after* the part of the install that does not depend on them:
  the layers before the `COPY` are then shared between every checkout, and
  only the ones after it are built per pin.
- **Where it installs** is up to it. The shipped ones use their own directory
  under `/usr/local` and link their binaries into `/usr/local/bin`, which is on
  every `PATH` however the environment arrives. Anything a build *writes* at
  run time belongs under the agent's home, `/home/agent`, which is the
  writable half of the sandbox.
- **What it installed** can be recorded by appending `name version` lines to
  `/usr/local/share/hura/toolchains`, which is what `hurad doctor` shows. It is
  optional; one that records nothing is listed by name.

The pin files come from a repository, so treat what is in them as untrusted
input: check that a version is a version before it reaches a command line, as
the shipped installs do.

### Why your config, and not the repository

A definition runs code when its image is built, on the machine `hurad` runs on,
and widens the policy of every session that uses it. Read from the repository
being worked on, that would let any repository you open do both. So the
definitions are yours, and a repository has a say only through its markers,
which tick the box, and its pins, which pick the version.

## Versions a checkout pins

A toolchain's `pins` are read from the commit the sandbox will clone: the tip of
the base branch, or of the pull request's branch for a session started from
one. hura reads them through a checkout of the same remote under the configured
roots, after fetching that branch into it, the same fetch a worktree session
makes before branching. Only a remote-tracking ref moves; your branches and
working copy stay where you left them. When no checkout can name that commit
(offline and never fetched, or a checkout with no `origin/HEAD` to say which
branch is the default), the working copies are read instead. A pin changed
locally but not yet pushed is not in the clone, and is not read. A session whose
toolchains read no pins fetches nothing.

What a pin *means* is the toolchain's business, and the shipped ones read theirs
like this:

**dotnet.** A `global.json` can pin the SDK a repository builds with, and with
`"rollForward": "disable"` it accepts that exact version and no other: on an
image whose SDK is one patch newer, every `dotnet` command in the repository
fails, `dotnet --version` included. So the dotnet install puts in the newest SDK
first, and then the exact version of every pin the SDKs already there do not
satisfy, `rollForward` honoured: a pin of `10.0.400` with the default
(`latestPatch`) is met by 10.0.403 and adds nothing. The SDKs install side by
side, and the `dotnet` host picks the one each repository asks for.

**node.** One node goes on `PATH`, so the first pin found wins: the root's over
one a level down, and `.nvmrc`, `.node-version`, `.tool-versions` in that order.
A major (`24`), a minor (`24.3`, its newest patch), a version (`24.3.1`),
`lts/*`, `lts/<codename>` and `node` are understood, and `.tool-versions` is
read for its `nodejs` (or `node`) line; anything else is the newest LTS. A node too old to run the chat
host (the install checks, by loading the host's Agent SDK under it) still goes
on `PATH` for the repository, and the host keeps the base image's node.

**rust.** The same order with `rust-toolchain.toml`, `rust-toolchain` and
`.tool-versions`. A channel (`stable`, `beta`, `nightly`), a release (`1.85.0`,
or `1.85` for its newest patch), or a dated channel (`nightly-2026-01-15`). The
pin's `components` and `targets` are not installed; the toolchain carries rustc,
cargo, rustfmt and clippy whatever it asks for.

## One image per base, toolchains and pins

Each session's image is the base with its toolchains layered on, tagged with
their names and a digest:

```
hura-sandbox:latest                       the base, what a session with no toolchain runs
hura-sandbox:dotnet-3f2a9c1e04b7          the base plus the .NET SDK
hura-sandbox:dotnet-rust-81c0d4a2b95e     the base plus both
```

The digest covers the base image it is built on, every file the build reads (the
definitions and the files beside them) and the checkout's pin files. So a tag
that exists is exactly what a session wants and is used as it is; editing a
definition, pushing a new pin or pulling a newer base simply means a tag that
does not exist yet, built by the first session that wants it. Docker's layer
cache keeps that quick: a rebuild is only the layers after whatever changed,
and a Rust session never carries the .NET SDK.

`--toolchain rust --toolchain dotnet` and `--toolchain dotnet,rust` name one
image: toolchains go in after the ones they require, and otherwise by name.

Images with toolchains are built on each machine, not published, since there
would be one per set and your own definitions are only on yours. The first
session wanting a new set waits for the installs, as long as their downloads
take. To have it ready ahead of time:

```sh
hurad image build --toolchain dotnet,rust    # as a checkout pinning nothing would have it
```

which a session with pins of its own then builds on, adding only the layers
after them.

The base under them moves: `hurad serve` pulls a newer one every few hours while
`auto_update` is on, and `hurad image build` makes one here. When it does, every
image with toolchains built on the previous base is built again on the new one,
in the background, which is also when the toolchains move to their newest
releases, and the old images are removed from Docker and from the sandbox
runtime. `hurad image refresh` does the same by hand. Until then `hurad doctor`
says they are there:

```
[ warn ] variants     hura-sandbox:dotnet-3f2a9c1e04b7 built on an earlier hura-sandbox:latest, and used by no new session
         fix: hurad image refresh, which builds their toolchains again and removes them
```

and when they are current it reports what each one actually carries, read from
the manifest the installs write inside the image rather than inferred from its
tag:

```
[  ok  ] variants     hura-sandbox:dotnet-node-0be1… (dotnet 10.0.403, dotnet 10.0.301, node 26.13.0)
```

To see exactly what would be built, Dockerfile and all:

```sh
hurad image context --toolchain dotnet,go /tmp/ctx
```

## The registries a toolchain may read

A toolchain is not only an install. `cargo build` on anything with a dependency
needs crates.io, and that endpoint is opened for the session that asked for the
toolchain and for no other. The registries of every toolchain a session has go
in one rule on its sandbox, with one more for each registry narrowed to a path
(`playwright`'s bucket on `storage.googleapis.com`, say), since a rule has one
path. The **Rules** view shows them like any other rule, and so does
`hurad policy <name>`:

```
  allow       index.crates.io:443, static.crates.io:443  GET,HEAD,OPTIONS /**
```

Which also means `--toolchain` is a *policy* choice as much as an image one.

**Read-only, not open.** A registry fetch is thousands of unpredictable paths,
so an allow-list would either be wrong or be `/**`; "read anything here, write
nothing" is what is meant, and publishing a package is not something a
sandboxed agent should be able to do by accident.

**For the whole sandbox, not for cargo.** A sandbox's rules are about where a
request goes, not which program sent it, so anything in a `rust` session can
read crates.io, not only cargo. That is the same trade every rule makes, and it
is a small one here: what the rule opens is reading a public registry.

`hurad policy <name> --widen` is the same idea for a session that turns out to
need more: npm, PyPI and Docker Hub (`registry-1.docker.io`, `auth.docker.io`
and its two CDN hosts), read-only, added to a running session.

## Why the image, and not the sandbox

The agent has `sudo` in its sandbox, so nothing stops it writing to
`/usr/local`; the wall is the microVM around it, not the file permissions
inside. It still cannot install a toolchain, because no policy template lets a
sandbox reach a download host. Widening the policy far enough for
`dotnet-install.sh` to work would hand every session a route to arbitrary
tarballs on the internet, which is most of what the isolation is for.

So the toolchain is the image's business, exactly as the agent's own version
is, and for reproducibility as much as for the policy: every session asking for
`dotnet` on one base, with one set of pins, gets the same SDK. The shipped
installs resolve what to install from the publisher's own release index, check
it against the checksum published beside it, and fail the build rather than
ship something that did not verify.

## What the shipped ones put where

The toolchains themselves are in `/usr/local`, owned by root. Everything a build
*writes* goes under the agent's home, `/home/agent`:

| | |
| --- | --- |
| `CARGO_HOME` | `/home/agent/.cargo`: the registry index, the crate cache, `cargo install` output |
| `NUGET_PACKAGES` | `/home/agent/.nuget/packages` |
| `DOTNET_CLI_HOME` | `/home/agent/.dotnet` |

and the three the SDK is quietened with: `DOTNET_CLI_TELEMETRY_OPTOUT`,
`DOTNET_NOLOGO` and `NUGET_CERT_REVOCATION_MODE=offline`. `SSL_CERT_DIR` is
`/home/agent/.aspnet/dev-certs/trust:/usr/lib/ssl/certs`, for the HTTPS
development certificate: an ASP.NET Core frontend commonly runs `dotnet
dev-certs https --trust` before its dev server starts, and on Linux that writes
the certificate to `~/.aspnet/dev-certs/trust` for OpenSSL and then exits 4,
failing the dev server, unless the directory is in `SSL_CERT_DIR` (measured, on
a webpack config that does exactly that). The system's own directory is listed
after it because `SSL_CERT_DIR` replaces the default rather than adding to it;
the runtime's proxy CA is in the bundle `SSL_CERT_FILE` names, so outbound HTTPS
is unaffected.

The .NET SDK's telemetry and its first-run workload banner are both turned off,
for the reason the image already turns off Claude Code's auto-updater: the
sandbox denies the traffic behind them, and a denial with nothing worth
investigating behind it is noise in the events pane.

So is NuGet's *online* certificate-revocation check, and that one was measured
rather than predicted. A `dotnet add package Newtonsoft.Json` succeeded and left
six denials in the feed, all of them NuGet checking the signing certificates
against `www.microsoft.com/pkiops/crl/...`, `crl3.digicert.com` and
`ocsp.digicert.com`. The restore does not need them (the check is soft-fail,
which is why it worked), so the choice was between allowing three more hosts
and not making the request. `NUGET_CERT_REVOCATION_MODE=offline` does the
latter. Signature verification itself is untouched.

The dotnet install adds no packages of its own: the base already has what the
SDK needs, and the install checks that some `libicu` is there, by any version
(Ubuntu 26.04 has 78), rather than naming one that a newer base would not have.
An older 10.0 SDK added for a pin does print "An issue was encountered verifying
workloads" during a build, since it finds the newer SDK's workload manifests;
the build itself is unaffected.

---

[← Documentation](README.md) · [README](../README.md)
