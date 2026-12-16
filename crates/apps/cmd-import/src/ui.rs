//! The `h2 import` screen (docs/apps/cli/import.md, "Picker"), in the look
//! of Halo 2's Xbox menus. [`render`] draws [`State`] (it records only how
//! far the log can scroll); [`State::key`] and [`State::apply`] are the only
//! things that change it, so both are tested without a terminal.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{self, Event as Ev, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::log;
use crate::run::{Event, Install, Installer, event_line};
use crate::{Kind, Scan, Status, Unknown};

/// A game's section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Game {
    Halo1,
    Halo2,
    Halo3,
}

impl Game {
    pub fn of(kind: Kind) -> Game {
        match kind {
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => Game::Halo1,
            Kind::Halo2Xbox | Kind::MapPack | Kind::Halo2XboxDlc | Kind::Halo2Vista => Game::Halo2,
            Kind::Halo3Xbox | Kind::Halo3XboxDlc => Game::Halo3,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Game::Halo1 => "HALO: COMBAT EVOLVED",
            Game::Halo2 => "HALO 2",
            Game::Halo3 => "HALO 3",
        }
    }

    /// The two-line mark beside the section's title.
    pub fn art(self) -> [&'static str; 2] {
        match self {
            Game::Halo1 => ["▄▄▄▄▄", "█ 1 █"],
            Game::Halo2 => ["▄▀▀▀▄", "█ 2 █"],
            Game::Halo3 => ["▟███▙", "█ 3 █"],
        }
    }
}

/// How a row is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Installed with the game; not a choice.
    Auto,
    /// A box to tick.
    Addon,
    /// Detected, not importable.
    Unsupported,
}

impl Role {
    pub fn of(kind: Kind) -> Role {
        match kind {
            Kind::Halo2Xbox | Kind::MapPack | Kind::Halo2XboxDlc => Role::Auto,
            _ if kind.status() == Status::Unsupported => Role::Unsupported,
            _ => Role::Addon,
        }
    }
}

/// One source on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub bytes: u64,
    pub maps: usize,
    pub install: Install,
    pub role: Role,
    pub checked: bool,
}

/// One picked item's gauge while installing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gauge1 {
    pub kind: Kind,
    pub done: u64,
    pub total: u64,
    pub finished: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Pick,
    Installing,
    Done,
}

/// What a key asks of the loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    Install(Vec<Kind>),
    Quit,
}

/// Everything the screen shows.
#[derive(Debug, Clone)]
pub struct State {
    pub dir: PathBuf,
    pub rows: Vec<Row>,
    pub unknown: Vec<Unknown>,
    /// Index into `rows`; always an add-on row when there is one.
    pub cursor: usize,
    pub phase: Phase,
    pub gauges: Vec<Gauge1>,
    /// The log, one line per entry (an entry with newlines is split).
    pub log: Vec<String>,
    /// How many screen lines the log is scrolled up from its tail; 0
    /// follows the tail.
    pub scroll: usize,
    /// The furthest the log can scroll, as last drawn (the render sets it:
    /// it depends on the width).
    pub scroll_max: Cell<usize>,
    /// The full log's file, named in the footer.
    pub log_path: Option<PathBuf>,
    /// The banner ring's turn, radians; the run loop advances it.
    pub spin: f32,
}

impl State {
    /// One row per kind (installs go by kind, so two folders of Custom
    /// Edition maps are one row), grouped by game; new and stale add-ons
    /// start ticked.
    pub fn new(dir: &Path, scan: &Scan, inst: &dyn Installer) -> State {
        let mut rows: Vec<Row> = Vec::new();
        for s in &scan.sources {
            if let Some(r) = rows.iter_mut().find(|r| r.kind == s.kind) {
                r.bytes += s.bytes;
                r.maps += s.maps.len();
                continue;
            }
            let install = inst.state(s.kind);
            let role = Role::of(s.kind);
            rows.push(Row {
                kind: s.kind,
                bytes: s.bytes,
                maps: s.maps.len(),
                install,
                role,
                checked: role == Role::Addon && install != Install::UpToDate,
            });
        }
        rows.sort_by_key(|r| (Game::of(r.kind), r.kind));
        let mut st = State {
            dir: dir.to_owned(),
            rows,
            unknown: scan.unknown.clone(),
            cursor: 0,
            phase: Phase::Pick,
            gauges: Vec::new(),
            log: Vec::new(),
            scroll: 0,
            scroll_max: Cell::new(0),
            log_path: None,
            spin: 0.0,
        };
        st.cursor = st.addons().first().copied().unwrap_or(0);
        st
    }

