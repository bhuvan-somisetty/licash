//! A hub's backups in memory, kept by the rules of the hub service
//! (apps/hub/src/backups.rs): an object of one size under an id, paid for by
//! a spend beyond its fee, each spend paying once, at a clock the test sets.

use std::collections::{HashMap, HashSet};

use licash_api::{
    backups::{self, Kept, Payment, Put, Stored, Terms, OBJECT},
    Code, Hex, Problem,
};
use licash_hub::Hub;
use licash_wallet::Msat;

/// An object kept.
pub struct Object {
    pub body: Vec<u8>,
    pub expires_at: i64,
    /// What the spend that wrote it paid beyond its fee.
    #[allow(dead_code)]
    pub paid: Msat,
}

/// The objects a hub keeps, and the spends that paid for them.
#[derive(Default)]
pub struct Backups {
    pub terms: Option<Terms>,
    pub now: i64,
    pub objects: HashMap<[u8; 32], Object>,
    used: HashSet<[u8; 32]>,
    pub writes: usize,
    /// The next write is lost: before the hub sees it, or after it is kept.
    pub lose: Option<Lost>,
    /// Ids whose writes are refused as invalid, nothing released.
    #[allow(dead_code)]
    pub refuse: HashSet<[u8; 32]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    Request,
    Answer,
}

impl Backups {
    pub fn read(&self, id: &[u8; 32]) -> Result<Vec<u8>, Problem> {
        match self.objects.get(id).filter(|o| o.expires_at > self.now) {
            Some(object) => Ok(serde_json::to_vec(&Stored {
                object: Hex(object.body.clone()),
                kept_until: object.expires_at,
            })
            .unwrap()),
            None => Err(Problem::new(Code::UnknownObject, "no such object")),
        }
    }

    pub fn write(&mut self, hub: &Hub, id: &[u8; 32], body: &[u8]) -> Result<Vec<u8>, Problem> {
        let terms = self
            .terms
            .ok_or_else(|| Problem::invalid("no such route"))?;
        if self.refuse.contains(id) {
            return Err(Problem::invalid("this id is not written here"));
        }
        let put: Put = serde_json::from_slice(body).map_err(|e| Problem::invalid(e.to_string()))?;
        let object = put.object()?.to_vec();
        let Payment::Spend(release) = &put.payment;
        let (signed, witness) = release.decode(|id| hub.keyset(id))?;
        let paid = hub
            .paid_beyond_fee(signed.proposal())
            .map_err(|e| Problem::new(Code::Unavailable, e.to_string()))?;
        if paid < terms.price {
            return Err(Problem::new(Code::Unpaid, "the spend pays too little"));
        }
        let proposal = *signed.proposal().id().as_bytes();
        let now = self.now;
        self.objects.retain(|_, o| o.expires_at > now);
        let held = self.objects.get(id).map(|o| o.body == object);
        if held == Some(false) {
            return Err(Problem::new(Code::Taken, "the id holds another object"));
        }
        if self.used.contains(&proposal) {
            return match self.objects.get(id) {
                Some(o) => Ok(serde_json::to_vec(&Kept {
                    kept_until: o.expires_at,
                })
                .unwrap()),
                None => Err(Problem::new(Code::Taken, "the spend paid for another")),
            };
        }
        hub.release(&signed, &witness)
            .map_err(|e| Problem::invalid(e.to_string()))?;
        self.used.insert(proposal);
        let expires_at = now + terms.kept_for;
        self.writes += 1;
        self.objects.insert(
            *id,
            Object {
                body: object,
                expires_at,
                paid,
            },
        );
        Ok(serde_json::to_vec(&Kept {
            kept_until: expires_at,
        })
        .unwrap())
    }

    #[allow(dead_code)]
    /// An object put there by someone else, as another install of a seed
    /// would.
    pub fn plant(&mut self, id: [u8; 32], body: Vec<u8>) {
        assert_eq!(body.len(), OBJECT);
        let expires_at = self.now + 1_000_000;
        self.objects.insert(
            id,
            Object {
                body,
                expires_at,
                paid: Msat::ZERO,
            },
        );
    }
}

/// The id a path names.
pub fn id_of(path: &str) -> Result<[u8; 32], Problem> {
    backups::id(path.trim_start_matches("/v1/backups/"))
}
