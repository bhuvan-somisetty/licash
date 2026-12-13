//! Backups at the wallet's hubs ([`licash_wallet::Wallet::backup_round`]):
//! on unless turned off, written and read back by the app's periodic
//! rounds. Each hub has a time of day of its own, so a round is cheap
//! whenever it is called. A hub frozen is passed over by the wallet itself,
//! as it spends nothing there.
//!
//! The other way, [`Wallet::restore_from_hubs`]: the newest checkpoint the
//! given hubs keep of the wallet, merged into it, for a wallet made of its
//! words alone.

use std::time::{SystemTime, UNIX_EPOCH};

use licash_contracts::holder::backup::{ContractRecord, Import};
use licash_wallet::{AuditOutcome, BackupOutcome, BackupRecord, RestoredRecord};

use super::Wallet;
use crate::LicashError;

/// A day, in seconds.
const DAY: i64 = 86_400;

/// What a round did, hub by hub, counted.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct HubBackupRound {
    /// Hubs a backup was written to.
    pub written: u32,
    /// Hubs a write failed or was passed over at: tried again by the next round.
    pub failed: u32,
    /// Hubs an object was read back from.
    pub audited: u32,
    /// Hubs that lost an object or could not be asked.
    pub audit_failed: u32,
    /// The reasons the failures gave, once each.
    pub reasons: Vec<String>,
}

/// What [`Wallet::restore_from_hubs`] found and did.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct HubRestore {
    /// When the checkpoint restored from was made, in Unix seconds: none if
    /// no hub asked kept one.
    pub made_at: Option<u64>,
    /// The hub it was read from.
    pub from: Option<String>,
    /// The hubs of the checkpoint the wallet knows now.
    pub hubs: u32,
    /// The notes taken from it, not held already.
    pub notes: u32,
    /// What the wallet can spend now at its hubs.
    pub balance_msat: u64,
    /// The hubs of the checkpoint not reached: a restore again, once they
    /// answer, takes their notes.
    pub unreachable: Vec<String>,
    /// What else went wrong, hub by hub.
    pub problems: Vec<String>,
    /// The contracts brought back, held until she confirms this is the only
    /// copy in use.
    pub contracts: u32,
    /// The recoveries brought back with them: their contracts are held no
    /// longer.
    pub recoveries: u32,
    /// The contract records refused or whose body no hub holds.
    pub contract_problems: Vec<String>,
}

/// A hub keeping backups, and where the wallet's stand there.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HubBackupStatus {
    pub hub: String,
    /// What it asks to keep an object, in sats.
    pub price_sat: u64,
    pub kept_for_days: u32,
    /// When the newest write was made, in Unix seconds.
    pub last_written_at: Option<i64>,
    /// When the oldest object of that write is forgotten.
    pub kept_until: Option<i64>,
    pub parts: u32,
    pub last_audit_at: Option<i64>,
    /// Whether the last audit found the object as written.
    pub audit_ok: Option<bool>,
    pub audit_reason: Option<String>,
    /// Why the hub was last passed over or refused a write, until one is kept.
    pub last_reason: Option<String>,
}

#[uniffi::export]
impl Wallet {
    /// Whether the wallet writes backups to its hubs: on unless turned off.
    pub fn hub_backups(&self) -> Result<bool, LicashError> {
        Ok(self.wallet.hub_backups()?)
    }

    /// Turn the writes of backups to hubs on or off. What was written stays
    /// at its hubs until they forget it.
    pub fn set_hub_backups(&self, on: bool) -> Result<(), LicashError> {
        Ok(self.wallet.set_hub_backups(on)?)
    }

    /// Write a backup at each hub whose time of day has come and that needs
    /// one, then read one back at each whose audit is due: what the app's
    /// periodic rounds call. Nothing is done while the backups are off.
    pub fn hub_backup_round(&self) -> Result<HubBackupRound, LicashError> {
        self.hub_backup_round_at(now())
    }

    /// Restore from the checkpoints the hubs at `urls` keep of this wallet:
    /// the newest whole one is merged in (its hubs added, its notes taken
    /// and checked against their hubs, the mailboxes looked through from
    /// where it was). Run again, it only adds: a hub unreachable at first is
    /// taken by a later call. Her funded contracts the hubs keep records of
    /// are imported too, held until she confirms this is the only copy in
    /// use. Nothing found is no error.
    pub fn restore_from_hubs(&self, urls: Vec<String>) -> Result<HubRestore, LicashError> {
        let restored = self
            .runtime
            .block_on(self.wallet.restore_from_hubs(&urls, now()))?;
        let brought = self.import_contract_records(&restored.records);
        Ok(HubRestore {
            contracts: brought.contracts,
            recoveries: brought.recoveries,
            contract_problems: brought.problems,
            made_at: restored.made_at,
            from: restored.from,
            hubs: u32::try_from(restored.hubs).unwrap_or(u32::MAX),
            notes: u32::try_from(restored.notes).unwrap_or(u32::MAX),
            balance_msat: restored.balance.msat(),
            unreachable: restored.unreachable,
            problems: restored.problems,
        })
    }

