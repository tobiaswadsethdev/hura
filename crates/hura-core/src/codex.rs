//! What a session running Codex needs that one running Claude Code does not.
//!
//! The image carries Codex and its fixed configuration (`config.toml` with
//! hura's defaults, and `hooks.json`, which Codex reads in Claude Code's
//! shape). What depends on the session is written by the seeder's `codex`
//! step, [`setup_script`]: how Codex signs in, which follows from the
//! credential the session was given; its MCP servers; and its skills.
//!
//! **Signing in.** Codex never holds a real credential. With an OpenAI API key
//! its `auth.json` holds the key's placeholder, as `codex login --with-api-key`
//! would write it, and the runtime's proxy puts the key in requests to
//! `api.openai.com`. With a ChatGPT plan it is given a model provider whose
//! bearer is read from [`crate::credentials::CODEX_TOKEN_ENV`] and whose
//! requests go to the ChatGPT backend, where the proxy puts the access token;
//! `requires_openai_auth = false` keeps it from looking for a login of its own
//! or refreshing one. Both as the runtime's own Codex kit does it (see
//! [`crate::chatgpt`]).

use crate::mcp::{Server, Transport};
use crate::seed::sh_quote;

/// Where Codex keeps its configuration in the sandbox.
pub const HOME: &str = "/home/agent/.codex";

/// The terminal's flag: Codex in the terminal's own process rather than on a
/// shared background server, so the agent is the process in tmux, which is
/// what attaching to it and reading its screen assume. Its hooks need no flag:
/// the image records them as trusted (`codex-trust.mjs`).
pub const EMBEDDED: &str = "--no-daemon";

/// Why a worktree session cannot run Codex on this server. A worktree runs
/// the server's own `codex`, as it runs the server's own `claude`, where a
/// sandbox runs the image's.
pub const NOT_ON_SERVER: &str = "a worktree session runs the server's own `codex`, and it is not \
     installed here: `npm install -g @openai/codex` on the server, or start it in a sandbox";

/// The name of the model provider a ChatGPT plan is reached through.
const PROVIDER: &str = "hura-chatgpt";

/// Where Codex reaches its model: the API with a key, the ChatGPT backend
/// with a plan's login. Opened for a Codex session whose policy opens the
/// model API at all, on that session's sandbox and no other, so a Claude
/// session's policy is what it always was.
pub const MODEL_HOSTS: [&str; 2] = ["api.openai.com:443", "chatgpt.com:443"];

/// The host a policy template opens the model API with, by which a Codex
/// session's policy is known to want its own opened beside it.
const ANTHROPIC_API: &str = "api.anthropic.com:443";

/// The rule opening [`MODEL_HOSTS`] for a session whose template `rules`
/// open the model API; `None` for one that keeps the agent off it, as
/// `readonly-explore` does.
pub fn model_rule(rules: &[sbx_client::RuleSpec]) -> Option<sbx_client::RuleSpec> {
    let opens_api = rules.iter().any(|r| {
        r.decision == sbx_client::Decision::Allow
            && r.methods.is_empty()
            && r.resources.iter().any(|h| h == ANTHROPIC_API)
    });
    opens_api.then(|| sbx_client::RuleSpec {
        decision: sbx_client::Decision::Allow,
        resources: MODEL_HOSTS.map(String::from).to_vec(),
        methods: Vec::new(),
        path: None,
        query: Vec::new(),
    })
}

/// The terminal agent's command, from the agent's own.
pub fn command(agent: &str) -> String {
    format!("{agent} {EMBEDDED}")
}

/// The terminal agent's command carrying on its last conversation, from
/// [`command`]'s: `codex resume --last`, where Claude Code takes `--continue`.
/// The flags after `resume`, since they are the subcommand's to take.
pub fn resume(command: &str) -> String {
    match command.split_once(' ') {
        Some((bin, rest)) => format!("{bin} resume --last {rest}"),
        None => format!("{command} resume --last"),
    }
}

