//! The pane under the picture: the cinematic's tracks on the kit's timeline
//! (docs/apps/studio/design/cinematic.md, "Tracks"), with the buttons that
//! play it over them. A press or a drag on a bar becomes a
//! [`Change`] of the package's document, or an edit of a level's own script
//! where that can hold it.

use std::collections::BTreeMap;

use ::workspace::cinematic::timeline::{Clip, Fade, Kind, SoundSource, Timeline, What};
use ::workspace::cinematic::{Change, Edge, Ripple};

use super::{Document, act, change, drag, drops, fixed, menus, own, secs, ticks};
use crate::app::cinematics::acts::{self, Heard};
use crate::app::cinematics::authored::Pick;
use crate::app::cinematics::sheet::{self, Ask, On, Sheet, Sort};
use crate::app::cinematics::timeline::{self as script, SPEEDS, Target, TimeDisplay};
use crate::app::{Action, App, CinematicAction};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::timeline::{self as kit, Clock, Hit, Item, Span, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, feedback, menu, tabs};
use crate::ui::shell::Cx;

/// How tall the pane starts.
pub(super) const HIGH: f32 = size::CINEMATIC_TIMELINE;
/// How tall a curve is while every curve shows.
const CURVE: f32 = 44.0;
/// The time on the ruler with nothing on it, in ticks.
const NOTHING: u32 = 14 * hs::cinematic::TICKS_PER_SECOND;
const FRAME: f32 = 1.0 / hs::cinematic::TICKS_PER_SECOND as f32;
const MENU: &str = "##cine-menu";
const SPEED_W: f32 = size::VALUE_ROW_INLINE;

const SIDES: [(&str, &str); 2] = [("Clips", "The bars, with a curve where one is folded open"), ("Curves", "Every curve, tall enough to work on")];
const TIMES: [(&str, &str); 2] = [("Seconds", "Writes times in seconds"), ("Frames", "Writes times in frames, 30 a second")];

/// How fast the menu of speeds plays.
const FAST: [f32; 6] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0];

/// The end of a bar in hand, and the shots either side of it when two meet
/// there.
#[derive(Clone, Copy, Debug)]
struct End {
    clip: u64,
    edge: Edge,
    /// The shots that meet there, first and second.
    meets: Option<(u64, u64)>,
    /// Option was down: what is after it moves along.
    all: bool,
}

#[derive(Default)]
pub(super) struct Tracks {
    pub span: Span,
    /// The rows a press opened or folded.
    open: BTreeMap<u32, bool>,
    highs: BTreeMap<u32, f32>,
    /// What the menu that is open is of, and the tick it was asked at.
    menu: (Option<Item>, u32),
    /// What was picked when the screen last looked, here and by its target
    /// in a level's own.
    own: Option<Pick>,
    level: Option<Target>,
    end: Option<End>,
    /// A script's bar while it is dragged: the script changes once, when it
    /// is let go.
    ghost: Option<(u32, [f32; 2])>,
    heard: BTreeMap<String, Option<Heard>>,
    sight: Option<[f32; 2]>,
    /// The cinematic these are of.
    of: Option<String>,
    /// The pane has the keyboard: the kit's timeline answers its keys.
    pub focused: bool,
}

pub(super) fn icon(sort: Sort) -> Icon {
    match sort {
        Sort::Camera => Icon::Camera,
        Sort::Person => Icon::Players,
        Sort::Vehicle => Icon::Vehicle,
        Sort::Line => Icon::Mic,
        Sort::Walk => Icon::Path,
        Sort::Face => Icon::Mouth,
        Sort::Weapon => Icon::Weapon,
        Sort::Sound => Icon::Sound,
        Sort::Light => Icon::Light,
        Sort::Effect => Icon::Effect,
        Sort::Title => Icon::Text,
        Sort::Fade => Icon::Moon,
        Sort::Sun => Icon::Sun,
        Sort::Event => Icon::Script,
        Sort::Folder => Icon::Folder,
        Sort::Points => Icon::Target,
        Sort::Curve => Icon::Curve,
    }
}

fn colour(sort: Sort) -> [f32; 4] {
    match sort {
        Sort::Camera | Sort::Points => ink::PICTURE,
        Sort::Person | Sort::Vehicle | Sort::Walk | Sort::Face | Sort::Weapon => ink::PERSON,
        Sort::Line | Sort::Light | Sort::Sun => ink::LIGHT,
        Sort::Sound => ink::SOUND,
        Sort::Effect => ink::PARTICLE,
        Sort::Title | Sort::Fade => ink::TITLE,
        Sort::Event => ink::EVENT,
        Sort::Folder | Sort::Curve => ink::THING,
    }
}

