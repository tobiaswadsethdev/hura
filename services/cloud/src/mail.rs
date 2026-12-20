//! Sending what [`crate::letters`] writes: the sign-in code, and a word
//! when the plan changes.

use std::time::Duration;

use serde_json::json;

use crate::letters::Letter;

/// Where a code goes.
pub enum Mailer {
    /// Through Resend, from a domain verified there.
    Resend {
        key: String,
        from: String,
        /// Where a reply goes, rather than back to `from`.
        reply_to: Option<String>,
        agent: ureq::Agent,
    },
    /// Printed, for running the service on a laptop. Never chosen unless
    /// asked for by name: see [`crate::config`].
    Log,
    /// Kept, for the tests to read: to whom, and what.
    #[cfg(test)]
    Kept(std::sync::Mutex<Vec<(String, Letter)>>),
}

impl Mailer {
    pub fn resend(key: String, from: String, reply_to: Option<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .build()
            .into();
        Mailer::Resend {
            key,
            from,
            reply_to,
            agent,
        }
    }

    pub async fn send_code(&self, to: &str, code: &str) -> Result<(), String> {
        if let Mailer::Log = self {
            eprintln!("sign-in code for {to}: {code}");
            return Ok(());
        }
        self.send(to, crate::letters::sign_in_code(code)).await
    }

    pub async fn send(&self, to: &str, letter: Letter) -> Result<(), String> {
        match self {
            Mailer::Resend {
                key,
                from,
                reply_to,
                agent,
            } => {
                let mut body = json!({
                    "from": from,
                    "to": [to],
                    "subject": letter.subject,
                    "text": letter.text,
                    "html": letter.html,
                });
                if let Some(reply_to) = reply_to {
                    body["reply_to"] = json!(reply_to);
                }
                let body = body.to_string();
                let (agent, key) = (agent.clone(), key.clone());
                tokio::task::spawn_blocking(move || {
                    agent
                        .post("https://api.resend.com/emails")
                        .header("Authorization", format!("Bearer {key}"))
                        .content_type("application/json")
                        .send(&body)
                        .map(|_| ())
                        .map_err(|e| format!("Resend: {e}"))
                })
                .await
                .map_err(|e| e.to_string())?
            }
            Mailer::Log => {
                eprintln!("mail to {to}: {}", letter.subject);
                Ok(())
            }
            #[cfg(test)]
            Mailer::Kept(kept) => {
                kept.lock().unwrap().push((to.to_string(), letter));
                Ok(())
            }
        }
    }
}
