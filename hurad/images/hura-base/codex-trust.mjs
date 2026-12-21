// Record the image's Codex hooks as trusted, while the image is built.
//
// Codex runs a hook only once its hash is recorded in `config.toml`, and asks
// a person to review it before then. These are the image's own, written by
// hura rather than by anything in a repository, so the build records them:
// the hashes Codex itself reports for them (`hooks/list`), which follow the
// Codex installed rather than a guess at its hashing. Without this a session
// would need `--dangerously-bypass-hook-trust`, which Codex warns about on
// every start, and which keeps it off its shared background server.
//
//   node codex-trust.mjs       (as the user whose ~/.codex it writes)

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import readline from "node:readline";

const home = process.env.CODEX_HOME ?? path.join(os.homedir(), ".codex");
const codex = spawn("codex", ["app-server"], { cwd: home, stdio: ["pipe", "pipe", "inherit"] });
const fail = (why) => {
  console.error(`codex-trust: ${why}`);
  codex.kill();
  process.exit(1);
};
setTimeout(() => fail("codex listed no hooks in 30s"), 30_000).unref();

readline.createInterface({ input: codex.stdout }).on("line", (line) => {
  const m = JSON.parse(line);
  if (m.id !== 2) return;
  const hooks = m.result?.data?.[0]?.hooks ?? [];
  if (!hooks.length) fail(`codex found no hooks: ${JSON.stringify(m.error ?? m.result)}`);
  const trust = hooks
    .map((h) => `\n[hooks.state.${JSON.stringify(h.key)}]\ntrusted_hash = ${JSON.stringify(h.currentHash)}\n`)
    .join("");
  fs.appendFileSync(path.join(home, "config.toml"), trust);
  console.log(`codex-trust: ${hooks.length} hooks trusted`);
  codex.kill();
  process.exit(0);
});

const say = (message) => codex.stdin.write(JSON.stringify(message) + "\n");
say({ id: 1, method: "initialize", params: { clientInfo: { name: "hura", title: "hura", version: "1" }, capabilities: null } });
say({ method: "initialized" });
say({ id: 2, method: "hooks/list", params: { cwds: [home] } });