/// What a row, a bar or a key of a package's own picks.
fn pick_of(sheet: &Sheet, item: Item) -> Option<Pick> {
    match item {
        Item::Clip(id) => Some(Pick::Clip(u64::from(id))),
        Item::Key(id) => sheet.keys.get(&id).map(|k| Pick::Clip(k.clip)),
        Item::Track(id) => match sheet.on.get(&id)? {
            On::Track(track) | On::Prop { track, .. } => Some(Pick::Track(*track)),
            On::Actor(..) => Some(Pick::Track(u64::from(id))),
            On::Missing(_) | On::Script(_) => None,
        },
    }
}

fn item_of(pick: Pick) -> Option<Item> {
    match pick {
        Pick::Clip(id) => Some(Item::Clip(id as u32)),
        Pick::Track(id) => Some(Item::Track(id as u32)),
        _ => None,
    }
}

/// The part of `heard` that `clip` plays, over its bar.
fn wave_of(heard: &Heard, clip: &Clip, looped: bool) -> Vec<f32> {
    if heard.wave.is_empty() {
        return Vec::new();
    }
    let parts = (clip.len * 2).clamp(8, 2000);
    let long = f64::from(heard.ticks.max(1));
    (0..parts)
        .map(|i| {
            let at = clip.content(f64::from(clip.at) + f64::from(clip.len) * (f64::from(i) + 0.5) / f64::from(parts)) / long;
            let at = if looped { at.rem_euclid(1.0) } else { at };
            if !(0.0..1.0).contains(&at) { 0.0 } else { heard.wave[(at * heard.wave.len() as f64) as usize] }
        })
        .collect()
}

/// The sound `clip` plays by itself, and whether it goes round.
fn sound_of(clip: &Clip) -> Option<(&str, bool)> {
    match &clip.what {
        What::Dialogue(l) => Some((l.sound.as_str(), false)),
        What::Sound(s) => match &s.source {
            SoundSource::Tag { sound, looped } => Some((sound.as_str(), *looped)),
            SoundSource::Mix { .. } => None,
        },
        _ => None,
    }
}

/// What dragging one end of a bar does: the line between two shots moves
/// both, unless Option keeps what is after it as long as it was.
fn trim(end: &End, to: u32) -> Change {
    match (end.meets, end.all) {
        (Some((left, right)), false) => Change::Roll { left, right, to },
        (Some((left, _)), true) => Change::Trim { clip: left, edge: Edge::End, to, ripple: Ripple::All },
        (None, all) => Change::Trim { clip: end.clip, edge: end.edge, to, ripple: if all { Ripple::All } else { Ripple::Off } },
    }
}

/// The end of `clip` a drag moved, for the whole of the drag.
fn taken(line: &Timeline, clip: &Clip, from: u32, to: u32, all: bool) -> Option<End> {
    let edge = match (from != clip.at, to != clip.end()) {
        (true, _) => Edge::Start,
        (_, true) => Edge::End,
        _ => return None,
    };
    let shot = clip.what.kind() == Kind::Camera;
    let meets = match edge {
        Edge::Start => acts::before(line, clip).map(|left| (left, clip.id)),
        Edge::End => acts::after(line, clip).map(|right| (clip.id, right)),
    };
    Some(End { clip: clip.id, edge, meets: meets.filter(|_| shot), all })
}

/// The changes that put keys at the times and heights the timeline says.
/// Keys that move to the right go from the last, so none runs into the
/// next.
fn keys_moved(line: &Timeline, sheet: &Sheet, keys: &[kit::Key]) -> Vec<Change> {
    let mut moves: Vec<(bool, u32, Change)> = Vec::new();
    for k in keys {
        let Some(of) = sheet.keys.get(&k.id) else { continue };
        let to = ticks(k.at);
        let row = line.main.track_of(of.clip).ok().map(|t| sheet::prop_row(t.id, of.prop));
        let was = row.and_then(|r| sheet.line(r)).and_then(|l| l.dots.iter().find(|d| d.id == k.id)).and_then(|d| d.high);
        let ends = row.and_then(|r| sheet.on.get(&r)).and_then(|on| if let On::Prop { ends, .. } = on { Some(*ends) } else { None });
        let value = match (k.value, was, ends) {
            (Some(high), Some(was), Some([lo, hi])) if (high - was).abs() > 1e-4 => Some(vec![lo + (hi - lo) * f64::from(high)]),
            _ => None,
        };
        if to != of.at || value.is_some() {
            moves.push((to > of.at, of.at, Change::MoveKey { clip: of.clip, prop: of.prop.into(), from: of.at, to, value }));
        }
    }
    moves.sort_by_key(|(later, at, _)| if *later { (0, u32::MAX - at) } else { (1, *at) });
    moves.into_iter().map(|(.., change)| change).collect()
}

/// Why the playing buttons rest.
fn nothing(app: &App) -> Option<&'static str> {
    (app.cinematics.row().is_none() || app.cinematics.length() == 0).then_some("There is nothing to play yet")
}

