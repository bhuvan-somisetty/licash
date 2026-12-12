//! One table or breakdown row opened in full: every cell with its column's
//! name, amounts and times exact, long text wrapped and scrolled.
//!
//! A [`Detail`] is a snapshot taken when the operator opens the row, so a
//! refresh of the report cannot swap what they are reading.

use std::cell::Cell as Shared;

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};
use ratatui::Frame;

use crate::app::Ui;
use crate::format;
use crate::page::{Cell, Tone};
use crate::series::Unit;
use crate::style::{self, DIM, FOCUS};
use crate::view::{BreakdownView, Number, PanelView, TableView, View};

const LABEL_MAX: usize = 22;

/// A row's cells, each with the name of its column.
#[derive(Debug)]
pub struct Detail {
    title: String,
    /// The row's place among its list's rows, from one.
    position: Option<(usize, usize)>,
    tone: Tone,
    fields: Vec<(String, String)>,
    /// What shows instead of fields when the list had no row.
    empty: String,
    scroll: usize,
    shown: Shared<Shown>,
}

/// What the last drawing showed, for the keys to clamp against.
#[derive(Clone, Copy, Debug, Default)]
struct Shown {
    max_scroll: usize,
    height: usize,
}

impl Detail {
    /// The row at `offset` (the first visible, clamped to the last) of the
    /// `focus`th list of `page`; none when the page has no list.
    pub(crate) fn open(view: &View, page: usize, focus: usize, offset: usize) -> Option<Self> {
        let panel = view
            .pages
            .get(page)?
            .rows
            .iter()
            .flatten()
            .filter(|p| matches!(p, PanelView::Table(_) | PanelView::Breakdown(_)))
            .nth(focus)?;
        Some(match panel {
            PanelView::Table(t) => Self::table(t, view.now, offset),
            PanelView::Breakdown(b) => Self::breakdown(b, offset),
            _ => return None,
        })
    }

    fn blank(title: &str, empty: &str) -> Self {
        Self {
            title: title.into(),
            position: None,
            tone: Tone::Normal,
            fields: Vec::new(),
            empty: empty.into(),
            scroll: 0,
            shown: Shared::default(),
        }
    }

    fn table(t: &TableView, now: i64, offset: usize) -> Self {
        let Some(last) = t.rows.len().checked_sub(1) else {
            return Self::blank(&t.title, &t.empty);
        };
        let at = offset.min(last);
        let row = &t.rows[at];
        let mut fields: Vec<(String, String)> = row
            .cells
            .iter()
            .enumerate()
            .map(|(i, cell)| {
                let label = match t.columns.get(i).filter(|c| !c.is_empty()) {
                    Some(c) => c.clone(),
                    None => format!("Field {}", i + 1),
                };
                (label, cell_text(cell, now))
            })
            .collect();
        if let Some(when) = row.at {
            let text = datetime(when, now);
            if !fields.iter().any(|(_, v)| *v == text) {
                fields.push(("At".into(), text));
            }
        }
        Self {
            position: Some((at + 1, t.rows.len())),
            tone: row.tone,
            fields,
            ..Self::blank(&t.title, &t.empty)
        }
    }

    fn breakdown(b: &BreakdownView, offset: usize) -> Self {
        let Some(last) = b.rows.len().checked_sub(1) else {
            return Self::blank(&b.title, "Nothing in this range");
        };
        let at = offset.min(last);
        let row = &b.rows[at];
        let mut fields = vec![("Label".to_owned(), row.label.clone())];
        for (i, number) in row.cells.iter().enumerate() {
            let label = match b.columns.get(i).filter(|c| !c.is_empty()) {
                Some(c) => c.clone(),
                None => format!("Field {}", i + 2),
            };
            fields.push((label, number_text(number)));
        }
        Self {
            position: Some((at + 1, b.rows.len())),
            fields,
            ..Self::blank(&b.title, "")
        }
    }

    /// Scrolls by `by` lines, to no further than the text goes as last drawn.
    pub(crate) fn scroll(&mut self, by: isize) {
        let max = self.shown.get().max_scroll;
        self.scroll = (self.scroll.min(max) as isize)
            .saturating_add(by)
            .clamp(0, max as isize) as usize;
    }

    /// Scrolls by the height last drawn, less one line of overlap.
    pub(crate) fn scroll_page(&mut self, down: bool) {
        let page = self.shown.get().height.saturating_sub(1).max(1) as isize;
        self.scroll(if down { page } else { -page });
    }
}