    /// The backups at each hub that keeps them, by URL.
    pub fn hub_backup_status(&self) -> Result<Vec<HubBackupStatus>, LicashError> {
        Ok(self
            .wallet
            .backup_status()?
            .into_iter()
            .filter_map(|b| {
                let terms = b.terms?;
                Some(HubBackupStatus {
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
}

impl Wallet {
    /// [`Wallet::hub_backup_round`] at `now`, in Unix seconds: for tests,
    /// which cannot wait for a hub's time of day.
    #[doc(hidden)]
    pub fn hub_backup_round_at(&self, now: u64) -> Result<HubBackupRound, LicashError> {
        self.set_contract_records();
        let mut done = HubBackupRound::default();
        let round = self.runtime.block_on(self.wallet.backup_round(now))?;
        for (_, outcome) in round.hubs {
            match outcome {
                BackupOutcome::NotDue => {}
                BackupOutcome::Wrote { .. } => done.written += 1,
                BackupOutcome::Skipped(why) | BackupOutcome::Failed(why) => {
                    done.failed += 1;
                    done.reasons.push(why);
                }
            }
        }
        let audits = self.runtime.block_on(self.wallet.backup_audit(now))?;
        for (_, outcome) in audits {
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
        for why in &done.reasons {
            tracing::warn!(%why, "a hub backup did not go through");
        }
        Ok(done)
    }

    /// Hand the wallet its contracts' records to back up, as of the chain's
    /// tip. None if backups are off or she has no contract (her contracts
    /// store is not made for it); a failure leaves the last set as it was.
    fn set_contract_records(&self) {
        let sent = (|| -> anyhow::Result<()> {
            if !self.wallet.hub_backups()?
                || licash_contracts::holder::list(self.wallet.path())?.is_empty()
            {
                return Ok(());
            }
            let records =
                licash_contracts::holder::backup::backup_records(&self.wallet, self.tip())?
                    .into_iter()
                    .map(|r| BackupRecord {
                        key: r.key,
                        body: r.body,
                        status: r.status,
                        urgent: r.urgent,
                    })
                    .collect();
            Ok(self.wallet.set_backup_records(records)?)
        })();
        if let Err(e) = sent {
            tracing::warn!("contract backup records not set: {e:#}");
        }
    }

    /// Import the contract records a restore found, making her contracts
    /// store only if there is one to import. A failure is a problem told:
    /// the restore ran, and runs again.
    fn import_contract_records(&self, found: &[RestoredRecord]) -> Brought {
        let (records, problems) = readable(found);
        let mut brought = Brought {
            problems,
            ..Brought::default()
        };
        if !records.is_empty() {
            match licash_contracts::holder::backup::import_records(&self.wallet, &records) {
                Ok(imports) => brought.tally(&imports),
                Err(e) => brought
                    .problems
                    .push(format!("contract records not imported: {e:#}")),
            }
        }
        brought
    }
}

/// What importing a restore's contract records came to.
#[derive(Debug, Default, PartialEq, Eq)]
struct Brought {
    contracts: u32,
    recoveries: u32,
    problems: Vec<String>,
}

impl Brought {
    fn tally(&mut self, imports: &[Import]) {
        for import in imports {
            match import {
                Import::Imported(_) => self.contracts += 1,
                Import::RecoveryImported(_) => self.recoveries += 1,
                Import::AlreadyHeld(_) | Import::RecoveryAlreadyHeld(_) => {}
                Import::Refused { key, reason } => {
                    self.problems
                        .push(format!("contract record {}: {reason}", short(key)));
                }
            }
        }
    }
}

/// The records of `found` whose body was read, and a problem for each whose
/// body no hub holds.
fn readable(found: &[RestoredRecord]) -> (Vec<ContractRecord>, Vec<String>) {
    let mut records = Vec::new();
    let mut problems = Vec::new();
    for r in found {
        match &r.body {
            Some(body) => records.push(ContractRecord {
                key: r.key,
                body: body.clone(),
                status: r.status.clone(),
                urgent: false,
            }),
            None => problems.push(format!(
                "contract record {}: no hub holds its body",
                short(&r.key)
            )),
        }
    }
    (records, problems)
}

fn short(key: &[u8; 32]) -> String {
    hex::encode(&key[..4])
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records without a body are problems, not imports; the rest are
    /// handed on as found, never urgent.
    #[test]
    fn a_record_without_a_body_is_a_problem_and_the_rest_are_read() {
        let found = [
            RestoredRecord {
                key: [1; 32],
                status: vec![9],
                body: Some(vec![7, 7]),
            },
            RestoredRecord {
                key: [2; 32],
                status: vec![],
                body: None,
            },
        ];
        let (records, problems) = readable(&found);
        assert_eq!(
            records,
            vec![ContractRecord {
                key: [1; 32],
                body: vec![7, 7],
                status: vec![9],
                urgent: false,
            }]
        );
        assert_eq!(
            problems,
            vec!["contract record 02020202: no hub holds its body".to_owned()]
        );
    }

    /// Contracts and recoveries imported are counted, those held already
    /// are not, and a refusal is a problem with its reason.
    #[test]
    fn imports_are_counted_and_refusals_told() {
        let mut brought = Brought::default();
        brought.tally(&[
            Import::Imported([1; 32]),
            Import::Imported([2; 32]),
            Import::AlreadyHeld([3; 32]),
            Import::RecoveryImported([1; 32]),
            Import::RecoveryAlreadyHeld([2; 32]),
            Import::Refused {
                key: [4; 32],
                reason: "its body".into(),
            },
        ]);
        assert_eq!(
            brought,
            Brought {
                contracts: 2,
                recoveries: 1,
                problems: vec!["contract record 04040404: its body".into()],
            }
        );
    }
}
