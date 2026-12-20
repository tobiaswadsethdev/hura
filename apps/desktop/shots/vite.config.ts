// The desktop's own Vite config, plus a way for take.mjs to run code in the
// window. Synthetic clicks into the Tauri window are refused by macOS without
// Accessibility permission, so the page drives itself instead: take.mjs POSTs
// a module to /__shot, the page is told over Vite's HMR socket to import it,
// and what its default export returns comes back as the response. Everything
// is same-origin, so the window's CSP has nothing to object to.
import base from "../vite.config";
import type { Plugin, UserConfig } from "vite";

const port = Number(process.env.SHOTS_VITE_PORT ?? 1521);
const pending = new Map<string, (v: string) => void>();
const modules = new Map<string, string>();
let next = 0;

async function body(req: AsyncIterable<Buffer>): Promise<string> {
  let s = "";
  for await (const c of req) s += c;
  return s;
}

const shots = (): Plugin => ({
  name: "hura-shots",
  transformIndexHtml: (html) =>
    html.replace("</head>", '<script type="module" src="/shots/harness.js"></script></head>'),
  configureServer(server) {
    server.middlewares.use(async (req, res, nextMiddleware) => {
      if (req.url?.startsWith("/__shot/mod/")) {
        const id = req.url.slice("/__shot/mod/".length).replace(/\.js.*$/, "");
        res.setHeader("Content-Type", "text/javascript");
        return res.end(modules.get(id) ?? "export default null");
      }
      if (req.url === "/__shot/result" && req.method === "POST") {
        const { id, result } = JSON.parse(await body(req));
        pending.get(id)?.(result);
        pending.delete(id);
        modules.delete(id);
        return res.end("ok");
      }
      if (req.url?.startsWith("/__shot?") || (req.url === "/__shot" && req.method === "POST")) {
        const wait = Number(new URL(req.url, "http://x").searchParams.get("wait") ?? 30000);
        const id = String(++next);
        modules.set(id, await body(req));
        const done = new Promise<string>((r) => pending.set(id, r));
        server.ws.send({ type: "custom", event: "shot", data: { id } });
        const timeout = new Promise<string>((r) => setTimeout(() => r("TIMEOUT"), wait));
        return res.end(await Promise.race([done, timeout]));
      }
      nextMiddleware();
    });
  },
});

const config = base as UserConfig;
export default {
  ...config,
  plugins: [...(config.plugins ?? []), shots()],
  server: { ...config.server, port, hmr: { overlay: false } },
} satisfies UserConfig;