    fn addons(&self) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| self.rows[i].role == Role::Addon)
            .collect()
    }

    /// What enter installs: the ticked add-ons and every automatic source
    /// not up to date.
    pub fn picks(&self) -> Vec<Kind> {
        let mut v: Vec<Kind> = Vec::new();
        for r in &self.rows {
            let take = match r.role {
                Role::Addon => r.checked,
                Role::Auto => r.install != Install::UpToDate,
                Role::Unsupported => false,
            };
            if take && !v.contains(&r.kind) {
                v.push(r.kind);
            }
        }
        v
    }

    /// Handles a key. While installing only the log's scroll keys do
    /// anything; once done they still scroll and any other key quits.
    pub fn key(&mut self, code: KeyCode) -> Action {
        let phase = self.phase;
        match phase {
            Phase::Installing => {
                self.scroll_key(code);
                Action::None
            }
            Phase::Done if self.scroll_key(code) => Action::None,
            Phase::Done => Action::Quit,
            Phase::Pick => match code {
                KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
                KeyCode::Up | KeyCode::Char('k') => self.step(-1),
                KeyCode::Down | KeyCode::Char('j') => self.step(1),
                KeyCode::Char(' ') => {
                    if let Some(r) = self
                        .rows
                        .get_mut(self.cursor)
                        .filter(|r| r.role == Role::Addon)
                    {
                        r.checked = !r.checked;
                    }
                    Action::None
                }
                KeyCode::Char('a') => {
                    let all = self
                        .rows
                        .iter()
                        .filter(|r| r.role == Role::Addon)
                        .all(|r| r.checked);
                    for r in self.rows.iter_mut().filter(|r| r.role == Role::Addon) {
                        r.checked = !all;
                    }
                    Action::None
                }
                KeyCode::Enter => {
                    let picks = self.picks();
                    if picks.is_empty() {
                        self.push_log("nothing is picked");
                        return Action::None;
                    }
                    self.gauges = picks
                        .iter()
                        .map(|&kind| Gauge1 {
                            kind,
                            done: 0,
                            total: 0,
                            finished: false,
                        })
                        .collect();
                    self.log.clear();
                    self.scroll = 0;
                    self.phase = Phase::Installing;
                    Action::Install(picks)
                }
                _ => Action::None,
            },
        }
    }

    /// Scrolls the log for PgUp, PgDn, up, down, Home and End; whether
    /// the key was one of them.
    fn scroll_key(&mut self, code: KeyCode) -> bool {
        let max = self.scroll_max.get();
        self.scroll = match code {
            KeyCode::PageUp => self.scroll + SCROLL_PAGE,
            KeyCode::PageDown => self.scroll.saturating_sub(SCROLL_PAGE),
            KeyCode::Up => self.scroll + 1,
            KeyCode::Down => self.scroll.saturating_sub(1),
            KeyCode::Home => max,
            KeyCode::End => 0,
            _ => return false,
        }
        .min(max);
        true
    }

    /// Adds `entry` to the log, one line per line of it: two entries never
    /// share a line, and a converter's embedded newline starts a new one.
    pub fn push_log(&mut self, entry: &str) {
        let at_tail = self.scroll == 0;
        let before = self.log.len();
        self.log.extend(
            entry
                .lines()
                .map(|l| l.trim_end().to_owned())
                .filter(|l| !l.trim().is_empty()),
        );
        // Scrolled up, the view stays on the lines it shows.
        if !at_tail {
            self.scroll += self.log.len() - before;
        }
    }

    fn step(&mut self, by: isize) -> Action {
        let addons = self.addons();
        if let Some(at) = addons.iter().position(|&i| i == self.cursor) {
            let to = (at as isize + by).clamp(0, addons.len() as isize - 1) as usize;
            self.cursor = addons[to];
        }
        Action::None
    }

    /// Takes one install event.
    pub fn apply(&mut self, e: Event) {
        if let Some(l) = event_line(&e) {
            self.push_log(&l);
        }
        match e {
            Event::Log(_) => {}
            Event::Start(k) => {
                if let Some(g) = self.gauges.iter_mut().find(|g| g.kind == k) {
                    g.done = 0;
                }
            }
            Event::Progress(k, done, total) => {
                if let Some(g) = self.gauges.iter_mut().find(|g| g.kind == k) {
                    g.done = done;
                    g.total = total;
                }
            }
            Event::Done(k) => {
                if let Some(g) = self.gauges.iter_mut().find(|g| g.kind == k) {
                    g.finished = true;
                }
            }
        }
    }

    /// The lines a run ends with: its closing lines or why it failed.
    pub fn closing(result: &Result<Vec<String>, String>) -> Vec<String> {
        match result {
            Ok(lines) => lines.clone(),
            Err(e) => vec![format!("failed: {e}")],
        }
    }

    /// The run ended: its closing lines or why it failed.
    pub fn finish(&mut self, result: Result<Vec<String>, String>) {
        for l in State::closing(&result) {
            self.push_log(&l);
        }
        self.phase = Phase::Done;
    }
}

