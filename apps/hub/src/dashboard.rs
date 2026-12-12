//! The hub's dashboard (`licash-hub dashboard`): what its files in its
//! data directory recorded, read only, beside the running hub or without
//! it, into a [`Report`] for its operator. History comes from the records
//! themselves: the ledger's movements of public value and events, and the
//! openings. Nothing is written anywhere.

mod pages;

use std::path::Path;

use anyhow::{Context as _, Result};
use licash::amount::Msat;
use licash_contracts::hub::Summary;
use licash_dashboard::{Probe, Report, Series, Unit};
use licash_hub::{Event, Ledger, LockRecord, Movement, MovementKind, Notice, Settled, Totals};

/// The kinds of payment, as the dashboard labels them.
const TRANSFER: &str = "transfers";
const LOCK: &str = "locks";
const CONTRACT: &str = "contracts";

/// The kinds of activity the terminal dashboard counts apart, beside
/// [`TRANSFER`].
const PAID: &str = "paid locks";
const REFUNDED: &str = "refunds";
const DOUBLE_SPEND: &str = "double spends";

/// The most events the overview lists.
const RECENT: usize = 100;

/// Everything the hub's files say, read at one moment each.
struct Records {
    created_at: i64,
    tip: Option<u32>,
    /// What the ledger knows of value, in public: its notes' amounts are
    /// hidden from it.
    movements: Vec<Movement>,
    totals: Totals,
    locks: Vec<LockRecord>,
    events: Vec<Event>,
    openings: Vec<Summary>,
}

/// The hub's dashboard of its data directory `data` as of now, its service
/// asked by `probe`.
pub fn report(data: &Path, probe: Option<&Probe>) -> Result<Report> {
    let records = read(data)?;
    let service = probe.map_or_else(licash_dashboard::unasked, Probe::check);
    Ok(pages::report(&records, now(), service, data))
}

