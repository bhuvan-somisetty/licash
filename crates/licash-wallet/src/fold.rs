//! The notes a cooperative close takes of the wallet: which they are, and
//! the payment of the wallet's notes to itself ([`Wallet::fold_consolidate`])
//! that first makes a note of exactly what the close claims, if it is worth
//! it. A close takes what its contract's cap and note count allow, never a
//! note worth more than what is left of the cap: the excess of one would be
//! lost. The forced close's selection ([`Wallet::claim_notes`]) is another.

use std::{cmp::Reverse, collections::BTreeMap};

use licash::{amount::Msat, spend::ProposalId};
use licash_api::{Info, NoteFee};
use rusqlite::{params, OptionalExtension};

use crate::{
    claims::{claim_note, fill, took},
    exports, hub_url,
    selection::{select, Selection},
    store, ClaimNote, ClaimSlot, Error, Sending, Transport, Wallet, MAX_INPUTS,
};

/// The most a consolidation pays its hub, in satoshis.
const MOST_FEE_SAT: u64 = 10;

/// The most a consolidation pays its hub, in percent of what the close then
/// claims.
const MOST_FEE_PERCENT: u64 = 1;

/// Most times the notes a consolidation would spend are asked about, each
/// time some were shown spent and the plan made again.
const CHECKS: usize = 4;

/// The least a note is worth to be claimed, in millisatoshis.
const LEAST_NOTE_MSAT: u64 = 1_000;

/// The payment of the wallet's notes to itself that comes before a close: one
/// note of `amount`, and one of the `change`, if any is left, as
/// [`Wallet::reshape`] makes them, the hub's `fee` paid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consolidation {
    /// The notes it spends, by identity.
    pub inputs: Vec<[u8; 64]>,
    /// What they are worth.
    pub total: Msat,
    /// The note made for the close: the contract's cap in whole satoshis if
    /// the notes cover it, else all they are worth after the fee.
    pub amount: Msat,
    /// What the hub is paid.
    pub fee: Msat,
    /// The note made beside it: nothing if none is.
    pub change: Msat,
}

/// The notes a close takes of a contract's keyset, and what it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldPlan {
    /// What the close claims, in whole satoshis: the cap at most.
    pub claim: u64,
    /// How many notes it names.
    pub notes: usize,
    /// The notes it names, if the wallet holds them: none while a
    /// consolidation is to make them.
    pub ids: Option<Vec<[u8; 64]>>,
    /// The payment of the wallet's notes to itself that comes first, if any
    /// is worth making.
    pub consolidation: Option<Consolidation>,
    /// What the close spends of the wallet: the face value of the notes it
    /// names, and the fee of the consolidation before it.
    pub spent: Msat,
    /// What the wallet keeps at the hub: all its unspent notes there, less
    /// `spent`.
    pub kept: Msat,
}

/// A note the close may take.
#[derive(Clone, Copy, Debug)]
struct FoldNote {
    id: [u8; 64],
    amount: Msat,
    /// Made by a payment of the wallet's notes to itself, and neither it nor
    /// another note of that payment known to the hub: none claimed in a
    /// close, none named in one that did not complete.
    fresh: bool,
}

/// What a hub charges and accepts of a consolidation.
#[derive(Clone, Copy, Debug)]
struct Terms {
    fee: NoteFee,
    outputs: usize,
}

/// A note of the close's notes, or one a consolidation would make (no id).
#[derive(Clone, Copy, Debug)]
struct Entry {
    id: Option<[u8; 64]>,
    amount: Msat,
    fresh: bool,
}

/// A consolidation and what a close would claim after it.
struct Candidate {
    spend: Consolidation,
    claim: u64,
    notes: usize,
    claimed: Msat,
}