/// `1.5 GB`, `320 MB`.
pub fn size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= 1024.0 * MB {
        format!("{:.1} GB", b / (1024.0 * MB))
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// The banner: [`crate::ring`] at `spin`, coloured. The inner (lived-on)
/// face is cyan, the outer hull blue, the "2r" white.
pub fn banner(spin: f32) -> Vec<Line<'static>> {
    use crate::ring::Cell;
    crate::ring::frame(spin)
        .into_iter()
        .map(|row| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            for cell in row {
                let (ch, style) = match cell {
                    Cell::Empty => (' ', Style::default()),
                    Cell::Glyph(ch) => (ch, Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
                    Cell::Ring { ch, lit, inner } => {
                        let fg = match (inner, lit > 0.7) {
                            (true, true) => Color::LightCyan,
                            (true, false) => Color::Cyan,
                            (false, true) => Color::LightBlue,
                            (false, false) => Color::Blue,
                        };
                        (ch, Style::default().fg(fg))
                    }
                };
                match spans.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push(ch),
                    _ => spans.push(Span::styled(ch.to_string(), style)),
                }
            }
            Line::from(spans)
        })
        .collect()
}

/// The banner's rows; shorter terminals drop it for the list.
const BANNER_H: u16 = crate::ring::H as u16;
/// The shortest terminal that keeps the banner.
const BANNER_MIN_SCREEN: u16 = 30;


/// Lines PgUp and PgDn move the log.
const SCROLL_PAGE: usize = 10;

/// Halo 2's Xbox menus: a deep navy ground, cool cyan-blue text, a
/// white-blue focus on a soft blue band, thin light-blue rules.
mod hue {
    use ratatui::style::Color;
    pub const GROUND: Color = Color::Rgb(0x04, 0x08, 0x14);
    pub const TEXT: Color = Color::Rgb(0x7f, 0xc4, 0xff);
    pub const FOCUS: Color = Color::Rgb(0xe8, 0xf4, 0xff);
    pub const DIM: Color = Color::Rgb(0x3d, 0x63, 0x8c);
    pub const RULE: Color = Color::Rgb(0x4f, 0x9a, 0xe0);
    pub const BAND: Color = Color::Rgb(0x16, 0x3d, 0x6b);
    pub const WARN: Color = Color::Rgb(0xff, 0xc2, 0x5c);
    pub const GOOD: Color = Color::Rgb(0x9c, 0xe6, 0xd2);
}

/// A menu heading's letter spacing: `HALO 2` is `H A L O   2`.
pub fn spaced(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn heading() -> Style {
    Style::default().fg(hue::TEXT).add_modifier(Modifier::BOLD)
}

/// A thin rule across `width` columns.
fn rule(width: usize) -> Line<'static> {
    Line::from(Span::styled("─".repeat(width), Style::default().fg(hue::DIM)))
}