/// The seeder's `codex` step: sign-in, MCP servers and skills.
pub fn setup_script(servers: &[Server]) -> String {
    let mut out = format!(
        r#"codex_home={home}
mkdir -p "$codex_home" /home/agent/.agents
if [ -n "${{{token}:-}}" ]; then
  # The key goes first: appended, it would land in whichever table the file
  # ends with, and Codex would ignore it there (measured, 0.179).
  {{ printf 'model_provider = "{provider}"\n\n'
    cat "$codex_home/config.toml" 2>/dev/null || true
    cat <<'EOF'

[model_providers.{provider}]
name = "ChatGPT"
base_url = "https://chatgpt.com/backend-api/codex"
env_key = "{token}"
wire_api = "responses"
requires_openai_auth = false
EOF
  }} > "$codex_home/config.toml.hura"
  mv -f "$codex_home/config.toml.hura" "$codex_home/config.toml"
  rm -f "$codex_home/auth.json"
elif [ -n "${{OPENAI_API_KEY:-}}" ]; then
  printf '{{"OPENAI_API_KEY": "%s"}}\n' "$OPENAI_API_KEY" > "$codex_home/auth.json"
  chmod 600 "$codex_home/auth.json"
fi
ln -sfn /home/agent/.claude/skills /home/agent/.agents/skills
"#,
        home = sh_quote(HOME),
        token = crate::credentials::CODEX_TOKEN_ENV,
        provider = PROVIDER,
    );
    out.push_str(&mcp_script(servers));
    out
}

/// Registering the MCP servers with Codex: `codex mcp add`, which owns the
/// file's shape, as `claude mcp add` does for Claude Code. Codex speaks
/// streamable HTTP only, so a server on the older SSE transport is left out,
/// said in the seed log rather than failing the session.
pub fn mcp_script(servers: &[Server]) -> String {
    let mut out = String::new();
    for s in servers {
        let name = sh_quote(&s.name);
        match s.transport {
            Transport::Http => out.push_str(&format!(
                "codex mcp remove {name} >/dev/null 2>&1 || true\ncodex mcp add {name} --url {url}\n",
                url = sh_quote(&s.url),
            )),
            Transport::Sse => out.push_str(&format!(
                "echo {}\n",
                sh_quote(&format!("{}: Codex has no SSE transport; left out", s.name))
            )),
        }
    }
    out
}

/// How long the model list is believed before `codex` is asked again.
const MODELS_FRESH_SECS: u64 = 24 * 60 * 60;

/// How long `codex` has to list its models.
const MODELS_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

