//! The day under the picture (docs/apps/studio/design/fog.md, "By the hour"):
//! a row for the air, one for each mist and one for each part of the sky, in
//! the colours they have from one midnight to the next, with the keys that
//! make them. The Fog tool, the Sky tool and the Skybox show it, each with its
//! own rows first. What a key does is `app::day_rows`.

use std::collections::BTreeMap;
use std::rc::Rc;

use content::fog_doc::LevelFog;
use dear_imgui_rs::{FocusedFlags, Key as Press, Ui};
use sky_edit::{Ramps, Sky};

use super::land;
use super::sky::layers;
use crate::app::App;
use crate::app::day_rows::{DAY, DayRow, LAST, Line, Move, Of, View};
use crate::app::environment as env;
use crate::app::sky_list;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::day;
use crate::ui::kit::form::Settings;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock, Len, Pad, Stick, across, column};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::timeline::{Clock, Hit, Item, Key, Span, Timeline, Track};
use crate::ui::kit::pane::{Pin, Title};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::shell::Cx;

/// How tall the pane starts.
pub(in crate::ui::screens) const TALL: f32 = size::LEVEL_CARD;
/// How tall a row with a line is.
const HIGH: f32 = size::TOOLBAR;
/// A minute: what is dragged keeps to it. A comma and a full stop go further.
const STEP: f32 = 1.0 / 60.0;
const QUARTER: f32 = 0.25;
/// Keys this near to an hour are the ones of it.
const NEAR: f32 = 0.02;
/// A row's keys are numbered from so many times its place in the list.
const KEYS: usize = 10_000;
/// A key moved up by less than this was moved along.
const LEVEL: f32 = 0.004;
const INK: [[f32; 4]; 1] = [t::DIM];
const MENU: &str = "##day-menu";

/// Whose the pane is: which rows come first, and which way Delete goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::screens) enum Whose {
    Fog,
    Sky,
}

fn id(row: usize, key: usize) -> u32 {
    (row * KEYS + key) as u32
}

fn of(id: u32) -> (usize, usize) {
    (id as usize / KEYS, id as usize % KEYS)
}

/// The row a key of this number is of, and its hour.
fn keyed(rows: &[DayRow], key: u32) -> Option<(usize, f32)> {
    let (row, n) = of(key);
    Some((row, *rows.get(row)?.hours.get(n)?))
}

/// The rows, and what they were made of.
struct Sheet {
    sky: Option<Sky>,
    fog: Option<LevelFog>,
    air: Option<String>,
    ramps: Ramps,
    volumes: bool,
    view: View,
    rows: Rc<Vec<DayRow>>,
}

/// The rows as they were when a key was taken: each frame of a drag is made
/// from that, so one key can go past another.
struct Held {
    rows: Rc<Vec<DayRow>>,
    now: BTreeMap<u32, Key>,
}

#[derive(Default)]
pub(in crate::ui::screens) struct Day {
    view: View,
    pins: [Option<f32>; 4],
    samples: Option<(Sky, [f32; 4], [Option<[f32; 3]>; 4])>,
    span: Span,
    sheet: Option<Sheet>,
    held: Option<Held>,
    /// A drag was refused, and that is said once.
    refused: bool,
    /// What was picked outside of here in the last frame.
    led: Option<Option<Line>>,
    high: f32,
    /// What the menu is of, and the hour it was asked at.
    menu: (Option<Item>, f32),
    /// The frame it was last drawn in, and whether it had the keyboard.
    seen: (usize, bool),
}

impl Day {
    pub(in crate::ui::screens) fn sky() -> Self {
        Self { span: Span::day(), ..Self::default() }
    }

    fn lately(&self, ui: &Ui) -> bool {
        ui.frame_count().saturating_sub(self.seen.0) <= 1
    }

    /// Whether the arrows, Delete and what else the rows have are its own.
    pub(in crate::ui::screens) fn focused(&self, ui: &Ui) -> bool {
        self.seen.1 && self.lately(ui)
    }