fn status_text(r: &Row) -> (&'static str, Color) {
    match (r.role, r.install) {
        (Role::Unsupported, _) => ("not supported yet", hue::DIM),
        (_, Install::Failed) => ("probe failed", hue::WARN),
        (Role::Auto, Install::UpToDate) => ("✓ installed", hue::GOOD),
        (Role::Auto, _) => ("automatic", hue::TEXT),
        (_, Install::New) => ("new", hue::FOCUS),
        (_, Install::Stale) => ("stale", hue::WARN),
        (_, Install::UpToDate) => ("up to date", hue::GOOD),
    }
}

/// The picker's lines `width` wide, and the index of the cursor's line.
fn pick_lines(st: &State, width: usize) -> (Vec<Line<'static>>, usize) {
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor_line = 0;
    if st.rows.is_empty() {
        lines.push(Line::styled(
            format!("Nothing found in {}", st.dir.display()),
            Style::default().fg(hue::TEXT),
        ));
    }
    let mut game = None;
    for (i, r) in st.rows.iter().enumerate() {
        let g = Game::of(r.kind);
        if game != Some(g) {
            game = Some(g);
            if !lines.is_empty() {
                lines.push(Line::from(""));
            }
            let art = g.art();
            let mark = Style::default().fg(hue::RULE).add_modifier(Modifier::BOLD);
            lines.push(Line::from(vec![
                Span::styled(art[0], mark),
                Span::raw("  "),
                Span::styled(spaced(g.title()), heading()),
            ]));
            let sub = if g == Game::Halo2 {
                "installed with the game"
            } else {
                "add-ons"
            };
            lines.push(Line::from(vec![
                Span::styled(art[1], mark),
                Span::raw("  "),
                Span::styled(sub, Style::default().fg(hue::DIM)),
            ]));
            lines.push(rule(width));
        }
        let here = i == st.cursor && st.phase == Phase::Pick && r.role == Role::Addon;
        if here {
            cursor_line = lines.len();
        }
        let mark = match r.role {
            Role::Addon if r.checked => "[x]",
            Role::Addon => "[ ]",
            Role::Auto => " · ",
            Role::Unsupported => " - ",
        };
        let (status, colour) = status_text(r);
        let mut base = Style::default().fg(if r.role == Role::Unsupported {
            hue::DIM
        } else {
            hue::TEXT
        });
        if here {
            base = base.fg(hue::FOCUS).bg(hue::BAND);
        }
        let maps = match r.maps {
            0 => String::new(),
            1 => "1 map".to_owned(),
            n => format!("{n} maps"),
        };
        let text = format!(
            "{}{mark} {:<42}{:>9}  {:<9}",
            if here { "▸ " } else { "  " },
            r.kind.label(),
            size(r.bytes),
            maps
        );
        // The focus band runs the full width.
        let used = text.chars().count() + status.chars().count();
        lines.push(Line::from(vec![
            Span::styled(text, base),
            Span::styled(status, base.fg(colour)),
            Span::styled(" ".repeat(width.saturating_sub(used)), base),
        ]));
    }
    if !st.unknown.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::styled(spaced("NOT RECOGNISED"), heading()));
        lines.push(rule(width));
        for u in &st.unknown {
            let name = u.path.file_name().map_or_else(
                || u.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            lines.push(Line::styled(
                format!("  {name}  ({})", u.reason),
                Style::default().fg(hue::DIM),
            ));
        }
    }
    (lines, cursor_line)
}

fn draw_pick(f: &mut Frame, st: &State, area: Rect) {
    let (lines, at) = pick_lines(st, area.width as usize);
    let h = area.height as usize;
    let scroll = if h > 0 && at >= h { at + 1 - h } else { 0 };
    f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), area);
}

/// Corner brackets round `area`, its heading on a thin top rule, in place
/// of a box; the area inside them.
fn bracket(f: &mut Frame, area: Rect, title: &str) -> Rect {
    if area.width < 8 || area.height < 3 {
        return area;
    }
    let corner = Style::default().fg(hue::RULE);
    let line = Style::default().fg(hue::DIM);
    let (l, r, t, b) = (area.x, area.right() - 2, area.y, area.bottom() - 1);
    let buf = f.buffer_mut();
    let title = format!(" {} ", spaced(title));
    let tw = title.chars().count() as u16;
    buf.set_string(l, t, "┌─", corner);
    buf.set_stringn(l + 2, t, &title, (r - l - 2) as usize, heading());
    let from = (l + 2 + tw).min(r);
    buf.set_string(from, t, "─".repeat((r - from) as usize), line);
    buf.set_string(r, t, "─┐", corner);
    buf.set_string(l, b, "└─", corner);
    buf.set_string(r, b, "─┘", corner);
    Rect {
        x: area.x + 2,
        y: area.y + 1,
        width: area.width - 4,
        height: area.height - 2,
    }
}