fn models_path() -> std::path::PathBuf {
    crate::agent_auth::dir().join("codex").join(".models.json")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Learnt {
    at: u64,
    models: Vec<crate::ops::ModelChoice>,
}

/// The models a Codex session can be started on: what [`learn_models`] last
/// found, or none.
pub fn models() -> Vec<crate::ops::ModelChoice> {
    read_learnt().map(|l| l.models).unwrap_or_default()
}

fn read_learnt() -> Option<Learnt> {
    serde_json::from_str(&std::fs::read_to_string(models_path()).ok()?).ok()
}

/// Whether the model list is missing or older than a day, and there is a
/// `codex` to ask.
pub fn models_stale() -> bool {
    crate::agent_auth::codex().is_some()
        && read_learnt()
            .is_none_or(|l| crate::session::now_epoch().saturating_sub(l.at) >= MODELS_FRESH_SECS)
}

/// Ask the server's `codex` which models it offers, and keep the answer for
/// [`models`]. `codex app-server`'s `model/list`, which answers without a
/// sign-in (measured, 0.179): the list is Codex's, the same for every plan.
pub fn learn_models() -> Result<Vec<crate::ops::ModelChoice>, String> {
    use std::io::{BufRead as _, Write as _};
    let codex = crate::agent_auth::codex().ok_or("`codex` is not installed on the server")?;
    let home = crate::agent_auth::dir().join("codex").join(".home");
    crate::state::private_dir(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let mut child = crate::host::command(&codex)
        .arg("app-server")
        .env("CODEX_HOME", &home)
        .current_dir(&home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("could not run `codex`: {e}"))?;
    let sent = child.stdin.as_mut().map(|stdin| {
        writeln!(stdin, r#"{{"id":1,"method":"initialize","params":{{"clientInfo":{{"name":"hura","title":"hura","version":"1"}},"capabilities":null}}}}"#)
            .and_then(|()| writeln!(stdin, r#"{{"method":"initialized"}}"#))
            .and_then(|()| writeln!(stdin, r#"{{"id":2,"method":"model/list","params":{{}}}}"#))
            .and_then(|()| stdin.flush())
    });
    let stdout = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Some(stdout) = stdout else { return };
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if message["id"] == 2 {
                let _ = tx.send(message);
                break;
            }
        }
    });
    let answer = match sent {
        Some(Ok(())) => rx
            .recv_timeout(MODELS_WAIT)
            .map_err(|_| format!("`codex` listed no models in {}s", MODELS_WAIT.as_secs())),
        _ => Err("could not ask `codex`".to_string()),
    };
    let _ = child.kill();
    let _ = child.wait();
    let models = models_of(&answer?)?;
    let learnt = Learnt {
        at: crate::session::now_epoch(),
        models: models.clone(),
    };
    let json = serde_json::to_string(&learnt).map_err(|e| e.to_string())?;
    crate::state::write_private(&models_path(), &json)
        .map_err(|e| format!("could not keep Codex's models: {e}"))?;
    Ok(models)
}

/// The models in a `model/list` answer, as a form offers them: the ones not
/// hidden, held to what a model id is made of.
fn models_of(reply: &serde_json::Value) -> Result<Vec<crate::ops::ModelChoice>, String> {
    if let Some(e) = reply["error"]["message"].as_str() {
        return Err(format!("`codex` refused: {e}"));
    }
    let models: Vec<_> = reply["result"]["data"]
        .as_array()
        .ok_or("`codex` listed no models")?
        .iter()
        .filter(|m| m["hidden"] != true)
        .filter_map(|m| {
            let id = m["model"].as_str()?.trim();
            crate::ops::clean_model(Some(id.to_string())).ok()??;
            Some(crate::ops::ModelChoice {
                model: id.to_string(),
                label: m["displayName"].as_str().unwrap_or(id).to_string(),
                summary: m["description"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect();
    if models.is_empty() {
        return Err("`codex` listed no models".into());
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_openai_where_the_template_opens_the_model_api() {
        let open = crate::policy::resolve("feature-work").unwrap();
        let rule = model_rule(&open.rules).unwrap();
        assert_eq!(rule.resources, MODEL_HOSTS);
        let closed = crate::policy::resolve("readonly-explore").unwrap();
        assert!(model_rule(&closed.rules).is_none());
    }

    #[test]
    fn the_model_list_is_codexs_visible_models() {
        let reply = serde_json::json!({"id": 2, "result": {"data": [
            {"model": "gpt-6.3-astra", "displayName": "GPT-6.3-Astra", "description": "Our most capable.", "hidden": false},
            {"model": "internal", "displayName": "Internal", "description": "", "hidden": true},
        ]}});
        let models = models_of(&reply).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(
            (models[0].model.as_str(), models[0].label.as_str()),
            ("gpt-6.3-astra", "GPT-6.3-Astra")
        );
        assert!(models_of(&serde_json::json!({"id": 2, "error": {"message": "no"}})).is_err());
    }

    #[test]
    fn carries_on_with_resume_rather_than_a_flag() {
        assert_eq!(command("codex"), "codex --no-daemon");
        assert_eq!(
            resume("codex --no-daemon --model 'gpt-x'"),
            "codex resume --last --no-daemon --model 'gpt-x'"
        );
        assert_eq!(resume("codex"), "codex resume --last");
    }

    #[test]
    fn signs_in_by_whichever_credential_the_session_has() {
        let script = setup_script(&[]);
        assert!(
            script.contains(r#"if [ -n "${HURA_CODEX_TOKEN:-}" ]; then"#),
            "{script}"
        );
        assert!(script.contains("env_key = \"HURA_CODEX_TOKEN\""));
        assert!(script.contains("requires_openai_auth = false"));
        assert!(script.contains(r#"elif [ -n "${OPENAI_API_KEY:-}" ]; then"#));
    }

    /// The script, run: a ChatGPT plan's provider, an API key's `auth.json`,
    /// and neither for a session given no OpenAI credential.
    #[test]
    #[cfg(unix)]
    fn the_script_writes_what_the_credential_needs() {
        let run = |env: &[(&str, &str)]| {
            let dir = std::env::temp_dir().join(format!(
                "hura-codex-seed-{}-{}",
                std::process::id(),
                env.len() + env.first().map_or(0, |(k, _)| k.len())
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let script = setup_script(&[])
                .replace(
                    &sh_quote(HOME),
                    &sh_quote(&dir.join("codex").to_string_lossy()),
                )
                .replace("/home/agent", &dir.to_string_lossy());
            // The image's, which ends in a table.
            std::fs::create_dir_all(dir.join("codex")).unwrap();
            if env.iter().any(|(k, _)| *k == "HURA_CODEX_TOKEN") {
                std::fs::write(
                    dir.join("codex/config.toml"),
                    "approval_policy = \"on-request\"\n\n[projects.\"/sandbox\"]\ntrust_level = \"trusted\"\n",
                )
                .unwrap();
            }
            let mut cmd = std::process::Command::new("sh");
            cmd.args(["-eu", "-c", &script])
                .env_remove("OPENAI_API_KEY")
                .env_remove("HURA_CODEX_TOKEN");
            for (k, v) in env {
                cmd.env(k, v);
            }
            assert!(cmd.status().unwrap().success());
            let read = |f: &str| std::fs::read_to_string(dir.join("codex").join(f)).ok();
            let out = (read("config.toml"), read("auth.json"));
            std::fs::remove_dir_all(&dir).unwrap();
            out
        };
        let (config, auth) = run(&[("HURA_CODEX_TOKEN", "hura-codex-1")]);
        // At the top level, not in the table the file ended with.
        let config: toml::Table = config.unwrap().parse().unwrap();
        assert_eq!(config["model_provider"].as_str(), Some("hura-chatgpt"));
        assert_eq!(config["approval_policy"].as_str(), Some("on-request"));
        assert_eq!(
            config["model_providers"]["hura-chatgpt"]["env_key"].as_str(),
            Some("HURA_CODEX_TOKEN")
        );
        assert!(
            config["projects"]["/sandbox"]
                .get("model_provider")
                .is_none()
        );
        assert_eq!(auth, None);
        let (config, auth) = run(&[("OPENAI_API_KEY", "sk-proj-hura1")]);
        assert_eq!(config, None);
        assert_eq!(auth.unwrap(), "{\"OPENAI_API_KEY\": \"sk-proj-hura1\"}\n");
        assert_eq!(run(&[]), (None, None));
    }

    #[test]
    fn registers_http_servers_and_says_why_an_sse_one_is_not() {
        let http = Server::parse(
            "docs",
            "http://host.docker.internal:9000/mcp",
            Transport::Http,
        )
        .unwrap();
        let sse = Server::parse(
            "old",
            "http://host.docker.internal:9001/sse",
            Transport::Sse,
        )
        .unwrap();
        let script = mcp_script(&[http, sse]);
        assert!(
            script.contains("codex mcp add 'docs' --url 'http://host.docker.internal:9000/mcp'"),
            "{script}"
        );
        assert!(script.contains("old: Codex has no SSE transport"));
        assert!(!script.contains("codex mcp add 'old'"));
    }
}
