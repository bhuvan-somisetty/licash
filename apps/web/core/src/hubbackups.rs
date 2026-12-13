//! Backups at the wallet's hubs, as the Android core serves them
//! (`licash_mobile::Wallet::hub_backup_round`, `hub_backup_status`,
//! `restore_from_hubs`), over the SDK's wallet on any transport: on unless
//! turned off, written and read back by the page's rounds, each hub having
//! a time of day of its own, so a round is cheap whenever it is called.

use licash_wallet::{AuditOutcome, BackupOutcome, Transport, Wallet};
use serde::Serialize;

use crate::views::*;

/// A day, in seconds.
const DAY: i64 = 86_400;

/// What a round did, hub by hub, counted.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Round {
    pub written: u32,
    pub failed: u32,
    pub audited: u32,
    pub audit_failed: u32,
    /// The reasons the failures gave, once each.
    pub reasons: Vec<String>,
}

/// A hub keeping backups, and where the wallet's stand there.
#[derive(Debug, Serialize)]
pub struct Status {
    pub hub: String,
    /// What it asks to keep an object, in sats.
    pub price_sat: u64,
    pub kept_for_days: u32,
    pub last_written_at: Option<i64>,
    pub kept_until: Option<i64>,
    pub parts: u32,
    pub last_audit_at: Option<i64>,
    pub audit_ok: Option<bool>,
    pub audit_reason: Option<String>,
    pub last_reason: Option<String>,
}

/// What a restore from the hubs found and did.
#[derive(Debug, Serialize)]
pub struct Restored {
    pub made_at: Option<u64>,
    pub from: Option<String>,
    pub hubs: u32,
    pub notes: u32,
    pub balance_msat: u64,
    pub unreachable: Vec<String>,
    pub problems: Vec<String>,
}

/// Whether the wallet writes backups to its hubs: on unless turned off.
pub fn enabled<T: Transport>(wallet: &Wallet<T>) -> Result<bool, Failure> {
    Ok(wallet.hub_backups()?)
}

/// Turn the writes on or off. What was written stays at the hubs until they
/// forget it.
pub fn set_enabled<T: Transport>(wallet: &Wallet<T>, on: bool) -> Result<(), Failure> {
    Ok(wallet.set_hub_backups(on)?)
}

/// The backups at each hub that keeps them, by URL.
pub fn status<T: Transport>(wallet: &Wallet<T>) -> Result<Vec<Status>, Failure> {
    Ok(wallet
        .backup_status()?
        .into_iter()
        .filter_map(|b| {
            let terms = b.terms?;
            Some(Status {
                hub: b.hub,
                price_sat: terms.price.sat_ceil(),
                kept_for_days: u32::try_from(terms.kept_for / DAY).unwrap_or(u32::MAX),
                last_written_at: b.last_write,
                kept_until: b.kept_until,
                parts: u32::try_from(b.parts).unwrap_or(u32::MAX),
                last_audit_at: b.last_audit.as_ref().map(|a| a.at),
                audit_ok: b.last_audit.as_ref().map(|a| a.ok),
                audit_reason: b.last_audit.and_then(|a| a.reason),
                last_reason: b.reason,
            })
        })
        .collect())
}

/// Write a backup at each hub whose time of day, as of `now` in Unix
/// seconds, has come and that needs one, then read one back at each whose
/// audit is due. Nothing is done while the backups are off.
pub async fn round<T: Transport>(wallet: &Wallet<T>, now: u64) -> Result<Round, Failure> {
    let mut done = Round::default();
    for (_, outcome) in wallet.backup_round(now).await?.hubs {
        match outcome {
            BackupOutcome::NotDue => {}
            BackupOutcome::Wrote { .. } => done.written += 1,
            BackupOutcome::Skipped(why) | BackupOutcome::Failed(why) => {
                done.failed += 1;
                done.reasons.push(why);
            }
        }
    }
    for (_, outcome) in wallet.backup_audit(now).await? {
        match outcome {
            AuditOutcome::NotDue | AuditOutcome::Nothing => {}
            AuditOutcome::Passed => done.audited += 1,
            AuditOutcome::Failed(why) | AuditOutcome::Unreachable(why) => {
                done.audited += 1;
                done.audit_failed += 1;
                done.reasons.push(why);
            }
        }
    }
    done.reasons.sort();
    done.reasons.dedup();
    Ok(done)
}

/// Restore from the checkpoints the hubs at `urls` keep of this wallet, as of
/// `now`: the newest whole one merged in. Again, it only adds. Nothing found
/// is no error.
pub async fn restore<T: Transport>(
    wallet: &Wallet<T>,
    urls: &[String],
    now: u64,
) -> Result<Restored, Failure> {
    let restored = wallet.restore_from_hubs(urls, now).await?;
    Ok(Restored {
        made_at: restored.made_at,
        from: restored.from,
        hubs: u32::try_from(restored.hubs).unwrap_or(u32::MAX),
        notes: u32::try_from(restored.notes).unwrap_or(u32::MAX),
        balance_msat: restored.balance.msat(),
        unreachable: restored.unreachable,
        problems: restored.problems,
    })
}

#[cfg(test)]
mod tests {
    use licash::spend::ChainProfile;

    use super::*;
    use crate::esplora::tests::{Chain, Fake};

    fn wallet(dir: &tempfile::TempDir, name: &str, seed: u8) -> Wallet<Fake> {
        Wallet::create(
            &dir.path().join(name),
            &[seed; 32],
            ChainProfile::Core30DefaultRegtest,
            Fake::new(Chain::new(3)),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn backups_are_on_by_default_turn_off_and_on_and_a_wallet_without_hubs_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = wallet(&dir, "wallet.sqlite", 7);
        assert!(enabled(&wallet).unwrap());
        assert!(status(&wallet).unwrap().is_empty());
        assert_eq!(round(&wallet, 86_400 * 3).await.unwrap(), Round::default());
        set_enabled(&wallet, false).unwrap();
        assert!(!enabled(&wallet).unwrap());
        assert_eq!(round(&wallet, 86_400 * 3).await.unwrap(), Round::default());
        set_enabled(&wallet, true).unwrap();
        assert!(enabled(&wallet).unwrap());
    }

    #[tokio::test]
    async fn a_restore_with_no_hub_finds_nothing_and_a_hub_that_answers_nothing_is_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = wallet(&dir, "wallet.sqlite", 7);
        let none = restore(&wallet, &[], 86_400 * 3).await.unwrap();
        assert_eq!((none.made_at, none.notes, none.hubs), (None, 0, 0));
        assert!(none.problems.is_empty());
        let down = restore(&wallet, &["http://hub.test".into()], 86_400 * 3)
            .await
            .unwrap();
        assert_eq!(down.made_at, None);
        assert_eq!(down.problems.len(), 1, "{:?}", down.problems);
    }

    #[test]
    fn a_status_is_told_as_the_view_reads_it() {
        let shown = serde_json::to_value(Status {
            hub: "http://hub.test".into(),
            price_sat: 2,
            kept_for_days: 90,
            last_written_at: Some(5),
            kept_until: None,
            parts: 1,
            last_audit_at: None,
            audit_ok: None,
            audit_reason: None,
            last_reason: Some("no room".into()),
        })
        .unwrap();
        for key in [
            "hub",
            "price_sat",
            "kept_for_days",
            "last_written_at",
            "kept_until",
            "parts",
            "last_audit_at",
            "audit_ok",
            "audit_reason",
            "last_reason",
        ] {
            assert!(shown.get(key).is_some(), "{key}");
        }
    }
}
