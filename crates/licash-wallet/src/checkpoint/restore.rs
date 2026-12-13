//! Restoring a wallet from its checkpoints at hubs, given its seed and
//! URLs of hubs to ask ([`Wallet::restore_from_hubs`]).

use std::cmp::Reverse;

use licash::{
    address::Address,
    amount::Msat,
    claim::Branch,
    crypto::{Point, ScalarBytes},
    note::{Keyset, Message, Note},
    spend::ProposalId,
};
use licash_api::{
    backups::{self, Stored},
    Code,
};
use rusqlite::params;

use super::{
    day_of, open, reassemble, writable, Checkpoint, HubState, Keys, Opened, DAY, MOST_PARTS,
};
use crate::{
    code::HubId, codes, in_lane, insert_note, receive_owners, Error, Lane, Transport, Wallet,
};

/// The most objects asked of one hub.
const MOST_READS: usize = 128;

/// The most slots of one day looked for.
const MOST_SLOTS: u8 = 32;

/// The most times the notes are checked against their hubs.
const MOST_CHECKS: usize = 64;

/// The most times the inboxes are looked through.
const MOST_LOOKS: usize = 8;

/// What [`Wallet::restore_from_hubs`] found and did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// When the checkpoint restored from was made, in unix seconds: none if
    /// no hub kept one.
    pub made_at: Option<u64>,
    /// The hub it was read from.
    pub from: Option<String>,
    /// The hubs of the checkpoint the wallet knows now.
    pub hubs: usize,
    /// The notes taken from it, not held already.
    pub notes: usize,
    /// What the wallet can spend now at its hubs, once brought up to date.
    pub balance: Msat,
    /// The hubs of the checkpoint not reached (by their first URL), with
    /// their notes left: a restore again, once they answer, takes them.
    pub unreachable: Vec<String>,
    /// What else went wrong: a hub asked that failed, notes not taken, the
    /// notes not brought up to date.
    pub problems: Vec<String>,
}

/// What one hub kept.
#[derive(Default)]
struct Scan {
    /// The newest checkpoint of it that is whole.
    found: Option<Checkpoint>,
    /// The slots of today whose first object the hub holds, whosever it is.
    today: Vec<u8>,
}

/// The objects of one hub asked for, within what one hub is asked.
struct Reader<'a> {
    keys: &'a Keys,
    url: &'a str,
    hub: HubId,
    reads: usize,
}

impl<T: Transport> Wallet<T> {
    /// Restore from the checkpoints the hubs at `urls` keep of this wallet,
    /// as of `now`, in unix seconds: for a wallet made of the seed alone
    /// ([`Wallet::create`]). The newest checkpoint of all that is whole is
    /// taken, its hubs added again, its notes kept and its counters raised,
    /// then the notes are checked against their hubs until they say no
    /// more, and the inboxes looked through from where the checkpoint was:
    /// notes spent since are dropped, change and payments since taken.
    ///
    /// Again, it merges: nothing held is changed but raised (the counters),
    /// or filled in (an inbox not looked through, a code's label), so that
    /// a hub unreachable at first is taken by a later restore. A checkpoint
    /// of no hub asked is not an error: [`Restored::made_at`] is none.
    /// A hub is asked at most 128 objects, one after another.
    pub async fn restore_from_hubs(&self, urls: &[String], now: u64) -> Result<Restored, Error> {
        let keys = self.checkpoint_keys()?.ok_or_else(|| {
            Error::Invalid("this wallet stores no seed, so it restores nothing".into())
        })?;
        let mut restored = Restored::default();
        let mut reached: Vec<(HubId, String)> = Vec::new();
        let mut found: Vec<(String, Checkpoint)> = Vec::new();
        for url in urls {
            let url = match self.new_hub_url(url) {
                Ok(url) => url,
                Err(e) => {
                    restored.problems.push(e.to_string());
                    continue;
                }
            };
            let info = match self.info(&url).await {
                Ok(info) if info.proved(self.network).unwrap_or(false) => info,
                Ok(_) => {
                    restored
                        .problems
                        .push(format!("{url}: it proves no identity"));
                    continue;
                }
                Err(e) => {
                    restored.problems.push(format!("{url}: {e}"));
                    continue;
                }
            };
            let hub = HubId::of(&info.address);
            let known = reached.iter().any(|(id, _)| *id == hub);
            reached.push((hub, url.clone()));
            let Some(terms) = info.backups.filter(|_| !known) else {
                continue;
            };
            let mut scan = Scan::default();
            let mut reader = Reader {
                keys: &keys,
                url: &url,
                hub,
                reads: 0,
            };
            let read = in_lane(
                Lane::Fresh,
                self.scan_hub(&mut reader, terms.kept_for, now, &mut scan),
            )
            .await;
            if let Err(e) = read {
                restored.problems.push(format!("{url}: {e}"));
            }
            self.keep_slots_taken(&keys, &hub, now, &scan.today)?;
            if let Some(checkpoint) = scan.found {
                found.push((url, checkpoint));
            }
        }
        found.sort_by_key(|(_, c)| Reverse(c.made_at));
        let Some((from, checkpoint)) = found.into_iter().next() else {
            return Ok(restored);
        };
        restored.made_at = Some(checkpoint.made_at);
        restored.from = Some(from);
        self.take_checkpoint(&checkpoint, &reached, &mut restored)
            .await?;
        self.bring_up_to_date(&mut restored).await;
        restored.balance = self
            .balance()?
            .iter()
            .fold(Msat::ZERO, |sum, b| sum.saturating_add(b.available));
        Ok(restored)
    }

