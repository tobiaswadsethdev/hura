//! Paying for a plan through the App Store, from the iPhone, beside Stripe
//! ([`crate::billing`]) for the desktop.
//!
//! **The app buys with StoreKit**, naming the account as the purchase's
//! `appAccountToken`, and hands the transaction's ID here. **Apple is asked
//! what it is**, over the App Store Server API with the In-App Purchase key:
//! nothing the phone says about a purchase is taken as it is, only which one
//! to ask about. A subscription bought for another account is refused, so
//! one Apple ID's subscription is not every account's it signs in to.
//!
//! **Apple's notifications only say when to ask again.** App Store Server
//! Notifications (version 2) are posted on a renewal, an expiry, a refund;
//! their payload is read for which subscription it is about, and only for an
//! account that has it or bought it is that subscription fetched from Apple
//! as above. So a notification is never trusted for what it says, and its
//! certificate chain need not be checked: a made-up one only makes the
//! service ask Apple sooner about a subscription it already knows.
//!
//! **Production, then the sandbox**, as Apple asks: App Review and
//! TestFlight buy in the sandbox, from the same build against this service.
//!
//! A subscription that is active, or in its billing grace period (Apple
//! retrying the card with the service kept on), is on the paid plan.
//!
//! **Configured by environment**: `APP_STORE_KEY` (an In-App Purchase key's
//! `.p8`, from App Store Connect), `APP_STORE_KEY_ID`, `APP_STORE_ISSUER_ID`
//! and `APP_STORE_PRODUCT_ID` (the subscription the app offers), and
//! `APP_STORE_PLAN`, the plan it buys (`pro` unless set). Without them the
//! iPhone has nothing to buy.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::signature::EcdsaKeyPair;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::Shared;
use crate::auth::Signed;
use crate::error::{Error, Result};
use crate::oauth::encode;
use crate::relay::apns::{es256, es256_key};

const PRODUCTION: &str = "https://api.storekit.itunes.apple.com";
const SANDBOX: &str = "https://api.storekit-sandbox.itunes.apple.com";

pub struct AppStore {
    key: EcdsaKeyPair,
    key_id: String,
    issuer: String,
    /// The app's bundle ID, which a transaction must be for.
    bundle: String,
    /// The subscription the app offers.
    pub product: String,
    pub plan: String,
}

impl AppStore {
    pub fn new(
        p8: &str,
        key_id: String,
        issuer: String,
        bundle: String,
        product: String,
        plan: String,
    ) -> std::result::Result<Self, String> {
        Ok(AppStore {
            key: es256_key(p8).map_err(|e| format!("APP_STORE_KEY {e}"))?,
            key_id,
            issuer,
            bundle,
            product,
            plan,
        })
    }

    /// From the environment, for the app `bundle`: none when it is not all
    /// there, and an error when the key is not one.
    pub fn from_env(bundle: &str) -> std::result::Result<Option<Self>, String> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let (Some(key), Some(key_id), Some(issuer), Some(product)) = (
            var("APP_STORE_KEY"),
            var("APP_STORE_KEY_ID"),
            var("APP_STORE_ISSUER_ID"),
            var("APP_STORE_PRODUCT_ID"),
        ) else {
            return Ok(None);
        };
        let plan = var("APP_STORE_PLAN").unwrap_or_else(|| "pro".into());
        AppStore::new(&key, key_id, issuer, bundle.into(), product, plan).map(Some)
    }

    /// A token for the App Store Server API, good for twenty minutes.
    fn token(&self) -> Result<String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        es256(
            &self.key,
            json!({ "alg": "ES256", "kid": self.key_id, "typ": "JWT" }),
            json!({
                "iss": self.issuer, "iat": now, "exp": now + 20 * 60,
                "aud": "appstoreconnect-v1", "bid": self.bundle,
            }),
        )
        .map_err(|_| Error::internal("could not sign the App Store token"))
    }
}

fn app_store(state: &Shared) -> Result<&AppStore> {
    state.app_store.as_ref().ok_or_else(|| {
        Error::new(
            StatusCode::CONFLICT,
            "hura cloud is not set up to take App Store payments",
        )
    })
}