/// A cell's text in full: amounts exact, a time to the second.
fn cell_text(cell: &Cell, now: i64) -> String {
    match cell {
        Cell::Time(at) => datetime(*at, now),
        Cell::Empty => "–".into(),
        Cell::Text(s) if s.trim().is_empty() => "–".into(),
        other => crate::view::cell_text(other, now),
    }
}

/// `2026-11-15 13:00:00 UTC (5m ago)`; the age is left out where it would
/// only repeat the date.
fn datetime(at: i64, now: i64) -> String {
    let secs = at.rem_euclid(86_400);
    let exact = format!(
        "{} {:02}:{:02}:{:02} UTC",
        format::date(at),
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    );
    let age = format::when(at, now);
    if age == format::date(at) {
        exact
    } else {
        format!("{exact} ({age})")
    }
}

fn number_text(n: &Number) -> String {
    match *n {
        Number::Value(v, unit) => format::amount(v, unit),
        Number::PerDay(v, unit) => {
            let (v, suffix) = match unit {
                Unit::Msat => (v / 1_000.0, " sat"),
                Unit::Sat => (v, " sat"),
                Unit::Count => (v, ""),
                Unit::Blocks => (v, " blocks"),
            };
            format!("{}{suffix} a day", decimal(v))
        }
        Number::Share(None) => "–".into(),
        Number::Share(Some(s)) => format::percent(s),
        Number::Change(c, v) => format::change(c, v),
        Number::Days(None) => "not falling".into(),
        Number::Days(Some(d)) => format::days(d),
    }
}

/// `v` grouped to up to three decimals: `1,234.5`.
fn decimal(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    let milli = (v * 1_000.0).round() as i64;
    let sign = if milli < 0 && milli > -1_000 { "-" } else { "" };
    let rest = (milli % 1_000).unsigned_abs();
    if rest == 0 {
        format!("{sign}{}", format::grouped(milli / 1_000))
    } else {
        let decimals = format!("{rest:03}");
        format!(
            "{sign}{}.{}",
            format::grouped(milli / 1_000),
            decimals.trim_end_matches('0')
        )
    }
}

