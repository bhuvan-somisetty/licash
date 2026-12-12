use rusqlite::{OptionalExtension, Transaction};

use crate::{bearers, exports, hub_url, Error, Transport, Wallet};

impl<T: Transport> Wallet<T> {
    /// Stop trusting a hub, preserving its keys and history. Apps keeping
    /// contracts must check those before calling this. Payments addressed
    /// to this hub will not be collected until it is added again.
    pub fn remove_hub(&self, url: &str) -> Result<(), Error> {
        let url = hub_url(url)?;
        let _codes = self.code_wallets.try_lock().map_err(|_| {
            Error::Invalid("extra codes are in use: try removing the hub again".into())
        })?;
        let codes = self.codes()?;
        self.store.write(|tx| {
            let hub = removable(tx, &url)?.ok_or_else(|| Error::UnknownHub(url.clone()))?;
            self.remove_code_hub(tx, &codes, &url)?;
            tx.execute("UPDATE hubs SET trusted = 0 WHERE id = ?1", [hub])?;
            Ok(())
        })
    }
}

pub(super) fn removable(tx: &Transaction<'_>, url: &str) -> Result<Option<i64>, Error> {
    let hub = tx.query_row(
        "SELECT h.id FROM hub_urls u JOIN hubs h ON u.hub = h.id WHERE u.url = ?1 AND h.trusted = 1",
        [url],
        |r| r.get::<_, i64>(0),
    ).optional()?;
    let Some(hub) = hub else { return Ok(None) };
    let thawed = exports::thawed_sql(tx, "?1")?;
    let busy: bool = tx.query_row(
        &format!("SELECT NOT ({thawed})
        OR EXISTS (SELECT 1 FROM notes n JOIN keysets k ON n.keyset = k.id
                   WHERE k.hub = ?1 AND n.spent_by IS NULL AND n.gone_at IS NULL)
        OR EXISTS (SELECT 1 FROM sends WHERE hub = ?1 AND done_at IS NULL AND abandoned IS NULL)
        OR EXISTS (SELECT 1 FROM deliveries d JOIN sends s ON s.id = d.send
                   WHERE s.hub = ?1 AND s.abandoned IS NULL AND d.kept_at IS NULL
                   AND d.acked_at IS NULL AND d.mailed_at IS NULL AND d.given_up_at IS NULL)
        OR EXISTS (SELECT 1 FROM locks WHERE hub = ?1 AND abandoned IS NULL
                   AND id NOT IN (SELECT id FROM lock_settlements))
        OR EXISTS (SELECT 1 FROM invoices WHERE hub = ?1 AND done_at IS NULL AND canceled IS NULL)
        OR EXISTS (SELECT 1 FROM deposits WHERE hub = ?1 AND done_at IS NULL AND canceled IS NULL)
        OR EXISTS (SELECT 1 FROM swaps WHERE ?1 IN (from_hub, to_hub) AND done_at IS NULL AND failed IS NULL)
        OR EXISTS (SELECT 1 FROM payouts WHERE from_hub = ?1 AND done_at IS NULL AND failed IS NULL)
        OR EXISTS (SELECT 1 FROM owed_tx_locks WHERE hub = ?1 AND settled IS NULL AND claimed_by IS NULL)
        OR EXISTS (SELECT 1 FROM owed_locks o WHERE o.hub = ?1 AND o.claimed_by IS NULL
                   AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.proposal = o.id AND n.branch = 0))"),
        [hub],
        |r| r.get(0),
    )?;
    if busy || bearers::needs_hub(tx, hub)? {
        return Err(Error::Invalid(
            "move any balance, finish pending payments and check for exported notes before removing this hub".into(),
        ));
    }
    Ok(Some(hub))
}
