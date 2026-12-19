// The relay's old address. The relay itself lives in hura cloud now
// (services/cloud/src/relay, docs/relay-api.md); this Worker only forwards
// what still comes here to it, unchanged, for the hurads whose routes and the
// app builds that still name hura-relay.<account>.workers.dev. Delete it once
// nothing does (see README.md).

export default {
  async fetch(req: Request, env: Env): Promise<Response> {
    const url = new URL(req.url);
    // Registrations that come this way are counted against the Worker's
    // address rather than the phone's: only an app from before the move, on a
    // phone it never registered from, registers here.
    const to = new Request(env.RELAY_URL.replace(/\/+$/, "") + url.pathname + url.search, req);
    return fetch(to, { redirect: "manual" });
  },
} satisfies ExportedHandler<Env>;