/// The hub's dashboard for its operator's terminal, of its data directory
/// `data` on `network` as of now, its service asked by `probe`. It reads
/// the same records as [`report`] into pages worded for what a hub does
/// not know: private amounts, and estimates of the contracts signed and
/// unexpired.
pub fn terminal_report(data: &Path, probe: Option<&Probe>, network: &str) -> Result<Report> {
    let records = read(data)?;
    let service = probe.map_or_else(licash_dashboard::unasked, Probe::check);
    Ok(pages::terminal(&records, now(), service, data, network))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

fn read(data: &Path) -> Result<Records> {
    let ledger = Ledger::open(&data.join("hub.sqlite")).context("read the hub")?;
    let mut events = Vec::new();
    loop {
        let after = events.last().map_or(0, |e: &Event| e.seq);
        let page = ledger.events(after, 10_000)?;
        if page.is_empty() {
            break;
        }
        events.extend(page);
    }
    Ok(Records {
        created_at: ledger.created_at()? as i64,
        tip: ledger.tip()?,
        movements: ledger.movements()?,
        totals: ledger.totals()?,
        locks: ledger.locks()?,
        events,
        openings: licash_contracts::hub::openings(data).context("read the openings")?,
    })
}

/// `amount` as the dashboard counts millisatoshis.
fn msat(amount: Msat) -> i64 {
    i64::try_from(amount.msat()).unwrap_or(i64::MAX)
}

/// `sat` as the dashboard counts millisatoshis.
fn of_sat(sat: u64) -> i64 {
    msat(Msat::from_sat(sat).unwrap_or(Msat::MAX))
}

/// The series of what the hub's records say happened, of millisatoshis.
fn flows(r: &Records) -> Vec<Series> {
    let mut volume = Series::flow("volume", "Volume", Unit::Msat);
    let mut fees = Series::flow("fees", "Fees", Unit::Msat);
    let mut failures = Series::flow("failures", "Failed payments", Unit::Msat);
    let mut openings = Series::flow("openings", "Openings", Unit::Count);
    for kind in [TRANSFER, LOCK] {
        volume.label(kind);
        fees.label(kind);
    }
    for e in &r.events {
        let at = e.at as i64;
        match e.notice() {
            Some(Notice::Released { fee, .. }) => {
                // What moved is hidden from the hub: counted, not summed.
                volume.add(at, TRANSFER, 0);
                fees.add(at, TRANSFER, msat(fee));
            }
            Some(Notice::Settled {
                amount,
                fee,
                branch,
                ..
            }) => {
                match branch {
                    Settled::Pay => volume.add(at, LOCK, amount.map_or(0, msat)),
                    Settled::Refund => failures.add(at, "lock refunded", amount.map_or(0, msat)),
                }
                fees.add(at, LOCK, msat(fee));
            }
            Some(Notice::DoubleSpend { .. }) => failures.add(at, "double spend", 0),
            _ => {}
        }
    }
    for o in &r.openings {
        if o.signed {
            openings.add(o.created_at as i64, "signed", 1);
            if let Some(terms) = &o.terms {
                fees.add(o.created_at as i64, CONTRACT, of_sat(terms.fee));
            }
        } else if o.abandoned {
            openings.add(o.updated_at as i64, "given up", 1);
        }
    }
    vec![volume, fees, failures, openings]
}

/// The series of what the hub's records say happened, for the terminal's
/// pages: payments counted by kind and never summed (what moved is hidden
/// from the hub), the ledger's fees apart from the prices of the contracts
/// it signed, which are agreed and not necessarily collected, dated by the
/// opening.
fn operator_flows(r: &Records) -> Vec<Series> {
    let mut activity = Series::flow("activity", "Activity", Unit::Count);
    let mut fees = Series::flow("fees", "Ledger fees", Unit::Msat);
    let mut prices = Series::flow("prices", "Signed contract prices", Unit::Msat);
    let mut openings = Series::flow("openings", "Openings", Unit::Count);
    for kind in [TRANSFER, PAID, REFUNDED, DOUBLE_SPEND] {
        activity.label(kind);
    }
    for kind in [TRANSFER, LOCK] {
        fees.label(kind);
    }
    prices.label("signed");
    for kind in ["signed", "given up"] {
        openings.label(kind);
    }
    for e in &r.events {
        let at = e.at as i64;
        match e.notice() {
            Some(Notice::Released { fee, .. }) => {
                activity.add(at, TRANSFER, 1);
                fees.add(at, TRANSFER, msat(fee));
            }
            Some(Notice::Settled { fee, branch, .. }) => {
                match branch {
                    Settled::Pay => activity.add(at, PAID, 1),
                    Settled::Refund => activity.add(at, REFUNDED, 1),
                }
                fees.add(at, LOCK, msat(fee));
            }
            Some(Notice::DoubleSpend { .. }) => activity.add(at, DOUBLE_SPEND, 1),
            _ => {}
        }
    }
    for o in &r.openings {
        if o.signed {
            openings.add(o.created_at as i64, "signed", 1);
            if let Some(terms) = &o.terms {
                prices.add(o.created_at as i64, "signed", of_sat(terms.fee));
            }
        } else if o.abandoned {
            openings.add(o.updated_at as i64, "given up", 1);
        }
    }
    vec![activity, fees, prices, openings]
}

/// The series of levels the hub's records moved: the value of its notes
/// outstanding, which is what it issued in public less what left, and what
/// moved by kind.
fn levels(r: &Records) -> Vec<Series> {
    let mut ecash = Series::level("ecash", "Notes outstanding", Unit::Msat);
    let mut moved = Series::flow("moved", "Value in public", Unit::Msat);
    ecash.label(NOTES);
    for kind in [ISSUED, COUNTED, PAID_OUT] {
        moved.label(kind);
    }
    for m in &r.movements {
        let (label, sign) = match m.kind {
            MovementKind::Issued => (ISSUED, 1),
            MovementKind::Fee => (COUNTED, -1),
            MovementKind::PaidOut => (PAID_OUT, -1),
        };
        ecash.add(m.at as i64, NOTES, sign * msat(m.amount));
        moved.add(m.at as i64, label, msat(m.amount));
    }
    vec![ecash, moved]
}

/// The labels of the value in public, and of the notes it backs.
const NOTES: &str = "notes";
const ISSUED: &str = "issued in public";
const COUNTED: &str = "fees";
const PAID_OUT: &str = "paid out";

#[cfg(test)]
mod tests {
    use licash_dashboard::Tone;

    use super::*;

    fn event(seq: u64, at: u64, notice: Notice) -> Event {
        Event {
            seq,
            at,
            kind: notice.kind().into(),
            data: serde_json::to_value(&notice).unwrap(),
        }
    }

    /// A row's cells but its time, as text: amounts in sat.
    fn texts(row: &licash_dashboard::Row) -> Vec<String> {
        use licash_dashboard::Cell;
        let text = |c: &Cell| match c {
            Cell::Text(s) => s.clone(),
            Cell::Sat(v) | Cell::Int(v) | Cell::Time(v) | Cell::Blocks(v) => v.to_string(),
            Cell::Msat(v) if v % 1_000 == 0 => (v / 1_000).to_string(),
            Cell::Msat(v) => (*v as f64 / 1_000.0).to_string(),
            Cell::Empty => String::new(),
        };
        row.cells.iter().skip(1).map(text).collect()
    }

    fn recent(r: &Records, now: i64) -> licash_dashboard::Table {
        let report = pages::report(r, now, licash_dashboard::unasked(), Path::new("hub"));
        if std::env::var_os("DASHBOARD_SCREEN").is_some() {
            for page in 0..report.pages.len() {
                for (width, height) in [(80, 30), (140, 44)] {
                    println!("HUB page {page} {width}x{height}");
                    licash_dashboard::testing::screen(&report, page, width, height);
                }
            }
        }
        let overview = &report.pages[0];
        match &overview.rows.last().unwrap()[..] {
            [licash_dashboard::Panel::Table(t)] if t.title == "Recent events" => t.clone(),
            _ => panic!("no recent events below the overview"),
        }
    }

    #[test]
    fn the_empty_hub_renders_every_page_at_terminal_sizes() {
        let dir = tempfile::tempdir().unwrap();
        licash_hub::Hub::init(&dir.path().join("seed"), &dir.path().join("hub.sqlite")).unwrap();
        let report = super::report(dir.path(), None).unwrap();
        for page in 0..report.pages.len() {
            for (width, height) in [(80, 30), (140, 44)] {
                let screen = licash_dashboard::testing::screen(&report, page, width, height);
                assert!(screen.contains("q quit"), "{screen}");
                assert!(screen.contains("? help"), "{screen}");
            }
        }
    }

    #[test]
    fn recent_events_read_what_each_lock_paid_for_newest_first() {
        const NOW: u64 = 1_800_000_000;
        let (pay, plain) = ([1; 32], [2; 32]);
        let proposal = |id: [u8; 32]| hex::encode(id);
        let events = vec![
            event(1, NOW - 600, Notice::Started { boot: "b".into() }),
            event(
                2,
                NOW - 500,
                Notice::Released {
                    proposal: proposal([9; 32]),
                    fee: Msat::sats(1),
                },
            ),
            event(
                3,
                NOW - 400,
                Notice::Locked {
                    proposal: proposal(pay),
                    amount: Some(Msat::sats(22)),
                    fee: Msat::sats(0),
                    expiry: 900,
                    own: false,
                },
            ),
            event(
                5,
                NOW - 300,
                Notice::Settled {
                    proposal: proposal(pay),
                    amount: Some(Msat::sats(22)),
                    fee: Msat::sats(2),
                    branch: Settled::Pay,
                },
            ),
            event(
                6,
                NOW - 200,
                Notice::Locked {
                    proposal: proposal(plain),
                    amount: Some(Msat::sats(50)),
                    fee: Msat::sats(1),
                    expiry: 950,
                    own: false,
                },
            ),
            // Of one second, the last recorded first.
            event(
                7,
                NOW - 200,
                Notice::Settled {
                    proposal: proposal(plain),
                    amount: Some(Msat::sats(50)),
                    fee: Msat::sats(1),
                    branch: Settled::Refund,
                },
            ),
            event(
                8,
                NOW - 100,
                Notice::Alert {
                    message: "low on collateral".into(),
                },
            ),
            // Of a newer hub.
            Event {
                seq: 9,
                at: NOW - 50,
                kind: "key_rotated".into(),
                data: serde_json::json!({"kind": "key_rotated"}),
            },
        ];
        let records = Records {
            created_at: (NOW - 1_000) as i64,
            tip: Some(800),
            movements: vec![],
            totals: Totals::default(),
            locks: vec![],
            events,
            // Given up short of the hub's signatures.
            openings: vec![Summary {
                id: [7; 32],
                phase: None,
                mock: false,
                signed: false,
                abandoned: true,
                created_at: NOW - 700,
                updated_at: NOW - 150,
                terms: None,
            }],
        };

        let table = recent(&records, NOW as i64);
        assert!(table.in_range);
        let rows: Vec<_> = table
            .rows
            .iter()
            .map(|r| (r.at.unwrap(), r.tone, texts(r).join(" | ")))
            .collect();
        let now = NOW as i64;
        assert_eq!(
            rows,
            [
                (now - 50, Tone::Muted, "hub | key rotated |  | "),
                (now - 100, Tone::Warn, "hub | alert |  | low on collateral"),
                (now - 150, Tone::Muted, "contract | given up |  | 07070707"),
                (
                    now - 200,
                    Tone::Warn,
                    "lock | refunded | 50 | fee 1 sat (2.0%) of input"
                ),
                (
                    now - 200,
                    Tone::Normal,
                    "lock | locked | 50 | awaiting its preimage, expires at block 950"
                ),
                (
                    now - 300,
                    Tone::Good,
                    "lock | settled | 22 | fee 2 sat (9.1%) of input"
                ),
                (
                    now - 400,
                    Tone::Normal,
                    "lock | locked | 22 | awaiting its preimage, expires at block 900"
                ),
                (now - 500, Tone::Good, "transfer | released |  | fee 1 sat"),
                (now - 600, Tone::Muted, "hub | started |  | "),
                (
                    now - 700,
                    Tone::Normal,
                    "contract | opened |  | 07070707 given up"
                ),
            ]
            .map(|(at, tone, text)| (at, tone, text.to_owned()))
        );
    }

    #[test]
    fn the_reserves_read_the_value_the_ledger_knows_in_public() {
        let at = 1_800_000_000;
        let movement = |kind, sat| Movement {
            at,
            kind,
            amount: Msat::sats(sat),
        };
        let records = Records {
            created_at: at as i64 - 1_000,
            tip: None,
            movements: vec![
                movement(MovementKind::Issued, 100),
                movement(MovementKind::Fee, 1),
                movement(MovementKind::PaidOut, 120),
            ],
            totals: Totals {
                issued: Msat::sats(100),
                fees: Msat::sats(1),
                paid_out: Msat::sats(120),
                notes_issued: 3,
                notes_retired: 1,
            },
            locks: vec![],
            events: vec![],
            openings: vec![],
        };
        let report = pages::report(
            &records,
            at as i64,
            licash_dashboard::unasked(),
            Path::new("hub"),
        );
        let titles: Vec<_> = report.pages.iter().map(|p| p.title.as_str()).collect();
        assert!(titles.contains(&"Reserves") && !titles.contains(&"Privacy"));
        let reserves = report.pages.iter().find(|p| p.title == "Reserves");
        let shown = format!("{:?}", reserves.unwrap().rows);
        // 21 sat left beyond all issued, 2 notes outstanding.
        assert!(
            shown.contains("Excess") && shown.contains("21000"),
            "{shown}"
        );
        assert!(shown.contains("Some(2)"), "{shown}");
    }

    #[test]
    fn recent_events_are_the_latest_only() {
        let events = (1..=RECENT as u64 + 5)
            .map(|seq| {
                let message = format!("alert {seq}");
                event(seq, 1_000 + seq, Notice::Alert { message })
            })
            .collect();
        let records = Records {
            created_at: 0,
            tip: None,
            movements: vec![],
            totals: Totals::default(),
            locks: vec![],
            events,
            openings: vec![],
        };
        let table = recent(&records, 2_000);
        assert_eq!(table.rows.len(), RECENT);
        assert_eq!(table.rows[0].at, Some(1_000 + RECENT as i64 + 5));
        assert_eq!(table.rows[RECENT - 1].at, Some(1_006));
    }

    mod terminal {
        use licash_contracts::hub::{HubPhase, Terms};
        use licash_dashboard::{Card, Cell, Panel, Report, Table, Value};

        use super::*;

        const NOW: u64 = 1_800_000_000;

        fn hex32(byte: u8) -> String {
            hex::encode([byte; 32])
        }

        fn terms(cap: u64, close: u32, fee: u64) -> Terms {
            Terms {
                cap,
                close,
                fee,
                reserve: 0,
                graph: cap * 3,
                funding: None,
            }
        }

        fn opening(
            id: u8,
            signed: bool,
            abandoned: bool,
            phase: HubPhase,
            terms: Option<Terms>,
        ) -> Summary {
            Summary {
                id: [id; 32],
                phase: Some(phase),
                mock: false,
                signed,
                abandoned,
                created_at: NOW - 5_000 + u64::from(id),
                updated_at: NOW - 100,
                terms,
            }
        }

        fn lock(id: u8, amount: Option<Msat>, expiry: u32) -> LockRecord {
            LockRecord {
                id: [id; 32],
                amount,
                own: false,
                expiry,
                created_at: NOW - 600,
                paid: None,
                settled_at: None,
            }
        }

        /// A hub at block 800 that moved two transfers, a paid lock, a
        /// refunded one and a double spend, with five openings.
        fn populated() -> Records {
            let sat = Msat::sats;
            let notice = |seq, ago, notice| event(seq, NOW - ago, notice);
            let locked = |id, amount, expiry| Notice::Locked {
                proposal: hex32(id),
                amount,
                fee: sat(0),
                expiry,
                own: false,
            };
            let events = vec![
                notice(1, 4_000, Notice::Started { boot: "b".into() }),
                notice(
                    2,
                    3_000,
                    Notice::Released {
                        proposal: hex32(9),
                        fee: sat(1),
                    },
                ),
                notice(
                    3,
                    2_900,
                    Notice::Released {
                        proposal: hex32(8),
                        fee: sat(2),
                    },
                ),
                notice(4, 2_800, locked(1, Some(sat(22)), 900)),
                notice(
                    5,
                    2_700,
                    Notice::Settled {
                        proposal: hex32(1),
                        amount: Some(sat(22)),
                        fee: sat(2),
                        branch: Settled::Pay,
                    },
                ),
                notice(6, 2_600, locked(2, None, 803)),
                notice(
                    7,
                    2_500,
                    Notice::Settled {
                        proposal: hex32(2),
                        amount: None,
                        fee: sat(1),
                        branch: Settled::Refund,
                    },
                ),
                notice(
                    8,
                    2_000,
                    Notice::DoubleSpend {
                        proposal: hex32(3),
                        spent_by: hex32(4),
                    },
                ),
                notice(
                    9,
                    1_000,
                    Notice::Alert {
                        message: "low on collateral".into(),
                    },
                ),
            ];
            let movement = |kind, amount| Movement {
                at: NOW - 3_000,
                kind,
                amount,
            };
            Records {
                created_at: (NOW - 10_000) as i64,
                tip: Some(800),
                movements: vec![
                    movement(MovementKind::Issued, sat(100)),
                    movement(MovementKind::Fee, sat(3)),
                    movement(MovementKind::PaidOut, sat(40)),
                ],
                totals: Totals {
                    issued: sat(100),
                    fees: sat(3),
                    paid_out: sat(40),
                    notes_issued: 5,
                    notes_retired: 2,
                },
                locks: vec![lock(5, None, 900), lock(6, Some(sat(7)), 803)],
                events,
                openings: vec![
                    opening(
                        1,
                        true,
                        false,
                        HubPhase::Funded,
                        Some(terms(1_000, 2_000, 20)),
                    ),
                    opening(
                        2,
                        true,
                        false,
                        HubPhase::Funded,
                        Some(terms(500, 1_100, 10)),
                    ),
                    opening(3, true, false, HubPhase::Funded, Some(terms(300, 790, 6))),
                    opening(4, false, false, HubPhase::Offered, None),
                    opening(5, false, true, HubPhase::Chosen, None),
                ],
            }
        }

        fn terminal(r: &Records) -> Report {
            pages::terminal(
                r,
                NOW as i64,
                licash_dashboard::unasked(),
                Path::new("hub"),
                "regtest",
            )
        }

        fn panels(report: &Report) -> impl Iterator<Item = &Panel> {
            let rows = report.pages.iter().flat_map(|p| p.rows.iter());
            rows.flat_map(|row| row.iter())
        }

        fn card<'a>(report: &'a Report, title: &str) -> &'a Card {
            let cards = panels(report).filter_map(|p| match p {
                Panel::Cards(cards) => Some(cards),
                _ => None,
            });
            cards
                .flatten()
                .find(|c| c.title == title)
                .unwrap_or_else(|| panic!("no card {title}"))
        }

        fn now_value(card: &Card) -> (Option<i64>, Tone, &str) {
            match &card.value {
                Value::Now {
                    value,
                    tone,
                    detail,
                    ..
                } => (*value, *tone, detail.as_str()),
                other => panic!("{} is not a value now: {other:?}", card.title),
            }
        }

        fn table<'a>(report: &'a Report, title: &str) -> &'a Table {
            let mut tables = panels(report).filter_map(|p| match p {
                Panel::Table(t) => Some(t),
                _ => None,
            });
            tables
                .find(|t| t.title == title)
                .unwrap_or_else(|| panic!("no table {title}"))
        }

        fn counted(report: &Report, series: &str, label: &str) -> usize {
            let s = report.series.iter().find(|s| s.id == series).unwrap();
            let at = s.labels.iter().position(|l| l == label).unwrap() as u32;
            s.facts.iter().filter(|f| f.label == at).count()
        }

        fn summed(report: &Report, series: &str) -> i64 {
            let s = report.series.iter().find(|s| s.id == series).unwrap();
            s.facts.iter().map(|f| f.value).sum()
        }

        #[test]
        fn the_terminal_pages_are_the_operators_tabs_in_a_bounded_layout() {
            let report = terminal(&populated());
            let titles: Vec<_> = report.pages.iter().map(|p| p.title.as_str()).collect();
            assert_eq!(
                titles,
                [
                    "Overview",
                    "Activity",
                    "Revenue",
                    "Ledger",
                    "Contracts",
                    "Health"
                ]
            );
            assert_eq!(report.subtitle, "hub · regtest");

            let overview = &report.pages[0];
            let cards: Vec<_> = match &overview.rows[0][..] {
                [Panel::Cards(cards)] => cards.iter().map(|c| c.title.as_str()).collect(),
                other => panic!("{other:?}"),
            };
            assert_eq!(
                cards,
                [
                    "Activity",
                    "Ledger fees",
                    "Outstanding now",
                    "Contracts est."
                ]
            );
            assert!(matches!(
                &overview.rows[1][..],
                [Panel::Health(_), Panel::Chart { series, .. }] if series == "activity"
            ));
            assert!(matches!(
                &overview.rows[2][..],
                [Panel::Table(t)] if t.title == "Recent events"
            ));
            assert_eq!(overview.rows.len(), 3);

            for page in &report.pages[1..5] {
                assert!(page.rows.len() <= 4, "{}", page.title);
                let charts = page.rows.iter().flatten();
                let charts = charts.filter(|p| matches!(p, Panel::Chart { .. }));
                assert!(charts.count() <= 1, "{}", page.title);
                for row in &page.rows {
                    if let [Panel::Cards(cards)] = &row[..] {
                        assert!(cards.len() <= 4, "{}", page.title);
                    }
                }
            }

            let shown = format!("{:?}", report.pages);
            for hidden in ["Success", "Volume", "Protected", "% of the holders"] {
                assert!(!shown.contains(hidden), "{hidden}");
            }
        }

        #[test]
        fn activity_counts_each_kind_apart_and_sums_no_hidden_value() {
            let report = terminal(&populated());
            for (label, n) in [
                ("transfers", 2),
                ("paid locks", 1),
                ("refunds", 1),
                ("double spends", 1),
            ] {
                assert_eq!(counted(&report, "activity", label), n, "{label}");
            }
            assert!(report.series.iter().all(|s| s.id != "volume"));
            // Each count is of events: no value rides on them but their number.
            assert_eq!(summed(&report, "activity"), 5);
            // The ledger's fees: 1 + 2 on transfers, 2 + 1 on locks.
            assert_eq!(summed(&report, "fees"), 6_000);
            // The prices of the three contracts signed, in a series of their own.
            assert_eq!(summed(&report, "prices"), 36_000);
            let fees = report.series.iter().find(|s| s.id == "fees").unwrap();
            assert_eq!(fees.labels, ["transfers", "locks"]);
            assert_eq!(counted(&report, "openings", "signed"), 3);
            assert_eq!(counted(&report, "openings", "given up"), 1);
        }

        #[test]
        fn the_recent_events_label_private_amounts_and_word_locks_alike() {
            let report = terminal(&populated());
            let recent = table(&report, "Recent events");
            let rows: Vec<_> = recent.rows.iter().map(|r| texts(r).join(" | ")).collect();
            let has = |text: &str| rows.iter().any(|r| r == text);
            assert!(
                has("transfer | released | private | fee 1 sat"),
                "{rows:#?}"
            );
            assert!(
                has("lock | locked | private | awaiting settlement, expires at block 803"),
                "{rows:#?}"
            );
            assert!(
                has("lock | paid | 22 | fee 2 sat (9.1%) of input"),
                "{rows:#?}"
            );
            assert!(has("lock | refunded | private | fee 1 sat"), "{rows:#?}");
            assert!(rows.iter().all(|r| !r.contains("preimage")), "{rows:#?}");
            // A contract's cap is not an amount moved.
            let contract = rows.iter().find(|r| r.contains("01010101")).unwrap();
            assert!(contract.starts_with("contract | opened |  | "), "{rows:#?}");
            assert!(
                contract.contains("signed, price 20 sat (2.0%) of cap"),
                "{rows:#?}"
            );
            assert!(contract.ends_with(", cap 1,000 sat"), "{rows:#?}");

            let json = pages::report(
                &populated(),
                NOW as i64,
                licash_dashboard::unasked(),
                Path::new("hub"),
            );
            let shown = format!("{:?}", json.pages[0]);
            assert!(shown.contains("awaiting its preimage"), "kept for JSON");
        }

        #[test]
        fn open_locks_come_by_expiry_and_refunds_and_double_spends_are_listed() {
            let report = terminal(&populated());
            let open = table(&report, "Under way");
            let rows: Vec<_> = open.rows.iter().map(|r| texts(r).join(" | ")).collect();
            assert_eq!(
                rows,
                [
                    "locks | 7 | 3 | awaiting settlement",
                    "locks | private | 100 | awaiting settlement"
                ]
            );
            assert_eq!(open.rows[0].tone, Tone::Warn);

            let exceptions = table(&report, "Refunds and double spends");
            let rows: Vec<_> = exceptions
                .rows
                .iter()
                .map(|r| (r.tone, texts(r).join(" | ")))
                .collect();
            assert_eq!(
                rows,
                [
                    (
                        Tone::Bad,
                        "double spend | private | 030303030303…".to_owned()
                    ),
                    (Tone::Warn, "refund | private | 020202020202…".to_owned()),
                ]
            );
        }

        #[test]
        fn revenue_separates_ledger_fees_from_signed_prices() {
            let report = terminal(&populated());
            let revenue = &report.pages[2];
            assert!(matches!(
                &revenue.rows[0][..],
                [Panel::Cards(c)] if c.iter().map(|c| c.title.as_str()).collect::<Vec<_>>()
                    == ["Ledger fees", "Transfer fees", "Lock fees", "Signed prices"]
            ));
            let prices = table(&report, "Signed contract prices, not necessarily realized");
            let rows: Vec<_> = prices.rows.iter().map(|r| texts(r).join(" | ")).collect();
            assert_eq!(
                rows,
                [
                    "03030303 | 6 | 300",
                    "02020202 | 10 | 500",
                    "01010101 | 20 | 1000"
                ]
            );
        }

        #[test]
        fn contracts_come_by_expiry_with_cap_collateral_and_stages() {
            let report = terminal(&populated());
            let sat = |title| now_value(card(&report, title)).0;
            assert_eq!(sat("Contracts est."), Some(2));
            assert_eq!(sat("Known total cap"), Some(1_500));
            assert_eq!(sat("Collateral"), Some(4_500));
            assert_eq!(sat("Under way"), Some(1));
            let (_, _, detail) = now_value(card(&report, "Contracts est."));
            assert_eq!(detail, "estimate at block 800");
            let (_, _, detail) = now_value(card(&report, "Collateral"));
            assert_eq!(detail, "3.0x the known cap");

            let contracts = table(&report, "Contracts");
            let states: Vec<_> = contracts
                .rows
                .iter()
                .map(|r| (r.tone, texts(r)[1].clone()))
                .collect();
            assert_eq!(
                states,
                [
                    (
                        Tone::Warn,
                        "signed, closes soon, price 2.0% of cap".to_owned()
                    ),
                    (
                        Tone::Normal,
                        "signed, unexpired, price 2.0% of cap".to_owned()
                    ),
                    (Tone::Normal, "under way, offered".to_owned()),
                    (Tone::Muted, "signed, expired, price 2.0% of cap".to_owned()),
                ]
            );

            let stages = table(&report, "Opening stages");
            let counts: Vec<_> = stages
                .rows
                .iter()
                .map(|r| match &r.cells[..] {
                    [Cell::Text(stage), Cell::Int(n)] => format!("{stage} {n}"),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(
                counts,
                [
                    "termed 0",
                    "chosen 0",
                    "offered 1",
                    "consented 0",
                    "signed 0",
                    "funded 3",
                    "given up 1"
                ]
            );
        }

        #[test]
        fn the_ledger_surfaces_an_accounting_excess() {
            let mut records = populated();
            records.totals.fees = Msat::sats(10);
            records.totals.paid_out = Msat::sats(120);
            let report = terminal(&records);
            let (excess, tone, _) = now_value(card(&report, "Excess"));
            assert_eq!((excess, tone), (Some(30_000), Tone::Bad));
            let (_, tone, detail) = now_value(card(&report, "Outstanding now"));
            assert_eq!(tone, Tone::Bad);
            assert!(detail.contains("30 sat excess"), "{detail}");

            let report = terminal(&populated());
            let (excess, tone, _) = now_value(card(&report, "Excess"));
            assert_eq!((excess, tone), (Some(0), Tone::Normal));
            let (outstanding, _, _) = now_value(card(&report, "Outstanding now"));
            assert_eq!(outstanding, Some(57_000));
        }

        #[test]
        fn contracts_are_estimates_when_no_chain_was_scanned() {
            let mut records = populated();
            records.tip = None;
            let report = terminal(&records);
            let (live, tone, detail) = now_value(card(&report, "Contracts est."));
            assert_eq!(live, Some(3));
            assert_eq!(tone, Tone::Warn);
            assert_eq!(detail, "estimate: no chain scanned");
        }

        #[test]
        fn the_json_report_keeps_its_pages_series_and_wording() {
            let json = pages::report(
                &populated(),
                NOW as i64,
                licash_dashboard::unasked(),
                Path::new("hub"),
            );
            let titles: Vec<_> = json.pages.iter().map(|p| p.title.as_str()).collect();
            assert_eq!(
                titles,
                [
                    "Overview",
                    "Payments",
                    "Fees",
                    "Reserves",
                    "Contracts",
                    "Health"
                ]
            );
            let ids: Vec<_> = json.series.iter().map(|s| s.id.as_str()).collect();
            assert_eq!(
                ids,
                ["volume", "fees", "failures", "openings", "ecash", "moved"]
            );
            let fees = json.series.iter().find(|s| s.id == "fees").unwrap();
            assert_eq!(fees.labels, ["transfers", "locks", "contracts"]);
        }

        #[test]
        fn the_empty_hub_renders_every_terminal_page() {
            let dir = tempfile::tempdir().unwrap();
            licash_hub::Hub::init(&dir.path().join("seed"), &dir.path().join("hub.sqlite"))
                .unwrap();
            let report = super::super::terminal_report(dir.path(), None, "regtest").unwrap();
            assert!(
                report.subtitle.ends_with(" · regtest"),
                "{}",
                report.subtitle
            );
            for page in 0..report.pages.len() {
                for (width, height) in [(80, 30), (140, 44)] {
                    let screen = licash_dashboard::testing::screen(&report, page, width, height);
                    assert!(screen.contains("q quit"), "{screen}");
                }
            }
        }

        /// Run with `--nocapture` to read the populated hub's terminal.
        #[test]
        fn the_terminal_preview_of_a_populated_hub() {
            let report = terminal(&populated());
            for (index, page) in report.pages.iter().enumerate() {
                for (width, height) in [(80, 30), (140, 44)] {
                    let screen = licash_dashboard::testing::screen(&report, index, width, height);
                    eprintln!("HUB TERMINAL {} {width}x{height}\n{screen}", page.title);
                    assert!(screen.contains("q quit"), "{screen}");
                }
            }
            let overview = licash_dashboard::testing::screen(&report, 0, 140, 44);
            for text in ["Outstanding now", "Contracts est.", "estimate"] {
                assert!(overview.contains(text), "{text}\n{overview}");
            }
        }
    }
}
