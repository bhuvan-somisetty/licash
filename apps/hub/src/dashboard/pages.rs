//! The hub's records as the pages its operator reads.

use std::collections::HashSet;
use std::path::Path;

use licash::amount::Msat;
use licash_contracts::hub::{HubPhase, Summary};
use licash_dashboard::{
    grouped, Better, Card, Cell, Check, Column, Measure, Page, Panel, Ref, Report, Row, Table,
    Tone, Unit, Value,
};
use licash_hub::{Notice, Settled};

use super::{
    flows, levels, msat, of_sat, operator_flows, Records, CONTRACT, COUNTED, DOUBLE_SPEND, ISSUED,
    LOCK, PAID, PAID_OUT, RECENT, REFUNDED, TRANSFER,
};

const DAY: i64 = 86_400;

/// Blocks to a lock's expiry, or a contract's close, that call for a look.
const SOON: i64 = 6;
const CLOSING: i64 = 1_008;

/// What is true of the hub now, beside its series.
struct Now {
    tip: Option<i64>,
    /// The value of the notes outstanding, in millisatoshis: what the hub
    /// issued in public less what left.
    holders: i64,
    /// Notes issued and not retired.
    notes: u64,
    /// What left the ledger beyond all it issued, in millisatoshis.
    excess: i64,
    /// Signed and not closed as far as the chain scanned: an approximation,
    /// as F may never have confirmed.
    live: Vec<Summary>,
    under_way: usize,
}

impl Now {
    fn of(r: &Records) -> Self {
        let t = &r.totals;
        let left = t.fees.saturating_add(t.paid_out);
        let tip = r.tip.map(i64::from);
        let live = r
            .openings
            .iter()
            .filter(|o| o.signed && !o.abandoned)
            .filter(|o| match (&o.terms, tip) {
                (Some(t), Some(tip)) => i64::from(t.close) > tip,
                _ => true,
            })
            .cloned()
            .collect();
        Self {
            tip,
            holders: msat(t.issued.saturating_sub(left)),
            notes: t.notes_issued.saturating_sub(t.notes_retired),
            excess: msat(t.excess()),
            live,
            under_way: r
                .openings
                .iter()
                .filter(|o| !o.signed && !o.abandoned)
                .count(),
        }
    }

    fn collateral(&self) -> i64 {
        let terms = self.live.iter().filter_map(|o| o.terms.as_ref());
        terms.map(|t| t.graph as i64).sum()
    }

    fn protected(&self) -> i64 {
        let terms = self.live.iter().filter_map(|o| o.terms.as_ref());
        terms.map(|t| t.cap as i64).sum()
    }
}

pub(super) fn report(r: &Records, now: i64, service: Check, data: &Path) -> Report {
    let state = Now::of(r);
    let mut series = flows(r);
    series.extend(levels(r));
    let failures = failures(&series[2]);
    let mut checks = checks(r, &state, now, service);
    checks.push(payouts(r, data));
    // Where its records are; how far it follows the chain is its health's.
    let subtitle = data.display().to_string();
    let pages = vec![
        overview(&state, checks.clone(), recent(r, false)),
        payments(r, &state, failures),
        fees(),
        reserves(&state),
        contracts(r, &state),
        Page::new(
            "Health",
            vec![vec![Panel::Health(checks), Panel::Table(alerts(r))]],
        ),
    ];
    Report {
        title: "licash hub".into(),
        subtitle,
        now,
        since: r.created_at,
        series,
        pages,
    }
}

fn total(title: &str, of: Ref, better: Better) -> Card {
    Card::new(title, Value::of(of), better)
}

fn now_sat(title: &str, value: i64, detail: impl Into<String>) -> Card {
    Card::new(
        title,
        Value::now(Some(value), Unit::Sat, detail, Tone::Normal),
        Better::Neither,
    )
}

/// The payments made, of every kind, over those and the failed ones.
fn success() -> Value {
    Value::Ratio {
        num: vec![Ref::count("volume")],
        den: vec![Ref::count("volume"), Ref::count("failures")],
    }
}

fn collateral(state: &Now) -> Card {
    let (collateral, protected) = (state.collateral(), state.protected());
    let detail = match protected {
        0 => "no contract live".to_owned(),
        p => format!(
            "{:.0}x the {} sat it protects",
            collateral as f64 / p as f64,
            grouped(p)
        ),
    };
    now_sat("Collateral", collateral, detail)
}

fn protected(state: &Now) -> Card {
    let (protected, holders) = (state.protected(), state.holders.max(0) / 1_000);
    let detail = match holders {
        _ if protected == 0 => "no contract live".to_owned(),
        0 => "of no notes outstanding".to_owned(),
        h => format!(
            "{:.0}% of the holders' notes",
            100.0 * protected.min(h) as f64 / h as f64
        ),
    };
    now_sat("Protected", protected, detail)
}