/// Which of `notes` a close takes without losing any of their worth: the
/// greatest sum of them, each counted at its worth rounded up to the
/// satoshi, of `cap` at most, in `max` notes at most, the fewest among equal
/// sums; of equal notes, those made by the wallet first. Their positions.
fn lossless(notes: &[Entry], cap: u64, max: usize) -> Vec<usize> {
    let mut groups: BTreeMap<Reverse<u64>, Vec<usize>> = BTreeMap::new();
    for (i, note) in notes.iter().enumerate() {
        if note.amount.msat() >= LEAST_NOTE_MSAT {
            groups
                .entry(Reverse(note.amount.sat_ceil()))
                .or_default()
                .push(i);
        }
    }
    for group in groups.values_mut() {
        group.sort_by_key(|&i| (Reverse(notes[i].fresh), notes[i].id));
    }
    let stock: Vec<(u64, usize)> = groups.iter().map(|(a, g)| (a.0, g.len())).collect();
    let take = fill(&stock, cap, max);
    (groups.values().zip(take))
        .flat_map(|(group, k)| group[..k].iter().copied())
        .collect()
}

/// What the notes at `picked` of `notes` are worth.
fn worth(notes: &[Entry], picked: &[usize]) -> Msat {
    (picked.iter())
        .map(|&i| notes[i].amount)
        .fold(Msat::ZERO, Msat::saturating_add)
}

/// The notes `terms` consolidates into one of the close's cap, if they
/// cover it, else into one of all of them (the `MAX_INPUTS` largest at
/// most), and what a close claims of the notes left then.
fn candidate(notes: &[Entry], cap: u64, max: usize, terms: &Terms) -> Option<Candidate> {
    let fee = &terms.fee;
    let by_position: Vec<(Msat, usize)> = notes.iter().map(|n| n.amount).zip(0..).collect();
    let spent: Selection<usize> = match select(&by_position, Msat::from_sat(cap)?, 1, fee) {
        Ok(selection) => {
            let made = 1 + usize::from(!selection.change().is_zero());
            if made > terms.outputs {
                return None;
            }
            selection
        }
        Err(_) => {
            let mut largest = by_position;
            largest.sort_by_key(|&(amount, _)| Reverse(amount));
            largest.truncate(MAX_INPUTS);
            let total = Msat::checked_sum(largest.iter().map(|n| n.0))?;
            let amount = total
                .checked_sub(fee.due(1))
                .filter(|amount| !amount.is_zero())?;
            let all = select(&largest, amount, 1, fee).ok()?;
            if terms.outputs < 1 || !all.change().is_zero() || all.inputs.len() != largest.len() {
                return None;
            }
            all
        }
    };
    let change = spent.change();
    let mut left: Vec<Entry> = (notes.iter().enumerate())
        .filter(|(i, _)| !spent.inputs.contains(i))
        .map(|(_, n)| *n)
        .collect();
    let made = |amount| Entry {
        id: None,
        amount,
        fresh: true,
    };
    left.push(made(spent.amount));
    if change.msat() >= LEAST_NOTE_MSAT {
        left.push(made(change));
    }
    let picked = lossless(&left, cap, max);
    let claimed = worth(&left, &picked);
    let claim = claimed.sat_floor();
    let percent = claimed.sat_floor().saturating_mul(10 * MOST_FEE_PERCENT);
    let bound = Msat::sats(MOST_FEE_SAT).min(Msat::from_msat(percent));
    if claim == 0 || spent.fee > bound {
        return None;
    }
    Some(Candidate {
        spend: Consolidation {
            inputs: spent.inputs.iter().filter_map(|&i| notes[i].id).collect(),
            total: spent.total,
            amount: spent.amount,
            fee: spent.fee,
            change,
        },
        claim,
        notes: picked.len(),
        claimed,
    })
}

