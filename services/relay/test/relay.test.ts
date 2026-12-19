import { env } from "cloudflare:test";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import worker from "../src/index";

let forwarded: Request[] = [];

beforeEach(() => {
  forwarded = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    forwarded.push(new Request(input as RequestInfo, init));
    return new Response(JSON.stringify({ sent: true }), { status: 200, headers: { "content-type": "application/json" } });
  });
});

afterEach(() => vi.restoreAllMocks());

it("forwards a request to the relay in hura cloud as it came", async () => {
  const body = JSON.stringify({ event_id: "h_x-1", kind: "test", title: "t", body: "b" });
  const res = await worker.fetch(
    new Request("https://hura-relay.example.workers.dev/v1/events?x=1", {
      method: "POST",
      headers: { authorization: "Bearer hup_abc", "content-type": "application/json" },
      body,
    }),
    env,
  );
  expect(res.status).toBe(200);
  expect(await res.json()).toEqual({ sent: true });
  expect(forwarded).toHaveLength(1);
  const req = forwarded[0];
  expect(req.url).toBe("https://cloud.test/relay/v1/events?x=1");
  expect(req.method).toBe("POST");
  expect(req.headers.get("authorization")).toBe("Bearer hup_abc");
  expect(await req.text()).toBe(body);
});

it("passes the relay's answer back, errors included", async () => {
  vi.mocked(fetch).mockResolvedValueOnce(new Response(null, { status: 401 }));
  const res = await worker.fetch(new Request("https://hura-relay.example.workers.dev/v1/link"), env);
  expect(res.status).toBe(401);
});