fn overview(state: &Now, checks: Vec<Check>, recent: Table) -> Page {
    Page::new(
        "Overview",
        vec![
            vec![Panel::Cards(vec![
                total("Volume", Ref::sum("volume"), Better::Up),
                total("Payments", Ref::count("volume"), Better::Up),
                total("Fees", Ref::sum("fees"), Better::Up),
                Card::new("Success", success(), Better::Up),
                total("Notes outstanding", Ref::level("ecash"), Better::Neither),
                collateral(state),
            ])],
            // Fees and notes outstanding are charted on their own pages.
            vec![
                Panel::Health(checks),
                Panel::chart("Volume", "volume", Measure::Sum),
            ],
            vec![Panel::Table(recent)],
        ],
    )
}

fn fees() -> Page {
    Page::new(
        "Fees",
        vec![
            vec![Panel::Cards(vec![
                total("Fees", Ref::sum("fees"), Better::Up),
                total("Transfers", Ref::sum("fees").of(TRANSFER), Better::Up),
                total("Contracts", Ref::sum("fees").of(CONTRACT), Better::Up),
            ])],
            vec![
                Panel::chart("Fees by kind", "fees", Measure::Sum),
                Panel::breakdown(
                    "Fees by kind",
                    "fees",
                    vec![
                        Column::value("fees", Ref::sum("fees")),
                        Column::share("share", Ref::sum("fees")),
                        Column::change("change", Ref::sum("fees")),
                        Column::per_day("per day", Ref::sum("fees")),
                    ],
                ),
            ],
        ],
    )
}

fn notes(state: &Now) -> Card {
    Card::new(
        "Notes",
        Value::now(
            Some(state.notes as i64),
            Unit::Count,
            "issued and not retired",
            Tone::Normal,
        ),
        Better::Neither,
    )
}

/// What left the ledger beyond all it issued. For `operator`, none is not
/// called good: private spends cannot show value made outside the ledger.
fn excess(state: &Now, operator: bool) -> Card {
    let (tone, detail) = match (state.excess > 0, operator) {
        (true, _) => (Tone::Bad, "left beyond all issued"),
        (false, false) => (Tone::Good, "left beyond all issued"),
        (false, true) => (Tone::Normal, "none seen beyond all issued"),
    };
    Card::new(
        "Excess",
        Value::now(Some(state.excess), Unit::Msat, detail, tone),
        Better::Down,
    )
}

fn reserves(state: &Now) -> Page {
    let moved = |title: &str, kind: &str| total(title, Ref::sum("moved").of(kind), Better::Neither);
    Page::new(
        "Reserves",
        vec![
            vec![Panel::Cards(vec![
                total("Outstanding", Ref::level("ecash"), Better::Neither),
                notes(state),
                moved("Issued in public", ISSUED),
                moved("Fees counted", COUNTED),
                moved("Paid out", PAID_OUT),
                excess(state, false),
                collateral(state),
                protected(state),
            ])],
            vec![
                Panel::chart("Notes outstanding", "ecash", Measure::Level),
                Panel::breakdown(
                    "Value in public",
                    "moved",
                    vec![
                        Column::value("total", Ref::sum("moved")),
                        Column::share("share", Ref::sum("moved")),
                        Column::change("change", Ref::sum("moved")),
                        Column::per_day("per day", Ref::sum("moved")),
                    ],
                ),
            ],
        ],
    )
}

fn payments(r: &Records, state: &Now, failures: Table) -> Page {
    let count = |title: &str, kind: &str| total(title, Ref::count("volume").of(kind), Better::Up);
    Page::new(
        "Payments",
        vec![
            vec![Panel::Cards(vec![
                count("Transfers", TRANSFER),
                count("Locks", LOCK),
                total("Failed", Ref::count("failures"), Better::Down),
            ])],
            vec![
                Panel::chart("Payments", "volume", Measure::Count),
                Panel::breakdown(
                    "By kind",
                    "volume",
                    vec![
                        Column::value("volume", Ref::sum("volume")),
                        Column::value("count", Ref::count("volume")),
                        Column::share("share", Ref::sum("volume")),
                        Column::change("change", Ref::sum("volume")),
                        Column::per_day("per day", Ref::sum("volume")),
                    ],
                ),
            ],
            vec![
                Panel::Table(under_way(r, state, false)),
                Panel::breakdown(
                    "Failures by reason",
                    "failures",
                    vec![
                        Column::value("failed", Ref::count("failures")),
                        Column::value("amount", Ref::sum("failures")),
                        Column::change("change", Ref::count("failures")),
                    ],
                ),
            ],
            vec![Panel::Table(failures)],
        ],
    )
}

/// The cell of an amount the hub does not know: private to its holders.
fn private() -> Cell {
    Cell::Text("private".into())
}

