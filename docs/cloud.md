# hura cloud

The service behind signing in: accounts, the devices signed in to them, and
the trackers they keep, read on a timer so a phone hears about a ticket on
time. Why it exists, and what comes next, is in
[plans/hura-cloud.md](plans/hura-cloud.md). Trackers live only here: signed
out, an app has none, and everything else in hura works as before.

This page is for running the service. Signing in, the free and Pro plans, and
what an account keeps are in [account.md](account.md).

It is `services/cloud`, one binary on Postgres, configured by its
environment. The hosted one is at `https://api.gethura.app`; the same image
runs anywhere else.

## Running it

| Variable | |
| --- | --- |
| `DATABASE_URL` | Postgres, required. The schema is brought up to date at every start |
| `LISTEN` | `0.0.0.0:8080` unless set. Plain HTTP: TLS is the proxy's in front of it |
| `RESEND_API_KEY` | sends sign-in codes through [Resend](https://resend.com) |
| `MAIL_FROM` | who they are from, `hura <sign-in@gethura.app>` unless set. Its domain has to be verified on the Resend account |
| `MAIL_REPLY_TO` | where a reply goes, `hura <hello@gethura.app>` unless set; `none` sends it back to `MAIL_FROM`. The subscription letters invite one |
| `HURA_CLOUD_MASTER_KEY` | required: 32 bytes in base64, from `openssl rand -base64 32`. It wraps each account's key for its trackers' tokens, so **losing it loses every stored token**: keep a copy somewhere safe that is not the database's backups |
| `HURA_CLOUD_APNS_KEY` | the APNs key the [push relay](#the-push-relay) sends with: the contents of `AuthKey_XXXXXXXXXX.p8` from the Apple Developer portal, or just the base64 between its lines. Without it the relay takes registrations and events but nothing reaches a phone, and the service says so at start |
| `HURA_CLOUD_APNS_KEY_ID`, `HURA_CLOUD_APNS_TEAM_ID` | that key's ID and its team's: `DV9JF5ZU2F` and `5CLNYT78JN` unless set. Pushes go to the app `HURA_CLOUD_APPLE_AUDIENCE` names |
| `HURA_CLOUD_RELAY` | another push relay for tracker notifications to go through, instead of the one in this service. The service sends only there, whatever a phone says |
| `HURA_CLOUD_APPLE_AUDIENCE` | the iOS app's bundle ID, which a Sign in with Apple token must be for: `dev.tobiaswadseth.hura.ios` unless set |
| `HURA_CLOUD_APPLE_SERVICES_ID` | the Services ID the desktop signs in with Apple as, through the browser. Its return URL at Apple is `{HURA_CLOUD_URL}/v1/oauth/apple/callback`, under the iOS app as its primary App ID so an Apple ID is the same account on both. Unset, only the iOS app signs in with Apple |
| `HURA_CLOUD_CLIENT_IP_HEADER` | the header the proxy in front puts the client's address in, which rate limits count by: `CF-Connecting-IP` unless set, for Cloudflare. Set it empty to count by the connection's address, with nothing in front. Only trust it when every request comes through that proxy |
| `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET`, `STRIPE_PRICE_ID` | taking payments: the API's secret key, the signing secret of a webhook endpoint at `{HURA_CLOUD_URL}/v1/webhooks/stripe` (sending the `customer.subscription.*` events), and the subscription's price. Without all three there is nothing to buy |
| `STRIPE_PLAN` | the plan the price buys, `pro` unless set. What each plan has room for is in the `plans` table |
| `APP_STORE_KEY`, `APP_STORE_KEY_ID`, `APP_STORE_ISSUER_ID`, `APP_STORE_PRODUCT_ID` | taking payments in the iOS app, through the App Store: an In-App Purchase key from App Store Connect (the contents of its `.p8`, or the base64 between its lines), its key ID, the issuer ID shown above the keys, and the auto-renewable subscription the app offers. Without all four the iPhone has nothing to buy. See [Selling in the iOS app](#selling-in-the-ios-app) |
| `APP_STORE_PLAN` | the plan that subscription buys, `pro` unless set |
| `HURA_CLOUD_URL` | where the service is reached from outside, `https://api.gethura.app` unless set: the address in the callbacks and the webhook it gives GitHub and Atlassian |
| `HURA_CLOUD_MAIL=log` | prints codes instead of sending them, for a laptop. Without this or a Resend key the service will not start |

On a laptop, with Docker for the database:

```sh
docker run -d --name hura-cloud-pg -e POSTGRES_PASSWORD=hura -p 55432:5432 postgres:17-alpine
DATABASE_URL=postgres://postgres:hura@localhost:55432/postgres HURA_CLOUD_MAIL=log \
  HURA_CLOUD_MASTER_KEY=$(openssl rand -base64 32) cargo run -p hura-cloud
```

Its tests run against the same database, each on one of its own, and skip
themselves without it:

```sh
HURA_CLOUD_TEST_DATABASE_URL=postgres://postgres:hura@localhost:55432/postgres \
  cargo test -p hura-cloud
```

## On Coolify

The image is `ghcr.io/tobiaswadsethdev/hura-cloud`, built from main by
`.github/workflows/cloud.yml`: `latest`, and one tag per commit to go back to.

1. **A Postgres** resource in the project, with Coolify's scheduled backups to
   S3 turned on. Its internal URL is the `DATABASE_URL`.
2. **An application** from that Docker image, on the same network as the
   database: port 8080, domain `https://api.gethura.app`, health check path
   `/healthz`. The package is private unless made public on GitHub; a private
   one needs ghcr.io credentials (a token with `read:packages`) added to
   Coolify.
3. **Its environment**: `DATABASE_URL`, `RESEND_API_KEY`,
   `HURA_CLOUD_MASTER_KEY` and `HURA_CLOUD_APNS_KEY` as secrets, and
   `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET` and `APP_STORE_KEY` with them
   once it takes payments.
4. **Redeploy** to take a new `latest`, by hand or with Coolify's webhook from
   the workflow.

## Selling in the iOS app

The app sells the plan as an auto-renewable subscription through the App
Store, beside Stripe for the desktop; an account is on the paid plan while
either is live. Once, in App Store Connect:

1. **The Paid Apps agreement**, with banking and tax, under Business.
2. **The subscription**: under the app, Monetization › Subscriptions, a
   group (`hura cloud`) and in it an auto-renewable subscription, its
   product ID being `APP_STORE_PRODUCT_ID` (the app's local StoreKit file
   uses `dev.tobiaswadseth.hura.ios.pro.monthly`). Give it a price, a
   display name and description, and a review screenshot of the Account tab.
3. **The key**: Users and Access › Integrations › In-App Purchase, a new
   key. Its `.p8` downloads once: it is `APP_STORE_KEY`, with its key ID
   and the issuer ID shown above the list.
4. **The notifications**: under the app, App Information › App Store Server
   Notifications, version 2, both the production and sandbox URL set to
   `{HURA_CLOUD_URL}/v1/webhooks/app-store`.
5. **The app's privacy policy and terms** in its App Store metadata: the
   policy is [gethura.app/privacy](https://gethura.app/privacy.html), the
   terms Apple's standard EULA, both also linked under the offer in the app.

A sandbox purchase is accepted too, since App Review buys in the sandbox
with the build it reviews: so a TestFlight tester's purchase puts their
account on the plan while it lasts. Run from Xcode, the app sells from
`apps/ios/Config/Hura.storekit` instead, which Apple's servers do not know:
the purchase sheet works, and the service refuses to apply what it bought.

**What it mails** (`services/cloud/src/letters.rs`, in Grove's light palette,
HTML with a plain-text twin): the sign-in code, "Welcome to hura cloud Pro"
when a subscription takes an account from `free` to a paid plan, and "Your
hura cloud Pro has ended" when it goes back, each once per move whatever the
number of events behind it, to the account's first address. Receipts are
Stripe's and Apple's own. An Apple ID that hides its address
(`@privaterelay.appleid.com`, or `@private.icloud.com` as Apple moves them)
is reached through Apple's relay only once both the sending domain and
Resend's return-path subdomain are registered as email sources: in the Apple
Developer portal, Certificates, Identifiers & Profiles › Services › Sign in
with Apple for Email Communication › Configure, add `gethura.app` and
`send.gethura.app`, and each should show a passing SPF check. There is no API
for it; mail to an unregistered source bounces.

Apple keeps the subscription: the service cannot cancel it, so deleting an
account leaves it renewing until it is cancelled in the iPhone's Settings,
which both apps say before deleting.

## The push relay

The relay ([relay-api.md](relay-api.md)) is in this service, under `/relay`:
`https://api.gethura.app/relay` is the address the iOS app registers with
and hands to each `hurad`. It keeps its own tables (`relay_*`), its own
credentials (device secrets and push tokens, not accounts) and its own error
shape, as it had when it was a Cloudflare Worker; tracker notifications go
to it in-process. Every five minutes it ends Live Activities whose turn
finished half an hour ago and clears old rows.

**Moving it off Cloudflare**, once, in this order:

1. Deploy this service with `HURA_CLOUD_APNS_KEY` set and, for now,
   `HURA_CLOUD_RELAY=https://hura-relay.twadseth.workers.dev`: until the rows
   are copied, the push tokens phones gave this service are known only to
   the Worker, and its own relay would refuse them and mark every route
   broken. Check that it reaches APNs: register a made-up device and send it
   a test, as [`services/relay/README.md`](../services/relay/README.md) shows,
   against `https://api.gethura.app/relay`. A `BadDeviceToken` answer means it
   works. Delete the test device afterwards.
2. Copy the Worker's rows over, so every phone and `hurad` keeps the
   credentials it holds:
   `services/cloud/scripts/relay-from-d1.sh > relay.sql`, then
   `psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f relay.sql`. Running it again
   adds only what is missing.
3. Deploy `services/relay`, now a forwarder, with `npm run deploy`. From then
   on anything still at `hura-relay.twadseth.workers.dev` reaches this
   service, and the D1 database is no longer read: run step 2 once more right
   after, for whatever came in between. Then unset `HURA_CLOUD_RELAY` and
   redeploy, so tracker notifications stay in-process.
4. Ship the iOS app built with `HURA_RELAY_HOST = api.gethura.app/relay`. On
   launch it links again every server whose `hurad` still sends to the old
   address, which moves that `hurad` over.
5. Once the Worker's logs show nothing for a while, delete it, its D1
   database and `services/relay`.

## The API

JSON in and out. A failure is a status and `{"error": "..."}`, in words that
can be shown to a person. Every route under `/v1` but signing in and
`/v1/token` takes `Authorization: Bearer <access token>`.

**Tokens.** Signing in gives a device a refresh token (`hura_rt_…`), which it
keeps until it signs out, and an access token (`hura_at_…`), which lasts an
hour. `POST /v1/token` swaps the first for a new second. A 401 from it means
the device was signed out, from itself or another; the service keeps only
hashes of either.

| | |
| --- | --- |
| `POST /v1/sign-in/email` `{email}` | sends a six-digit code. 204 whether or not the address has an account; 429 if one was sent in the last minute (five an hour at most) |
| `POST /v1/sign-in/email/verify` `{email, code, device: {name, platform}}` | `{account, device, refresh_token, access_token, expires_in}`. Signs in to the address's account, made if it has none. A code lasts ten minutes, is used once, and is spent after five wrong tries |
| `POST /v1/sign-in/apple` `{identity_token, nonce, device: {name, platform}}` | the same answer, for Sign in with Apple in the iOS app. The token's signature is checked against Apple's published keys, and it must be for the app (`HURA_CLOUD_APPLE_AUDIENCE`), unexpired, and carry the SHA-256 of `nonce`. It signs in to the account this Apple ID used before, or one whose verified address it shares (never a relayed "hide my email" one), or a new one |
| `POST /v1/sign-in/apple/start` `{secret, port, device: {name, platform}}` | `{url}`: where to send the browser to sign in with Apple, for the desktop. `secret` is the app's own (kept as its hash); `port` is where on 127.0.0.1 it waits for the browser to come back. 409 without `HURA_CLOUD_APPLE_SERVICES_ID` |
| `POST /v1/oauth/apple/callback` | Apple posts the identity token here (`form_post`); it is checked as the iOS app's is, but for the Services ID, and the browser sent on to `http://127.0.0.1:{port}/apple?code=…`, or `?error=…`. Back on the computer that started, never another: a sign-in link somebody else started signs nobody in for them |
| `POST /v1/sign-in/apple/finish` `{secret, code}` | the same answer as signing in, with `email` (the Apple ID's verified address, or null), once, within ten minutes of the start |
| `POST /v1/token` `{refresh_token}` | `{access_token, expires_in}` |
| `GET /v1/me` | `{account, plan, sign_ins: [{provider, email}], watch}`: `watch` is how the account's trackers are being read (`last_read_at`, `next_read_at`, `failures`, `routes`), or null before anything has asked them to be. The billing fields are below |
| (any) | **429** with `Retry-After` when an address asks too often: 20 a minute for signing in and `/v1/token` (bursts of 10), 240 for `/v1/tracker` (120), 600 for the rest (200). Webhooks and `/healthz` are not counted |
| (adding or changing trackers) | **402** `your plan has room for N trackers` (or filters) when a change would take the account past its plan's `max_trackers` or `max_filters`, counted across all its trackers; connecting through GitHub or Jira says the same on its page. Only growing past a limit is refused: an account already over one can still edit and remove. `free` has room for 1 tracker and 3 filters, `pro` has no limits |
| `POST /v1/billing/checkout` | `{url}`: Stripe Checkout, to subscribe. 409 when already subscribed, here or through the App Store, or with no Stripe configured |
| `POST /v1/billing/portal` | `{url}`: Stripe's customer portal, to change or cancel the subscription and see invoices |
| `GET /billing/done` | the page Stripe Checkout returns the browser to, saying to go back to hura |
| `POST /v1/billing/app-store` `{transaction_id}` | `{plan, app_store}`: a subscription bought or restored in the iOS app. The service asks the App Store Server API about the transaction (production, then the sandbox), and keeps it if it was bought for this account (its `appAccountToken`); 403 if it was bought for another, 400 if Apple does not know it, 409 with no App Store configured. Active or in its grace period puts the account on `APP_STORE_PLAN`. `GET /v1/me` says `app_store_product`, the product to offer, and `app_store` (`status`, `expires_at`, `auto_renew`, `product_id`, `environment`, `original_transaction_id`) |
| `POST /v1/webhooks/app-store` | App Store Server Notifications, version 2. Only read for which subscription a notification is about; for an account that has it, or that it was bought for, Apple is asked again as above, so a notification is never taken at its word |
| `POST /v1/webhooks/stripe` | Stripe's `customer.subscription.*` events, checked against `STRIPE_WEBHOOK_SECRET`. The account is the subscription's `metadata.account`, set at checkout; active, trialing or past due puts it on `STRIPE_PLAN`, otherwise a live App Store subscription keeps it on `APP_STORE_PLAN`, and anything else puts it on `free`. An event older than the last applied is ignored. `GET /v1/me` says `can_subscribe` and the `subscription` (`status`, `current_period_end`, `cancel_at_period_end`) |
| `GET /v1/me/export` | everything kept about the account, as JSON: the account, its sign-ins, devices, push routes, trackers (filters and connection included) and what was last seen. Tokens are said to be kept and never shown |
| `DELETE /v1/me` `{confirm: "delete"}` | deletes the account now and for good: the webhooks made on Jira and Fizzy are taken off first, then the account and everything under it, every device signed out. Codes still out for its addresses go too. Backups keep it until they rotate out |
| `GET /v1/devices` | `[{id, name, platform, created_at, last_seen_at, current}]`, newest first; times in Unix seconds |
| `DELETE /v1/devices/{id}` | signs that device out; its tokens stop working at once |
| `POST /v1/sign-out` | signs out the device asking |
| `GET /healthz` | `ok`, once the database answers |

### Trackers

The same checks on adding one as hura-core makes, a name that is never
changed, and a token that is stored but never shown. Each change answers
with the whole list, `[{source, token_set}]`. A token is encrypted with a key
of the account's own, which the master key wraps.

| | |
| --- | --- |
| `GET /v1/trackers` | the list |
| `POST /v1/trackers` `{source, token?}` | adds one. 400 if it could not work (a Jira tracker with no site), 409 if the name is taken |
| `PUT /v1/trackers/{name}` `{source}` | changes one, keeping its token. Not its name |
| `PUT /v1/trackers/{name}/token` `{token}` | stores or replaces its token |
| `DELETE /v1/trackers/{name}` | takes it away, token and all |
| `POST /v1/tracker` `{op, ...}` | one of hura-core's tracker requests (`hura_core::tracker::request`), on the account's trackers: how both apps read and change them |

`POST /v1/tracker` takes `hura_core::tracker::request`'s requests, with two
differences: where a request takes a `tracker`, it is the name of one of the
account's, never a tracker with its token, and `inbox` and `pull_check` read
all of them. It answers 200 with `{"ok": ...}` or `{"error": ...}`, so a
tracker that failed reads like any other answer.

### Connecting a tracker through its own sign-in

Instead of pasting a token, a tracker can be connected through GitHub (as a
GitHub App, with user tokens that act as you, so "assigned to me" is still
you) or through Atlassian's OAuth for Jira. The service swaps the code for
tokens, keeps them encrypted on a tracker of the account's (one already there
for the same account or site is connected in place, keeping its filters), and
renews them before they run out.

| | |
| --- | --- |
| `GET /v1/connect` | `{github, jira}`: which the service is set up to connect |
| `POST /v1/connect/{provider}` `{return}` | `{url}`, where to send the browser. `return` is `app`, to come back on `hura://cloud/connected`, or `browser`, to end on a page saying to go back |
| `GET /v1/oauth/{github,jira}/callback` | where the providers send the browser back |
| `POST /v1/oauth/confirm` | the confirmation page's Connect, or its cancel (see below) |
| `POST /v1/webhooks/github` | the GitHub App's webhook: signed with its secret, and every account whose GitHub login is in a delivery is read at the watcher's next pass |
| `POST /v1/webhooks/fizzy/{id}` | a webhook the service put on a Fizzy board with the tracker's own token (see [tickets.md](tickets.md#notifications)): `X-Webhook-Signature` is checked against that webhook's own secret, kept encrypted with the account's key, and its account is read at the watcher's next pass |
| `POST /v1/webhooks/jira` | the webhook the service put on each connected Jira site (see [tickets.md](tickets.md#notifications)): the bearer token is a JWT signed with the Jira OAuth app's secret, and an account named by `matchedWebhookIds` is read at the watcher's next pass when the issue is assigned to or reported by whoever connected, or was in its last read. Any other issue, on a tracker with filters, is queued and asked of Jira a few seconds later, a tracker's together in one search; a match makes the account due. Each pass logs a `jira filters:` line with what it asked and how long it took, and a site that says to slow down is logged as such |

A connected tracker's list entry carries `connected`, who it is connected as;
its token cannot be set by hand. A Fizzy tracker's, or a connected Jira tracker's, carries `webhooks`:
what the last look at its boards or its site found, in words.

**Nothing is saved before it is confirmed.** Back from the provider, the
browser is shown a page naming the hura account the connection would join,
and only its Connect saves it. A connect link started by one account and
finished by somebody else would otherwise put that person's GitHub or Jira on
the first account. The page cannot be shown inside another, and its Connect
carries a state of its own.

**A refresh that fails** for the provider being away (a timeout, a 5xx) keeps
the tokens, to try at the next read; only a refusal clears them. The Jira
sites of one consent share its refresh token, which Atlassian changes at
every use, and are renewed together.

**Setting the apps up.** While either is missing, the service writes
`setup: <url>/setup?token=…` to its log at start; the token is fresh at each
start and is the only way in. The page makes the GitHub App with GitHub's
manifest flow (one button, and its credentials come straight back), and takes
the Jira OAuth app's client ID and secret, with the steps for making one in
Atlassian's console. Both are kept encrypted with the master key. The GitHub
App is private to whoever makes it until it is made public in its settings.

### Notifications

The phone links the service on the push relay as it links an `hurad`
([relay-api.md](relay-api.md)): a push token from the relay and a key it makes
for the text, handed over with `PUT /v1/push`. From then on the account's
trackers are read every minute or so on `pro`, every hour on `free`, by the same comparison the apps make
for themselves (`hura_core::tracker::changes`), against what was seen kept per
account. Each change goes to every device with a route as a `tracker_change`
event whose text only the phone can read.

| | |
| --- | --- |
| `PUT /v1/push` `{server_id, push_token, push_key}` | where to tell this device. The token is tried with the relay first; the token and key are kept encrypted |
| `GET /v1/push` | `{configured, broken}`: `broken` says why the relay stopped taking the token |
| `DELETE /v1/push` | stop telling this device |

A desktop is told over a connection it keeps open while its window is:

| | |
| --- | --- |
| `GET /v1/events` | server-sent events: a `tracker_change` event for each read that found something, its data `{"changes": [...]}` as `hura_core::tracker::changes` gives them, and a comment every fifteen seconds to keep proxies from closing it |

An account with a stream open is read even with no phone linked. The
streams are the process's own, so for now the service runs as one instance.

What was seen moves on only once every device has been told, or could not be
for good. (While one device's relay keeps putting its events off, the
others may be told again of changes they had, if more arrive meanwhile and
change what the notification says; the relay's duplicate check is by the
text.) A relay that is away means the same changes are sent again at the
next read under the same event IDs, which the relay drops as duplicates. An
account is read only while it has a working route or an open stream, as often
as its plan allows (`min_read_seconds`) plus up to half a minute, and less
often while none of its trackers answers. "Read at the watcher's next pass"
above is for a plan that reads at once (`instant`, `pro`'s); on `free` a
webhook changes nothing and the account waits for its hourly read, and Jira
is not searched for its filters.

### Seen

Looking at the inbox on one device counts on all of them: what was waiting
on you then (tickets assigned to you, pull requests asking for your review,
as `tracker/id`) is kept for the account, and the account's other phones are
woken quietly to clear their badge and the tracker notifications they showed
before then.

| | |
| --- | --- |
| `GET /v1/seen` | `{items, at}`; `at` in Unix seconds, or null before the inbox has been looked at anywhere |
| `PUT /v1/seen` `{items}` | the inbox was just looked at on this device. When that differs from what was seen, every other device with a push route gets an `inbox_seen` background push |

iOS spaces background pushes out as it sees fit, so a phone may catch up only
when it is next opened, which asks too.

What counts is what was waiting on you, and the others are told when that
changes. Looking again at the same things does not tell them, so a
notification that arrived on a phone since the last change stays until the
inbox is looked at on that phone; telling the phones at every look would be a
background push each time, which iOS would soon stop delivering.

The service only sends requests over HTTPS to public addresses. A Jira site
or a self-hosted Fizzy inside the server's own network (`https://10.0.0.5`,
`localhost`) is refused, since otherwise any account could make the server ask
its neighbours.
