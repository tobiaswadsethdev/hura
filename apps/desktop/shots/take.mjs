#!/usr/bin/env node
// Retake the desktop app's screenshots: every scene in scenes.js, or the ones
// named. macOS only, from anywhere in the repository:
//
//     node apps/desktop/shots/take.mjs [scene ...]
//
// It builds the app in release (so no inspector opens over the window) with
// its devUrl pointed at a Vite server of its own on SHOTS_VITE_PORT (1521),
// which serves the real frontend plus harness.js; starts
// scripts/fake-hurad.py on SHOTS_PORT (18955, and the next port for its
// cloud); opens the window paired with the fake; then for each scene reloads
// the page, sets it up through the harness, and captures the window with
// `screencapture -l`, cropped with `sips` where a scene asks. Everything it
// started is stopped at the end. The terminal running it needs the Screen
// Recording permission; nothing needs Accessibility, which is the point of
// driving the page from inside.

import { spawn, execFileSync } from "node:child_process";
import { copyFileSync, chmodSync, mkdirSync, existsSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { homedir, tmpdir } from "node:os";

const here = dirname(fileURLToPath(import.meta.url));
const desktop = resolve(here, "..");
const root = resolve(desktop, "../..");
const PORT = Number(process.env.SHOTS_PORT ?? 18955);
const VITE = Number(process.env.SHOTS_VITE_PORT ?? 1521);
const targetDir = join(desktop, "src-tauri/target/shots");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const children = [];
function start(cmd, args, opts = {}) {
  const child = spawn(cmd, args, { stdio: ["ignore", "pipe", "pipe"], ...opts });
  children.push(child);
  return child;
}
function stopAll() {
  for (const c of children.reverse()) {
    try { c.kill("SIGTERM"); } catch {}
  }
}
process.on("exit", stopAll);
process.on("SIGINT", () => process.exit(130));

function busy(port) {
  try {
    execFileSync("lsof", ["-nP", `-iTCP:${port}`, "-sTCP:LISTEN"], { stdio: "pipe" });
    return true;
  } catch {
    return false;
  }
}

/// Run a module in the window and return what it returned.
async function inPage(code, wait = 30000) {
  const res = await fetch(`http://localhost:${VITE}/__shot?wait=${wait}`, { method: "POST", body: code });
  const text = await res.text();
  if (text.startsWith("ERR ") || text === "TIMEOUT") throw new Error(text);
  return text;
}

/// Wait for the page to be loaded and its harness listening.
async function ready() {
  for (let i = 0; i < 60; i++) {
    try {
      if ((await inPage("export default () => 'up'", 1000)) === "up") return;
    } catch {}
    await sleep(250);
  }
  throw new Error("the page never answered");
}

async function main() {
  if (process.platform !== "darwin") throw new Error("screenshots are taken on macOS");
  for (const p of [PORT, PORT + 1, VITE]) if (busy(p)) throw new Error(`port ${p} is in use; set SHOTS_PORT or SHOTS_VITE_PORT`);

  const { scenes } = await import(join(here, "scenes.js"));
  const wanted = process.argv.slice(2);
  for (const name of wanted) if (!scenes[name]) throw new Error(`no scene "${name}"; there are ${Object.keys(scenes).join(", ")}`);
  const names = wanted.length ? wanted : Object.keys(scenes);

  if (!existsSync(join(desktop, "node_modules"))) {
    execFileSync("npm", ["ci", "--no-audit", "--no-fund"], { cwd: desktop, stdio: "inherit" });
  }
  console.log("building the app…");
  execFileSync("cargo", ["build", "--release", "--target-dir", targetDir], {
    cwd: join(desktop, "src-tauri"),
    stdio: "inherit",
    env: { ...process.env, TAURI_CONFIG: JSON.stringify({ build: { devUrl: `http://localhost:${VITE}` } }) },
  });

  const fake = start("python3", [join(root, "scripts/fake-hurad.py"), String(PORT)], { cwd: root });
  const state = await new Promise((ok, fail) => {
    let out = "";
    fake.stdout.on("data", (d) => {
      out += d;
      const m = out.match(/XDG_STATE_HOME=(\S+)/);
      if (m) ok(m[1]);
    });
    fake.on("exit", () => fail(new Error(`fake-hurad exited:\n${out}`)));
  });

  start("npx", ["vite", "--config", "shots/vite.config.ts"], {
    cwd: desktop,
    env: { ...process.env, SHOTS_VITE_PORT: String(VITE) },
  });
  for (let i = 0; !busy(VITE); i++) {
    if (i > 100) throw new Error("Vite did not start");
    await sleep(100);
  }

  // Run under a name of its own. A bare binary's webview keeps its storage
  // under ~/Library/WebKit/<executable name>, which for `hura-desktop` is
  // shared with every development build on this Mac; as `hura-shots` it has
  // a directory nobody else uses, emptied here so each run starts from the
  // window's defaults rather than from whatever the last one left behind.
  const binary = join(targetDir, "release/hura-shots");
  copyFileSync(join(targetDir, "release/hura-desktop"), binary);
  chmodSync(binary, 0o755);
  rmSync(join(homedir(), "Library/WebKit/hura-shots"), { recursive: true, force: true });
  const app = start(binary, [], {
    env: { ...process.env, XDG_STATE_HOME: state },
  });
  let windowId = "";
  for (let i = 0; !windowId; i++) {
    if (i > 60) throw new Error("the window did not appear");
    await sleep(500);
    windowId = execFileSync("swift", [join(here, "window.swift"), String(app.pid)]).toString().trim();
  }

  await ready();

  const tmp = join(tmpdir(), `hura-shots-${process.pid}`);
  mkdirSync(tmp, { recursive: true });
  for (const name of names) {
    const scene = scenes[name];
    process.stdout.write(`${name}… `);
    // A fresh page for each, so no scene inherits another's state.
    await inPage("export default () => { setTimeout(() => location.reload(), 50); return 'ok' }");
    await sleep(1000);
    await ready();
    const said = await inPage(`export default async (h) => {
      const { prepare, scenes } = await import("/shots/scenes.js?t=${Date.now()}");
      await prepare(h);
      return String(await scenes[${JSON.stringify(name)}].run(h) ?? "ok");
    }`);
    await sleep(700);
    const raw = join(tmp, `${name}.png`);
    execFileSync("screencapture", ["-o", "-x", "-l", windowId, raw]);
    if (scene.crop) {
      // The capture is the window at the screen's scale; the crop is in points.
      const width = Number(execFileSync("sips", ["-g", "pixelWidth", raw]).toString().match(/pixelWidth: (\d+)/)[1]);
      const s = width / 1280;
      const { x, y, w, h } = scene.crop;
      execFileSync("sips", ["-c", String(Math.round(h * s)), String(Math.round(w * s)),
        "--cropOffset", String(Math.round(y * s)), String(Math.round(x * s)), raw], { stdio: "pipe" });
    }
    for (const out of scene.out) {
      mkdirSync(dirname(join(root, out)), { recursive: true });
      copyFileSync(raw, join(root, out));
    }
    console.log(scene.out.join(", ") + (said === "ok" ? "" : `  (${said})`));
  }
  rmSync(tmp, { recursive: true, force: true });
}

main().then(
  () => process.exit(0),
  (e) => {
    console.error(`\n${e.message ?? e}`);
    process.exit(1);
  },
);