/// The locks under way, the soonest to expire first.
fn under_way(r: &Records, state: &Now, operator: bool) -> Table {
    let mut rows: Vec<(i64, Row)> = Vec::new();
    for lock in r.locks.iter().filter(|l| l.settled_at.is_none()) {
        let left = state.tip.map(|tip| i64::from(lock.expiry) - tip);
        let tone = match left {
            Some(left) if left <= SOON => Tone::Warn,
            _ => Tone::Normal,
        };
        rows.push((
            left.unwrap_or(i64::MAX),
            Row::new(
                None,
                tone,
                vec![
                    Cell::Time(lock.created_at as i64),
                    Cell::Text(LOCK.into()),
                    lock.amount.map_or_else(
                        || if operator { private() } else { Cell::Empty },
                        |a| Cell::Msat(msat(a)),
                    ),
                    left.map_or(Cell::Empty, Cell::Blocks),
                    Cell::Text(
                        if operator {
                            "awaiting settlement"
                        } else {
                            "awaiting its preimage"
                        }
                        .into(),
                    ),
                ],
            ),
        ));
    }
    rows.sort_by_key(|(left, row)| (*left, std::cmp::Reverse(time(row))));
    Table::now(
        "Under way",
        &["since", "kind", "amount", "expires", "state"],
        rows.into_iter().map(|(_, row)| row).collect(),
        "nothing under way",
    )
}

fn time(row: &Row) -> i64 {
    match row.cells.first() {
        Some(Cell::Time(t)) => *t,
        _ => 0,
    }
}

/// Each failed payment, newest first, as its series has it.
fn failures(series: &licash_dashboard::Series) -> Table {
    let mut rows: Vec<Row> = series
        .facts
        .iter()
        .map(|f| {
            let reason = &series.labels[f.label as usize];
            Row::new(
                Some(f.at),
                Tone::Bad,
                vec![
                    Cell::Time(f.at),
                    Cell::Msat(f.value),
                    Cell::Text(reason.clone()),
                ],
            )
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.at));
    Table::in_range(
        "Failed payments",
        &["when", "amount", "reason"],
        rows,
        "no payment failed",
    )
}

fn contracts(r: &Records, state: &Now) -> Page {
    let live = state.live.len() as i64;
    let mocks = state.live.iter().filter(|o| o.mock).count();
    let detail = match (mocks, state.under_way) {
        (0, 0) => "signed, not closed".to_owned(),
        (0, n) => format!("{n} more under way"),
        (m, _) => format!("{m} under mock proofs: they protect nothing"),
    };
    let tone = if mocks > 0 { Tone::Warn } else { Tone::Normal };
    Page::new(
        "Contracts",
        vec![
            vec![Panel::Cards(vec![
                Card::new(
                    "Live",
                    Value::now(Some(live), Unit::Count, detail, tone),
                    Better::Neither,
                ),
                collateral(state),
                protected(state),
                total("Opening fees", Ref::sum("fees").of(CONTRACT), Better::Up),
                total("Signed", Ref::count("openings").of("signed"), Better::Up),
                total(
                    "Given up",
                    Ref::count("openings").of("given up"),
                    Better::Down,
                ),
            ])],
            vec![Panel::Table(openings(r, state, false))],
        ],
    )
}

/// The contracts opened, newest first; for `operator`, those closing
/// soonest first, then those under way, then those that closed.
fn openings(r: &Records, state: &Now, operator: bool) -> Table {
    let live: HashSet<[u8; 32]> = state.live.iter().map(|o| o.id).collect();
    let mut rows: Vec<((u8, i64), Row)> = Vec::new();
    for o in r.openings.iter().rev().filter(|o| !o.abandoned) {
        let left = match (&o.terms, state.tip) {
            (Some(t), Some(tip)) => Some(i64::from(t.close) - tip),
            _ => None,
        };
        let closing = left.is_some_and(|l| l <= CLOSING);
        let (what, tone, rank) = match (live.contains(&o.id), o.signed, operator) {
            (true, _, false) if closing => ("live, closing", Tone::Warn, 0),
            (true, _, false) => ("live", Tone::Good, 0),
            (true, _, true) if closing => ("signed, closes soon", Tone::Warn, 0),
            (true, _, true) => ("signed, unexpired", Tone::Normal, 0),
            (false, true, false) => ("closed", Tone::Muted, 2),
            (false, true, true) => ("signed, expired", Tone::Muted, 2),
            (false, false, _) => ("under way", Tone::Normal, 1),
        };
        let what = match (o.mock, o.phase) {
            (true, _) => format!("{what}, mock"),
            (false, Some(phase)) if !o.signed => format!("{what}, {phase:?}").to_lowercase(),
            _ => what.to_owned(),
        };
        let what = match o
            .terms
            .as_ref()
            .and_then(|t| licash_dashboard::fee_share(t.fee as i64, t.cap as i64))
        {
            Some(share) if operator => format!("{what}, price {share} of cap"),
            Some(share) => format!("{what}, cost {share} of cap"),
            None => what,
        };
        let sat = |v: Option<u64>| v.map_or(Cell::Empty, |v| Cell::Sat(v as i64));
        let t = o.terms.as_ref();
        let row = Row::new(
            None,
            tone,
            vec![
                Cell::Time(o.created_at as i64),
                Cell::Text(hex::encode(&o.id[..4])),
                Cell::Text(what),
                sat(t.map(|t| t.cap)),
                sat(t.map(|t| t.graph)),
                left.map_or(Cell::Empty, Cell::Blocks),
                sat(t.map(|t| t.fee)),
                Cell::Text(t.and_then(|t| t.funding).map_or(String::new(), |f| {
                    let f = f.to_string();
                    format!("{}…", &f[..12])
                })),
            ],
        );
        rows.push(((rank, left.unwrap_or(i64::MAX)), row));
    }
    if operator {
        rows.sort_by_key(|(key, _)| *key);
    }
    let columns: [&str; 8] = if operator {
        [
            "opened",
            "id",
            "state",
            "cap",
            "collateral",
            "closes",
            "price",
            "funding",
        ]
    } else {
        [
            "opened",
            "id",
            "state",
            "protects",
            "collateral",
            "closes",
            "fee",
            "funding",
        ]
    };
    Table::now(
        "Contracts",
        &columns,
        rows.into_iter().map(|(_, row)| row).collect(),
        "no contract opened",
    )
}