impl Tracks {
    pub(super) fn with_editor_ruler() -> Self {
        Self { span: Span::editor_ruler(size::LEFT.0), ..Self::default() }
    }

    /// The rows there are now.
    pub(super) fn sheet(&self, app: &App) -> Result<Sheet, String> {
        let tool = &app.cinematics;
        if let Some((_, line)) = own(app) {
            let open = |id: u32, was: bool| self.open.get(&id).copied().unwrap_or(was);
            // With no level read, nobody is said to be missing.
            let object = |name: &str| app.session.scenario().is_none_or(|_| app.object_named(name).is_some());
            return Ok(sheet::of_line(&line, &Ask { open: &open, object: &object, curves: tool.view.curves }));
        }
        match (tool.row(), &tool.piece) {
            (Some(_), Some(Err(why))) => Err(why.clone()),
            (Some(_), Some(Ok(piece))) => {
                let tracks = sheet::sorted(app.cinematic_tracks().unwrap_or_default());
                Ok(sheet::of_script(piece, &tracks, tool.length()))
            }
            _ => Ok(Sheet::nothing()),
        }
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::ui::kit::layout::{Area, Dock};
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        self.focused = cx.focused;
        if self.of != cx.app.cinematics.selected {
            self.of.clone_from(&cx.app.cinematics.selected);
            self.open.clear();
            self.ghost = None;
            self.end = None;
            self.span.fit();
        }
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            self.bar(cx, head.width());
        });
        let sheet = match self.sheet(cx.app) {
            Ok(sheet) => sheet,
            Err(why) => {
                pane.fill(|body| feedback::empty(ui, "cine-unread", Icon::Script, "Its script does not read", &why, None, body.size()));
                return;
            }
        };
        self.follow(cx, &sheet);
        self.hear(cx.app);
        let hits = pane.fill(|timeline| self.show(cx, &sheet, timeline.size())).unwrap_or_default();
        for hit in hits {
            self.hit(cx, &sheet, hit);
        }
        // What is in sight, for `cinematic.view`.
        let sight = self.span.sight().map(|s| s.map(|t| t / FRAME));
        if sight != self.sight {
            self.sight = sight;
            cx.actions.push(act(CinematicAction::View(script::View { sight, ..cx.app.cinematics.view })));
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            let (item, at) = self.menu;
            menus::on_timeline(cx, &sheet, item, at);
        }
    }

    /// Take over what was picked, or looked at, elsewhere.
    fn follow(&mut self, cx: &Cx<'_, '_>, sheet: &Sheet) {
        let tool = &cx.app.cinematics;
        if !self.span.scrubbing() {
            self.span.head = secs(tool.shown_tick());
        }
        if tool.view.sight != self.sight {
            self.sight = tool.view.sight;
            self.span.look(self.sight.map(|s| s.map(|t| t * FRAME)));
        }
        let own = tool.authored.picked.filter(|_| tool.shown_authored().is_some());
        let level = tool.picked.clone().filter(|_| tool.shown_authored().is_none());
        if own == self.own && level == self.level {
            return;
        }
        let item = own.and_then(item_of).or_else(|| level.as_ref().and_then(|t| sheet.number_of(t)).map(Item::Clip));
        (self.own, self.level) = (own, level);
        match item {
            Some(item) => {
                self.span.pick(item);
                let row = match item {
                    Item::Clip(id) => sheet.bar(id).map(|(line, _)| line.id),
                    Item::Track(id) => Some(id),
                    Item::Key(_) => None,
                };
                if let Some(row) = row {
                    self.span.show_track(row);
                }
            }
            None => self.span.picked.clear(),
        }
    }

    /// Decode one more of the sounds that are shown, a frame, and one that is
    /// still read again.
    fn hear(&mut self, app: &mut App) {
        let Some((_, line)) = own(app) else { return };
        let next = line.main.tracks.iter().flat_map(|t| &t.clips).filter_map(sound_of).map(|(path, _)| path).find(|p| self.heard.get(*p).is_none_or(|h| h.as_ref().is_some_and(|h| h.reading)));
        if let Some(path) = next {
            let heard = app.cinematic_heard(path);
            self.heard.insert(path.to_owned(), heard);
            crate::perf::keep_drawing("cinematic sound");
        }
    }

    fn show(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, room: [f32; 2]) -> Vec<Hit> {
        let ui = cx.ui;
        let app = &*cx.app;
        let tool = &app.cinematics;
        let line = own(app).map(|(_, line)| line);
        let Self { span, highs, heard, ghost, .. } = self;
        // The sound of a row, over its first bar.
        let waves: Vec<Vec<f32>> = sheet
            .lines
            .iter()
            .map(|l| {
                let clip = l.bars.first().filter(|_| matches!(l.sort, Sort::Sound | Sort::Line)).and_then(|b| line.as_ref()?.main.clip(u64::from(b.id)).ok());
                let sound = clip.and_then(sound_of);
                let heard = sound.and_then(|(path, _)| heard.get(path)?.as_ref());
                match (clip, sound, heard) {
                    (Some(clip), Some((_, looped)), Some(heard)) => wave_of(heard, clip, looped),
                    _ => Vec::new(),
                }
            })
            .collect();
        let tracks: Vec<kit::Track<'_>> = sheet
            .lines
            .iter()
            .zip(&waves)
            .map(|(l, wave)| {
                let curve = l.sort == Sort::Curve && tool.view.curves;
                kit::Track {
                    id: l.id,
                    depth: l.depth,
                    icon: Some(icon(l.sort)),
                    name: &l.name,
                    does: &l.does,
                    note: &l.note,
                    folds: l.folds,
                    high: highs.get(&l.id).copied().unwrap_or(if curve { CURVE } else { 0.0 }),
                    clips: l
                        .bars
                        .iter()
                        .map(|b| {
                            let [from, to] = ghost.filter(|(id, _)| *id == b.id).map_or([secs(b.from), secs(b.to)], |(_, at)| at);
                            kit::Clip {
                                id: b.id,
                                from,
                                to,
                                spread: None,
                                name: &b.name,
                                does: &b.does,
                                colour: colour(b.sort),
                                moves: b.moves,
                                trims: b.trims,
                                fades: b.fades.map(|f| f.map(secs)),
                                ..kit::Clip::default()
                            }
                        })
                        .collect(),
                    keys: l.dots.iter().map(|d| kit::Key { id: d.id, at: secs(d.at), value: d.high }).collect(),
                    lines: l.curves.iter().map(|c| c.iter().map(|(t, v)| [t * FRAME, *v]).collect()).collect(),
                    ends: l.ends.as_ref().map(|[top, foot]| [top.as_str(), foot.as_str()]),
                    wave,
                    muted: l.muted,
                    wrong: l.wrong.as_deref(),
                    ..kit::Track::default()
                }
            })
            .collect();
        let timed = line.iter().flat_map(|l| &l.main.marks).map(|m| kit::Mark { at: secs(m.from), name: &m.text });
        let marks: Vec<kit::Mark<'_>> = timed.chain(tool.markers_shown().iter().map(|m| kit::Mark { at: secs(m.tick), name: &m.name })).collect();
        let takes = |carried: &crate::ui::kit::drag::Carried| drops::judge(app, carried);
        let timeline = kit::Timeline {
            id: "cine",
            length: secs(if sheet.ticks > 0 { sheet.ticks.max(tool.length()) } else { NOTHING }),
            clock: if tool.view.time == TimeDisplay::Frames { Clock::Frames(1.0 / FRAME) } else { Clock::Seconds },
            step: FRAME,
            tracks: &tracks,
            marks: &marks,
            range: tool.view.range.map(|(a, z)| [secs(a), secs(z)]),
            snap: tool.view.snap,
            takes: Some(&takes),
            off: None,
        };
        timeline.show(ui, room, span)
    }

    fn hit(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, hit: Hit) {
        let view = cx.app.cinematics.view;
        match hit {
            Hit::Head { at, done } => {
                cx.actions.push(act(CinematicAction::Scrub(ticks(at))));
                if done {
                    cx.actions.push(act(CinematicAction::ScrubEnd));
                }
            }
            Hit::Play => play(cx.app, cx.actions),
            Hit::Range(range) => {
                let range = range.and_then(|r| script::clamp_range((ticks(r[0]), ticks(r[1])), cx.app.cinematics.length()));
                cx.actions.push(act(CinematicAction::View(script::View { range, ..view })));
            }
            Hit::Picked => self.picked(cx, sheet),
            Hit::Folded(id) => {
                let now = sheet.line(id).and_then(|l| l.folds).unwrap_or_default();
                self.open.insert(id, !now);
            }
            Hit::High { track, high } => {
                self.highs.insert(track, high);
            }
            Hit::Menu { on, at, anchor } => {
                self.menu = (on, ticks(at));
                menu::open_at(cx.ui, MENU, anchor);
            }
            Hit::Muted(row) => mute(cx, row),
            Hit::Open(item) => {
                if let Item::Clip(id) = item
                    && let Some((_, bar)) = sheet.bar(id)
                {
                    cx.actions.extend([act(CinematicAction::Scrub(bar.from)), act(CinematicAction::ScrubEnd)]);
                }
                cx.show_pane(super::PROPERTIES);
            }
            Hit::Delete => self.delete(cx),
            Hit::Duplicate => self.duplicate(cx),
            Hit::AddKey { track, at, value } => {
                let height = match sheet.on.get(&track) {
                    Some(On::Prop { ends: [lo, hi], .. }) => value.map(|v| lo + (hi - lo) * f64::from(v)),
                    _ => None,
                };
                key(cx, sheet, Some(Item::Track(track)), ticks(at), height);
            }
            Hit::Dropped { what, track, at } => {
                let place = drops::ahead(cx.app);
                drops::put(cx, &what, track.and_then(|t| sheet.on.get(&t)), ticks(at), place);
            }
            Hit::Moved { .. } | Hit::Trimmed { .. } | Hit::Faded { .. } | Hit::KeysMoved { .. } => match own(cx.app).map(|(_, line)| line) {
                Some(line) => self.dragged(cx, sheet, &line, hit),
                None => self.script_dragged(cx, sheet, hit),
            },
            // The cinematic's bar has no kept part.
            Hit::Kept { .. } | Hit::Spread { .. } | Hit::Switched(_) => {}
        }
    }

    /// One frame of a drag in a package's own, and the end of it.
    fn dragged(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, line: &Timeline, hit: Hit) {
        let (changes, done) = match hit {
            Hit::Moved { clips, done } => {
                let by = clips.first().and_then(|(id, from)| {
                    let clip = line.main.clip(u64::from(*id)).ok()?;
                    Some(i64::from(ticks(*from)) - i64::from(clip.at))
                });
                let ids = clips.iter().map(|(id, _)| u64::from(*id)).collect();
                let moved = by.filter(|by| *by != 0).map(|by| Change::MoveClips { clips: ids, by, to: None, ripple: Ripple::Off });
                (moved.into_iter().collect::<Vec<_>>(), done)
            }
            Hit::Trimmed { clip, from, to, done } => {
                let (from, to) = (ticks(from), ticks(to));
                let clip = line.main.clip(u64::from(clip)).ok();
                if self.end.is_none() {
                    self.end = clip.and_then(|c| taken(line, c, from, to, cx.ui.io().key_alt()));
                }
                let end = self.end;
                if done {
                    self.end = None;
                }
                let moved = match (end, clip) {
                    (Some(end), Some(clip)) => match end.edge {
                        Edge::Start if from != clip.at => Some(trim(&end, from)),
                        Edge::End if to != clip.end() => Some(trim(&end, to)),
                        _ => None,
                    },
                    _ => None,
                };
                (moved.into_iter().collect(), done)
            }
            Hit::Faded { clip, fades, done } => {
                let clip = line.main.clip(u64::from(clip)).ok();
                let faded = clip.and_then(|c| {
                    let [comes, goes] = fades.map(ticks);
                    let now = |was: Fade, ticks: u32| (was.ticks != ticks).then_some(Fade { ticks, ..was });
                    let (comes, goes) = (now(c.fade_in, comes), now(c.fade_out, goes));
                    (comes.is_some() || goes.is_some()).then(|| acts::fades(c.id, comes, goes))
                });
                (faded.into_iter().collect(), done)
            }
            Hit::KeysMoved { keys, done } => (keys_moved(line, sheet, &keys), done),
            _ => return,
        };
        if !changes.is_empty() {
            cx.actions.push(drag(changes));
        }
        if done {
            cx.actions.push(act(CinematicAction::AuthorEnd));
        }
    }

    /// The same in a level's own: the bar shows where it goes, and the
    /// script changes when it is let go.
    fn script_dragged(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet, hit: Hit) {
        let (id, at, done) = match hit {
            Hit::Moved { clips, done } => {
                let Some(&(id, from)) = clips.first() else { return };
                let Some((_, bar)) = sheet.bar(id) else { return };
                (id, [from, from + secs(bar.to - bar.from)], done)
            }
            Hit::Trimmed { clip, from, to, done } => (clip, [from, to], done),
            _ => return,
        };
        self.ghost = (!done).then_some((id, at));
        let (true, Some((_, bar)), Some(target)) = (done, sheet.bar(id), sheet.targets.get(&id)) else { return };
        let [from, to] = at.map(ticks);
        match target {
            Target::Shot(shot, _) if to != bar.to => {
                cx.actions.push(act(CinematicAction::Retime { shot: *shot, ticks: to.saturating_sub(bar.from).max(1) }));
            }
            Target::Call(span) if from != bar.from => cx.actions.push(act(CinematicAction::MoveCall { span: *span, tick: from })),
            _ => {}
        }
    }

    /// Something else is picked on the timeline.
    fn picked(&mut self, cx: &mut Cx<'_, '_>, sheet: &Sheet) {
        let last = self.span.picked.iter().next_back().copied();
        if cx.app.cinematics.shown_authored().is_some() {
            self.own = last.and_then(|item| pick_of(sheet, item));
            cx.actions.push(act(CinematicAction::AuthorPick(self.own)));
            return;
        }
        self.level = last.and_then(|item| match item {
            Item::Clip(id) => sheet.targets.get(&id).cloned(),
            Item::Track(id) => sheet.line(id).filter(|l| l.sort == Sort::Person).map(|l| Target::Actor(l.name.clone())),
            Item::Key(_) => None,
        });
        cx.actions.push(act(CinematicAction::Pick(self.level.clone())));
    }

    /// The bars that are picked, or the shot at the playhead with none.
    fn clips(&self, line: &Timeline, head: u32) -> Vec<u64> {
        let picked: Vec<u64> = self.span.picked.iter().filter_map(|i| if let Item::Clip(id) = i { Some(u64::from(*id)) } else { None }).collect();
        if picked.is_empty() {
            crate::app::cinematics::line::shot_at(line, head).map(|c| c.id).into_iter().collect()
        } else {
            picked
        }
    }

    /// Split what is picked at the playhead.
    pub(super) fn split(&self, cx: &mut Cx<'_, '_>) {
        let head = cx.app.cinematics.playhead;
        let Some((_, line)) = own(cx.app) else { return refuse(cx) };
        let inside = |id: &u64| line.main.clip(*id).is_ok_and(|c| c.at < head && head < c.end());
        let changes: Vec<Change> = self.clips(&line, head).into_iter().filter(inside).map(|clip| Change::Split { clip, at: head }).collect();
        if changes.is_empty() {
            cx.app.info("Put the playhead inside what is to be split");
        } else {
            cx.actions.push(change(changes));
        }
    }

    pub(super) fn duplicate(&self, cx: &mut Cx<'_, '_>) {
        let Some((_, line)) = own(cx.app) else { return refuse(cx) };
        let clips = self.clips(&line, cx.app.cinematics.playhead);
        if !clips.is_empty() {
            cx.actions.push(change(vec![Change::Duplicate { clips }]));
        }
    }

    /// Take away the keys that are picked, or the bars, or the tracks, or
    /// the camera point or mark picked in the picture.
    pub(super) fn delete(&mut self, cx: &mut Cx<'_, '_>) {
        let Some((_, line)) = own(cx.app) else { return refuse(cx) };
        let Ok(sheet) = self.sheet(cx.app) else { return };
        let (mut keys, mut clips, mut tracks) = (Vec::new(), Vec::new(), Vec::new());
        for item in &self.span.picked {
            match item {
                Item::Key(id) => keys.extend(sheet.keys.get(id).map(|k| Change::RemoveKey { clip: k.clip, prop: k.prop.into(), at: k.at })),
                Item::Clip(id) => clips.push(u64::from(*id)),
                Item::Track(id) => tracks.extend(match sheet.on.get(id) {
                    Some(On::Track(track)) => Some(Change::RemoveTrack { track: *track }),
                    Some(On::Actor(_, actor)) => Some(Change::RemoveActor { actor: actor.clone() }),
                    _ => None,
                }),
            }
        }
        clips.retain(|id| line.main.clip(*id).is_ok());
        let changes = if !keys.is_empty() {
            keys
        } else if !clips.is_empty() {
            vec![Change::RemoveClips { clips, ripple: Ripple::Off }]
        } else {
            tracks
        };
        if changes.is_empty() {
            if let Some(gone) = cx.app.cinematics.authored.picked.and_then(menus::remove) {
                cx.actions.push(gone);
            }
            return;
        }
        self.span.picked.clear();
        self.own = None;
        cx.actions.extend([change(changes), act(CinematicAction::AuthorPick(None))]);
    }

    /// Keys on what is picked, at the playhead.
    pub(super) fn key(&self, cx: &mut Cx<'_, '_>) {
        let Ok(sheet) = self.sheet(cx.app) else { return };
        let item = self.span.picked.iter().next_back().copied();
        let head = cx.app.cinematics.playhead;
        key(cx, &sheet, item, head, None);
    }

    /// Turn the picked track off, or on again.
    pub(super) fn mute(&self, cx: &mut Cx<'_, '_>) {
        let Ok(sheet) = self.sheet(cx.app) else { return };
        let row = self.span.picked.iter().next_back().and_then(|item| match item {
            Item::Track(id) => Some(*id),
            Item::Clip(id) => sheet.bar(*id).map(|(line, _)| line.id),
            Item::Key(_) => None,
        });
        match row {
            Some(row) => mute(cx, row),
            None => cx.app.info("Pick a track first"),
        }
    }

    /// Show what is picked, or all of it.
    pub(super) fn find(&mut self, app: &App) {
        let Ok(sheet) = self.sheet(app) else { return };
        let bars = self.span.picked.iter().filter_map(|i| if let Item::Clip(id) = i { sheet.bar(*id) } else { None });
        let ends = bars.fold(None, |ends: Option<[u32; 2]>, (_, b)| Some(ends.map_or([b.from, b.to], |[a, z]| [a.min(b.from), z.max(b.to)])));
        self.span.look(ends.map(|[a, z]| {
            let room = (secs(z - a) * 0.1).max(FRAME * 5.0);
            [secs(a) - room, secs(z) + room]
        }));
    }

    /// The starts of the shots.
    pub(super) fn cuts(&self, app: &App) -> Vec<u32> {
        self.sheet(app).map(|s| s.cuts()).unwrap_or_default()
    }

    /// Every edge, key and mark there is to step to.
    pub(super) fn stops(&self, app: &App) -> Vec<u32> {
        let Ok(sheet) = self.sheet(app) else { return Vec::new() };
        let bars = sheet.lines.iter().flat_map(|l| &l.bars).flat_map(|b| [b.from, b.to]);
        let dots = sheet.lines.iter().flat_map(|l| &l.dots).map(|d| d.at);
        let mut all: Vec<u32> = bars.chain(dots).chain(app.cinematics.markers_shown().iter().map(|m| m.tick)).collect();
        if let Some((_, line)) = own(app) {
            all.extend(line.main.marks.iter().map(|m| m.from));
        }
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The buttons over the tracks.
    fn bar(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let right = 2.0 * size::TOOL + bar::NEXT;
        bar::tools(ui, "cine-more", w, right, |end, _| match end {
            bar::End::Left => self.left(cx),
            bar::End::Right => {
                record(cx);
                bar::next(ui);
                if Tool::new("cine-fit", Icon::Fit, "Show all of it", "Puts the whole cinematic in sight").key(Bound::Panel("Show what is picked, or all of it")).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.span.fit();
                }
            }
        });
    }

    fn left(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let none = nothing(cx.app);
        let view = cx.app.cinematics.view;
        if Tool::new("cine-start", Icon::ToStart, "To the start", "Puts the playhead on the first frame").key(Bound::Panel("To the start")).off(none).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            to(cx.actions, 0);
        }
        bar::next(ui);
        let playing = cx.app.cinematics.preview.is_some();
        let (face, name, does) = if playing {
            (Icon::Pause, "Pause", "Stops here")
        } else {
            (Icon::Play, "Play", "Plays it here, in the picture")
        };
        if Tool::new("cine-play", face, name, does).key(Bound::Panel("Play it here, or stop")).off(none).show(ui) {
            play(cx.app, cx.actions);
        }
        bar::next(ui);
        if Tool::new("cine-end", Icon::ToEnd, "To the end", "Puts the playhead on the last frame").key(Bound::Panel("To the end")).off(none).show(ui) {
            to(cx.actions, cx.app.cinematics.length());
        }
        bar::next(ui);
        let round = cx.app.cinematics.loop_play;
        if Tool::new("cine-loop", Icon::Repeat, "Go round", "Starts again at the end").switch(round).show(ui) {
            cx.actions.push(act(CinematicAction::Loop(!round)));
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = FAST.map(|s| format!("{s}\u{d7}"));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let shown = format!("{}\u{d7}", view.speed);
        let on = FAST.iter().position(|s| *s == view.speed).unwrap_or(3);
        let tip = Tip::new("Speed", "How fast it plays here. The game always plays at its own");
        if let Some(n) = Combo::new("cine-speed", tip, &shown, SPEED_W).bar().choose(ui, &words, on) {
            let speed = FAST[n].clamp(SPEEDS[0], SPEEDS[1]);
            cx.actions.push(act(CinematicAction::View(script::View { speed, ..view })));
        }
        bar::gap(ui);
        let theirs = fixed(cx.app);
        if Tool::new("cine-key", Icon::Key, "Add a key", "Holds what is picked as it is at the playhead").key(Bound::Panel("A key here on the picked track")).off(theirs).show(ui) {
            self.key(cx);
        }
        bar::next(ui);
        if Tool::new("cine-snap", Icon::Snap, "Snap", "What is dragged catches on the ends of the others").switch(view.snap).show(ui) {
            cx.actions.push(act(CinematicAction::View(script::View { snap: !view.snap, ..view })));
        }
        bar::next(ui);
        if Tool::new("cine-split", Icon::Split, "Split", "Cuts what is picked in two at the playhead").key(Bound::Panel("Split what is picked here")).off(theirs).show(ui) {
            self.split(cx);
        }
        bar::next(ui);
        if Tool::new("cine-mark", Icon::Flag, "Mark this moment", "Puts a named mark on the ruler, to come back to").key(Bound::Panel("A mark here")).off(none).show(ui) {
            mark(cx.app, cx.actions, cx.app.cinematics.playhead);
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "cine-side", &SIDES, usize::from(view.curves)) {
            cx.actions.push(act(CinematicAction::View(script::View { curves: n == 1, ..view })));
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "cine-times", &TIMES, usize::from(view.time == TimeDisplay::Frames)) {
            let time = if n == 1 { TimeDisplay::Frames } else { TimeDisplay::Seconds };
            cx.actions.push(act(CinematicAction::View(script::View { time, ..view })));
        }
    }
}