/// One subscription, as Apple says it is now.
struct Found {
    original: String,
    /// Who it was bought for: the purchase's `appAccountToken`.
    account: Option<Uuid>,
    /// What is kept, and shown: `{original_transaction_id, product_id,
    /// status, expires_at, auto_renew, environment}`.
    kept: Value,
    live: bool,
}

/// The claims of a JWS Apple signed, unchecked: for what came from Apple
/// over TLS, or only says what to ask Apple about.
fn payload(jws: &str) -> Option<Value> {
    let claims = jws.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()
}

/// The subscriptions `transaction` is one of, from whichever of production
/// and the sandbox has it; none when neither does.
async fn subscriptions(state: &Shared, store: &AppStore, transaction: &str) -> Result<Vec<Found>> {
    for base in [PRODUCTION, SANDBOX] {
        let (status, text) = state
            .web
            .send(
                "GET",
                &format!("{base}/inApps/v1/subscriptions/{}", encode(transaction)),
                &[("Authorization", format!("Bearer {}", store.token()?))],
                None,
            )
            .await
            .map_err(Error::internal)?;
        match status {
            200 => {
                let v: Value = serde_json::from_str(&text).map_err(Error::internal)?;
                return Ok(found(store, &v));
            }
            // This environment's, it is not: the other's, or nobody's.
            404 => continue,
            400 => return Err(Error::bad("that is not an App Store purchase")),
            _ => {
                return Err(Error::internal(format!(
                    "the App Store answered {status}: {text}"
                )));
            }
        }
    }
    Ok(Vec::new())
}