/// What the hub did, newest first, the latest [`RECENT`]: its ledger's
/// events, beside the contracts asked for, which the ledger does not see.
/// For `operator`, the amounts the hub does not know read private, and a
/// lock's wording holds for any of its kinds.
fn recent(r: &Records, operator: bool) -> Table {
    let mut rows: Vec<Row> = Vec::new();
    // In millisatoshis.
    let mut push = |at: i64, tone, kind: &str, event: &str, amount: Option<i64>, detail: String| {
        let amount = match amount {
            Some(amount) => Cell::Msat(amount),
            None if operator && (kind == TRANSFER || kind == LOCK) => private(),
            None => Cell::Empty,
        };
        rows.push(Row::new(
            Some(at),
            tone,
            vec![
                Cell::Time(at),
                Cell::Text(noun(kind).into()),
                Cell::Text(event.into()),
                amount,
                Cell::Text(detail),
            ],
        ));
    };
    for e in &r.events {
        let at = e.at as i64;
        match e.notice() {
            Some(Notice::Started { .. }) => {
                push(at, Tone::Muted, "hub", "started", None, "".into())
            }
            Some(Notice::Released { fee, .. }) => {
                push(
                    at,
                    Tone::Good,
                    TRANSFER,
                    "released",
                    None,
                    fees_of(fee, None),
                );
            }
            Some(Notice::Locked { amount, expiry, .. }) => {
                let wait = if operator {
                    "awaiting settlement"
                } else {
                    "awaiting its preimage"
                };
                let detail = format!("{wait}, expires at block {expiry}");
                push(at, Tone::Normal, LOCK, "locked", amount.map(msat), detail);
            }
            Some(Notice::Settled {
                amount,
                fee,
                branch,
                ..
            }) => {
                let (tone, event) = match branch {
                    Settled::Pay if operator => (Tone::Good, "paid"),
                    Settled::Pay => (Tone::Good, "settled"),
                    Settled::Refund => (Tone::Warn, "refunded"),
                };
                push(
                    at,
                    tone,
                    LOCK,
                    event,
                    amount.map(msat),
                    fees_of(fee, amount),
                );
            }
            Some(Notice::Activated {
                height, refunded, ..
            }) => {
                let secret = if operator { "secret" } else { "preimage" };
                let (tone, detail) = match refunded {
                    false => (
                        Tone::Normal,
                        format!("{secret} on Bitcoin at block {height}"),
                    ),
                    true => (
                        Tone::Bad,
                        format!("after its refund, at block {height}: both branches owed"),
                    ),
                };
                push(at, tone, LOCK, "activated", None, detail);
            }
            Some(Notice::Reorg { height }) => {
                let detail = format!("at block {height}: the scan stopped");
                push(at, Tone::Bad, "hub", "reorganized", None, detail);
            }
            Some(Notice::DoubleSpend { proposal, .. }) => {
                let detail = format!("proposal {}…", &proposal[..12.min(proposal.len())]);
                push(at, Tone::Bad, "hub", "double spend", None, detail);
            }
            Some(Notice::Alert { message }) => push(at, Tone::Warn, "hub", "alert", None, message),
            // Of a newer hub.
            _ => {
                let event = e.kind.replace('_', " ");
                push(at, Tone::Muted, "hub", &event, None, String::new());
            }
        }
    }
    for o in &r.openings {
        let id = hex::encode(&o.id[..4]);
        let t = o.terms.as_ref();
        let price = if operator { "price" } else { "fee" };
        let state = match (o.signed, o.abandoned, t.map_or(0, |t| t.fee)) {
            (true, _, 0) => "signed".to_owned(),
            (true, _, fee) => format!(
                "signed, {price} {} of cap",
                licash_dashboard::fee(fee as i64, t.map_or(0, |t| t.cap) as i64)
            ),
            (false, true, _) => "given up".to_owned(),
            (false, false, _) => "under way".to_owned(),
        };
        let mock = if o.mock { ", mock" } else { "" };
        let (at, cap) = (o.created_at as i64, t.map(|t| of_sat(t.cap)));
        // A cap is not an amount moved: for `operator` it reads in the detail.
        let (amount, cap_note) = match cap {
            Some(cap) if operator => (
                None,
                format!(", cap {}", licash_dashboard::amount(cap, Unit::Msat)),
            ),
            cap => (cap, String::new()),
        };
        push(
            at,
            Tone::Normal,
            CONTRACT,
            "opened",
            amount,
            format!("{id} {state}{mock}{cap_note}"),
        );
        if o.abandoned {
            let at = o.updated_at as i64;
            push(at, Tone::Muted, CONTRACT, "given up", amount, id);
        }
    }
    // Newest first: of one second, the last recorded.
    rows.reverse();
    rows.sort_by_key(|row| std::cmp::Reverse(row.at));
    rows.truncate(RECENT);
    Table::in_range(
        "Recent events",
        &["when", "kind", "event", "amount", "detail"],
        rows,
        "nothing happened",
    )
}

