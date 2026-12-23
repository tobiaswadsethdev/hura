//! Leaving a tracker alone for a while after it says it is being asked too
//! often.
//!
//! **Every read of an account's inbox comes through here**: the watch's, and
//! the apps' through `POST /v1/tracker`. They all ask with the same token, so
//! a tracker that refused one of them is not asked by any of them until its
//! wait is over. Asking again while refused is what GitHub says makes a
//! secondary rate limit last longer.
//!
//! **The wait doubles** with each refusal in a row, from a minute to an hour,
//! as GitHub asks of a client that is not told how long: hura-core reads an
//! answer's status and body, not its headers, so `retry-after` is not seen.
//! A read the tracker answers ends it.

use hura_core::tracker::{Inbox, Stored};
use uuid::Uuid;

use crate::Shared;
use crate::error::{Error, Result};

/// The first wait, in seconds.
const FIRST: f64 = 60.0;
/// The longest.
const LONGEST: f64 = 3600.0;

/// An account's inbox: every one of `trackers` that is not being left alone,
/// read, and those that are said to be in its warnings. Answers whether any
/// tracker was asked at all.
pub async fn inbox(
    state: &Shared,
    account: Uuid,
    trackers: Vec<Stored>,
    prefix: &str,
) -> Result<(Inbox, bool)> {
    let held: Vec<(String, i64)> = sqlx::query_as(
        "select name, ceil(extract(epoch from held_until - now()))::bigint from trackers
         where account_id = $1 and held_until > now()",
    )
    .bind(account)
    .fetch_all(&state.db)
    .await?;
    let (left, asked): (Vec<Stored>, Vec<Stored>) = trackers
        .into_iter()
        .partition(|t| held.iter().any(|(name, _)| *name == t.source.name));

    let any = !asked.is_empty();
    let prefix = prefix.to_string();
    let mut inbox = if !any {
        Inbox::default()
    } else {
        tokio::task::spawn_blocking(move || hura_core::tracker::inbox(&asked, &prefix))
            .await
            .map_err(Error::internal)?
    };
    for t in &left {
        let (name, seconds) = held
            .iter()
            .find(|(name, _)| *name == t.source.name)
            .expect("partitioned by it");
        let minutes = (seconds + 59) / 60;
        inbox.warnings.push(format!(
            "{name}: not asked for another {minutes} minute{}, because {} said it was being asked too often",
            if minutes == 1 { "" } else { "s" },
            t.source.kind.name()
        ));
    }
    record(state, account, &inbox).await?;
    Ok((inbox, any))
}

/// Holds the trackers that refused, each for twice as long as the last time,
/// and lets go of those that answered.
pub(crate) async fn record(state: &Shared, account: Uuid, inbox: &Inbox) -> Result<()> {
    if !inbox.limited.is_empty() {
        sqlx::query(
            "update trackers set held_strikes = held_strikes + 1,
                 held_until = now() + make_interval(secs => least($3 * 2 ^ least(held_strikes, 12), $4))
             where account_id = $1 and name = any($2)",
        )
        .bind(account)
        .bind(&inbox.limited)
        .bind(FIRST)
        .bind(LONGEST)
        .execute(&state.db)
        .await?;
    }
    let answered: Vec<String> = inbox
        .read
        .iter()
        .chain(&inbox.pulls_read)
        .filter(|name| !inbox.limited.contains(name))
        .cloned()
        .collect();
    if !answered.is_empty() {
        sqlx::query(
            "update trackers set held_until = null, held_strikes = 0
             where account_id = $1 and name = any($2) and held_strikes > 0",
        )
        .bind(account)
        .bind(answered)
        .execute(&state.db)
        .await?;
    }
    Ok(())
}