/// One progress row: the name left, a thin bar, the percent right.
fn gauge_line(g: &Gauge1, name_w: usize, width: usize) -> Line<'static> {
    let ratio = if g.finished {
        1.0
    } else if g.total > 0 {
        (g.done as f64 / g.total as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pct = format!(" {:>3}%", (ratio * 100.0) as u32);
    let bar_w = width.saturating_sub(name_w + 1 + pct.len());
    let full = ((ratio * bar_w as f64).round() as usize).min(bar_w);
    let lit = if g.finished { hue::GOOD } else { hue::TEXT };
    let name: String = g.kind.label().chars().take(name_w).collect();
    Line::from(vec![
        Span::styled(format!("{name:<name_w$} "), Style::default().fg(hue::TEXT)),
        Span::styled("━".repeat(full), Style::default().fg(lit)),
        Span::styled("─".repeat(bar_w - full), Style::default().fg(hue::DIM)),
        Span::styled(
            pct,
            Style::default().fg(if g.finished { hue::GOOD } else { hue::FOCUS }),
        ),
    ])
}

/// The log as screen lines `width` wide: the dim prefix, the message, and
/// wrapped lines hanging under the message.
fn log_lines(st: &State, width: usize) -> Vec<Line<'static>> {
    let dim = Style::default().fg(hue::DIM);
    let mut v = Vec::new();
    for e in &st.log {
        for row in log::rows(e) {
            let warn = row.text.contains("failed") || row.text.contains("not imported");
            let style = Style::default().fg(if warn { hue::WARN } else { hue::TEXT });
            for (lead, text) in log::wrap(&row, width) {
                v.push(Line::from(vec![
                    Span::styled(lead, dim),
                    Span::styled(text, style),
                ]));
            }
        }
    }
    v
}

fn draw_install(f: &mut Frame, st: &State, area: Rect) {
    let gh = (st.gauges.len() as u16 + 2).min(area.height / 2);
    let [top, bottom] = Layout::vertical([Constraint::Length(gh), Constraint::Min(1)]).areas(area);
    let inner = bracket(f, top, "INSTALLING");
    let name_w = st
        .gauges
        .iter()
        .map(|g| g.kind.label().chars().count())
        .max()
        .unwrap_or(0)
        .min(inner.width as usize / 2);
    let gauges: Vec<Line> = st
        .gauges
        .iter()
        .map(|g| gauge_line(g, name_w, inner.width as usize))
        .collect();
    f.render_widget(Paragraph::new(gauges), inner);

    let inner = bracket(f, bottom, "LOG");
    let lines = log_lines(st, inner.width as usize);
    let h = inner.height as usize;
    let max = lines.len().saturating_sub(h);
    st.scroll_max.set(max);
    let top = max - st.scroll.min(max);
    let shown: Vec<Line> = lines.into_iter().skip(top).take(h).collect();
    f.render_widget(Paragraph::new(shown), inner);
}

/// Key hints: the key bright, what it does dim.
fn hints(keys: &[(&'static str, &'static str)]) -> Vec<Span<'static>> {
    let mut v = Vec::new();
    for (i, (k, what)) in keys.iter().enumerate() {
        if i > 0 {
            v.push(Span::raw("   "));
        }
        v.push(Span::styled(*k, Style::default().fg(hue::TEXT)));
        v.push(Span::styled(format!(" {what}"), Style::default().fg(hue::DIM)));
    }
    v
}