/// A kind of payment, as one event of it reads.
fn noun(kind: &str) -> &str {
    match kind {
        TRANSFER => "transfer",
        LOCK => "lock",
        CONTRACT => "contract",
        kind => kind,
    }
}

/// The hub's fee, if any, beside what it was of if the hub knows it.
fn fees_of(fee: Msat, amount: Option<Msat>) -> String {
    match (fee.is_zero(), amount) {
        (true, _) => String::new(),
        (false, Some(amount)) => format!(
            "fee {} of input",
            licash_dashboard::msat_fee(msat(fee), msat(amount))
        ),
        (false, None) => format!("fee {}", licash_dashboard::amount(msat(fee), Unit::Msat)),
    }
}

/// What the hub alerted of, newest first.
fn alerts(r: &Records) -> Table {
    let mut rows: Vec<Row> = Vec::new();
    for e in &r.events {
        let at = e.at as i64;
        let (tone, text) = match e.notice() {
            Some(Notice::Alert { message }) => (Tone::Warn, message),
            Some(Notice::DoubleSpend { proposal, .. }) => (
                Tone::Bad,
                format!(
                    "double spend: proposal {}…",
                    &proposal[..12.min(proposal.len())]
                ),
            ),
            Some(Notice::Reorg { height }) => (
                Tone::Bad,
                format!("reorganized at block {height}: the scan stopped"),
            ),
            Some(Notice::Activated {
                height,
                refunded: true,
                ..
            }) => (
                Tone::Bad,
                format!("a refunded lock activated at block {height}: both branches owed"),
            ),
            Some(Notice::Started { .. }) => (Tone::Muted, "started".to_owned()),
            _ => continue,
        };
        rows.push(Row::new(
            Some(at),
            tone,
            vec![Cell::Time(at), Cell::Text(text)],
        ));
    }
    rows.reverse();
    Table::in_range("Alerts", &["when", "what"], rows, "no alert")
}

/// Whether the hub's payments out are paused, as `data` keeps it
/// ([`crate::payouts`]), and the value the ledger let out beyond all it
/// issued.
fn payouts(r: &Records, data: &Path) -> Check {
    let beyond = r.totals.excess();
    let paused = match crate::payouts::kept(data) {
        Ok(Some(kept)) => kept.paused,
        Ok(None) if beyond.is_zero() => {
            return Check::new("Payouts", Tone::Muted, "not watched yet");
        }
        Ok(None) => None,
        Err(_) => Some("payouts.json does not read".into()),
    };
    match (paused, beyond) {
        (Some(why), _) => Check::new(
            "Payouts",
            Tone::Bad,
            format!("Value made outside the ledger, payouts watch paused: {why}"),
        ),
        (None, n) if n.is_zero() => {
            Check::new("Payouts", Tone::Good, "no more left than was issued")
        }
        (None, n) => Check::new(
            "Payouts",
            Tone::Warn,
            format!("{n} left beyond all issued, taken as known"),
        ),
    }
}

