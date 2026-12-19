# The relay's old address

The hura relay, how `hurad` reaches a phone, is part of hura cloud now
([`services/cloud/src/relay`](../cloud/src/relay), at
`https://api.gethura.app/relay`). Its API is in
[docs/relay-api.md](../../docs/relay-api.md), and what `hurad` sends, and when,
is in [docs/notifications.md](../../docs/notifications.md).

Until December 2026 it was this Cloudflare Worker, with a D1 database, at
`https://hura-relay.twadseth.workers.dev`. Every `hurad` a phone linked before
then sends there, and so does an app built before then. This Worker now only
forwards each request, unchanged, to the relay in hura cloud. The moving
itself, the D1 rows included, is in
[docs/cloud.md](../../docs/cloud.md#the-push-relay).

Registrations that come this way are counted against the Worker's address
rather than the phone's: ten an hour for every phone on an old app that has
never registered. A phone that has registered before keeps its device.

**Delete it** once its logs (Workers & Pages → hura-relay → Logs) show nothing
for a while: the app links each `hurad` again with the new address when it
sees one still sending to this one.

## Develop

```sh
npm ci            # if npm 10.9 trips over this tree, use: npx npm@11 ci
npm test
npm run typecheck
npm run deploy    # needs `npx wrangler login`
```

## Check that the relay can reach APNs

This needs no app. Register a device with a made-up token and ask the relay for
a test push:

```sh
RELAY=https://api.gethura.app/relay
curl -s $RELAY/v1/devices -H 'content-type: application/json' \
  -d "{\"apns_token\":\"$(printf '0%.0s' {1..64})\",\"environment\":\"sandbox\"}"
# → {"device_id":"d_…","device_secret":"hud_…"}
curl -s -X POST $RELAY/v1/devices/<device_id>/test -H "authorization: Bearer <device_secret>"
```

| Answer | Meaning |
|---|---|
| `"apns_status":400,"apns_reason":"BadDeviceToken"` | The relay reached APNs over HTTP/2 and the key works. Only the fake token was refused |
| `"apns_status":403,"apns_reason":"InvalidProviderToken"` | The relay reached APNs, but the key ID, the team ID or the `.p8` is wrong |
| `"apns_status":0` | The relay never got an answer. `"apns_reason":"the APNs key is not configured"` means `HURA_CLOUD_APNS_KEY` is not set |

Delete the test device afterwards:

```sh
curl -X DELETE $RELAY/v1/devices/<device_id> -H "authorization: Bearer <device_secret>"
```

## Try it with `hurad`, without the app

You can play the app's part with `curl` and point a running `hurad` at the
relay. The `push-configure` request has to come over a paired connection,
since a route belongs to the token it was set up with:

```sh
# register a device (a real token from a development build, or a fake one)
curl -s $RELAY/v1/devices -H 'content-type: application/json' \
  -d '{"apns_token":"<hex>","environment":"sandbox"}'
# link a server; the server ID is any h_ and 16 base32 characters you choose
curl -s $RELAY/v1/servers -H "authorization: Bearer <device_secret>" \
  -H 'content-type: application/json' -d '{"server_id":"h_aaaabbbbccccdddd","label":"studio"}'
# hand the push token to hurad, with a token from `hurad pair`, then send a test
curl -sk https://<hurad>:17671/rpc -H "authorization: Bearer <pairing token>" \
  -d '{"op":"push-configure","relay_url":"'$RELAY'","push_token":"hup_…","server_id":"h_aaaabbbbccccdddd"}'
curl -sk https://<hurad>:17671/rpc -H "authorization: Bearer <pairing token>" -d '{"op":"push-test"}'
```

`-k` is there because `curl` has no way to pin the certificate's fingerprint
the way hura's clients do. Use it only against a server you know.
