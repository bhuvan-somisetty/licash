//! Backups at the wallet's hubs, as the Android engine runs them: on unless
//! turned off, written and read back by a round at most every [`BETWEEN`]
//! once the wallet is up to date. Each hub has a time of day of its own, so
//! most rounds do nothing. The view reads what stands at each hub, turns
//! the backups on or off, and restores from the hubs.

use std::time::{Duration, Instant};

use licash_mobile::{HubBackupStatus, HubRestore};
use serde_json::{json, Value};

use crate::{lock, Host, Open};

/// The least time between two rounds.
pub(crate) const BETWEEN: Duration = Duration::from_secs(30 * 60);

/// Whether a round is due at `now`, `next` being when the last one allows the
/// next: if it is, the next is [`BETWEEN`] on.
pub(crate) fn due(next: &mut Option<Instant>, now: Instant) -> bool {
    if next.is_some_and(|at| now < at) {
        return false;
    }
    *next = Some(now + BETWEEN);
    true
}

impl Host {
    /// A round's look at the hub backups: once `synced`, and [`BETWEEN`] after
    /// the last, the backups due written and one read back where an audit is
    /// due. A failure is logged and tried again by a later round.
    pub(crate) fn hub_backups(&self, open: &Open, synced: bool) {
        if !synced || !due(&mut lock(&self.background).hub_backups_next, Instant::now()) {
            return;
        }
        let _held = self.hold();
        match open.wallet.hub_backup_round() {
            Ok(done) if done.written > 0 => self.changed(),
            Ok(_) => {}
            Err(e) => tracing::warn!("hub backups: {e}"),
        }
    }

    /// A round now, as of `now` in Unix seconds, in place of the clock's:
    /// for tests, which cannot wait for a hub's time of day.
    #[doc(hidden)]
    pub fn hub_backup_round_at(&self, now: u64) -> Result<Value, Value> {
        let open = self
            .current()
            .ok_or_else(|| crate::invalid("there is no wallet yet"))?;
        let _held = self.hold();
        let done = open
            .wallet
            .hub_backup_round_at(now)
            .map_err(crate::failure)?;
        self.changed();
        Ok(json!({
            "written": done.written,
            "failed": done.failed,
            "audited": done.audited,
            "audit_failed": done.audit_failed,
            "reasons": done.reasons,
        }))
    }
}

/// What stands at one hub, as the view reads it.
pub(crate) fn status(hub: &HubBackupStatus) -> Value {
    json!({
        "hub": hub.hub,
        "price_sat": hub.price_sat,
        "kept_for_days": hub.kept_for_days,
        "last_written_at": hub.last_written_at,
        "kept_until": hub.kept_until,
        "parts": hub.parts,
        "last_audit_at": hub.last_audit_at,
        "audit_ok": hub.audit_ok,
        "audit_reason": hub.audit_reason,
        "last_reason": hub.last_reason,
        "record_reason": hub.record_reason,
    })
}

/// What a restore from the hubs found and did, as the view reads it.
pub(crate) fn restored(done: HubRestore) -> Value {
    json!({
        "made_at": done.made_at,
        "from": done.from,
        "hubs": done.hubs,
        "notes": done.notes,
        "balance_msat": done.balance_msat,
        "unreachable": done.unreachable,
        "problems": done.problems,
        "contracts": done.contracts,
        "recoveries": done.recoveries,
        "contract_problems": done.contract_problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first round is due at once, then none until [`BETWEEN`] has passed.
    #[test]
    fn a_round_is_due_at_once_and_then_every_half_hour() {
        let mut next = None;
        let start = Instant::now();
        assert!(due(&mut next, start));
        assert!(!due(&mut next, start + BETWEEN - Duration::from_secs(1)));
        assert!(due(&mut next, start + BETWEEN));
        assert!(!due(&mut next, start + BETWEEN + Duration::from_secs(1)));
    }

    #[test]
    fn a_status_carries_the_reason_of_a_record_that_was_not_saved() {
        let hub = |record_reason: Option<&str>| HubBackupStatus {
            hub: "https://hub.test".into(),
            price_sat: 2,
            kept_for_days: 90,
            last_written_at: Some(5),
            kept_until: None,
            parts: 1,
            last_audit_at: None,
            audit_ok: None,
            audit_reason: None,
            last_reason: Some("it asks 5 sat".into()),
            record_reason: record_reason.map(Into::into),
        };
        let shown = status(&hub(Some("refused")));
        assert_eq!(shown["record_reason"], "refused");
        assert_eq!(shown["last_reason"], "it asks 5 sat");
        assert_eq!(status(&hub(None))["record_reason"], Value::Null);
    }
}