/// The subscriptions in an answer to `GET /inApps/v1/subscriptions`, for
/// this app.
fn found(store: &AppStore, answer: &Value) -> Vec<Found> {
    let environment = answer["environment"].as_str().unwrap_or_default();
    let mut found = Vec::new();
    for group in answer["data"].as_array().into_iter().flatten() {
        for last in group["lastTransactions"].as_array().into_iter().flatten() {
            let Some(tx) = last["signedTransactionInfo"].as_str().and_then(payload) else {
                continue;
            };
            if tx["bundleId"].as_str() != Some(store.bundle.as_str()) {
                continue;
            }
            let renewal = last["signedRenewalInfo"]
                .as_str()
                .and_then(payload)
                .unwrap_or_default();
            let status = match last["status"].as_i64() {
                Some(1) => "active",
                Some(2) => "expired",
                Some(3) => "billing_retry",
                Some(4) => "grace_period",
                Some(5) => "revoked",
                _ => "unknown",
            };
            let original = tx["originalTransactionId"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            found.push(Found {
                account: tx["appAccountToken"]
                    .as_str()
                    .and_then(|a| Uuid::parse_str(a).ok()),
                kept: json!({
                    "original_transaction_id": original,
                    "product_id": tx["productId"],
                    "status": status,
                    "expires_at": tx["expiresDate"].as_i64().map(|ms| ms / 1000),
                    "auto_renew": renewal["autoRenewStatus"].as_i64() == Some(1),
                    "environment": environment,
                }),
                live: matches!(status, "active" | "grace_period"),
                original,
            });
        }
    }
    found
}

/// Keeps `found` as the account's App Store subscription, and puts the
/// account on the plan that follows. Never one that has ended over another
/// that is live: an account paying through two Apple IDs stays paid.
async fn keep(state: &Shared, account: Uuid, found: &Found) -> Result<()> {
    let mut tx = state.db.begin().await?;
    sqlx::query(&format!(
        "update accounts set app_store_transaction = $2, app_store = $3
         where id = $1 and ($4 or app_store_transaction is not distinct from $2
                            or not coalesce({}, false))",
        crate::billing::APP_STORE_LIVE
    ))
    .bind(account)
    .bind(&found.original)
    .bind(sqlx::types::Json(&found.kept))
    .bind(found.live)
    .execute(&mut *tx)
    .await?;
    let moved = crate::billing::settle(&mut *tx, state, account).await?;
    tx.commit().await?;
    if let Some(moved) = moved {
        crate::billing::tell(state, account, moved).await;
    }
    eprintln!(
        "app store: {account} {} {}",
        found.original, found.kept["status"]
    );
    Ok(())
}

/// The best of an account's subscriptions: a live one, then the one that
/// ran latest.
fn best(found: Vec<Found>) -> Option<Found> {
    found
        .into_iter()
        .max_by_key(|f| (f.live, f.kept["expires_at"].as_i64().unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct Claim {
    /// Any transaction of the subscription: a purchase, a renewal.
    transaction_id: String,
}

/// `POST /v1/billing/app-store`: a subscription bought or restored in the
/// app, for the service to ask Apple about.
pub async fn claim(
    State(state): State<Shared>,
    signed: Signed,
    Json(body): Json<Claim>,
) -> Result<Json<Value>> {
    let store = app_store(&state)?;
    let found = subscriptions(&state, store, body.transaction_id.trim()).await?;
    if found.is_empty() {
        return Err(Error::bad("the App Store does not know that purchase"));
    }
    let mine = found
        .into_iter()
        .filter(|f| f.account == Some(signed.account))
        .collect();
    let Some(found) = best(mine) else {
        return Err(Error::new(
            StatusCode::FORBIDDEN,
            "that App Store subscription belongs to another hura cloud account",
        ));
    };
    keep(&state, signed.account, &found).await?;
    let (plan, app_store): (String, Option<Value>) =
        sqlx::query_as("select plan, app_store from accounts where id = $1")
            .bind(signed.account)
            .fetch_one(&state.db)
            .await?;
    Ok(Json(json!({ "plan": plan, "app_store": app_store })))
}

/// `POST /v1/webhooks/app-store`: Apple saying a subscription changed.
pub async fn notified(State(state): State<Shared>, body: Bytes) -> Result<StatusCode> {
    let Some(store) = state.app_store.as_ref() else {
        return Ok(StatusCode::NOT_FOUND);
    };
    let v: Value = serde_json::from_slice(&body).map_err(|_| Error::bad("not JSON"))?;
    let notification = v["signedPayload"]
        .as_str()
        .and_then(payload)
        .ok_or_else(|| Error::bad("no signedPayload"))?;
    let kind = notification["notificationType"]
        .as_str()
        .unwrap_or_default();
    // A `TEST`, or one that is not about a subscription.
    let Some(tx) = notification["data"]["signedTransactionInfo"]
        .as_str()
        .and_then(payload)
    else {
        eprintln!("app store: {kind}, about no transaction");
        return Ok(StatusCode::OK);
    };
    let Some(original) = tx["originalTransactionId"].as_str() else {
        return Ok(StatusCode::OK);
    };
    let named = tx["appAccountToken"]
        .as_str()
        .and_then(|a| Uuid::parse_str(a).ok());
    // Only an account that has this subscription, or that it says it was
    // bought for, is asked about: nothing else sends a request to Apple.
    let account: Option<Uuid> = sqlx::query_scalar(
        "select id from accounts where app_store_transaction = $1 or id = $2
         order by app_store_transaction = $1 desc nulls last limit 1",
    )
    .bind(original)
    .bind(named)
    .fetch_optional(&state.db)
    .await?;
    let Some(account) = account else {
        eprintln!("app store: {kind} {original}, for no account");
        return Ok(StatusCode::OK);
    };
    let found = subscriptions(&state, store, original)
        .await?
        .into_iter()
        .filter(|f| f.original == original && f.account == Some(account))
        .collect();
    match best(found) {
        Some(found) => keep(&state, account, &found).await?,
        None => eprintln!("app store: {kind} {original}, not {account}'s at Apple"),
    }
    Ok(StatusCode::OK)
}

/// A JWS as Apple's look, unsigned, around `claims`: for the tests.
#[cfg(test)]
pub(crate) fn unsigned(claims: Value) -> String {
    format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"ES256"}"#),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}