/// Say why a level's own does not change.
fn refuse(cx: &mut Cx<'_, '_>) {
    if let Some(why) = fixed(cx.app) {
        cx.app.info(why);
    }
}

pub(super) fn to(actions: &mut Vec<Action>, tick: u32) {
    actions.extend([act(CinematicAction::Scrub(tick)), act(CinematicAction::ScrubEnd)]);
}

/// Play it here from the playhead, or stop.
pub(super) fn play(app: &App, actions: &mut Vec<Action>) {
    if nothing(app).is_none() {
        actions.push(act(CinematicAction::Preview(app.cinematics.preview.is_none())));
    }
}

/// A named mark at `tick`: in a package's own document, and beside a
/// level's own while it is open.
pub(super) fn mark(app: &App, actions: &mut Vec<Action>, tick: u32) {
    actions.push(match own(app) {
        Some((_, line)) => change(vec![Change::AddMark { from: tick, to: None, text: format!("Mark {}", line.main.marks.len() + 1) }]),
        None => act(CinematicAction::MarkerAdd { tick, name: None }),
    });
}

fn mute(cx: &mut Cx<'_, '_>, row: u32) {
    let Some((_, line)) = own(cx.app) else { return refuse(cx) };
    if let Ok(track) = line.main.track(u64::from(row)) {
        cx.actions.push(change(vec![Change::SetTrack { track: track.id, name: None, mute: Some(!track.mute), solo: None, lock: None }]));
    }
}