/// What a close of `cap` satoshis and `max` notes at most takes of `notes`
/// (the wallet's notes of a keyset worth a satoshi or more, to the hub,
/// `held` in all there), consolidating them first under `consolidating`, if
/// given: when that claims more than the notes as they are, or, costing no
/// more than its fee, when they are not already one fresh note (see
/// `FoldNote`). A consolidation is worth no more than 10 satoshis, and 1% of
/// what the close claims.
fn plan(
    notes: &[FoldNote],
    held: Msat,
    cap: u64,
    max: usize,
    consolidating: Option<Terms>,
) -> FoldPlan {
    let entries: Vec<Entry> = notes
        .iter()
        .map(|n| Entry {
            id: Some(n.id),
            amount: n.amount,
            fresh: n.fresh,
        })
        .collect();
    let picked = lossless(&entries, cap, max);
    let as_they_are = worth(&entries, &picked);
    let alone = matches!(picked[..], [i] if entries[i].fresh);
    let claim = as_they_are.sat_floor();
    let better = consolidating
        .and_then(|terms| candidate(&entries, cap, max, &terms))
        .filter(|c| {
            c.claim > claim || (!alone && c.claim.saturating_add(c.spend.fee.sat_ceil()) >= claim)
        });
    let (claim, count, ids, consolidation, spent) = match better {
        Some(c) => (
            c.claim,
            c.notes,
            None,
            Some(c.spend.clone()),
            c.claimed.saturating_add(c.spend.fee),
        ),
        None => (
            claim,
            picked.len(),
            Some(picked.iter().filter_map(|&i| entries[i].id).collect()),
            None,
            as_they_are,
        ),
    };
    FoldPlan {
        claim,
        notes: count,
        ids,
        consolidation,
        spent,
        kept: held.saturating_sub(spent),
    }
}

impl<T: Transport> Wallet<T> {
    /// What a cooperative close of `slot` takes of the wallet's notes, from
    /// what the wallet holds alone: the notes of the slot's keyset it could
    /// take ([`Wallet::claim_fold_notes`]), none of a hub frozen.
    ///
    /// The plan consolidates, as [`Wallet::fold_consolidate`] would, when
    /// the hub's fee is worth it, and the notes after it claim more, or are
    /// not one note made by a payment of the wallet's notes to itself none of
    /// whose notes the hub has seen: with a note worth exactly what the close
    /// claims, the claim names no note of more than the cap leaves, and the
    /// rest of the wallet's notes is change nothing links to it. It never
    /// consolidates a hub that is unknown or frozen, nor one whose fees are
    /// above the owner's ceilings, nor if not `consolidating`: the notes as
    /// they are then.
    pub fn fold_plan(
        &self,
        url: &str,
        slot: &ClaimSlot,
        consolidating: bool,
    ) -> Result<FoldPlan, Error> {
        self.fold_planned(url, slot, consolidating)
            .map(|(plan, _)| plan)
    }

    /// The plan, and the hub it consolidates at, with its fees as it
    /// advertised them, if it does.
    fn fold_planned(
        &self,
        url: &str,
        slot: &ClaimSlot,
        consolidate: bool,
    ) -> Result<(FoldPlan, Option<(i64, Info)>), Error> {
        let (keyset_hub, notes, held) = self.fold_notes(&slot.keyset)?;
        let hub = match (consolidate, hub_url(url)) {
            (true, Ok(url)) => match self.hub(&url) {
                Ok((hub, info)) if Some(hub) == keyset_hub => {
                    match self.agreed_fees(hub, &url, &info) {
                        Ok(fees) => Some((hub, info, fees)),
                        Err(Error::FeesRaised { .. }) => None,
                        Err(e) => return Err(e),
                    }
                }
                Ok(_) | Err(Error::UnknownHub(_)) => None,
                Err(e) => return Err(e),
            },
            _ => None,
        };
        let terms = hub.as_ref().map(|(_, info, fees)| Terms {
            fee: fees.spending(),
            outputs: info.outputs_allowed(),
        });
        let plan = plan(&notes, held, slot.cap, slot.max, terms);
        Ok((plan, hub.map(|(hub, info, _)| (hub, info))))
    }

