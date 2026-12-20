//! Talking to Apple: ES256 provider tokens signed with the APNs key, and
//! sends over HTTP/2, which is all APNs speaks.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use serde_json::{Value, json};

const PRODUCTION: &str = "https://api.push.apple.com";
const SANDBOX: &str = "https://api.sandbox.push.apple.com";

/// Apple takes a provider token for an hour and refuses one refreshed more
/// often than every 20 minutes; 50 minutes sits safely in between.
const TOKEN_LIFETIME: Duration = Duration::from_secs(50 * 60);

/// APNs reasons meaning the device token will never work again.
pub const DEAD_TOKEN_REASONS: &[&str] =
    &["BadDeviceToken", "Unregistered", "DeviceTokenNotForTopic"];

/// The same for a Live Activity's tokens, which also expire with the activity.
pub fn dead_activity_token(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| DEAD_TOKEN_REASONS.contains(&r) || r == "ExpiredToken")
}

pub fn dead_token(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| DEAD_TOKEN_REASONS.contains(&r))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushType {
    Alert,
    /// Sent at low priority, which APNs requires of one, and when the phone
    /// is ready rather than at once.
    Background,
    /// To the app's Live Activity topic.
    LiveActivity,
}

impl PushType {
    fn as_str(self) -> &'static str {
        match self {
            PushType::Alert => "alert",
            PushType::Background => "background",
            PushType::LiveActivity => "liveactivity",
        }
    }
}

/// What APNs said. A status of 0 is no answer at all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub apns_id: Option<String>,
    pub reason: Option<String>,
}

impl Answer {
    pub fn ok(&self) -> bool {
        self.status == 200
    }

    fn none(reason: impl Into<String>) -> Self {
        Answer {
            status: 0,
            apns_id: None,
            reason: Some(reason.into()),
        }
    }

    /// What a relay answer says of it, for a 502.
    pub fn describe(&self) -> String {
        let status = match self.status {
            0 => "nothing".to_string(),
            s => s.to_string(),
        };
        match &self.reason {
            Some(r) => format!("APNs answered {status} ({r})"),
            None => format!("APNs answered {status}"),
        }
    }
}

/// One push, as the tests see it.
#[cfg(test)]
#[derive(Debug, Clone)]
pub struct Push {
    pub token: String,
    pub environment: String,
    pub push_type: PushType,
    pub payload: Value,
}

pub enum Apns {
    Https {
        client: reqwest::Client,
        key: Option<Box<Key>>,
        /// The app's bundle ID.
        topic: String,
        token: Mutex<Option<(String, Instant)>>,
    },
    /// Kept for the tests to read, answering with the front of the queue
    /// (200 when empty).
    #[cfg(test)]
    Kept {
        sent: Mutex<Vec<Push>>,
        answers: Mutex<Vec<Answer>>,
    },
}

/// The APNs key, from the Apple Developer portal, with its ID and its team's.
pub struct Key {
    pair: EcdsaKeyPair,
    key_id: String,
    team_id: String,
}

impl Key {
    /// `p8` is the contents of `AuthKey_XXXXXXXXXX.p8`, or just the base64
    /// between its lines.
    pub fn new(p8: &str, key_id: String, team_id: String) -> Result<Key, String> {
        Ok(Key {
            pair: es256_key(p8).map_err(|e| format!("the APNs key {e}"))?,
            key_id,
            team_id,
        })
    }

    fn sign(&self) -> Result<String, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        es256(
            &self.pair,
            json!({ "alg": "ES256", "kid": self.key_id }),
            json!({ "iss": self.team_id, "iat": now }),
        )
        .map_err(|_| "could not sign the APNs token".into())
    }
}

/// A P-256 key from Apple, as a `.p8` file's contents or just the base64
/// between its lines: an APNs key, or an App Store Server API one.
pub fn es256_key(p8: &str) -> Result<EcdsaKeyPair, String> {
    let b64: String = p8
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .flat_map(|l| l.split_whitespace())
        .collect();
    let der = STANDARD
        .decode(b64)
        .map_err(|_| "is not a .p8 file's contents")?;
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &SystemRandom::new())
        .map_err(|_| "is not a P-256 private key".into())
}

/// A JWT with `header` and `claims`, signed with `pair`.
pub fn es256(
    pair: &EcdsaKeyPair,
    header: Value,
    claims: Value,
) -> Result<String, ring::error::Unspecified> {
    let input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header.to_string()),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    // The fixed form is the raw r||s JWS expects.
    let sig = pair.sign(&SystemRandom::new(), input.as_bytes())?;
    Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref())))
}