fn checks(r: &Records, state: &Now, now: i64, service: Check) -> Vec<Check> {
    let mut checks = vec![service];
    let last = |kind: &str| {
        r.events
            .iter()
            .rev()
            .find(|e| e.kind == kind)
            .map(|e| e.at as i64)
    };
    checks.push(match (state.tip, last("reorg")) {
        (_, Some(reorg)) if last("started").is_none_or(|s| s < reorg) => Check::new(
            "Chain",
            Tone::Bad,
            "reorganized below a checkpoint: the scan stopped",
        ),
        (None, _) => Check::new("Chain", Tone::Warn, "following no chain: locks are refused"),
        (Some(tip), _) => Check::new("Chain", Tone::Good, format!("scanned to block {tip}")),
    });
    let open: Vec<_> = r.locks.iter().filter(|l| l.settled_at.is_none()).collect();
    let soon = open
        .iter()
        .filter(|l| {
            state
                .tip
                .is_some_and(|tip| i64::from(l.expiry) - tip <= SOON)
        })
        .count();
    checks.push(match soon {
        0 => Check::new("Locks", Tone::Good, format!("{} open", open.len())),
        n => Check::new(
            "Locks",
            Tone::Warn,
            format!("{n} of {} open expire within {SOON} blocks", open.len()),
        ),
    });
    let closing = state
        .live
        .iter()
        .filter_map(|o| o.terms.as_ref())
        .filter(|t| {
            state
                .tip
                .is_some_and(|tip| i64::from(t.close) - tip <= CLOSING)
        })
        .count();
    checks.push(
        match (state.live.len(), state.live.iter().any(|o| o.mock), closing) {
            (0, _, _) => Check::new("Contracts", Tone::Muted, "none live"),
            (_, true, _) => Check::new(
                "Contracts",
                Tone::Warn,
                "under mock proofs: they protect nothing",
            ),
            (n, _, 0) => Check::new("Contracts", Tone::Good, format!("{n} live")),
            (n, _, c) => Check::new(
                "Contracts",
                Tone::Warn,
                format!("{c} of {n} close within {CLOSING} blocks"),
            ),
        },
    );
    let recent = r
        .events
        .iter()
        .filter(|e| e.kind == "alert" && now - (e.at as i64) < DAY)
        .count();
    checks.push(match recent {
        0 => Check::new("Alerts", Tone::Good, "none in the last day"),
        n => Check::new("Alerts", Tone::Warn, format!("{n} in the last day")),
    });
    let doubles = r.events.iter().filter(|e| e.kind == "double_spend").count();
    checks.push(match doubles {
        0 => Check::new("Double spends", Tone::Good, "none"),
        n => Check::new(
            "Double spends",
            Tone::Bad,
            format!("{n} signed: see the alerts"),
        ),
    });
    checks
}

/// The hub's records as its operator reads them in the terminal: the same
/// records and helpers as [`report`], paged by what an operator asks of
/// them, and worded for what the hub does not know: private amounts,
/// estimates of what is signed and unexpired, ledger fees apart from the
/// prices of signed contracts.
pub(super) fn terminal(
    r: &Records,
    now: i64,
    service: Check,
    data: &Path,
    network: &str,
) -> Report {
    let state = Now::of(r);
    let mut series = operator_flows(r);
    series.extend(levels(r));
    let mut checks = checks(r, &state, now, service);
    if let Some(c) = checks.iter_mut().find(|c| c.name == "Contracts") {
        *c = contracts_check(&state);
    }
    let mut paid = payouts(r, data);
    if paid.tone == Tone::Good {
        paid.tone = Tone::Muted;
        paid.detail = "none seen beyond all issued; private amounts are not audited".into();
    }
    checks.push(paid);
    let pages = vec![
        terminal_overview(&state, checks.clone(), recent(r, true)),
        terminal_activity(r, &state),
        terminal_revenue(r),
        terminal_ledger(&state),
        terminal_contracts(r, &state),
        Page::new(
            "Health",
            vec![vec![Panel::Health(checks)], vec![Panel::Table(alerts(r))]],
        ),
    ];
    Report {
        title: "licash hub".into(),
        subtitle: format!("{} · {network}", data.display()),
        now,
        since: r.created_at,
        series,
        pages,
    }
}

fn short(proposal: &str) -> String {
    format!("{}…", proposal.chars().take(12).collect::<String>())
}

/// What the signed and unexpired contracts are: an estimate, of what the
/// chain scanned says, not of what F's confirmations say.
fn contracts_check(state: &Now) -> Check {
    let closing = state
        .live
        .iter()
        .filter_map(|o| o.terms.as_ref())
        .filter(|t| {
            state
                .tip
                .is_some_and(|tip| i64::from(t.close) - tip <= CLOSING)
        })
        .count();
    match (state.live.len(), state.live.iter().any(|o| o.mock), closing) {
        (0, _, _) => Check::new("Contracts", Tone::Muted, "none signed and unexpired"),
        (_, true, _) => Check::new(
            "Contracts",
            Tone::Warn,
            "under mock proofs: they protect nothing",
        ),
        (n, _, 0) => Check::new(
            "Contracts",
            Tone::Normal,
            format!("{n} signed, unexpired (estimate)"),
        ),
        (n, _, c) => Check::new(
            "Contracts",
            Tone::Warn,
            format!("{c} of {n} close within {CLOSING} blocks (estimate)"),
        ),
    }
}

