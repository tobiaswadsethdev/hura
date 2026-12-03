//! Keeping the list to what needs you, T3 Code's way: a worktree can be
//! pinned to the top, settled onto a shelf at the bottom once its work is
//! done, or snoozed until a time, when it comes back by itself.
//!
//! **On the record, not in each client.** The desktop and the phone kept this
//! for themselves until a settled worktree on one was still in the way on the
//! other. Here, as a session's [`Session::rank`] is, so every client draws the
//! same list; a client reads it from the sessions it already refreshes.
//!
//! A session that is waiting on you is never kept out of sight by any of it:
//! a settled or snoozed worktree that asks something comes back to its
//! project. That is each client's to draw, from the state it already has.
//!
//! A settled session is also put to sleep once its agent has stopped -- see
//! [`crate::ops::hibernate`] -- and anything that unsettles it wakes it.
//!
//! [`Session::rank`]: crate::session::Session::rank

use serde::{Deserialize, Serialize};

use crate::session::{self, Session};
use crate::store;

/// Where a worktree is kept in the list, apart from its order and its group.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Triage {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// When it was settled, in epoch seconds.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<u64>,
    /// When it comes back, in epoch seconds. Left on the record once that time
    /// has passed, since a time in the past snoozes nothing: a client compares
    /// it with its own clock, as it has to for the moment it comes back anyway.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<u64>,
}

impl Triage {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Settling unpins and wakes it, since it is done; snoozing unsettles it,
    /// since it is coming back; pinning wakes and unsettles it, since it is
    /// wanted now. The rules both clients kept before this was the server's.
    pub fn apply(&mut self, change: &Change, now: u64) {
        match *change {
            Change::Pin => {
                self.pinned = true;
                self.settled = None;
                self.snoozed_until = None;
            }
            Change::Unpin => self.pinned = false,
            Change::Settle => {
                // Settling one already settled keeps when it was: the shelf
                // is in the order things were put on it.
                self.settled = Some(self.settled.unwrap_or(now));
                self.pinned = false;
                self.snoozed_until = None;
            }
            Change::Unsettle => self.settled = None,
            Change::Snooze { until } => {
                self.snoozed_until = Some(until);
                self.settled = None;
            }
            Change::Unsnooze => self.snoozed_until = None,
        }
    }
}

/// What can be done to a worktree's triage.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, rename = "TriageChange"))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Change {
    Pin,
    Unpin,
    /// Settled now, by the server's clock, which is the one every client is
    /// compared against.
    Settle,
    Unsettle,
    Snooze {
        /// Epoch seconds. Chosen by the client, whose clock is the one that
        /// knows what "this evening" means where the person is.
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        until: u64,
    },
    Unsnooze,
}

/// Change a session's triage, and answer with the record as it now is.
///
/// Waking one that was hibernating is the caller's: it is a sandbox to start,
/// which is not something to do while holding the store's lock.
pub fn change(name: &str, change: &Change) -> Result<Session, String> {
    let now = session::now_epoch();
    store::update(|store| {
        let mut record = store
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no session called `{name}`"))?;
        record.triage.apply(change, now);
        store.upsert(record.clone());
        Ok(record)
    })
    .map_err(|e| format!("could not update the session cache: {e}"))?
}

/// Put sessions in a group, or with `None` in none. Sent by a client for
/// every worktree it moved, so joining a group takes one out of another.
///
/// A name with no record is passed over, as [`crate::ops::reorder`] passes
/// one over. The group is not checked against the session's project: one
/// kept for a group that has gone counts for nothing, and a client draws it
/// among the project's own, so nothing has to be tidied for the list to be
/// right.
pub fn set_group(names: &[String], group: Option<&str>) -> Result<(), String> {
    store::update(|store| {
        for name in names {
            if let Some(record) = store.get(name) {
                let mut record = record.clone();
                record.group = group.map(str::to_string);
                store.upsert(record);
            }
        }
    })
    .map_err(|e| format!("could not update the session cache: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(changes: &[Change]) -> Triage {
        let mut t = Triage::default();
        for (i, c) in changes.iter().enumerate() {
            t.apply(c, 100 + i as u64);
        }
        t
    }

    #[test]
    fn settling_unpins_and_wakes() {
        let t = after(&[Change::Pin, Change::Snooze { until: 999 }, Change::Settle]);
        assert_eq!(
            t,
            Triage {
                settled: Some(102),
                ..Triage::default()
            }
        );
    }

    #[test]
    fn snoozing_unsettles_and_pinning_clears_both() {
        let t = after(&[Change::Settle, Change::Snooze { until: 999 }]);
        assert_eq!(t.settled, None);
        assert_eq!(t.snoozed_until, Some(999));
        let t = after(&[Change::Settle, Change::Pin]);
        assert_eq!(
            t,
            Triage {
                pinned: true,
                ..Triage::default()
            }
        );
    }

    #[test]
    fn settling_twice_keeps_when_it_was_first_settled() {
        assert_eq!(after(&[Change::Settle, Change::Settle]).settled, Some(100));
    }

    #[test]
    fn an_empty_triage_is_left_off_the_wire() {
        let json = serde_json::to_string(&Triage::default()).unwrap();
        assert_eq!(json, "{}");
        let t: Triage = serde_json::from_str("{}").unwrap();
        assert!(t.is_empty());
    }

    #[test]
    fn a_change_is_tagged_by_what_it_does() {
        let c: Change = serde_json::from_str(r#"{"do":"snooze","until":5}"#).unwrap();
        assert_eq!(c, Change::Snooze { until: 5 });
        let c: Change = serde_json::from_str(r#"{"do":"unsettle"}"#).unwrap();
        assert_eq!(c, Change::Unsettle);
    }
}
