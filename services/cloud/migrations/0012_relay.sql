-- The push relay (docs/relay-api.md), moved here from the Cloudflare Worker
-- and its D1 database. The tables are D1's, prefixed, with times kept as unix
-- milliseconds as they were there, so its rows copy over as they are
-- (services/cloud/scripts/relay-from-d1.sh). Secrets are kept as SHA-256 hex
-- digests only.

create table relay_devices (
    id text primary key,                          -- d_…
    secret_hash text not null unique,
    apns_token text not null,
    environment text not null check (environment in ('sandbox', 'production')),
    created_at bigint not null,
    updated_at bigint not null,
    -- APNs said the token is gone.
    disabled_at bigint,
    -- The push-to-start token for Live Activities, when the app gave one.
    activity_token text,
    -- 'agents' when the device shows one activity for every session; null for
    -- one per session.
    activity_style text
);

create table relay_links (
    id text primary key,                          -- l_…
    device_id text not null references relay_devices (id) on delete cascade,
    server_id text not null,                      -- h_…, chosen by the app
    label text not null,
    token_hash text not null unique,
    created_at bigint not null,
    last_event_at bigint
);
create index relay_links_device on relay_links (device_id);

-- Idempotency (24 h) and the per-link rate limit (1 min).
create table relay_events (
    link_id text not null references relay_links (id) on delete cascade,
    event_id text not null,
    created_at bigint not null,
    primary key (link_id, event_id)
);
create index relay_events_link_time on relay_events (link_id, created_at);

-- Device registrations per source address, for rate limiting.
create table relay_registrations (
    ip text not null,
    at bigint not null
);
create index relay_registrations_ip_time on relay_registrations (ip, at);

-- The update token of the activity showing one session from one link, or ''
-- while a push has started it and the phone has not yet said where its
-- updates go.
create table relay_activities (
    link_id text not null references relay_links (id) on delete cascade,
    session text not null,
    token text not null,
    updated_at bigint not null,
    -- What the activity should show once the phone gives its token: the
    -- latest event that came while it was still starting.
    pending text,
    -- When the activity was started, or first heard of from the phone.
    started_at bigint,
    -- The `done` or `failed` content it shows from `updated_at` on; null
    -- while the session is in a turn.
    done text,
    primary key (link_id, session)
);

-- What each session shows in a device's one activity: its latest event, as
-- the JSON of its content.
create table relay_agent_rows (
    device_id text not null references relay_devices (id) on delete cascade,
    link_id text not null references relay_links (id) on delete cascade,
    session text not null,
    state text not null,
    at bigint not null,                           -- unix seconds, the event's
    done integer not null default 0,              -- 1 once the turn finished or failed
    updated_at bigint not null,
    primary key (device_id, link_id, session)
);

-- The update token of a device's one activity, or '' while starting.
create table relay_agent_activities (
    device_id text primary key references relay_devices (id) on delete cascade,
    token text not null,
    updated_at bigint not null,
    started_at bigint not null
);