/// The hub's value in notes outstanding: what it issued in public less
/// what left, as its ledger sees it.
fn outstanding(state: &Now) -> Card {
    let (tone, detail) = match state.excess {
        0 => (
            Tone::Normal,
            format!("{} notes; public ledger only", state.notes),
        ),
        excess => (
            Tone::Bad,
            format!(
                "{} excess: see Ledger",
                licash_dashboard::amount(excess, Unit::Msat)
            ),
        ),
    };
    Card::new(
        "Outstanding now",
        Value::now(Some(state.holders), Unit::Msat, detail, tone),
        Better::Neither,
    )
}

/// The signed contracts not closed as far as the chain scanned.
fn unexpired(state: &Now) -> Card {
    let scan = match state.tip {
        Some(tip) => format!("estimate at block {tip}"),
        None => "estimate: no chain scanned".to_owned(),
    };
    let mocks = state.live.iter().filter(|o| o.mock).count();
    let (tone, detail) = match (mocks, state.tip) {
        (0, Some(_)) => (Tone::Normal, scan),
        (0, None) => (Tone::Warn, scan),
        (m, _) => (Tone::Warn, format!("{scan}; {m} mock")),
    };
    Card::new(
        "Contracts est.",
        Value::now(Some(state.live.len() as i64), Unit::Count, detail, tone),
        Better::Neither,
    )
}

fn terminal_overview(state: &Now, checks: Vec<Check>, recent: Table) -> Page {
    Page::new(
        "Overview",
        vec![
            vec![Panel::Cards(vec![
                total("Activity", Ref::count("activity"), Better::Neither),
                total("Ledger fees", Ref::sum("fees"), Better::Up),
                outstanding(state),
                unexpired(state),
            ])],
            vec![
                Panel::Health(checks),
                Panel::chart("Activity", "activity", Measure::Count),
            ],
            vec![Panel::Table(recent)],
        ],
    )
}

/// Transfers, paid locks, refunds and double spends, counted apart.
fn terminal_activity(r: &Records, state: &Now) -> Page {
    let count =
        |title: &str, label: &str, better| total(title, Ref::count("activity").of(label), better);
    let all = Ref::count("activity");
    Page::new(
        "Activity",
        vec![
            vec![Panel::Cards(vec![
                count("Transfers", TRANSFER, Better::Up),
                count("Paid locks", PAID, Better::Up),
                count("Refunds", REFUNDED, Better::Down),
                count("Double spends", DOUBLE_SPEND, Better::Down),
            ])],
            vec![Panel::breakdown(
                "By kind",
                "activity",
                vec![
                    Column::value("count", all.clone()),
                    Column::share("share", all.clone()),
                    Column::change("change", all.clone()),
                    Column::per_day("per day", all),
                ],
            )],
            vec![Panel::Table(under_way(r, state, true))],
            vec![Panel::Table(exceptions(r))],
        ],
    )
}

/// Each refunded lock and double spend, newest first.
fn exceptions(r: &Records) -> Table {
    let mut rows: Vec<Row> = Vec::new();
    for e in &r.events {
        let at = e.at as i64;
        let (tone, what, amount, proposal) = match e.notice() {
            Some(Notice::Settled {
                proposal,
                amount,
                branch: Settled::Refund,
                ..
            }) => (
                Tone::Warn,
                "refund",
                amount.map_or_else(private, |a| Cell::Msat(msat(a))),
                proposal,
            ),
            Some(Notice::DoubleSpend { proposal, .. }) => {
                (Tone::Bad, "double spend", private(), proposal)
            }
            _ => continue,
        };
        rows.push(Row::new(
            Some(at),
            tone,
            vec![
                Cell::Time(at),
                Cell::Text(what.into()),
                amount,
                Cell::Text(short(&proposal)),
            ],
        ));
    }
    rows.reverse();
    Table::in_range(
        "Refunds and double spends",
        &["when", "event", "amount", "proposal"],
        rows,
        "none",
    )
}

