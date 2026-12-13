//! Backups at the wallet's hubs, as the Android core serves them
//! (`licash_mobile::Wallet::hub_backup_round`, `hub_backup_status`,
//! `restore_from_hubs`), over the SDK's wallet on any transport: on unless
//! turned off, written and read back by the page's rounds, each hub having
//! a time of day of its own, so a round is cheap whenever it is called.

use licash_wallet::{AuditOutcome, BackupOutcome, RestoredRecord, Transport, Wallet};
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
    /// The contracts taken from the checkpoint's records, held until their
    /// owner confirms this is the only copy in use unless their recovery
    /// came too.
    pub contracts: u32,
    /// The contracts' recoveries taken.
    pub recoveries: u32,
    /// The records of contracts that were refused or whose body no hub gave.
    pub contract_problems: Vec<String>,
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

/// Hand the contracts of `wallet`, as of the chain's height `tip`, to the
/// backups as the whole current set of records. Nothing is set where the
/// wallet has no contracts: a restore's records, not yet held again, are
/// carried by the backups until their objects expire.
#[cfg(feature = "vaults")]
pub fn publish_contracts<T: Transport>(wallet: &Wallet<T>, tip: u32) -> Result<(), Failure> {
    let failed = |error: &dyn std::fmt::Display| Failure::failed(format!("{error:#}"));
    let held = licash_contracts::holder::list(wallet.path()).map_err(|e| failed(&e))?;
    if held.is_empty() {
        return Ok(());
    }
    let records = licash_contracts::holder::backup::backup_records(wallet, tip)
        .map_err(|e| failed(&e))?
        .into_iter()
        .map(|r| licash_wallet::BackupRecord {
            key: r.key,
            body: r.body,
            status: r.status,
            urgent: r.urgent,
        })
        .collect();
    Ok(wallet.set_backup_records(records)?)
}

/// A build without vaults has no contracts to hand over.
#[cfg(not(feature = "vaults"))]
pub fn publish_contracts<T: Transport>(_: &Wallet<T>, _: u32) -> Result<(), Failure> {
    Ok(())
}

/// What importing the records of a restore came to: the contracts and
/// recoveries kept, and what was not.
#[derive(Debug, Default, PartialEq, Eq)]
struct Brought {
    contracts: u32,
    recoveries: u32,
    problems: Vec<String>,
}

fn short(key: &[u8; 32]) -> String {
    key.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// Keep the contracts the restore's `records` carry. The wallet's contracts
/// are not opened where no record has a body.
#[cfg(feature = "vaults")]
fn bring_back<T: Transport>(wallet: &Wallet<T>, records: &[RestoredRecord]) -> Brought {
    use licash_contracts::holder::backup::{import_records, ContractRecord, Import};

    let mut brought = Brought::default();
    let mut found = Vec::new();
    for record in records {
        match &record.body {
            Some(body) => found.push(ContractRecord {
                key: record.key,
                body: body.clone(),
                status: record.status.clone(),
                urgent: false,
            }),
            None => brought.problems.push(format!(
                "record {}: no hub gave its body",
                short(&record.key)
            )),
        }
    }
    if found.is_empty() {
        return brought;
    }
    match import_records(wallet, &found) {
        Ok(imports) => {
            for import in imports {
                match import {
                    Import::Imported(_) => brought.contracts += 1,
                    Import::RecoveryImported(_) => brought.recoveries += 1,
                    Import::AlreadyHeld(_) | Import::RecoveryAlreadyHeld(_) => {}
                    Import::Refused { key, reason } => brought
                        .problems
                        .push(format!("record {}: {reason}", short(&key))),
                }
            }
        }
        Err(e) => brought.problems.push(format!("contracts not kept: {e:#}")),
    }
    brought
}

#[cfg(not(feature = "vaults"))]
fn bring_back<T: Transport>(_: &Wallet<T>, records: &[RestoredRecord]) -> Brought {
    Brought {
        problems: records
            .iter()
            .map(|r| format!("record {}: this build keeps no contracts", short(&r.key)))
            .collect(),
        ..Brought::default()
    }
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
    let brought = bring_back(wallet, &restored.records);
    Ok(Restored {
        made_at: restored.made_at,
        from: restored.from,
        hubs: u32::try_from(restored.hubs).unwrap_or(u32::MAX),
        notes: u32::try_from(restored.notes).unwrap_or(u32::MAX),
        balance_msat: restored.balance.msat(),
        unreachable: restored.unreachable,
        problems: restored.problems,
        contracts: brought.contracts,
        recoveries: brought.recoveries,
        contract_problems: brought.problems,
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

    #[cfg(feature = "vaults")]
    #[test]
    fn contracts_are_handed_over_only_where_the_wallet_has_some() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = wallet(&dir, "wallet.sqlite", 7);
        publish_contracts(&wallet, 100).unwrap();
        licash_contracts::holder::seed_contract(
            wallet.path(),
            "https://hub.example",
            &Default::default(),
        )
        .unwrap();
        publish_contracts(&wallet, 100).unwrap();
    }

    #[cfg(feature = "vaults")]
    #[test]
    fn records_of_a_restore_are_kept_or_said_why_not_and_none_opens_the_contracts() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = wallet(&dir, "wallet.sqlite", 7);
        assert_eq!(bring_back(&wallet, &[]), Brought::default());
        let lost = RestoredRecord {
            key: [0xab; 32],
            status: Vec::new(),
            body: None,
        };
        let brought = bring_back(&wallet, std::slice::from_ref(&lost));
        assert_eq!(
            (brought.contracts, brought.recoveries, brought.problems),
            (
                0,
                0,
                vec!["record abababab: no hub gave its body".to_owned()]
            )
        );
        assert!(licash_contracts::holder::list(wallet.path())
            .unwrap()
            .is_empty());
        let garbage = RestoredRecord {
            body: Some(vec![9; 40]),
            ..lost
        };
        let brought = bring_back(&wallet, &[garbage]);
        assert_eq!((brought.contracts, brought.recoveries), (0, 0));
        assert_eq!(brought.problems.len(), 1, "{:?}", brought.problems);
        assert!(brought.problems[0].starts_with("record abababab: "));
    }

    #[tokio::test]
    async fn a_restore_is_told_with_its_contracts() {
        let dir = tempfile::tempdir().unwrap();
        let wallet = wallet(&dir, "wallet.sqlite", 7);
        let none = restore(&wallet, &[], 86_400 * 3).await.unwrap();
        let shown = serde_json::to_value(none).unwrap();
        assert_eq!(shown["contracts"], 0);
        assert_eq!(shown["recoveries"], 0);
        assert_eq!(shown["contract_problems"], serde_json::json!([]));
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
