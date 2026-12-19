#!/bin/sh
# Copies the relay's rows from the Worker's D1 database into hura cloud's
# Postgres, once, when the relay moves (docs/cloud.md, "The push relay").
# Devices, links and their secrets' hashes carry over as they are, so a phone
# and every hurad it linked go on working with the tokens they hold.
#
#   services/cloud/scripts/relay-from-d1.sh > relay.sql
#   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f relay.sql
#
# Needs `npx wrangler login` first, and hura cloud started once since
# migration 0012, so the tables are there. Run it again and it adds only rows
# that are not there yet.
set -eu

DATABASE_ID=${D1_DATABASE_ID:-0e85a680-1981-4460-915d-bccceecdf8b2}
here=$(cd "$(dirname "$0")" && pwd)
relay="$here/../../relay"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The Worker's own config no longer names the database.
cat > "$work/wrangler.jsonc" <<JSON
{
  "name": "hura-relay-export",
  "main": "$relay/src/index.ts",
  "compatibility_date": "2026-09-01",
  "d1_databases": [{ "binding": "DB", "database_name": "hura-relay", "database_id": "$DATABASE_ID" }]
}
JSON

export_table() {
  (cd "$relay" && npx wrangler d1 execute hura-relay --remote --json \
    --config "$work/wrangler.jsonc" --command "SELECT $2 FROM $1") > "$work/$1.json"
}

# Parents before children, for the foreign keys.
set -- \
  "devices|id, secret_hash, apns_token, environment, created_at, updated_at, disabled_at, activity_token, activity_style" \
  "links|id, device_id, server_id, label, token_hash, created_at, last_event_at" \
  "events|link_id, event_id, created_at" \
  "activities|link_id, session, token, updated_at, pending, started_at, done" \
  "agent_rows|device_id, link_id, session, state, at, done, updated_at" \
  "agent_activities|device_id, token, updated_at, started_at"

for spec in "$@"; do
  export_table "${spec%%|*}" "${spec#*|}" >&2
done

python3 -I - "$work" "$@" <<'PY'
import json, sys

work, specs = sys.argv[1], sys.argv[2:]

def literal(v):
    if v is None:
        return "null"
    if isinstance(v, bool):
        return "1" if v else "0"
    if isinstance(v, (int, float)):
        return str(int(v))
    return "'" + str(v).replace("'", "''") + "'"

print("begin;")
for spec in specs:
    table, columns = spec.split("|")
    names = [c.strip() for c in columns.split(",")]
    with open(f"{work}/{table}.json") as f:
        rows = json.load(f)[0]["results"]
    for row in rows:
        values = ", ".join(literal(row[n]) for n in names)
        print(f"insert into relay_{table} ({', '.join(names)}) values ({values}) on conflict do nothing;")
    print(f"-- {table}: {len(rows)}", file=sys.stderr)
print("commit;")
PY