    /// The hub of keyset `keyset`, the notes of it a close could take
    /// (those [`Wallet::claim_notes`] chooses of), and what the wallet holds
    /// of unspent notes at the hub, of any amount.
    fn fold_notes(&self, keyset: &[u8; 32]) -> Result<(Option<i64>, Vec<FoldNote>, Msat), Error> {
        self.store.read(|c| {
            let hub: Option<i64> = c
                .query_row("SELECT hub FROM keysets WHERE id = ?1", [keyset], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(hub) = hub else {
                return Ok((None, Vec::new(), Msat::ZERO));
            };
            let thawed = exports::thawed_sql(c, "hub")?;
            let mut stmt = c.prepare(&format!(
                "SELECT id, amount,
                    known_to_hub = 0
                    AND proposal IN (SELECT id FROM sends WHERE maintenance = 1)
                    AND NOT EXISTS (
                        SELECT 1 FROM notes sibling
                        WHERE sibling.proposal = notes.proposal AND sibling.id != notes.id
                            AND (sibling.known_to_hub = 1 OR sibling.spent_kind = 'recovery'))
                 FROM notes
                 WHERE keyset = ?1 AND spent_by IS NULL AND gone_at IS NULL
                    AND amount >= {LEAST_NOTE_MSAT}
                    AND keyset IN (SELECT id FROM keysets WHERE {thawed})
                 ORDER BY amount DESC, id"
            ))?;
            let rows = stmt.query_map([keyset], |r| {
                Ok(FoldNote {
                    id: r.get(0)?,
                    amount: store::msat(r.get::<_, i64>(1)?),
                    fresh: r.get(2)?,
                })
            })?;
            let notes = rows.collect::<Result<_, _>>()?;
            let held: i64 = c.query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM notes
                 WHERE keyset IN (SELECT id FROM keysets WHERE hub = ?1)
                    AND spent_by IS NULL AND gone_at IS NULL",
                [hub],
                |r| r.get(0),
            )?;
            Ok((Some(hub), notes, store::msat(held)))
        })
    }

    /// [`Wallet::fold_plan`] after making the note it plans, if it plans one:
    /// the wallet's notes at the hub paid to itself, in one spend of
    /// the notes it names, to a note of exactly what the close claims and
    /// the change, if any is left (a payment of the wallet's to itself, no
    /// payment made). The plan returned names the notes the wallet holds
    /// then. Nothing is made if the plan consolidates nothing.
    ///
    /// The payments of the wallet's notes to itself at the hub that are not
    /// finished are first: refused as [`Error::Pending`] if one still is,
    /// as the notes it holds are not the wallet's to plan with. The notes it
    /// would spend are asked about first ([`Wallet::check_notes`]), as a
    /// close refused for notes the hub says are spent asks: those it proves
    /// spent (by a newer copy of the wallet, say) are dropped, the change of
    /// their spends taken, and the plan made again. A hub that refuses the
    /// fee it advertised, or an input it proves nothing of, refuses the spend
    /// as [`Error::Refused`], nothing paid: its fees are not asked again here.
    pub async fn fold_consolidate(&self, url: &str, slot: &ClaimSlot) -> Result<FoldPlan, Error> {
        let url = hub_url(url)?;
        if let Ok((hub, _)) = self.hub(&url) {
            self.finish_maintenance(hub).await?;
        }
        let mut planned = self.fold_planned(&url, slot, true)?;
        for _ in 0..CHECKS {
            let Some(spend) = &planned.0.consolidation else {
                break;
            };
            let found = self.check_notes(&spend.inputs).await?;
            if found.dropped.saturating_add(found.recovered).is_zero() {
                break;
            }
            planned = self.fold_planned(&url, slot, true)?;
        }
        let (plan, hub) = planned;
        let (Some(spend), Some((hub, info))) = (&plan.consolidation, hub) else {
            return Ok(plan);
        };
        let keyset = self.keyset_of(&slot.keyset)?;
        let selection = Selection {
            inputs: spend.inputs.clone(),
            total: spend.total,
            amount: spend.amount,
            fee: spend.fee,
        };
        let me = self.address();
        let mut parts = vec![(me, spend.amount)];
        if !spend.change.is_zero() {
            parts.push((me, spend.change));
        }
        let sending = Sending {
            payee: me,
            amount: spend.amount,
            delivered: None,
            key: None,
            note: None,
            maintenance: true,
        };
        self.start(&url, hub, &info, keyset, selection, parts, sending)
            .await?;
        self.fold_planned(&url, slot, false).map(|(plan, _)| plan)
    }

