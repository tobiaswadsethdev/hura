//! What the service is told by its environment, which is how Coolify (or
//! anybody running their own) configures it.
//!
//! - `DATABASE_URL`: Postgres. Required.
//! - `LISTEN`: the address to serve on, `0.0.0.0:8080` unless set. TLS is the
//!   proxy's in front of it.
//! - `RESEND_API_KEY`: sends sign-in codes through Resend, from `MAIL_FROM`
//!   (`hura <sign-in@gethura.app>` unless set), whose domain has to be
//!   verified on that Resend account; replies go to `MAIL_REPLY_TO`
//!   (`hura <hello@gethura.app>` unless set, `none` for back to `MAIL_FROM`).
//! - `HURA_CLOUD_MASTER_KEY`: 32 bytes in base64 (`openssl rand -base64 32`),
//!   which wraps each account's key for its trackers' tokens. Required. Lost,
//!   every stored tracker token is lost with it: keep a copy beside the
//!   database's backups, and not in them.
//! - `HURA_CLOUD_APNS_KEY`: the APNs key the push relay under `/relay` sends
//!   with: the contents of `AuthKey_XXXXXXXXXX.p8` from the Apple Developer
//!   portal, or the base64 between its lines. Without it the relay takes
//!   registrations and events but can send nothing, and says so at start.
//! - `HURA_CLOUD_APNS_KEY_ID`, `HURA_CLOUD_APNS_TEAM_ID`: that key's ID and
//!   its team's, `DV9JF5ZU2F` and `5CLNYT78JN` unless set. Pushes go to the
//!   app named by `HURA_CLOUD_APPLE_AUDIENCE`.
//! - `HURA_CLOUD_RELAY`: another push relay for tracker notifications to go
//!   through, instead of the one in this process. The only one: the phone
//!   links this service on it, and an address a client chose is not one the
//!   service would send to.
//! - `HURA_CLOUD_APPLE_AUDIENCE`: the iOS app's bundle ID, which a Sign in
//!   with Apple identity token must be for, `dev.tobiaswadseth.hura.ios`
//!   unless set.
//! - `HURA_CLOUD_APPLE_SERVICES_ID`: the Services ID a browser signs in with
//!   Apple as, for the desktop; its return URL at Apple is
//!   `{HURA_CLOUD_URL}/v1/oauth/apple/callback`. Without it, only the iOS
//!   app signs in with Apple.
//! - `HURA_CLOUD_CLIENT_IP_HEADER`: the header the proxy in front puts the
//!   client's address in, which rate limits are counted by:
//!   `CF-Connecting-IP` unless set, for Cloudflare. Set it empty to count by
//!   the connection's address instead, with nothing in front.
//! - `HURA_CLOUD_URL`: where the service is reached from outside,
//!   `https://api.gethura.app` unless set: the address in the callbacks and
//!   the webhook it gives GitHub and Atlassian.
//! - `STRIPE_*` and `APP_STORE_*`: taking payments, read by
//!   [`crate::billing`] and [`crate::app_store`].
//! - `HURA_CLOUD_MAIL=log`: prints codes instead, for running it on a laptop.
//!   One of the two is required, so a deployment missing its key fails to
//!   start rather than signing nobody in.

use std::net::SocketAddr;

use crate::Mailer;
use crate::crypto::Keys;
use crate::relay::apns::Key;

pub struct Config {
    pub database_url: String,
    pub listen: SocketAddr,
    pub mail: Mailer,
    pub keys: Keys,
    /// Another relay to send through; none for this process's own.
    pub relay: Option<String>,
    pub apns_key: Option<Key>,
    pub apple_audience: String,
    pub apple_services_id: Option<String>,
    pub client_ip_header: String,
    pub url: String,
}

pub const DEFAULT_FROM: &str = "hura <sign-in@gethura.app>";
pub const DEFAULT_REPLY_TO: &str = "hura <hello@gethura.app>";

impl Config {
    pub fn from_env() -> Result<Config, String> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let database_url = var("DATABASE_URL").ok_or("DATABASE_URL is not set")?;
        let listen = var("LISTEN")
            .unwrap_or_else(|| "0.0.0.0:8080".into())
            .parse()
            .map_err(|e| format!("LISTEN: {e}"))?;
        let mail = match (var("RESEND_API_KEY"), var("HURA_CLOUD_MAIL").as_deref()) {
            (Some(key), _) => {
                let reply_to = match var("MAIL_REPLY_TO").as_deref() {
                    Some("none") => None,
                    Some(to) => Some(to.to_string()),
                    None => Some(DEFAULT_REPLY_TO.into()),
                };
                Mailer::resend(
                    key,
                    var("MAIL_FROM").unwrap_or_else(|| DEFAULT_FROM.into()),
                    reply_to,
                )
            }
            (None, Some("log")) => Mailer::Log,
            _ => {
                return Err(
                    "set RESEND_API_KEY to send sign-in codes, or HURA_CLOUD_MAIL=log to print them".into(),
                );
            }
        };
        let keys =
            Keys::from_base64(&var("HURA_CLOUD_MASTER_KEY").ok_or(
                "HURA_CLOUD_MASTER_KEY is not set; make one with `openssl rand -base64 32`",
            )?)?;
        let relay = var("HURA_CLOUD_RELAY");
        let apns_key = var("HURA_CLOUD_APNS_KEY")
            .map(|p8| {
                Key::new(
                    &p8,
                    var("HURA_CLOUD_APNS_KEY_ID").unwrap_or_else(|| "DV9JF5ZU2F".into()),
                    var("HURA_CLOUD_APNS_TEAM_ID").unwrap_or_else(|| "5CLNYT78JN".into()),
                )
                .map_err(|e| format!("HURA_CLOUD_APNS_KEY: {e}"))
            })
            .transpose()?;
        let apple_audience =
            var("HURA_CLOUD_APPLE_AUDIENCE").unwrap_or_else(|| "dev.tobiaswadseth.hura.ios".into());
        let apple_services_id = var("HURA_CLOUD_APPLE_SERVICES_ID");
        // Read as it is, so that set empty means none.
        let client_ip_header = std::env::var("HURA_CLOUD_CLIENT_IP_HEADER")
            .unwrap_or_else(|_| "CF-Connecting-IP".into())
            .trim()
            .to_string();
        let url = var("HURA_CLOUD_URL")
            .unwrap_or_else(|| "https://api.gethura.app".into())
            .trim_end_matches('/')
            .to_string();
        Ok(Config {
            database_url,
            listen,
            mail,
            keys,
            relay,
            apns_key,
            apple_audience,
            apple_services_id,
            client_ip_header,
            url,
        })
    }
}