/// The footer: the keys, then (installing) where the full log is.
fn footer(st: &State) -> Vec<Line<'static>> {
    let dim = Style::default().fg(hue::DIM);
    let mut first = match st.phase {
        Phase::Pick => hints(&[
            ("↑↓", "move"),
            ("space", "toggle"),
            ("a", "all"),
            ("enter", "install"),
            ("q", "quit"),
        ]),
        Phase::Installing => {
            let mut v = vec![Span::styled("installing...   ", Style::default().fg(hue::FOCUS))];
            v.extend(hints(&[("PgUp PgDn", "scroll"), ("End", "follow")]));
            v
        }
        Phase::Done => {
            let mut v = vec![Span::styled("done   ", Style::default().fg(hue::FOCUS))];
            v.extend(hints(&[("PgUp PgDn", "scroll"), ("any key", "quit")]));
            v
        }
    };
    if st.phase != Phase::Pick && st.scroll > 0 {
        first.push(Span::styled(format!("   ↑ {} lines", st.scroll), dim));
    }
    let mut v = vec![Line::from(first)];
    if let (Some(p), true) = (&st.log_path, st.phase != Phase::Pick) {
        v.push(Line::from(vec![
            Span::styled("full log  ", dim),
            Span::styled(p.display().to_string(), Style::default().fg(hue::TEXT)),
        ]));
    }
    v
}

/// The whole screen. Pure but for [`State::scroll_max`], which records
/// how far the drawn log can scroll.
pub fn render(f: &mut Frame, st: &State) {
    f.render_widget(
        Block::default().style(Style::default().bg(hue::GROUND)),
        f.area(),
    );
    let foot = footer(st);
    let art_h = if f.area().height >= BANNER_MIN_SCREEN { BANNER_H } else { 0 };
    let [art, body, gap, foot_area] = Layout::vertical([
        Constraint::Length(art_h),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(foot.len() as u16),
    ])
    .areas(f.area());
    let lines = banner(st.spin);
    f.render_widget(Paragraph::new(lines).centered(), art);
    match st.phase {
        Phase::Pick => draw_pick(f, st, body),
        _ => draw_install(f, st, body),
    }
    f.render_widget(Paragraph::new(rule(gap.width as usize)), gap);
    f.render_widget(Paragraph::new(foot), foot_area);
}

/// How fast the banner ring turns.
const SPIN_RAD_PER_SEC: f32 = 0.9;
/// The redraw interval while waiting for a key (20 a second).
const FRAME: Duration = Duration::from_millis(50);

/// The full-screen run: picker, install, closing log. The install's lines
/// go whole to the full log (`Installer::log_dir`), and to the screen.
pub fn run_tui(dir: &Path, found: Scan, inst: &mut dyn Installer) -> io::Result<()> {
    let mut st = State::new(dir, &found, inst);
    let mut term = ratatui::init();
    let r = (|| -> io::Result<()> {
        let start = Instant::now();
        loop {
            st.spin = start.elapsed().as_secs_f32() * SPIN_RAD_PER_SEC;
            term.draw(|f| render(f, &st))?;
            if !event::poll(FRAME)? {
                continue;
            }
            let Ev::Key(k) = event::read()? else { continue };
            if k.kind == KeyEventKind::Release {
                continue;
            }
            match st.key(k.code) {
                Action::None => {}
                Action::Quit => return Ok(()),
                Action::Install(picks) => {
                    let mut full = inst.log_dir().and_then(|d| log::Full::open(&d).ok());
                    st.log_path = full.as_ref().map(|(p, _)| p.clone());
                    let res = inst.install(&picks, &mut |e| {
                        if let (Some(l), Some((_, f))) = (event_line(&e), full.as_mut()) {
                            f.line(&l);
                        }
                        st.apply(e);
                        // The log scrolls while the install runs.
                        while matches!(event::poll(Duration::ZERO), Ok(true)) {
                            match event::read() {
                                Ok(Ev::Key(k)) if k.kind != KeyEventKind::Release => {
                                    st.key(k.code);
                                }
                                _ => {}
                            }
                        }
                        st.spin = start.elapsed().as_secs_f32() * SPIN_RAD_PER_SEC;
                        let _ = term.draw(|f| render(f, &st));
                    });
                    if let Some((_, f)) = full.as_mut() {
                        State::closing(&res).iter().for_each(|l| f.line(l.as_str()));
                    }
                    st.finish(res);
                }
            }
        }
    })();
    ratatui::restore();
    r
}