    /// Finish the payments of the wallet's notes to itself at `hub` that
    /// are not, refused as [`Error::Pending`] if one still is not.
    async fn finish_maintenance(&self, hub: i64) -> Result<(), Error> {
        let unfinished = || -> Result<Vec<[u8; 32]>, Error> {
            self.store.read(|c| {
                let mut stmt = c.prepare(
                    "SELECT id FROM sends
                     WHERE hub = ?1 AND maintenance = 1
                        AND done_at IS NULL AND abandoned IS NULL
                     ORDER BY created_at",
                )?;
                let rows = stmt.query_map([hub], |r| r.get(0))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
        };
        for id in unfinished()? {
            let _ = self.advance(&ProposalId::from_bytes(id)).await;
        }
        match unfinished()?.first() {
            Some(id) => Err(Error::Pending {
                id: hex::encode(id),
                reason: "a payment of the wallet's notes to itself at this hub is under way: \
                         try again in a moment"
                    .into(),
            }),
            None => Ok(()),
        }
    }

    /// Take for the cooperative close of contract `id`, `slot`, the wallet's
    /// notes `notes`, as [`Wallet::claim_notes`] takes its share: all or
    /// none, refused as [`Error::NoteTaken`] if one is not of the slot's
    /// keyset, or is spent, gone, worth less than a satoshi or of a frozen
    /// hub, and as [`Error::Invalid`] if the recovery took notes already or
    /// they come to more than the slot's cap (each counted rounded up to the
    /// satoshi) or number more than its most.
    pub fn claim_fold_notes(
        &self,
        id: &[u8; 32],
        slot: &ClaimSlot,
        notes: &[[u8; 64]],
    ) -> Result<Vec<ClaimNote>, Error> {
        if slot.id != *id {
            return Err(Error::Invalid("a recovery claiming in no slot".into()));
        }
        let keyset = self.keyset_of(&slot.keyset)?;
        self.store.write(|t| {
            if took(t, id)? {
                return Err(Error::Invalid(
                    "this recovery took its notes already".into(),
                ));
            }
            let mut sorted = notes.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            if sorted.len() != notes.len() {
                return Err(Error::Invalid("a note named twice".into()));
            }
            let thawed = exports::thawed_sql(t, "hub")?;
            let mut sum = 0u64;
            for y in notes {
                let amount: Option<i64> = t
                    .query_row(
                        &format!(
                            "SELECT amount FROM notes
                             WHERE id = ?1 AND keyset = ?2
                                AND spent_by IS NULL AND gone_at IS NULL
                                AND amount >= {LEAST_NOTE_MSAT}
                                AND keyset IN (SELECT id FROM keysets WHERE {thawed})"
                        ),
                        params![y, slot.keyset],
                        |r| r.get(0),
                    )
                    .optional()?;
                let amount = amount.ok_or(Error::NoteTaken)?;
                sum = sum.saturating_add(store::msat(amount).sat_ceil());
            }
            if sum > slot.cap || notes.len() > slot.max {
                return Err(Error::Invalid(
                    "the notes named come to more than the contract's cap or count".into(),
                ));
            }
            let mut claimed = Vec::with_capacity(notes.len());
            for y in notes {
                let taken = t.execute(
                    "UPDATE notes SET spent_by = ?1, spent_kind = ?3
                     WHERE id = ?2 AND spent_by IS NULL AND gone_at IS NULL",
                    params![id, y, crate::Spender::Recovery.name()],
                )?;
                if taken != 1 {
                    return Err(Error::NoteTaken);
                }
                claimed.push(claim_note(t, &keyset, y)?);
            }
            Ok(claimed)
        })
    }
}

#[cfg(test)]
mod tests {
    use licash_api::SpendFee;

    use super::*;

    fn fee(base_sat: u64) -> NoteFee {
        NoteFee {
            fee: SpendFee {
                base: Msat::sats(base_sat),
            },
            output_msat: Msat::ZERO,
            least: Msat::ZERO,
        }
    }

    fn terms(base_sat: u64, outputs: usize) -> Option<Terms> {
        Some(Terms {
            fee: fee(base_sat),
            outputs,
        })
    }

    fn note(n: u8, amount: Msat, fresh: bool) -> FoldNote {
        FoldNote {
            id: [n; 64],
            amount,
            fresh,
        }
    }

    fn received(amounts: &[u64]) -> Vec<FoldNote> {
        (amounts.iter().zip(1..))
            .map(|(a, n)| note(n, Msat::sats(*a), false))
            .collect()
    }

    fn held(notes: &[FoldNote]) -> Msat {
        notes.iter().map(|n| n.amount).sum()
    }

    fn planned(notes: &[FoldNote], cap: u64, max: usize, t: Option<Terms>) -> FoldPlan {
        plan(notes, held(notes), cap, max, t)
    }

    #[test]
    fn notes_above_the_cap_are_made_into_one_of_the_cap_and_change() {
        let notes = received(&[65_536, 65_536, 65_536]);
        let p = planned(&notes, 131_071, 8, terms(2, 16));
        assert_eq!((p.claim, p.notes, p.ids), (131_071, 1, None));
        let c = p.consolidation.unwrap();
        assert_eq!(c.inputs.len(), 3);
        assert_eq!(c.total, Msat::sats(196_608));
        assert_eq!(c.amount, Msat::sats(131_071));
        assert_eq!(c.fee, Msat::sats(2));
        assert_eq!(c.change, Msat::sats(65_535));
        assert_eq!(p.spent, Msat::sats(131_073));
        assert_eq!(p.kept, Msat::sats(65_535));
    }

    #[test]
    fn without_a_consolidation_no_note_above_what_the_cap_leaves_is_named() {
        let notes = received(&[65_536, 65_536, 65_536]);
        let p = planned(&notes, 131_071, 8, None);
        assert_eq!((p.claim, p.notes), (65_536, 1));
        assert_eq!(p.ids.as_ref().map(Vec::len), Some(1));
        assert_eq!((p.spent, p.kept), (Msat::sats(65_536), Msat::sats(131_072)));
        let alone = planned(&received(&[500]), 100, 8, None);
        assert_eq!((alone.claim, alone.notes, alone.ids), (0, 0, Some(vec![])));
    }

    #[test]
    fn a_note_of_exactly_the_cap_that_a_consolidation_made_is_left_as_it_is() {
        let mut notes = vec![
            note(1, Msat::sats(1_000), true),
            note(2, Msat::sats(300), true),
        ];
        let p = planned(&notes, 1_000, 8, terms(2, 16));
        assert_eq!((p.claim, p.notes, p.consolidation), (1_000, 1, None));
        assert_eq!(p.ids, Some(vec![[1; 64]]));
        assert_eq!((p.spent, p.kept), (Msat::sats(1_000), Msat::sats(300)));
        notes[0].fresh = false;
        let p = planned(&notes, 1_000, 8, terms(2, 16));
        assert!(p.consolidation.is_some(), "a received note is not unlinked");
        assert_eq!(p.claim, 1_000);
    }

    #[test]
    fn a_note_below_the_cap_is_consolidated_for_what_it_is_worth_less_the_fee() {
        let p = planned(&received(&[500]), 1_000, 8, terms(2, 16));
        assert_eq!((p.claim, p.notes), (498, 1));
        let c = p.consolidation.unwrap();
        assert_eq!(
            (c.amount, c.change, c.fee),
            (Msat::sats(498), Msat::ZERO, Msat::sats(2))
        );
        assert_eq!((p.spent, p.kept), (Msat::sats(500), Msat::ZERO));
        let mine = [note(1, Msat::sats(500), true)];
        let p = planned(&mine, 1_000, 8, terms(2, 16));
        assert!(p.consolidation.is_none());
        assert_eq!(p.claim, 500);
    }

    #[test]
    fn all_the_notes_are_consolidated_with_no_change_of_less_than_a_satoshi() {
        let notes = [
            note(1, Msat::from_msat(300_500), false),
            note(2, Msat::from_msat(200_700), false),
        ];
        let p = planned(&notes, 500, 8, terms(2, 16));
        let c = p.consolidation.unwrap();
        assert_eq!(c.total, Msat::from_msat(501_200));
        assert_eq!(c.fee, Msat::sats(2));
        assert_eq!(c.amount, Msat::from_msat(499_200));
        assert_eq!(c.change, Msat::ZERO);
        assert_eq!(p.claim, 499);
        assert_eq!((p.spent, p.kept), (Msat::from_msat(501_200), Msat::ZERO));
        let fee_over_sat = NoteFee {
            fee: SpendFee {
                base: Msat::from_msat(1_500),
            },
            output_msat: Msat::from_msat(100),
            least: Msat::ZERO,
        };
        let t = Some(Terms {
            fee: fee_over_sat,
            outputs: 16,
        });
        let c = planned(&notes, 500, 8, t).consolidation.unwrap();
        assert_eq!(c.fee, Msat::from_msat(1_600));
        assert_eq!(c.amount, Msat::from_msat(499_600));
        assert_eq!(c.change, Msat::ZERO);
    }

    #[test]
    fn a_fee_of_more_than_10_sat_or_1_percent_of_the_claim_is_not_paid() {
        let notes = received(&[100_000, 100_000]);
        assert!(planned(&notes, 150_000, 8, terms(10, 16))
            .consolidation
            .is_some());
        let dear = planned(&notes, 150_000, 8, terms(11, 16));
        assert!(dear.consolidation.is_none());
        assert_eq!(dear.claim, 100_000);
        let small = received(&[1_000]);
        assert!(planned(&small, 2_000, 8, terms(10, 16))
            .consolidation
            .is_none());
        assert!(planned(&small, 2_000, 8, terms(9, 16))
            .consolidation
            .is_some());
        let fitting = received(&[2_000]);
        let p = planned(&fitting, 5_000, 8, terms(10, 16));
        assert_eq!(p.consolidation.map(|c| c.fee), Some(Msat::sats(10)));
    }

    #[test]
    fn a_hub_accepting_one_note_gets_none_consolidated_that_needs_change() {
        let notes = received(&[65_536, 65_536, 65_536]);
        let p = planned(&notes, 131_071, 8, terms(2, 1));
        assert!(p.consolidation.is_none());
        assert_eq!((p.claim, p.notes), (65_536, 1));
        let p = planned(&notes, 196_606, 8, terms(2, 1));
        let c = p.consolidation.unwrap();
        assert_eq!((c.amount, c.change), (Msat::sats(196_606), Msat::ZERO));
        assert!(planned(&notes, 131_071, 8, terms(2, 0))
            .consolidation
            .is_none());
    }

    #[test]
    fn a_close_names_no_more_notes_than_its_most() {
        let notes = received(&[1_000; 6]);
        let p = planned(&notes, 100_000, 3, None);
        assert_eq!((p.claim, p.notes), (3_000, 3));
        let p = planned(&notes, 100_000, 3, terms(2, 16));
        let c = p.consolidation.unwrap();
        assert_eq!(
            (c.inputs.len(), c.amount, c.fee),
            (6, Msat::sats(5_998), Msat::sats(2))
        );
        assert_eq!((p.claim, p.notes), (5_998, 1));
        let zero = planned(&notes, 1_000, 0, None);
        assert_eq!((zero.claim, zero.notes), (0, 0));
    }

    #[test]
    fn at_most_max_inputs_notes_are_consolidated() {
        let notes = received(&[100; MAX_INPUTS + 6]);
        let p = planned(&notes, 1_000_000, 100, terms(2, 16));
        let c = p.consolidation.unwrap();
        assert_eq!(c.inputs.len(), MAX_INPUTS);
        assert_eq!(c.amount, Msat::sats(100 * MAX_INPUTS as u64 - 2));
        assert_eq!(p.notes, 7);
        assert_eq!(p.claim, 100 * (MAX_INPUTS as u64 + 6) - 2);
        assert_eq!(p.kept, Msat::ZERO);

        let capped = planned(&notes, 6_000, 100, terms(2, 16));
        let c = capped.consolidation.unwrap();
        assert_eq!(c.amount, Msat::sats(6_000));
        assert_eq!(c.inputs.len(), 61);
        assert_eq!(capped.claim, 6_000);
        assert_eq!(capped.notes, 1);
        assert_eq!(capped.kept, held(&notes) - Msat::sats(6_002));
    }

    #[test]
    fn a_made_note_is_preferred_to_a_received_one_of_the_same_amount() {
        let notes = [
            note(1, Msat::sats(50), false),
            note(2, Msat::sats(50), true),
        ];
        let p = planned(&notes, 50, 1, None);
        assert_eq!(p.ids, Some(vec![[2; 64]]));
    }
}