impl Apns {
    pub fn https(key: Option<Key>, topic: String) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("an HTTP client");
        Apns::Https {
            client,
            key: key.map(Box::new),
            topic,
            token: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn kept() -> Self {
        Apns::Kept {
            sent: Mutex::default(),
            answers: Mutex::default(),
        }
    }

    /// Sends `payload` to a device token, expiring `expires_in` seconds from
    /// now.
    pub async fn send(
        &self,
        token: &str,
        environment: &str,
        payload: &Value,
        expires_in: u64,
        push_type: PushType,
    ) -> Answer {
        match self {
            Apns::Https {
                client,
                key,
                topic,
                token: cached,
            } => {
                let Some(key) = key else {
                    return Answer::none("the APNs key is not configured");
                };
                let topic = match push_type {
                    PushType::LiveActivity => format!("{topic}.push-type.liveactivity"),
                    _ => topic.clone(),
                };
                let origin = if environment == "production" {
                    PRODUCTION
                } else {
                    SANDBOX
                };
                let url = format!("{origin}/3/device/{token}");
                let expiration = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
                    + expires_in;
                let body = payload.to_string();
                for attempt in 0..2 {
                    let jwt = match provider_token(key, cached) {
                        Ok(jwt) => jwt,
                        Err(e) => return Answer::none(e),
                    };
                    let response = client
                        .post(&url)
                        .header("authorization", format!("bearer {jwt}"))
                        .header("apns-topic", &topic)
                        .header("apns-push-type", push_type.as_str())
                        .header(
                            "apns-priority",
                            if push_type == PushType::Background {
                                "5"
                            } else {
                                "10"
                            },
                        )
                        .header("apns-expiration", expiration.to_string())
                        .header("content-type", "application/json")
                        .body(body.clone())
                        .send()
                        .await;
                    let response = match response {
                        Ok(r) => r,
                        Err(e) => return Answer::none(e.to_string()),
                    };
                    let status = response.status().as_u16();
                    let apns_id = response
                        .headers()
                        .get("apns-id")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_string);
                    if status == 200 {
                        return Answer {
                            status,
                            apns_id,
                            reason: None,
                        };
                    }
                    let reason = response
                        .bytes()
                        .await
                        .ok()
                        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                        .and_then(|v| v["reason"].as_str().map(str::to_string));
                    // A stale or refused provider token: mint a fresh one and
                    // try once more.
                    let stale = matches!(
                        reason.as_deref(),
                        Some("ExpiredProviderToken" | "InvalidProviderToken")
                    );
                    if status == 403 && attempt == 0 && stale {
                        *cached.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        continue;
                    }
                    return Answer {
                        status,
                        apns_id,
                        reason,
                    };
                }
                Answer::none("unreachable")
            }
            #[cfg(test)]
            Apns::Kept { sent, answers } => {
                sent.lock().unwrap().push(Push {
                    token: token.to_string(),
                    environment: environment.to_string(),
                    push_type,
                    payload: payload.clone(),
                });
                let mut answers = answers.lock().unwrap();
                if answers.is_empty() {
                    Answer {
                        status: 200,
                        apns_id: Some("kept".into()),
                        reason: None,
                    }
                } else {
                    answers.remove(0)
                }
            }
        }
    }
}

/// The cached provider token, or a fresh one when it is old.
fn provider_token(key: &Key, cached: &Mutex<Option<(String, Instant)>>) -> Result<String, String> {
    let mut cached = cached.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((jwt, at)) = cached.as_ref()
        && at.elapsed() < TOKEN_LIFETIME
    {
        return Ok(jwt.clone());
    }
    let jwt = key.sign()?;
    *cached = Some((jwt.clone(), Instant::now()));
    Ok(jwt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, KeyPair as _, UnparsedPublicKey};

    #[test]
    fn a_provider_token_is_signed_with_the_key() {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let pem = format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            STANDARD.encode(pkcs8.as_ref())
        );
        let key = Key::new(&pem, "KEYID".into(), "TEAMID".into()).unwrap();
        let jwt = key.sign().unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(header, json!({ "alg": "ES256", "kid": "KEYID" }));
        assert_eq!(claims["iss"], "TEAMID");
        let public = UnparsedPublicKey::new(
            &ECDSA_P256_SHA256_FIXED,
            key.pair.public_key().as_ref().to_vec(),
        );
        public
            .verify(
                format!("{}.{}", parts[0], parts[1]).as_bytes(),
                &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn a_key_that_is_not_one_is_refused() {
        assert!(Key::new("not a key", "K".into(), "T".into()).is_err());
    }
}
