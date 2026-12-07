//! The `h2 import` screen (docs/apps/cli/import.md, "Picker"). [`render`] is a
//! pure function of [`State`]; [`State::key`] and [`State::apply`] are the
//! only things that change it, so both are tested without a terminal.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::crossterm::event::{self, Event as Ev, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, Paragraph};

use crate::run::{Event, Install, Installer};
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
            Kind::Halo2Xbox | Kind::MapPack | Kind::Halo2XboxDlc | Kind::Halo2Pc => Game::Halo2,
            Kind::Halo3Xbox => Game::Halo3,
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
    pub log: Vec<String>,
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

    /// Handles a key. Only the picker reacts to most keys.
    pub fn key(&mut self, code: KeyCode) -> Action {
        match self.phase {
            Phase::Installing => Action::None,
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
                        self.log.push("nothing is picked".to_owned());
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
                    self.phase = Phase::Installing;
                    Action::Install(picks)
                }
                _ => Action::None,
            },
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
        match e {
            Event::Log(l) => self.log.push(l),
            Event::Start(k) => {
                if let Some(g) = self.gauges.iter_mut().find(|g| g.kind == k) {
                    g.done = 0;
                }
                self.log.push(format!("{}: installing", k.label()));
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
                self.log.push(format!("{}: done", k.label()));
            }
        }
    }

    /// The run ended: its closing lines or why it failed.
    pub fn finish(&mut self, result: Result<Vec<String>, String>) {
        match result {
            Ok(lines) => self.log.extend(lines),
            Err(e) => self.log.push(format!("failed: {e}")),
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

fn status_text(r: &Row) -> (&'static str, Color) {
    match (r.role, r.install) {
        (Role::Unsupported, _) => ("not supported yet", Color::DarkGray),
        (Role::Auto, Install::UpToDate) => ("✓ installed", Color::Green),
        (Role::Auto, _) => ("automatic", Color::Gray),
        (_, Install::New) => ("new", Color::Cyan),
        (_, Install::Stale) => ("stale", Color::Yellow),
        (_, Install::UpToDate) => ("up to date", Color::Green),
    }
}

/// The picker's lines, and the index of the cursor's line.
fn pick_lines(st: &State) -> (Vec<Line<'static>>, usize) {
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor_line = 0;
    if st.rows.is_empty() {
        lines.push(Line::from(format!("Nothing found in {}", st.dir.display())));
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
            let head = Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD);
            lines.push(Line::from(vec![
                Span::styled(art[0], head),
                Span::raw("  "),
                Span::styled(g.title(), head),
            ]));
            let sub = if g == Game::Halo2 {
                "installed with the game"
            } else {
                "add-ons"
            };
            lines.push(Line::from(vec![
                Span::styled(art[1], head),
                Span::raw("  "),
                Span::styled(sub, Style::default().fg(Color::DarkGray)),
            ]));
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
        let mut base = Style::default();
        if r.role == Role::Unsupported {
            base = base.fg(Color::DarkGray);
        }
        if here {
            base = base.add_modifier(Modifier::REVERSED);
        }
        let maps = match r.maps {
            0 => String::new(),
            1 => "1 map".to_owned(),
            n => format!("{n} maps"),
        };
        lines.push(Line::from(vec![
            Span::styled(if here { "> " } else { "  " }, base),
            Span::styled(format!("{mark} {:<42}", r.kind.label()), base),
            Span::styled(format!("{:>9}  {:<9}", size(r.bytes), maps), base),
            Span::styled(status, base.fg(colour)),
        ]));
    }
    if !st.unknown.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Not recognised",
            Style::default().add_modifier(Modifier::BOLD),
        )));
        for u in &st.unknown {
            let name = u.path.file_name().map_or_else(
                || u.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            lines.push(Line::from(Span::styled(
                format!("  {name}  ({})", u.reason),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM),
            )));
        }
    }
    (lines, cursor_line)
}

fn draw_pick(f: &mut Frame, st: &State, area: Rect) {
    let (lines, at) = pick_lines(st);
    let h = area.height as usize;
    let scroll = if h > 0 && at >= h { at + 1 - h } else { 0 };
    f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), area);
}

fn draw_install(f: &mut Frame, st: &State, area: Rect) {
    let gh = (st.gauges.len() as u16 + 2).min(area.height / 2);
    let [top, bottom] = Layout::vertical([Constraint::Length(gh), Constraint::Min(1)]).areas(area);
    let block = Block::default().borders(Borders::ALL).title(" Installing ");
    let inner = block.inner(top);
    f.render_widget(block, top);
    for (i, g) in st.gauges.iter().enumerate().take(inner.height as usize) {
        let row = Rect {
            y: inner.y + i as u16,
            height: 1,
            ..inner
        };
        let ratio = if g.finished {
            1.0
        } else if g.total > 0 {
            (g.done as f64 / g.total as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let label = format!("{} {:>3}%", g.kind.label(), (ratio * 100.0) as u32);
        f.render_widget(
            Gauge::default()
                .ratio(ratio)
                .label(label)
                .gauge_style(Style::default().fg(if g.finished {
                    Color::Green
                } else {
                    Color::Cyan
                })),
            row,
        );
    }
    let block = Block::default().borders(Borders::ALL).title(" Log ");
    let inner = block.inner(bottom);
    f.render_widget(block, bottom);
    let skip = st.log.len().saturating_sub(inner.height as usize);
    let lines: Vec<Line> = st
        .log
        .iter()
        .skip(skip)
        .map(|l| Line::from(l.as_str()))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

/// The whole screen. Pure: the same state draws the same frame.
pub fn render(f: &mut Frame, st: &State) {
    let art_h = if f.area().height >= BANNER_MIN_SCREEN { BANNER_H } else { 0 };
    let [art, body, foot] = Layout::vertical([
        Constraint::Length(art_h),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(f.area());
    let lines = banner(st.spin);
    f.render_widget(Paragraph::new(lines).centered(), art);
    match st.phase {
        Phase::Pick => draw_pick(f, st, body),
        _ => draw_install(f, st, body),
    }
    let help = match st.phase {
        Phase::Pick => "↑↓ move   space toggle   a all   enter install   q quit",
        Phase::Installing => "installing...",
        Phase::Done => "done; press any key",
    };
    f.render_widget(
        Paragraph::new(help).style(Style::default().fg(Color::DarkGray)),
        foot,
    );
}

/// How fast the banner ring turns.
const SPIN_RAD_PER_SEC: f32 = 0.9;
/// The redraw interval while waiting for a key (20 a second).
const FRAME: Duration = Duration::from_millis(50);

/// The full-screen run: picker, install, closing log.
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
                    let res = inst.install(&picks, &mut |e| {
                        st.apply(e);
                        st.spin = start.elapsed().as_secs_f32() * SPIN_RAD_PER_SEC;
                        let _ = term.draw(|f| render(f, &st));
                    });
                    st.finish(res);
                }
            }
        }
    })();
    ratatui::restore();
    r
}