/// Keys at `tick` on a row's value, on a bar, or on the shot there.
pub(super) fn key(cx: &mut Cx<'_, '_>, sheet: &Sheet, item: Option<Item>, tick: u32, value: Option<f64>) {
    let Some((doc, line)) = own(cx.app) else { return refuse(cx) };
    match keys_for(doc, &line, sheet, item, tick, value) {
        Ok(changes) => cx.actions.push(change(changes)),
        Err(why) => cx.app.info(crate::app::cinematics::words::sentence(&why)),
    }
}

fn keys_for(doc: &Document, line: &Timeline, sheet: &Sheet, item: Option<Item>, tick: u32, value: Option<f64>) -> Result<Vec<Change>, String> {
    let there = |track: u64| line.main.track(track).ok().and_then(|t| t.clips.iter().rev().find(|c| c.at <= tick && tick <= c.end()));
    let clip = match item {
        Some(Item::Track(id)) => match sheet.on.get(&id) {
            Some(On::Prop { track, prop, .. }) => return acts::key_on(line, *track, prop, tick, value),
            Some(On::Track(track) | On::Actor(track, _)) => there(*track),
            _ => None,
        },
        Some(Item::Key(id)) => match sheet.keys.get(&id) {
            Some(k) => return acts::key_on(line, line.main.track_of(k.clip)?.id, k.prop, tick, value),
            None => None,
        },
        Some(Item::Clip(id)) => line.main.clip(u64::from(id)).ok(),
        None => crate::app::cinematics::line::shot_at(line, tick),
    };
    acts::key_here(doc, clip.ok_or("there is nothing here to put a key on")?, tick)
}