/// The row in `area`, labeled, wrapped to its width, scrolled.
pub(crate) fn draw(f: &mut Frame, area: Rect, ui: &Ui) {
    let Some(d) = &ui.detail else {
        return;
    };
    let mut title = format::fit(&d.title, (area.width as usize).saturating_sub(4));
    if let Some((at, of)) = d.position {
        title = format!("{title} · {at}/{of}");
    }
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(FOCUS))
        .title(Span::styled(format!(" {title} "), Style::new().fg(FOCUS)))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    if d.fields.is_empty() {
        f.render_widget(block, area);
        d.shown.set(Shown::default());
        if inner.height > 0 {
            f.render_widget(
                Paragraph::new(Line::styled(d.empty.clone(), DIM).centered()),
                Rect {
                    y: inner.y + inner.height / 2,
                    height: 1,
                    ..inner
                },
            );
        }
        return;
    }

    let width = inner.width as usize;
    let label_width = d
        .fields
        .iter()
        .map(|(l, _)| l.chars().count())
        .max()
        .unwrap_or(0)
        .min(LABEL_MAX)
        .min(width / 3)
        .max(1);
    let value_width = width.saturating_sub(label_width + 2).max(1);
    let value_style = style::tone(d.tone);
    let mut lines: Vec<Line> = Vec::new();
    for (label, value) in &d.fields {
        let label = format!("{:<label_width$}", format::fit(label, label_width));
        for (i, text) in format::wrap(value, value_width).into_iter().enumerate() {
            let head = if i == 0 {
                label.clone()
            } else {
                " ".repeat(label_width)
            };
            lines.push(Line::from(vec![
                Span::styled(head, DIM),
                Span::raw("  "),
                Span::styled(text, value_style),
            ]));
        }
    }

    let height = inner.height as usize;
    let max_scroll = lines.len().saturating_sub(height);
    d.shown.set(Shown { max_scroll, height });
    let scroll = d.scroll.min(max_scroll);
    if max_scroll > 0 {
        let last = (scroll + height).min(lines.len());
        block = block.title_bottom(
            Line::styled(format!(" {}-{}/{} ", scroll + 1, last, lines.len()), DIM).right_aligned(),
        );
    }
    f.render_widget(block, area);
    f.render_widget(
        Paragraph::new(
            lines
                .into_iter()
                .skip(scroll)
                .take(height)
                .collect::<Vec<_>>(),
        ),
        inner,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;

    use super::*;
    use crate::app::Action;
    use crate::page::{Column, Page, Panel, Ref, Row};
    use crate::series::Series;
    use crate::{Range, Report};

    const NOW: i64 = 1_794_700_800 + 13 * 3600;
    const HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn payments(rows: Vec<Row>) -> Report {
        let mut volume = Series::flow("volume", "Volume", Unit::Sat);
        volume.add(NOW - 3600, "transfers", 70_000);
        volume.add(NOW - 3600, "lightning", 1_234_567);
        let table = crate::page::Table::now("Payments", &["Time", "Amount", "Hash"], rows, "none");
        let breakdown = Panel::breakdown(
            "By kind",
            "volume",
            vec![Column::Value {
                title: "Volume".into(),
                of: Ref::sum("volume"),
            }],
        );
        Report {
            title: "licash hub".into(),
            subtitle: String::new(),
            now: NOW,
            since: NOW - 86_400,
            series: vec![volume],
            pages: vec![Page::new(
                "Overview",
                vec![vec![Panel::Table(table)], vec![breakdown]],
            )],
        }
    }

    fn row(at: i64, msat: i64, hash: &str) -> Row {
        Row::new(
            Some(at),
            Tone::Normal,
            vec![Cell::Time(at), Cell::Msat(msat), Cell::Text(hash.into())],
        )
    }

    fn three() -> Report {
        payments(vec![
            row(NOW - 300, 1_234_567_891, HASH),
            row(NOW - 600, 5_000, "second"),
            row(NOW - 900, 7_000, "third"),
        ])
    }

    fn open(report: &Report, offset: usize) -> Ui {
        let mut ui = Ui::new(Range::Month);
        let view = View::new(report, ui.range);
        ui.scroll.insert((0, 0), offset);
        ui.detail = Detail::open(&view, 0, 0, ui.offset(0));
        ui
    }

    fn screen(ui: &Ui, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw(f, f.area(), ui)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn press(ui: &mut Ui, report: &Report, code: KeyCode, modifiers: KeyModifiers) -> Action {
        let view = View::new(report, ui.range);
        ui.press(KeyEvent::new(code, modifiers), &view)
    }

    #[test]
    fn a_row_shows_every_cell_under_its_column_with_exact_amount_and_time() {
        let report = three();
        let out = screen(&open(&report, 0), 80, 12);
        assert!(out.contains("Payments · 1/3"), "{out}");
        assert!(out.contains("2026-11-15 12:55:00 UTC (5m ago)"), "{out}");
        assert!(out.contains("1,234,567.891 sat"), "{out}");
        assert!(out.contains(HASH), "{out}");
        let line = out.lines().find(|l| l.contains("Amount")).unwrap();
        assert!(line.contains("1,234,567.891 sat"), "{line}");
    }

    #[test]
    fn the_first_visible_row_opens_and_an_offset_past_the_end_opens_the_last() {
        let report = three();
        assert!(screen(&open(&report, 1), 80, 12).contains("second"));
        let out = screen(&open(&report, 99), 80, 12);
        assert!(out.contains("third") && out.contains("3/3"), "{out}");
    }

    #[test]
    fn a_refresh_leaves_the_opened_row_as_it_was_read() {
        let report = three();
        let mut ui = open(&report, 0);
        let refreshed = payments(vec![row(NOW - 30, 42, "replaced")]);
        let key = |ui: &mut Ui, code| press(ui, &refreshed, code, KeyModifiers::NONE);
        key(&mut ui, KeyCode::Down);
        let out = screen(&ui, 80, 12);
        assert!(out.contains(HASH) && !out.contains("replaced"), "{out}");
        assert!(out.contains("1/3"), "{out}");
    }

    #[test]
    fn long_values_wrap_whole_and_scroll_to_their_end_and_back() {
        let long = "word ".repeat(40);
        let report = payments(vec![row(NOW - 300, 5_000, &format!("{HASH}{HASH} {long}"))]);
        let mut ui = open(&report, 0);
        let narrow = screen(&ui, 36, 8);
        assert!(narrow.contains("Hash"), "{narrow}");
        assert!(narrow.contains("1-6/"), "{narrow}");
        let none = KeyModifiers::NONE;
        press(&mut ui, &report, KeyCode::End, none);
        let end = screen(&ui, 36, 8);
        let total: usize = end
            .lines()
            .last()
            .and_then(|bottom| bottom.rsplit('/').next())
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse().ok())
            .unwrap();
        assert!(
            end.contains(&format!("{}-{total}/{total}", total - 5)),
            "{end}"
        );
        press(&mut ui, &report, KeyCode::Up, none);
        let up = screen(&ui, 36, 8);
        assert!(
            up.contains(&format!("{}-{}/{total}", total - 6, total - 1)),
            "{up}"
        );
        press(&mut ui, &report, KeyCode::Home, none);
        assert!(screen(&ui, 36, 8).contains("1-6/"));
        press(&mut ui, &report, KeyCode::PageDown, none);
        assert!(screen(&ui, 36, 8).contains("6-11/"));
        press(&mut ui, &report, KeyCode::PageUp, none);
        assert!(screen(&ui, 36, 8).contains("1-6/"));
    }

    #[test]
    fn wrapped_long_text_keeps_every_character() {
        let report = three();
        let out = screen(&open(&report, 0), 30, 14);
        let hash: String = out
            .lines()
            .skip_while(|l| !l.contains("Hash"))
            .flat_map(|l| l.chars())
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        assert!(hash.contains(HASH), "{out}");
        assert!(!out.contains(HASH), "{out}");
    }

    #[test]
    fn a_list_without_rows_opens_to_its_empty_message() {
        let report = payments(vec![]);
        let ui = open(&report, 0);
        assert!(ui.detail.is_some());
        let out = screen(&ui, 40, 8);
        assert!(out.contains("Payments") && out.contains("none"), "{out}");
        let mut ui = ui;
        press(&mut ui, &report, KeyCode::Down, KeyModifiers::NONE);
        assert!(screen(&ui, 40, 8).contains("none"));
    }

    #[test]
    fn a_page_without_lists_opens_nothing() {
        let mut report = three();
        report.pages = vec![Page::new("Empty", vec![])];
        let view = View::new(&report, Range::Month);
        assert!(Detail::open(&view, 0, 0, 0).is_none());
        assert!(Detail::open(&view, 4, 0, 0).is_none());
    }

    #[test]
    fn a_breakdown_row_opens_with_its_label_and_columns() {
        let report = three();
        let view = View::new(&report, Range::Month);
        let mut ui = Ui::new(Range::Month);
        ui.focus = 1;
        ui.detail = Detail::open(&view, 0, 1, 0);
        let out = screen(&ui, 60, 8);
        assert!(out.contains("By kind · 1/2"), "{out}");
        assert!(out.contains("lightning"), "{out}");
        assert!(out.contains("1,234,567 sat"), "{out}");
    }

    #[test]
    fn enter_opens_the_focused_row_and_esc_or_enter_returns() {
        let report = three();
        let mut ui = Ui::new(Range::Month);
        let none = KeyModifiers::NONE;
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Enter, none),
            Action::Nothing
        ));
        assert!(ui.detail.is_some());
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Esc, none),
            Action::Nothing
        ));
        assert!(ui.detail.is_none());
        press(&mut ui, &report, KeyCode::Enter, none);
        press(&mut ui, &report, KeyCode::Enter, none);
        assert!(ui.detail.is_none());
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Esc, none),
            Action::Quit
        ));
    }

    #[test]
    fn q_and_ctrl_c_quit_from_a_row_and_other_keys_leave_it_open() {
        let report = three();
        let none = KeyModifiers::NONE;
        let mut ui = open(&report, 0);
        for code in [
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::Char('2'),
            KeyCode::Char(']'),
        ] {
            assert!(matches!(
                press(&mut ui, &report, code, none),
                Action::Nothing
            ));
        }
        assert!(ui.detail.is_some());
        assert_eq!((ui.page, ui.focus, ui.range), (0, 0, Range::Month));
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Char('r'), none),
            Action::Refresh
        ));
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Char('q'), none),
            Action::Quit
        ));
        assert!(matches!(
            press(&mut ui, &report, KeyCode::Char('c'), KeyModifiers::CONTROL),
            Action::Quit
        ));
    }

    #[test]
    fn rows_are_opened_from_the_focused_lists_offset() {
        let report = three();
        let mut ui = Ui::new(Range::Month);
        let none = KeyModifiers::NONE;
        press(&mut ui, &report, KeyCode::Down, none);
        press(&mut ui, &report, KeyCode::Enter, none);
        assert!(screen(&ui, 80, 12).contains("2/3"));
    }

    #[test]
    fn amounts_per_day_and_negative_fractions_read_in_full() {
        assert_eq!(decimal(1234.5), "1,234.5");
        assert_eq!(decimal(-0.25), "-0.25");
        assert_eq!(decimal(10.0), "10");
        assert_eq!(
            number_text(&Number::PerDay(2_500.0, Unit::Msat)),
            "2.5 sat a day"
        );
        assert_eq!(datetime(NOW - 20 * 86_400, NOW), "2026-10-26 13:00:00 UTC");
    }
}