/// What the ledger counted of fees, apart from what signed contracts
/// priced: those are agreed, and not necessarily collected.
fn terminal_revenue(r: &Records) -> Page {
    let kind = |title: &str, label: &str| total(title, Ref::sum("fees").of(label), Better::Up);
    Page::new(
        "Revenue",
        vec![
            vec![Panel::Cards(vec![
                total("Ledger fees", Ref::sum("fees"), Better::Up),
                kind("Transfer fees", TRANSFER),
                kind("Lock fees", LOCK),
                total("Signed prices", Ref::sum("prices"), Better::Up),
            ])],
            vec![
                Panel::chart("Ledger fees by kind", "fees", Measure::Sum),
                Panel::breakdown(
                    "Ledger fees by kind",
                    "fees",
                    vec![
                        Column::value("fees", Ref::sum("fees")),
                        Column::share("share", Ref::sum("fees")),
                        Column::change("change", Ref::sum("fees")),
                        Column::per_day("per day", Ref::sum("fees")),
                    ],
                ),
            ],
            vec![Panel::Table(signed_prices(r))],
        ],
    )
}

/// The contracts the hub signed and the price each agreed, newest first.
fn signed_prices(r: &Records) -> Table {
    let mut rows: Vec<Row> = Vec::new();
    for o in r.openings.iter().rev().filter(|o| o.signed) {
        let Some(t) = &o.terms else { continue };
        let at = o.created_at as i64;
        rows.push(Row::new(
            Some(at),
            Tone::Normal,
            vec![
                Cell::Time(at),
                Cell::Text(hex::encode(&o.id[..4])),
                Cell::Sat(t.fee as i64),
                Cell::Sat(t.cap as i64),
            ],
        ));
    }
    Table::in_range(
        "Signed contract prices, not necessarily realized",
        &["opened", "id", "price", "cap"],
        rows,
        "no contract signed",
    )
}

fn terminal_ledger(state: &Now) -> Page {
    let moved = |title: &str, kind: &str| total(title, Ref::sum("moved").of(kind), Better::Neither);
    Page::new(
        "Ledger",
        vec![
            vec![Panel::Cards(vec![
                moved("Issued in public", ISSUED),
                moved("Fees counted", COUNTED),
                moved("Paid out", PAID_OUT),
                excess(state, true),
            ])],
            vec![
                Panel::chart("Outstanding, public ledger only", "ecash", Measure::Level),
                Panel::breakdown(
                    "Value in public",
                    "moved",
                    vec![
                        Column::value("total", Ref::sum("moved")),
                        Column::share("share", Ref::sum("moved")),
                        Column::change("change", Ref::sum("moved")),
                        Column::per_day("per day", Ref::sum("moved")),
                    ],
                ),
            ],
            vec![Panel::Cards(vec![outstanding(state), notes(state)])],
        ],
    )
}

fn terminal_contracts(r: &Records, state: &Now) -> Page {
    let (cap, collateral) = (state.protected(), state.collateral());
    let known = state.live.iter().filter(|o| o.terms.is_some()).count();
    let cap_detail = match state.live.len() {
        0 => "none signed and unexpired".to_owned(),
        n => format!("terms read for {known} of {n}"),
    };
    let collateral_detail = match cap {
        0 => "of those with terms read".to_owned(),
        cap => format!("{:.1}x the known cap", collateral as f64 / cap as f64),
    };
    let count = Ref::count("openings");
    Page::new(
        "Contracts",
        vec![
            vec![Panel::Cards(vec![
                unexpired(state),
                now_sat("Known total cap", cap, cap_detail),
                now_sat("Collateral", collateral, collateral_detail),
                Card::new(
                    "Under way",
                    Value::now(
                        Some(state.under_way as i64),
                        Unit::Count,
                        "not yet signed",
                        Tone::Normal,
                    ),
                    Better::Neither,
                ),
            ])],
            vec![
                Panel::Table(stages(r)),
                Panel::breakdown(
                    "Signed and given up",
                    "openings",
                    vec![
                        Column::value("count", count.clone()),
                        Column::change("change", count),
                    ],
                ),
            ],
            vec![Panel::Table(openings(r, state, true))],
        ],
    )
}

/// How far each opening not given up went, then those given up.
fn stages(r: &Records) -> Table {
    let mut rows: Vec<Row> = Vec::new();
    if !r.openings.is_empty() {
        let reached = |phase: Option<HubPhase>| {
            let open = r.openings.iter().filter(|o| !o.abandoned);
            open.filter(|o| o.phase == phase).count() as i64
        };
        let mut push = |name: String, n: i64| {
            let tone = if n == 0 { Tone::Muted } else { Tone::Normal };
            rows.push(Row::new(None, tone, vec![Cell::Text(name), Cell::Int(n)]));
        };
        for phase in HubPhase::ALL {
            push(format!("{phase:?}").to_lowercase(), reached(Some(phase)));
        }
        if reached(None) > 0 {
            push("unknown".into(), reached(None));
        }
        let given_up = r.openings.iter().filter(|o| o.abandoned).count();
        push("given up".into(), given_up as i64);
    }
    Table::now(
        "Opening stages",
        &["stage", "openings"],
        rows,
        "no contract opened",
    )
}