/// Whose part the pick is, by the name its level has for them.
fn who(app: &App) -> Option<String> {
    match own(app) {
        Some((_, line)) => {
            let name = match app.cinematics.authored.picked? {
                Pick::Track(id) => line.main.actor_of(id)?.to_owned(),
                Pick::Clip(id) => line.main.actor_of(line.main.track_of(id).ok()?.id)?.to_owned(),
                _ => return None,
            };
            Some(line.actor(&name)?.object.clone())
        }
        None => match app.cinematics.picked.as_ref()? {
            Target::Actor(name) => Some(name.clone()),
            _ => None,
        },
    }
}

/// What the red button does now, or why nothing.
fn recording(app: &App) -> Result<(CinematicAction, &'static str), &'static str> {
    let tool = &app.cinematics;
    if tool.take.is_some() {
        return Ok((CinematicAction::RecordStop, "Stops, and puts what you did on their track"));
    }
    if tool.possessed.is_some() {
        return Ok((CinematicAction::RecordStart, "Records what you do from the playhead on. Escape gives the player back"));
    }
    if !app.cinematic_can_look() {
        return Err("The game has to be running: you play their part in it");
    }
    let name = who(app).ok_or("Pick somebody first: you play their part in the game")?;
    Ok((CinematicAction::Possess(name), "Makes you play them in the game. Press it again to record what you do"))
}

fn record(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let on = cx.app.cinematics.take.is_some();
    let (asked, does, off) = match recording(cx.app) {
        Ok((asked, does)) => (Some(asked), does, None),
        Err(why) => (None, "Plays somebody's part in the game, and keeps it", Some(why)),
    };
    let name = if on { "Stop recording" } else { "Record" };
    if Tool::new("cine-record", if on { Icon::Stop } else { Icon::Record }, name, does).on(on).off(off).show(ui)
        && let Some(asked) = asked
    {
        cx.actions.push(act(asked));
    }
}

#[cfg(test)]
#[path = "tracks_tests.rs"]
mod tests;