    /// The newest checkpoint at the hub of `reader` that is whole, from
    /// today back as far as it keeps objects: the first day holding one,
    /// its slots tried from the last.
    async fn scan_hub(
        &self,
        reader: &mut Reader<'_>,
        kept_for: i64,
        now: u64,
        scan: &mut Scan,
    ) -> Result<(), Error> {
        let today = day_of(now);
        let back =
            u32::try_from((kept_for.max(0) + DAY as i64 - 1) / DAY as i64).unwrap_or(u32::MAX);
        let oldest = today.saturating_sub(back.min(MOST_READS as u32));
        for day in (oldest..=today).rev() {
            let mut opened: Vec<(u8, Opened)> = Vec::new();
            for slot in 0..MOST_SLOTS {
                let Some(first) = reader.read(self, day, slot, 0).await? else {
                    break;
                };
                if day == today {
                    scan.today.push(slot);
                }
                if let Some(first) = first {
                    opened.push((slot, first));
                }
            }
            for (slot, first) in opened.into_iter().rev() {
                if let Some(checkpoint) = self.assembled(reader, day, slot, first).await? {
                    scan.found = Some(checkpoint);
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// The checkpoint of the write of `slot` on `day`, its first object
    /// `first`, if every part is there, opens, and decodes.
    async fn assembled(
        &self,
        reader: &mut Reader<'_>,
        day: u32,
        slot: u8,
        first: Opened,
    ) -> Result<Option<Checkpoint>, Error> {
        let parts = usize::from(first.parts);
        if parts == 0 || parts > MOST_PARTS {
            return Ok(None);
        }
        let mut opened = vec![first];
        for part in 1..parts {
            match reader.read(self, day, slot, part as u8).await? {
                Some(Some(next)) => opened.push(next),
                _ => return Ok(None),
            }
        }
        Ok(reassemble(opened)
            .ok()
            .filter(|c| c.network == self.network.name()))
    }

    /// Record the slots of today taken at `hub`, as writes given up, so
    /// that the wallet's next write there goes to a slot after them and no
    /// payment is wasted on an id taken: and none is made today there,
    /// where a write of the seed was made today.
    fn keep_slots_taken(
        &self,
        keys: &Keys,
        hub: &HubId,
        now: u64,
        slots: &[u8],
    ) -> Result<(), Error> {
        if slots.is_empty() {
            return Ok(());
        }
        let day = day_of(now);
        self.store.write(|tx| {
            writable(tx)?;
            for slot in slots {
                let object = keys.object(hub, day, *slot, 0);
                tx.execute(
                    "INSERT INTO writes
                        (object, hub, day, slot, part, parts, pay_key, created_at, retired)
                     VALUES (?1, ?2, ?3, ?4, 0, 1, ?5, ?6, 1) ON CONFLICT DO NOTHING",
                    params![
                        object,
                        hub.0,
                        day,
                        slot,
                        super::pay_key(&object),
                        super::secs(now)
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Take `checkpoint` into the wallet: its hubs, then in one
    /// transaction its notes and counters.
    async fn take_checkpoint(
        &self,
        checkpoint: &Checkpoint,
        reached: &[(HubId, String)],
        restored: &mut Restored,
    ) -> Result<(), Error> {
        let mut hubs: Vec<Option<(i64, Vec<Keyset>)>> = Vec::new();
        for state in &checkpoint.hubs {
            let taken = self.take_hub(state, reached, restored).await?;
            hubs.push(taken);
        }
        restored.hubs = hubs.iter().flatten().count();
        let mut keysets: Vec<Option<Keyset>> = Vec::new();
        for state in &checkpoint.keysets {
            let ours = hubs.get(state.hub as usize).and_then(Option::as_ref);
            let carried = Keyset::from_bytes(&state.bytes).ok();
            let same = carried.as_ref().and_then(|carried| {
                let (_, shown) = ours?;
                let at = shown.iter().find(|k| k.id() == carried.id())?;
                (at.to_bytes() == state.bytes).then(|| at.clone())
            });
            if same.is_none() && ours.is_some() {
                restored
                    .problems
                    .push("a keyset of the checkpoint that its hub does not show".into());
            }
            keysets.push(same);
        }
        let (taken, skipped) = self.store.write(|tx| {
            let (mut taken, mut skipped) = (0usize, 0usize);
            for note in &checkpoint.notes {
                let Some(Some(keyset)) = keysets.get(note.keyset as usize) else {
                    continue;
                };
                let Some((held, ephemeral, proposal, branch)) = rebuilt(keyset, note) else {
                    skipped += 1;
                    continue;
                };
                match insert_note(
                    tx,
                    keyset,
                    &held,
                    &proposal,
                    &ephemeral,
                    branch,
                    note.position,
                    note.known_to_hub,
                ) {
                    Ok(inserted) => {
                        taken += usize::from(inserted);
                        if note.owner.is_some() {
                            receive_owners::ensure(tx)?;
                        }
                        receive_owners::record_note(tx, &note.id, note.owner)?;
                    }
                    Err(Error::Reused) => skipped += 1,
                    Err(e) => return Err(e),
                }
            }
            for (state, taken) in checkpoint.hubs.iter().zip(&hubs) {
                if let Some((hub, _)) = taken {
                    tx.execute(
                        "UPDATE hubs SET inbox_after = ?2 WHERE id = ?1 AND inbox_after IS NULL",
                        params![hub, state.inbox_after.and_then(|v| i64::try_from(v).ok())],
                    )?;
                    if let Some(next) = state.deposit_next.and_then(|v| i64::try_from(v).ok()) {
                        tx.execute(
                            "UPDATE hubs SET deposit_next = MAX(COALESCE(deposit_next, 0), ?2)
                             WHERE id = ?1",
                            params![hub, next],
                        )?;
                    }
                }
            }
            receive_owners::raise_next(tx, checkpoint.owners_next)?;
            codes::restore(tx, &checkpoint.codes)?;
            Ok((taken, skipped))
        })?;
        restored.notes = taken;
        if skipped > 0 {
            restored
                .problems
                .push(format!("{skipped} notes of the checkpoint not taken"));
        }
        Ok(())
    }

    /// The hub `state` names, added (or only visited, if the checkpoint
    /// did not trust it) at the first URL that answers as that hub: its
    /// number and keysets. None, and reported, if no URL does.
    async fn take_hub(
        &self,
        state: &HubState,
        reached: &[(HubId, String)],
        restored: &mut Restored,
    ) -> Result<Option<(i64, Vec<Keyset>)>, Error> {
        let Ok(address) = Address::from_bytes(&state.address) else {
            restored
                .problems
                .push("a hub of the checkpoint with no address".into());
            return Ok(None);
        };
        let id = HubId::of(&address);
        let mut urls = state.urls.clone();
        urls.extend(
            reached
                .iter()
                .filter(|(hub, _)| *hub == id)
                .map(|(_, url)| url.clone()),
        );
        let mut last = None;
        for url in &urls {
            let url = match self.new_hub_url(url) {
                Ok(url) => url,
                Err(e) => {
                    last = Some(e.to_string());
                    continue;
                }
            };
            match self.info(&url).await {
                Ok(info) if info.address == address => {}
                Ok(_) => {
                    last = Some(format!("{url}: not the hub of the checkpoint"));
                    continue;
                }
                Err(e) => {
                    last = Some(format!("{url}: {e}"));
                    continue;
                }
            }
            let added = match state.trusted {
                true => self.add_hub(&url).await.map(drop),
                false => self.visit(&url, id).await.map(drop),
            };
            match added.and_then(|()| self.hub(&url)) {
                Ok((hub, _)) => return Ok(Some((hub, self.keysets(hub)?))),
                Err(e) => last = Some(format!("{url}: {e}")),
            }
        }
        let first = state.urls.first().cloned().unwrap_or_default();
        if let Some(why) = last {
            restored.problems.push(why);
        }
        restored.unreachable.push(first);
        Ok(None)
    }

    /// Bring the notes up to date with their hubs: checked until nothing
    /// more is asked, then the inboxes looked through. What fails is
    /// reported, the notes taken staying.
    async fn bring_up_to_date(&self, restored: &mut Restored) {
        for _ in 0..MOST_CHECKS {
            match self.check().await {
                Ok(checked) if checked.dropped == Msat::ZERO && checked.recovered == Msat::ZERO => {
                    break
                }
                Ok(_) => {}
                Err(e) => {
                    restored
                        .problems
                        .push(format!("the notes not checked against their hubs: {e}"));
                    break;
                }
            }
        }
        for _ in 0..MOST_LOOKS {
            match self.collect_inbox().await {
                Ok(inboxed) => {
                    for (url, why) in &inboxed.failed {
                        restored.problems.push(format!("{url}: inbox: {why}"));
                    }
                    if inboxed.received.is_empty() {
                        break;
                    }
                }
                Err(e) => {
                    restored
                        .problems
                        .push(format!("the inboxes not looked through: {e}"));
                    break;
                }
            }
        }
    }
}

impl Reader<'_> {
    /// The object of `part` of the write of `slot` on `day`: none if the
    /// hub keeps none under its id, some none if it keeps one that does not
    /// open as this wallet's, at this id.
    async fn read<T: Transport>(
        &mut self,
        wallet: &Wallet<T>,
        day: u32,
        slot: u8,
        part: u8,
    ) -> Result<Option<Option<Opened>>, Error> {
        if self.reads >= MOST_READS {
            return Err(Error::Invalid(format!(
                "no checkpoint within the {MOST_READS} objects a hub is asked"
            )));
        }
        self.reads += 1;
        let id = self.keys.object(&self.hub, day, slot, part);
        let stored: Result<Stored, Error> = wallet.get(self.url, &backups::path(&id)).await;
        match stored {
            Ok(stored) => Ok(Some(open(self.keys, &id, &stored.object.0).ok())),
            Err(Error::Refused { problem, .. }) if problem.code == Code::UnknownObject => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The note `state` holds, under `keyset`, with where it was made.
fn rebuilt(keyset: &Keyset, state: &super::NoteState) -> Option<(Note, Point, ProposalId, Branch)> {
    let message = Message::from_bytes(&state.id).ok()?;
    let blinding = ScalarBytes(state.blinding.as_slice().try_into().ok()?);
    let note = Note::from_compact_bytes(
        keyset,
        &message,
        Msat::from_msat(state.amount),
        &blinding,
        &state.issuance,
    )
    .ok()?;
    let ephemeral = Point(state.ephemeral.as_slice().try_into().ok()?);
    let proposal = ProposalId::from_bytes(state.proposal.as_slice().try_into().ok()?);
    let branch = match state.branch {
        0 => Branch::Pay,
        _ => Branch::Refund,
    };
    Some((note, ephemeral, proposal, branch))
}