    /// Whether keys are in hand: the step of Undo they are stays open.
    pub(in crate::ui::screens) fn drags(&self, ui: &Ui) -> bool {
        self.held.is_some() && self.lately(ui)
    }

    pub(in crate::ui::screens) fn draw(&mut self, cx: &mut Cx<'_, '_>, whose: Whose) -> Result<(), String> {
        let (ui, room) = (cx.ui, cx.room);
        self.seen = (ui.frame_count(), ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS));
        self.view.sky = whose == Whose::Sky;
        if self.seen.1 {
            cx.app.fog.placing.day_at = Some(self.seen.0);
        }
        let rows = self.rows(cx.app);
        if rows.is_empty() && !self.view.all {
            match whose {
                Whose::Fog => land::say(ui, Level::Info, "The air is clear and there is no mist. Lay some in the Fog pane, and it has a row here"),
                Whose::Sky => {
                    feedback::empty(ui, "day-no-keys", Icon::Clock, "This sky has no keys", "", None, room);
                }
            }
            return Ok(());
        }
        self.follow(cx.app, &rows, whose);
        let hour = cx.app.fog_hour();
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let ground = size::SKYBOX_GROUND;
        if whose == Whose::Sky && cx.app.level_sky().is_some() && room[1] >= ground + size::LEVEL_PICTURE && room[0] >= size::EMPTY_WIDTH {
            dock.gap(size::PANE_GAP).top(ground, |area| self.ground(cx, area, hour)).unwrap_or(Ok(()))?;
        }
        if !self.span.scrubbing() {
            self.span.head = hour;
        }
        dock.fill(|area| {
            let mut done = Ok(());
            for hit in self.timeline(cx, &rows, area.size()) {
                let did = self.hit(cx, &rows, whose, hour, hit);
                done = done.and(did);
            }
            let done = done.and(self.list(cx, &rows, whose));
            // At the left of the clock, over the names.
            let tools = area.stick(Stick::TopLeft, [area.width(), size::RULER]);
            let mut acted = Ok(());
            tools.overlay(ui, |_| acted = self.tools(cx, &rows, whose, hour));
            done.and(acted)
        }).unwrap_or(Ok(()))
    }

    fn ground(&mut self, cx: &mut Cx<'_, '_>, area: Area, hour: f32) -> Result<(), String> {
        let ui = cx.ui;
        let sky = cx.app.level_sky().expect("checked above");
        let hours = std::array::from_fn(|i| self.pins[i].unwrap_or(i as f32 * 6.0));
        let sample = |at| cx.app.level_sky_now(Some(at)).map(|now| now.light().on([0.0, 0.0, 1.0]));
        if self.samples.as_ref().is_none_or(|(was, at, _)| was != sky || *at != hours)
            || cx.app.level_sky_reading().is_empty() && self.samples.as_ref().is_some_and(|s| s.2.contains(&None))
        {
            self.samples = Some((sky.clone(), hours, hours.map(sample)));
        }
        let lights = self.samples.as_ref().unwrap().2;
        let build = env::clock(sky.day.hour(0.0));
        let selected = sample(hour).map_or_else(|| "Light unavailable".into(), |[r, g, b]| format!("RGB {r:.2}  {g:.2}  {b:.2}"));
        let mut to = None;
        let mut sun = None;
        let mut wind = None;
        let mut ground = Dock::new(ui, area);
        ground.top(size::PANE_TITLE, |area| {
            across(ui, area.size(), &[Len::REST, Len::Is(size::TOOL)], 0.0, |n, cell| {
                if n == 0 {
                    Title {
                        id: "sky-ground-light", words: "Light on the ground", focused: false, pin: Pin::None,
                        menu: false, closes: false, moves: false, fills: false, key: Bound::None,
                    }.show(ui, cell.width());
                } else {
                    Settings::popup(ui, "sky-ground-settings", || {
                        let off = cx.app.pairing.environment.playing().then_some("Hold the day before changing the sun or wind");
                        let heights: Vec<_> = (0..=48).map(|i| sky_edit::angles(sky.day.sun(i as f32 * 0.5))[1]).collect();
                        column(ui, |body| {
                            to = body.put(|width| day::DayLine {
                                id: "sun-hours", tip: Tip::new("Sun path", "Drag to an hour, or use Left and Right for a quarter hour"),
                                width, heights: &heights, hour, marks: &hours, off: None,
                            }.show(ui));
                            body.band(day::MATCH_HEIGHT, |row| {
                                let air = &sky.wind;
                                across(ui, row.size(), &[Len::REST; 2], space::WORD, |n, cell| {
                                    if n == 0 {
                                        sun = day::direction(ui, false, cell.width(), sky_edit::angles(sky.day.sun(hour)), off);
                                    } else {
                                        wind = day::direction(ui, true, cell.width(), [sky_edit::day::at(&air.towards, hour), sky_edit::day::at(&air.speed, hour)], off);
                                    }
                                });
                            });
                            body.put(|_| {
                                Button::new("hour-views", "Level pictures", "Compare the ground from one camera")
                                    .off(Some("The game cannot draw another hour without changing the level clock")).show(ui);
                            });
                        });
                    });
                }
            });
        });
        ground.fill(|area| {
            area.pad(Pad::all(space::EDGE)).draw(ui, |area| {
                column(ui, |body| {
                    body.band(day::MATCH_HEIGHT, |row| {
                        across(ui, row.size(), &[Len::REST; 4], space::WORD, |i, cell| {
                            let at = hours[i];
                            let label = env::clock(at);
                            let tip = Tip::new(&label, "Show this hour. Right-click or Shift+F10 to pin the current hour or reset this sample");
                            let on = day::ground(ui, &format!("ground-{i}"), cell.width(), tip, lights[i], (at - hour).abs() < NEAR);
                            if on.clicked {
                                to = Some(at);
                            }
                            if let Some(_menu) = menu::context(ui, &format!("ground-options-{i}"), &on) {
                                if MenuRow::new("pin", &format!("Pin {}", env::clock(hour))).does("Replace this comparison hour for this session").show(ui) {
                                    self.pins[i] = Some(hour);
                                }
                                if MenuRow::new("reset", "Reset hour").does("Restore this sample to its original hour").show(ui) {
                                    self.pins[i] = None;
                                }
                            }
                        });
                    });
                    body.put(|_| words::muted(ui, format!("{} · {selected}   |   Static build · {build}", env::clock(hour))));
                });
            });
        });
        if let Some([angle, speed]) = wind {
            let dial = |name, value, range| sky.turn_dial(name, hour, sky_edit::Worth::Number { value, range, unit: "" })
                .map_err(|_| "Cannot change the wind at this hour".to_owned());
            let ops = [dial("wind.towards", angle, [-360.0, 360.0])?, dial("wind.speed", speed, [0.0, 1000.0])?];
            cx.app.level_sky_edit_all(&ops)?;
        } else if let Some([azimuth, up]) = sun {
            env::set_sun(cx.app, azimuth, up)?;
        } else if let Some(at) = to {
            go(cx.app, at)?;
        }
        Ok(())
    }

    /// The rows, made again when what they are of has changed.
    fn rows(&mut self, app: &App) -> Rc<Vec<DayRow>> {
        let (sky, fog) = (app.level_sky(), app.session.fog());
        let air = app.sky_fog().map(|f| &f.id);
        // Of a sky's own the ramps go by the hour, and its rows do not.
        let ramps = if sky.is_some() { Ramps::default() } else { app.level_air().ramps };
        let volumes = app.volumes_off().is_none();
        let same = |s: &&Sheet| {
            s.sky.as_ref() == sky && s.fog.as_ref() == fog && s.air.as_ref() == air && s.ramps == ramps && s.volumes == volumes && s.view == self.view
        };
        if let Some(sheet) = self.sheet.as_ref().filter(same) {
            return sheet.rows.clone();
        }
        let rows = Rc::new(app.day_rows(&self.view));
        self.sheet = Some(Sheet { sky: sky.cloned(), fog: fog.cloned(), air: air.cloned(), ramps, volumes, view: self.view.clone(), rows: rows.clone() });
        rows
    }

    /// The row that is picked, or the first.
    fn row<'r>(&self, rows: &'r [DayRow]) -> Option<&'r DayRow> {
        self.row_picked().and_then(|n| rows.get(n)).or(rows.first())
    }

    fn row_picked(&self) -> Option<usize> {
        self.span.picked.iter().find_map(|item| match item {
            Item::Track(n) => Some(*n as usize),
            Item::Key(k) => Some(of(*k).0),
            Item::Clip(_) => None,
        })
    }

    /// What is picked in the list or in the picture.
    fn lead(app: &App, whose: Whose) -> Option<Line> {
        match whose {
            Whose::Fog => Some(app.fog.placing.picked.clone().map_or(Line::Level, Line::Place)),
            Whose::Sky if app.sky_sun_picked() => Some(Line::Sky("sun".into())),
            Whose::Sky => app.sky_picked().lead().and_then(sky_list::Item::layer).map(|id| Line::Sky(id.to_owned())),
        }
    }

    /// Picks that here as well.
    fn follow(&mut self, app: &App, rows: &[DayRow], whose: Whose) {
        if self.held.is_some() {
            return;
        }
        if whose == Whose::Fog && app.fog.placing.keys.is_empty() {
            self.span.picked.retain(|item| !matches!(item, Item::Key(_)));
        }
        let lead = Self::lead(app, whose);
        if self.led.as_ref() == Some(&lead) {
            return;
        }
        let row = lead.as_ref().and_then(|line| rows.iter().position(|row| row.of.line == *line));
        match row {
            Some(n) => {
                self.span.pick(Item::Track(n as u32));
                self.span.show_track(n as u32);
            }
            None => self.span.picked.clear(),
        }
        self.led = Some(lead);
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, rows: &[DayRow], whose: Whose, hour: f32) -> Result<(), String> {
        let ui = cx.ui;
        let runs = cx.app.pairing.environment.playing();
        let mut done = Ok(());
        let (icon, name, does) = if runs {
            (Icon::Pause, "Hold the day", "Stays at the hour it is")
        } else {
            (Icon::Play, "Run the day", "The hours go by, in the picture and in a game that runs")
        };
        crate::ui::kit::bar::action_group_spaced(ui, space::icon(), |row| {
    if row.item(size::RULER, |ui| Tool::new("day-play", icon, name, does).key(Bound::Own("Space")).side(size::RULER).show(ui)) {
                done = env::set_playing(cx.app, !runs).map(drop);
            }
            let does = "Keeps what the picked row is at this hour. Go to another hour, change it there, and it goes from one to the other";
            let off = runs.then_some("The day runs. Hold it first");
            if row.item(size::RULER, |ui| Tool::new("day-key", Icon::Key, "A key at this hour", does).key(Bound::Own("K")).side(size::RULER).off(off).show(ui))
                && let Some(row) = self.row(rows)
            {
                done = self.key(cx, &row.of, whose, hour);
            }
            let does = match whose {
                Whose::Fog => "Rows for the sky, its light and its weather as well",
                Whose::Sky => "Rows for the mist as well, and for what has no keys yet",
            };
            if row.item(size::RULER, |ui| Tool::new("day-all", Icon::Layers, "Every part", does).side(size::RULER).switch(self.view.all).show(ui)) {
                self.view.all = !self.view.all;
                // The rows have other numbers.
                self.span.picked.clear();
                self.led = None;
            }
        });
        done
    }

    fn timeline(&mut self, cx: &Cx<'_, '_>, rows: &[DayRow], room: [f32; 2]) -> Vec<Hit> {
        let held = self.held.as_ref().filter(|h| h.rows.len() == rows.len());
        let high = if self.high > 0.0 { self.high } else { HIGH };
        // In a drag a row has the keys and the height it had, and the line and
        // the colours it has by now.
        let shown: Vec<DayRow> = rows
            .iter()
            .enumerate()
            .map(|(n, row)| match held.map(|h| &h.rows[n]) {
                Some(was) => DayRow { hours: was.hours.clone(), ends: was.ends, ..row.clone() },
                None => row.clone(),
            })
            .collect();
        let words: Vec<[String; 3]> = shown.iter().map(|row| [note(row, self.span.head), number(row.ends[1]), number(row.ends[0])]).collect();
        let icon = |line: &Line| match line {
            Line::Sky(part) if part == "sky" => Icon::Colour,
            Line::Sky(part) => cx.app.level_sky().and_then(|sky| sky.layer(part)).map_or(Icon::Sky, |layer| layers::icon(&layer.kind)),
            _ => Icon::Fog,
        };
        let tracks: Vec<Track<'_>> = shown
            .iter()
            .zip(&words)
            .enumerate()
            .map(|(n, (row, [note, top, foot]))| {
                let along = |i: usize, of: usize| i as f32 / (of.max(2) - 1) as f32 * DAY;
                let line = |(i, value): (usize, &f32)| [along(i, row.line.len()), row.share(*value)];
                let keys = row.hours.iter().enumerate().map(|(k, at)| {
                    let at = held.and_then(|h| h.now.get(&id(n, k))).map_or(*at, |key| key.at);
                    Key { id: id(n, k), at, value: row.share_at(at) }
                });
                let value = row.of.value.is_some();
                Track {
                    id: n as u32,
                    depth: u8::from(value),
                    icon: (!value).then(|| icon(&row.of.line)),
                    name: &row.name,
                    does: does(row),
                    note,
                    folds: row.open,
                    high: if row.line.is_empty() { 0.0 } else { high },
                    keys: keys.collect(),
                    lines: if row.line.len() > 1 { vec![row.line.iter().enumerate().map(line).collect()] } else { Vec::new() },
                    inks: &INK,
                    washes: row.washes.iter().enumerate().map(|(i, ink)| (along(i, row.washes.len()), *ink)).collect(),
                    ends: (value && !row.line.is_empty()).then_some([top.as_str(), foot.as_str()]),
                    muted: matches!(row.of, Of { line: Line::Level | Line::Place(_), value: None }).then_some(row.hidden),
                    ..Track::default()
                }
            })
            .collect();
        Timeline { id: "day", length: DAY, clock: Clock::Hours, step: STEP, tracks: &tracks, marks: &[], range: None, snap: true, takes: None, off: None }
            .show(cx.ui, room, &mut self.span)
    }

    fn hit(&mut self, cx: &mut Cx<'_, '_>, rows: &Rc<Vec<DayRow>>, whose: Whose, hour: f32, hit: Hit) -> Result<(), String> {
        match hit {
            Hit::Head { at, .. } => {
                // Comma and full stop go as far here as over the picture.
                let by = [(Press::Comma, -QUARTER), (Press::Period, QUARTER)];
                match by.into_iter().find(|(key, _)| cx.ui.is_key_pressed(*key)) {
                    Some((_, by)) => go(cx.app, (hour + by).rem_euclid(DAY)),
                    None => go(cx.app, at),
                }
            }
            Hit::Open(Item::Key(key)) => keyed(rows, key).map_or(Ok(()), |(_, at)| go(cx.app, at)),
            Hit::Play => {
                let on = !cx.app.pairing.environment.playing();
                env::set_playing(cx.app, on).map(drop)
            }
            Hit::Picked => {
                self.pick(cx.app, rows, whose);
                Ok(())
            }
            Hit::Folded(n) => {
                if let Some(row) = rows.get(n as usize) {
                    self.fold(row.of.line.clone());
                }
                Ok(())
            }
            Hit::Muted(n) => match rows.get(n as usize) {
                Some(DayRow { of: Of { line: Line::Level, .. }, hidden, .. }) => cx.app.mist_hide(None, !hidden),
                Some(DayRow { of: Of { line: Line::Place(id), .. }, hidden, .. }) => cx.app.mist_hide(Some(id.as_str()), !hidden),
                _ => Ok(()),
            },
            Hit::High { high, .. } => {
                self.high = high;
                Ok(())
            }
            Hit::AddKey { track, at, .. } => rows.get(track as usize).map_or(Ok(()), |row| self.key(cx, &row.of, whose, at)),
            Hit::KeysMoved { keys, done } => self.moved(cx.app, rows, whose, &keys, done),
            Hit::Menu { on, at, anchor } => {
                self.menu = (on, at);
                menu::open_at(cx.ui, MENU, anchor);
                Ok(())
            }
            // The Fog tool has Delete for itself, and has the picked keys.
            Hit::Delete if whose == Whose::Sky => self.delete(cx.app, rows),
            _ => Ok(()),
        }
    }

    /// Shows a row for each value of a line, or puts them away.
    fn fold(&mut self, line: Line) {
        if !self.view.open.remove(&line) {
            self.view.open.insert(line);
        }
        // The rows under it have other numbers.
        self.span.picked.clear();
        self.led = None;
    }

    /// What is picked here is for the pane and the picture too.
    fn pick(&mut self, app: &mut App, rows: &[DayRow], whose: Whose) {
        let line = self.row_picked().and_then(|n| rows.get(n)).map(|row| row.of.line.clone());
        match line {
            Some(Line::Place(id)) => app.fog.placing.pick(Some(id)),
            Some(Line::Air | Line::Level) => app.fog.placing.pick(None),
            Some(Line::Sky(part)) if part == "sun" && self.span.picked.len() == 1 => app.sky_pick_sun(),
            Some(Line::Sky(_)) => {
                // What of the sky is not in its list, as the horizon, picks nothing.
                let mut picked = Vec::new();
                for item in &self.span.picked {
                    let n = match item {
                        Item::Track(n) => *n as usize,
                        Item::Key(key) => of(*key).0,
                        Item::Clip(_) => continue,
                    };
                    let Some(Line::Sky(part)) = rows.get(n).map(|row| &row.of.line) else { continue };
                    let item = sky_list::Item::Layer(part.clone());
                    if app.level_sky().is_some_and(|sky| sky.layer(part).is_some()) && !picked.contains(&item) {
                        picked.push(item);
                    }
                }
                if !picked.is_empty() {
                    app.sky_pick(picked);
                }
            }
            None => {}
        }
        self.hand_over(app, rows, whose);
        self.led = Some(Self::lead(app, whose));
    }

    /// Delete and Up and Down of the Fog tool are of the keys picked here.
    fn hand_over(&self, app: &mut App, rows: &[DayRow], whose: Whose) {
        if whose == Whose::Fog {
            app.fog.placing.keys = self.keys(rows);
        }
    }

    /// The picked keys, by their rows and their hours.
    fn keys(&self, rows: &[DayRow]) -> Vec<(Of, f32)> {
        let key = |item: &Item| {
            let Item::Key(key) = item else { return None };
            let (row, at) = keyed(rows, *key)?;
            Some((rows[row].of.clone(), at))
        };
        self.span.picked.iter().filter_map(key).collect()
    }

    /// Picks the keys that are at these hours by now: one that was put in, or
    /// went past another, gives others new numbers.
    fn pick_at(&mut self, app: &mut App, whose: Whose, keys: &[(Of, f32)]) {
        let rows = self.rows(app);
        let find = |(of, hour): &(Of, f32)| {
            let n = rows.iter().position(|row| row.of == *of)?;
            let k = rows[n].hours.iter().position(|at| (at - hour).abs() < NEAR)?;
            Some(Item::Key(id(n, k)))
        };
        self.span.picked = keys.iter().filter_map(find).collect();
        self.hand_over(app, &rows, whose);
    }

    /// A key at an hour of a row, and the clock there.
    fn key(&mut self, cx: &mut Cx<'_, '_>, of: &Of, whose: Whose, hour: f32) -> Result<(), String> {
        let hour = hour.clamp(0.0, LAST);
        cx.app.day_key(of, hour)?;
        if let Line::Place(id) = &of.line {
            cx.app.fog.placing.pick(Some(id.clone()));
            self.led = Some(Self::lead(cx.app, whose));
        }
        self.pick_at(cx.app, whose, &[(of.clone(), hour)]);
        go(cx.app, hour)
    }

    fn delete(&mut self, app: &mut App, rows: &[DayRow]) -> Result<(), String> {
        let keys = self.keys(rows);
        app.fog.placing.keys.clear();
        self.span.picked.retain(|item| !matches!(item, Item::Key(_)));
        if keys.is_empty() { Ok(()) } else { app.day_unkey(&keys) }
    }

    fn moved(&mut self, app: &mut App, rows: &Rc<Vec<DayRow>>, whose: Whose, keys: &[Key], done: bool) -> Result<(), String> {
        let held = self.held.get_or_insert_with(|| Held { rows: rows.clone(), now: BTreeMap::new() });
        let mut moves = Vec::new();
        for key in keys {
            let Some((n, from)) = keyed(&held.rows, key.id) else { continue };
            let row = &held.rows[n];
            let to = key.at.clamp(0.0, LAST);
            let was = row.share_at(from);
            let value = key.value.filter(|v| was.is_some_and(|was| (v - was).abs() > LEVEL)).map(|v| row.value(v));
            held.now.insert(key.id, Key { at: to, ..*key });
            moves.push(Move { of: row.of.clone(), from, to, value });
        }
        let did = app.day_move(&moves, done);
        if done {
            (self.held, self.led) = (None, Some(Self::lead(app, whose)));
            let now: Vec<(Of, f32)> = moves.into_iter().map(|m| (m.of, m.to)).collect();
            self.pick_at(app, whose, &now);
        }
        let said = std::mem::replace(&mut self.refused, did.is_err() && !done);
        if said { Ok(()) } else { did }
    }

    /// The menu of a row, a key or nothing.
    fn list(&mut self, cx: &mut Cx<'_, '_>, rows: &[DayRow], whose: Whose) -> Result<(), String> {
        let ui = cx.ui;
        let Some(_menu) = menu::popup(ui, MENU) else { return Ok(()) };
        let (on, at) = self.menu;
        let key = if let Some(Item::Key(key)) = on { keyed(rows, key) } else { None };
        let row = match on {
            Some(Item::Track(n)) => rows.get(n as usize),
            _ => key.and_then(|(n, _)| rows.get(n)),
        };
        let at = key.map_or(at, |(_, at)| at).clamp(0.0, LAST);
        let mut done = Ok(());
        let words = format!("Go to {}", env::clock(at));
        if MenuRow::new("day-go", &words).does("The level as it is at that hour").icon(Icon::Clock).show(ui) {
            done = go(cx.app, at);
        }
        if whose == Whose::Sky && cx.app.level_sky().is_some() {
            for i in 0..4 {
                let was = self.pins[i].unwrap_or(i as f32 * 6.0);
                if MenuRow::new(&format!("pin-{i}"), &format!("Replace {} with {}", env::clock(was), env::clock(at)))
                    .does("Pin the hour here in the ground strip").show(ui) {
                    self.pins[i] = Some(at);
                }
            }
        }
        if let Some(row) = row.filter(|_| key.is_none()) {
            let words = format!("A key at {}", env::clock(at));
            if MenuRow::new("day-add", &words).does("Keeps what it is at that hour").icon(Icon::Key).show(ui) {
                done = self.key(cx, &row.of, whose, at);
            }
        }
        if let Some(row) = row
            && let Some(open) = row.open
        {
            let words = if open { "Put its values away" } else { "A row for each value" };
            if MenuRow::new("day-open", words).does("Each value has keys of its own there").show(ui) {
                self.fold(row.of.line.clone());
            }
        }
        if key.is_some() {
            menu::rule(ui);
            if MenuRow::new("day-take", "Take the picked keys out").does("Without its last key a thing is the same all day").danger().key(Bound::Own("Delete")).show(ui) {
                done = self.delete(cx.app, rows);
            }
        }
        done
    }
}

fn go(app: &mut App, hour: f32) -> Result<(), String> {
    env::set_hour(app, hour.clamp(0.0, LAST)).map(drop)
}

fn number(value: f32) -> String {
    if value.abs() < 10.0 { format!("{value:.2}") } else { format!("{value:.0}") }
}

/// What is at the right of a row's name: of a number what it is at `hour`.
fn note(row: &DayRow, hour: f32) -> String {
    let number = row.of.value.as_ref().and_then(|_| row.share_at(hour)).map(|share| number(row.value(share)));
    match (number, row.hidden, row.hours.len()) {
        (Some(number), ..) if row.unit.is_empty() => number,
        (Some(number), ..) => format!("{number} {}", row.unit),
        (None, true, _) => "hidden".to_owned(),
        (None, false, 0) => "all day".to_owned(),
        (None, false, 1) => "1 key".to_owned(),
        (None, false, n) => format!("{n} keys"),
    }
}

fn does(row: &DayRow) -> &'static str {
    match (&row.of.value, row.open, row.line.is_empty()) {
        (None, None, _) => "The colour of the air, which is the same all day. The air of a map made here goes by the hour",
        (None, ..) if row.hours.is_empty() => "The same all day. Double click its line for a key there. Its arrow shows a row for each value",
        (None, _, false) => "Its colour, and how much of it there is, over the day. A key holds all of it. Drag one along for its hour, and up for more. Its arrow shows a row for each value",
        (None, ..) => "Its colour over the day. A key holds all that changes of it. Drag one to another hour. Its arrow shows a row for each value",
        (Some(_), _, false) => "This value alone. Drag a key along for its hour, and up for more. Double click for another",
        (Some(_), ..) => "This colour alone. Drag a key to another hour. Double click for another",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: Option<&str>, hours: &[f32]) -> DayRow {
        DayRow {
            of: Of { line: Line::Level, value: value.map(str::to_owned) },
            name: String::new(),
            hidden: false,
            open: None,
            hours: hours.to_vec(),
            line: vec![1.0, 3.0],
            ends: [0.0, 4.0],
            unit: "units",
            washes: Vec::new(),
        }
    }

    #[test]
    fn a_keys_number_has_its_row_and_its_place() {
        assert_eq!([id(0, 0), id(2, 5), id(33, 1023)].map(of), [(0, 0), (2, 5), (33, 1023)]);
        let rows = [row(None, &[6.0]), row(None, &[3.0, 9.0])];
        assert_eq!(keyed(&rows, id(1, 1)), Some((1, 9.0)));
        assert!(keyed(&rows, id(1, 2)).is_none() && keyed(&rows, id(9, 0)).is_none());
    }

    #[test]
    fn a_value_says_what_it_is_and_a_part_how_many_keys_it_has() {
        assert_eq!(note(&row(Some("ceiling"), &[6.0]), 12.0), "2.00 units");
        assert_eq!([&[][..], &[6.0], &[6.0, 9.0]].map(|hours| note(&row(None, hours), 12.0)), ["all day", "1 key", "2 keys"]);
    }
}
