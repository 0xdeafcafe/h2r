//! The pane under him: the clip's tracks on the kit's timeline
//! (`app::anim::sheet`, docs/apps/studio/design/animation.md, "Clip"), with
//! the buttons that play it over them. What is picked here is picked in the
//! picture and the tree too.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use anim_edit::AnimDoc;
use anim_edit::graph::{EventList, Graph};
use dear_imgui_rs::{Key, MouseButton, Ui};
use map::TagId;
use tags::anim_keys::Kind;

use super::picture::View;
use super::{act, doc_of, duplicate, go, menus, tell};
use crate::app::anim::bench::{Act, KeyAt, LONGEST, Showing, Starts, secs};
use crate::app::anim::sheet::{self, Dot, Held, Of, Row};
use crate::app::anim::view::Clip;
use crate::app::anim::{HZ, Transport};
use crate::app::App;
use crate::theme::AXES;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{Cargo, Carried};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::timeline::{self as kit, Clock, Hit, Item, Span, ink};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{bar, menu, tabs};
use crate::ui::screens::model::parts::tidy;
use crate::ui::shell::Cx;

/// How tall the pane starts.
pub(super) const HIGH: f32 = size::RIGHT.0;
/// How tall a curve is.
const CURVE: f32 = 56.0;
const FRAME: f32 = 1.0 / HZ;
const MENU: &str = "##clip-menu";
const SPEED_W: f32 = size::VALUE_ROW_INLINE;

const SIDES: [(&str, &str); 2] = [("Clips", "The keys of each bone, with its curves where one is folded open"), ("Curves", "The curves of every bone listed")];
const TIMES: [(&str, &str); 2] = [("Seconds", "Writes times in seconds"), ("Frames", "Writes times in frames, 30 a second")];

/// A new clip's sounds and moments: why there are none.
const NEW: &str = "A new clip starts things once it is saved and built into the graph";

fn frame_at(at: f32) -> usize {
    ((at * HZ).round().max(0.0) as usize).min(LONGEST)
}

/// What the rows were made from.
struct Made {
    clip: Clip,
    revision: u64,
    graph: Option<Arc<Graph>>,
    open: BTreeSet<usize>,
    bones: BTreeSet<usize>,
    curves: bool,
    only: bool,
}

impl Made {
    fn from(app: &App, s: &Showing, open: &BTreeSet<usize>) -> Self {
        let bench = &app.anim.bench;
        Self {
            clip: s.clip,
            revision: doc_of(app, s).map_or(0, AnimDoc::revision),
            graph: app.clip_graph_read(),
            open: open.clone(),
            bones: bench.bones.clone(),
            curves: bench.curves,
            only: bench.only,
        }
    }

    fn same(&self, other: &Self) -> bool {
        let graph = match (&self.graph, &other.graph) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        graph
            && (self.clip, self.revision, self.curves, self.only) == (other.clip, other.revision, other.curves, other.only)
            && self.open == other.open
            && self.bones == other.bones
    }
}

#[derive(Default)]
pub(super) struct Tracks {
    span: Span,
    /// The bones whose curves show.
    open: BTreeSet<usize>,
    highs: BTreeMap<u32, f32>,
    /// What the menu that is open is of, and the frame it was asked at.
    menu: (Option<Item>, usize),
    /// Ask what happens at this frame.
    ask: Option<usize>,
    /// The keys in hand.
    held: Option<Held>,
    /// Bars while they are dragged: the graph changes once, when they are
    /// let go.
    ghost: Vec<(u32, f32)>,
    rows: Option<(Made, Rc<Vec<Row>>)>,
    /// The keys and bones picked when the timeline last looked.
    was: (BTreeSet<KeyAt>, BTreeSet<usize>),
    of: Option<(TagId, Clip)>,
}

fn icon(of: Of) -> Icon {
    match of {
        Of::Moments => Icon::Flag,
        Of::Sounds => Icon::Sound,
        Of::Moves => Icon::Path,
        Of::Bone(_) => Icon::Bone,
        Of::Channel(..) => Icon::Curve,
    }
}

fn colour(list: EventList) -> [f32; 4] {
    match list {
        EventList::Frame => ink::EVENT,
        EventList::Sound => ink::SOUND,
        EventList::Effect => ink::PARTICLE,
    }
}

const INKS: [[f32; 4]; 3] = [AXES[0], AXES[1], AXES[2]];

/// The colours of a channel's curves: one an axis, or the track's own.
fn inks(of: Of) -> &'static [[f32; 4]] {
    match of {
        Of::Channel(_, Kind::Rotation | Kind::Translation) => &INKS,
        _ => &[],
    }
}

/// What letting `carried` go on the timeline does. None for what has
/// nothing to do with a clip.
fn judge(s: &Showing, carried: &Carried) -> Option<Result<String, String>> {
    let Cargo::Tag { class, .. } = &carried.what else { return None };
    let does = match class.trim() {
        "snd!" => "Plays from here, with the clip",
        "effe" => "Starts from here, with the clip",
        _ => return Some(Err("A clip takes sounds and effects".to_owned())),
    };
    Some(if s.retail().is_some() { Ok(does.to_owned()) } else { Err(NEW.to_owned()) })
}

/// The items that stand for the keys picked, or for the bones with none.
fn items(keys: &BTreeSet<KeyAt>, bones: &BTreeSet<usize>, rows: &[Row]) -> BTreeSet<Item> {
    if keys.is_empty() {
        return bones.iter().map(|n| Item::Track(Of::Bone(*n).id())).collect();
    }
    let there: BTreeSet<u32> = rows.iter().flat_map(|r| &r.dots).map(|d| d.0).collect();
    let dots = keys.iter().flat_map(|&(node, kind, frame)| {
        let axes = (0..3).map(move |axis| Dot::Axis { node, kind, axis, frame });
        std::iter::once(Dot::Bone { node, frame }).chain(axes)
    });
    dots.map(Dot::id).filter(|id| there.contains(id)).map(Item::Key).collect()
}

impl Tracks {
    /// Ask what the game does at `frame`: the pane has to be in front.
    pub(super) fn ask(&mut self, frame: usize) {
        self.ask = Some(frame);
    }

    fn rows(&mut self, app: &mut App, s: &Showing) -> Rc<Vec<Row>> {
        if self.held.is_some() {
            return Rc::new(app.clip_rows(s, &self.open, self.held.as_ref()));
        }
        let now = Made::from(app, s, &self.open);
        if let Some((_, rows)) = self.rows.as_ref().filter(|(made, _)| made.same(&now)) {
            return rows.clone();
        }
        let rows = Rc::new(app.clip_rows(s, &self.open, None));
        self.rows = Some((now, rows.clone()));
        rows
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, view: &View) {
        use crate::ui::kit::layout::{Area, Dock};
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let of = Some((s.tag, s.clip));
        if self.of != of {
            *self = Self { of, highs: std::mem::take(&mut self.highs), ask: self.ask.take(), ..Self::default() };
        }
        if self.held.as_ref().is_some_and(|h| Some(h.doc) != s.doc) {
            self.held = None;
        }
        pane.top(size::TOOLBAR, |head| {
            bar::ground(ui, head.width(), head.height());
            self.bar(cx, s, head.width());
        });
        let app = &mut *cx.app;
        let rows = self.rows(app, s);
        self.follow(app, &rows);
        if cx.focused {
            self.keys(ui, app);
        }
        let hits = pane.fill(|timeline| self.show(ui, app, s, &rows, timeline.size())).unwrap_or_default();
        for hit in hits {
            self.hit(cx, s, view, hit);
        }
        if !ui.is_mouse_down(MouseButton::Left) {
            self.held = None;
            self.ghost.clear();
        }
        if let Some(frame) = self.ask.take() {
            self.menu = (Some(Item::Track(sheet::MOMENTS)), frame);
            menu::open_here(ui, MENU);
        }
        if let Some(_menu) = menu::popup(ui, MENU) {
            let (item, frame) = self.menu;
            menus::on_timeline(ui, cx.app, s, item, frame);
        }
    }

    /// What the timeline leaves to its screen while it has the keyboard.
    fn keys(&self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        if !super::free(ui) || io.key_super() || io.key_ctrl() || io.key_alt() || io.key_shift() {
            return;
        }
        // With a track picked it answers K itself, as a key for the track.
        if ui.is_key_pressed_with_repeat(Key::K, false) && !self.span.picked.iter().any(|i| matches!(i, Item::Track(_))) {
            act(app, &Act::Key {});
        }
        if ui.is_key_pressed_with_repeat(Key::Escape, false) && !ui.is_mouse_down(MouseButton::Left) {
            let bench = &mut app.anim.bench;
            if bench.keys.is_empty() { bench.pick_bone(None) } else { bench.keys.clear() }
        }
    }

    /// Take over what was picked elsewhere, and where the playhead is.
    fn follow(&mut self, app: &App, rows: &[Row]) {
        let bench = &app.anim.bench;
        if !self.span.scrubbing() {
            self.span.head = bench.head.frame * FRAME;
        }
        if self.held.is_some() || (self.was.0 == bench.keys && self.was.1 == bench.bones) {
            return;
        }
        self.span.picked = items(&bench.keys, &bench.bones, rows);
        if self.was.1 != bench.bones
            && let Some(lead) = bench.lead
        {
            self.span.show_track(Of::Bone(lead).id());
        }
        self.was = (bench.keys.clone(), bench.bones.clone());
    }

    fn show(&mut self, ui: &Ui, app: &App, s: &Showing, rows: &[Row], room: [f32; 2]) -> Vec<Hit> {
        let Self { span, highs, ghost, .. } = self;
        let bench = &app.anim.bench;
        let ends: Vec<Option<[String; 2]>> = rows.iter().map(|r| r.range.map(|[lo, hi]| [tidy(hi), tidy(lo)])).collect();
        let tracks: Vec<kit::Track<'_>> = rows
            .iter()
            .zip(&ends)
            .map(|(r, ends)| {
                let curve = matches!(r.of, Of::Channel(..)) || (r.of == Of::Moves && bench.curves);
                let id = r.of.id();
                kit::Track {
                    id,
                    depth: u8::from(matches!(r.of, Of::Channel(..))),
                    icon: Some(icon(r.of)),
                    name: &r.name,
                    does: &r.does,
                    note: &r.note,
                    folds: r.folds,
                    high: if curve { highs.get(&id).copied().unwrap_or(CURVE) } else { 0.0 },
                    clips: r
                        .bars
                        .iter()
                        .map(|b| {
                            let from = ghost.iter().find(|g| g.0 == b.id).map_or(b.from * FRAME, |g| g.1);
                            kit::Clip {
                                id: b.id,
                                from,
                                to: from + (b.to - b.from) * FRAME,
                                name: &b.name,
                                does: &b.does,
                                colour: colour(b.list),
                                moves: true,
                                ..kit::Clip::default()
                            }
                        })
                        .collect(),
                    keys: r.dots.iter().map(|&(id, frame, value)| kit::Key { id, at: secs(frame), value }).collect(),
                    lines: r.curves.iter().map(|c| c.iter().map(|[f, v]| [f * FRAME, *v]).collect()).collect(),
                    inks: inks(r.of),
                    ends: ends.as_ref().filter(|_| curve).map(|[top, foot]| [top.as_str(), foot.as_str()]),
                    wrong: r.wrong.as_deref(),
                    ..kit::Track::default()
                }
            })
            .collect();
        let round = app.clip_graph_read().and_then(|g| usize::try_from(g.clips.get(s.retail()?)?.loop_from).ok()).filter(|f| *f > 0);
        let marks: Vec<kit::Mark<'_>> = round.map(|f| kit::Mark { at: secs(f), name: "goes round to here" }).into_iter().collect();
        let takes = |carried: &Carried| judge(s, carried);
        let timeline = kit::Timeline {
            id: "clip",
            length: secs(s.frames.saturating_sub(1)).max(FRAME),
            clock: if bench.counts { Clock::Frames(HZ) } else { Clock::Seconds },
            step: FRAME,
            tracks: &tracks,
            marks: &marks,
            range: bench.range.map(|r| r.map(secs)),
            snap: bench.hands.catch,
            takes: Some(&takes),
            off: None,
        };
        timeline.show(ui, room, span)
    }

    fn hit(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, view: &View, hit: Hit) {
        let app = &mut *cx.app;
        match hit {
            Hit::Head { at, .. } => go(app, s, frame_at(at)),
            Hit::Play => app.anim.bench.head.toggle(s.frames),
            Hit::Range(range) => {
                let last = s.frames.saturating_sub(1);
                app.anim.bench.range = range.map(|r| r.map(|t| frame_at(t).min(last))).filter(|r| r[0] < r[1] && *r != [0, last]);
            }
            Hit::Picked => self.picked(app, s),
            Hit::Folded(id) => self.fold(app, s, id),
            Hit::High { track, high } => {
                self.highs.insert(track, high);
            }
            Hit::Menu { on, at, anchor } => {
                self.menu = (on, frame_at(at));
                menu::open_at(cx.ui, MENU, anchor);
            }
            Hit::Open(item) => self.opened(app, s, view, item),
            Hit::Delete => self.delete(app),
            Hit::Duplicate => duplicate(app),
            Hit::AddKey { track, at, .. } => self.add(app, s, track, frame_at(at)),
            Hit::KeysMoved { keys, done } => self.keys_moved(app, s, &keys, done),
            Hit::Moved { clips, done } => {
                self.ghost = clips;
                if done {
                    let to: Vec<_> = std::mem::take(&mut self.ghost).into_iter().filter_map(|(id, at)| sheet::bar_of(id).map(|(list, index)| (list, index, frame_at(at)))).collect();
                    let done = app.clip_moments_moved(s, &to);
                    app.anim.bench.said = Some(done);
                }
            }
            Hit::Dropped { what, at, .. } => {
                let Cargo::Tag { path, class } = what.what else { return };
                let starts = if class.trim() == "effe" { Starts::Effect(path) } else { Starts::Sound(path) };
                act(app, &Act::Moment { starts, frame: Some(frame_at(at)) });
            }
            // No bar of a clip has an end, a spread or a fade of its own.
            _ => {}
        }
    }

    /// Pick the bones and the keys picked here in the picture too.
    fn picked(&mut self, app: &mut App, s: &Showing) {
        let mut bones = BTreeSet::new();
        let mut dots = Vec::new();
        for item in &self.span.picked {
            match item {
                Item::Track(id) => bones.extend(Of::from_id(*id).and_then(Of::bone)),
                Item::Key(id) => dots.extend(Dot::from_id(*id)),
                Item::Clip(_) => {}
            }
        }
        bones.extend(dots.iter().map(|d| match d {
            Dot::Bone { node, .. } | Dot::Axis { node, .. } => *node,
        }));
        let keys = s.doc.map(|doc| app.clip_keys_of(doc, dots)).unwrap_or_default();
        let bench = &mut app.anim.bench;
        bench.keys = keys;
        if !bones.is_empty() || self.span.picked.is_empty() {
            bench.lead = bench.lead.filter(|n| bones.contains(n)).or_else(|| bones.first().copied());
            bench.bones = bones;
        }
        self.was = (bench.keys.clone(), bench.bones.clone());
    }

    /// Fold a bone's curves away or open them. While every curve shows,
    /// the others stay open.
    fn fold(&mut self, app: &mut App, s: &Showing, id: u32) {
        let Some(Of::Bone(node)) = Of::from_id(id) else { return };
        if std::mem::take(&mut app.anim.bench.curves) {
            self.open = doc_of(app, s).map(|d| d.channels().map(|c| c.0).collect()).unwrap_or_default();
            self.open.remove(&node);
        } else if !self.open.remove(&node) {
            self.open.insert(node);
        }
    }

    fn opened(&mut self, app: &mut App, s: &Showing, view: &View, item: Item) {
        match item {
            Item::Key(id) => {
                if let Some(Dot::Bone { frame, .. } | Dot::Axis { frame, .. }) = Dot::from_id(id) {
                    go(app, s, frame);
                }
            }
            Item::Clip(id) => {
                let rows = self.rows(app, s);
                if let Some(bar) = rows.iter().flat_map(|r| &r.bars).find(|b| b.id == id) {
                    go(app, s, bar.from.round() as usize);
                }
            }
            Item::Track(id) => match Of::from_id(id) {
                Some(Of::Moments) => self.ask = Some(app.anim.bench.frame()),
                Some(Of::Bone(_) | Of::Channel(..)) => view.fit(app),
                _ => {}
            },
        }
    }

    /// A key for a track: what is there is asked on Moments.
    fn add(&mut self, app: &mut App, s: &Showing, track: u32, frame: usize) {
        match Of::from_id(track) {
            Some(Of::Moments) => self.ask = Some(frame),
            Some(Of::Sounds) => tell(app, Err("Drag a sound or an effect here from the Library".to_owned())),
            Some(Of::Bone(node) | Of::Channel(node, _)) => {
                go(app, s, frame);
                if !app.anim.bench.bones.contains(&node) {
                    app.anim.bench.pick_bone(Some(node));
                }
                act(app, &Act::Key {});
            }
            Some(Of::Moves) | None => {}
        }
    }

    fn keys_moved(&mut self, app: &mut App, s: &Showing, keys: &[kit::Key], done: bool) {
        let to: Vec<(Dot, usize, Option<f32>)> = keys.iter().filter_map(|k| Some((Dot::from_id(k.id)?, frame_at(k.at), k.value))).collect();
        let Some(id) = s.doc else { return };
        if self.held.is_none() {
            let dots: Vec<Dot> = to.iter().map(|t| t.0).collect();
            self.held = app.anim_doc(id).ok().map(|doc| Held::new(id, doc, &dots));
        }
        let Some(held) = &mut self.held else { return };
        let moved = app.clip_keys_moved(s, held, &to, done);
        tell(app, moved);
        if !done {
            return;
        }
        let Some(held) = self.held.take() else { return };
        let picked = std::mem::take(&mut self.span.picked);
        self.span.picked = picked.into_iter().map(|i| if let Item::Key(id) = i { Item::Key(held.renumbered(id)) } else { i }).collect();
        self.picked(app, s);
    }

    /// Take away the bars picked, or the keys.
    pub(super) fn delete(&mut self, app: &mut App) {
        let mut bars: Vec<(EventList, usize)> = self.span.picked.iter().filter_map(|i| if let Item::Clip(id) = i { sheet::bar_of(*id) } else { None }).collect();
        if bars.is_empty() {
            act(app, &Act::Unkey {});
            return;
        }
        // From the last, so that the numbers of the others hold.
        bars.sort_by_key(|b| std::cmp::Reverse(b.1));
        for (list, index) in bars {
            act(app, &Act::RemoveMoment { list, index });
        }
        self.span.picked.retain(|i| !matches!(i, Item::Clip(_)));
    }

    /// The buttons over the tracks.
    fn bar(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, w: f32) {
        let ui = cx.ui;
        bar::ends(ui, w, size::TOOL, |end| match end {
            bar::End::Left => self.left(ui, cx.app, s),
            bar::End::Right => {
                if Tool::new("clip-fit", Icon::Fit, "Show all of it", "Puts the whole clip in sight").key(Bound::Panel("Show what is picked, or all of it")).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.span.fit();
                }
            }
        });
    }

    fn left(&mut self, ui: &Ui, app: &mut App, s: &Showing) {
        let off = s.why.as_deref();
        if Tool::new("clip-start", Icon::ToStart, "To the start", "Puts the playhead on the first frame").key(Bound::Panel("To the start")).show(ui) {
            crate::ui::kit::touch::acted("to_the_start");
            go(app, s, 0);
        }
        bar::next(ui);
        let (face, name, does) = if app.anim.bench.head.playing { (Icon::Pause, "Pause", "Stops here") } else { (Icon::Play, "Play", "Plays it here, in the picture") };
        if Tool::new("clip-play", face, name, does).key(Bound::Panel("Play it here, or stop")).off(off).show(ui) {
            app.anim.bench.head.toggle(s.frames);
        }
        bar::next(ui);
        if Tool::new("clip-end", Icon::ToEnd, "To the end", "Puts the playhead on the last frame").key(Bound::Panel("To the end")).show(ui) {
            go(app, s, s.frames.saturating_sub(1));
        }
        bar::next(ui);
        let head = &mut app.anim.bench.head;
        if Tool::new("clip-loop", Icon::Repeat, "Go round", "Starts again at the end").switch(head.looping).show(ui) {
            head.looping = !head.looping;
        }
        bar::gap(ui);
        bar::word(ui, "Speed");
        let words = Transport::SPEEDS.map(|s| format!("{s}\u{d7}"));
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let shown = format!("{}\u{d7}", head.speed);
        let on = Transport::SPEEDS.iter().position(|s| *s == head.speed).unwrap_or(2);
        let tip = Tip::new("Speed", "How fast it plays here. The game always plays at its own");
        if let Some(n) = Combo::new("clip-speed", tip, &shown, SPEED_W).bar().choose(ui, &words, on) {
            head.speed = Transport::SPEEDS[n];
        }
        bar::gap(ui);
        if Tool::new("clip-key", Icon::Key, "Key it here", "Keys the bones picked as they stand at this frame, or the whole body with none picked").key(Bound::Panel("Key what is picked here, or the whole body")).off(off).show(ui) {
            act(app, &Act::Key {});
        }
        bar::next(ui);
        let bench = &mut app.anim.bench;
        if Tool::new("clip-catch", Icon::Snap, "Snap", "What is dragged catches on the other keys and on the playhead").switch(bench.hands.catch).show(ui) {
            bench.hands.catch = !bench.hands.catch;
        }
        bar::next(ui);
        if Tool::new("clip-only", Icon::Filter, "Only what is picked", "Lists the bones picked and no others").switch(bench.only).show(ui) {
            bench.only = !bench.only;
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "clip-side", &SIDES, usize::from(bench.curves)) {
            bench.curves = n == 1;
        }
        bar::gap(ui);
        if let Some(n) = tabs::switch(ui, "clip-times", &TIMES, usize::from(bench.counts)) {
            bench.counts = n == 1;
        }
        bar::gap(ui);
        if Tool::new("clip-copy", Icon::Copy, "Copy the keys", "The keys picked, or those of the bones picked here").key(Bound::Panel("Copy the keys picked, or those here")).off(off).show(ui) {
            act(app, &Act::Copy {});
        }
        bar::next(ui);
        let none = off.or((!app.anim.bench.has_copied()).then_some("Copy some keys first"));
        if Tool::new("clip-paste", Icon::Paste, "Put them here", "The keys that were copied, from the playhead on").key(Bound::Panel("Put the copied keys here")).off(none).show(ui) {
            act(app, &Act::Paste { across: false });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(of: Of, dots: &[Dot]) -> Row {
        Row { of, name: String::new(), does: String::new(), note: String::new(), folds: None, bars: Vec::new(), dots: dots.iter().map(|d| (d.id(), 0, None)).collect(), curves: Vec::new(), range: None, wrong: None }
    }

    #[test]
    fn a_time_is_the_frame_it_is_nearest() {
        assert_eq!([0.0, 0.016, 0.018, 1.0, -1.0].map(frame_at), [0, 0, 1, 30, 0]);
        assert_eq!((0..200).map(|f| frame_at(secs(f))).collect::<Vec<_>>(), (0..200).collect::<Vec<_>>());
    }

    #[test]
    fn what_is_picked_elsewhere_is_picked_where_it_is_listed() {
        let bone = Dot::Bone { node: 3, frame: 5 };
        let turn = Dot::Axis { node: 3, kind: Kind::Rotation, axis: 1, frame: 5 };
        let keys = BTreeSet::from([(3, Kind::Rotation, 5)]);
        let bones = BTreeSet::from([3, 7]);
        let folded = [row(Of::Bone(3), &[bone])];
        assert_eq!(items(&keys, &bones, &folded), BTreeSet::from([Item::Key(bone.id())]), "folded, the bone's own key stands for it");
        let open = [row(Of::Bone(3), &[bone]), row(Of::Channel(3, Kind::Rotation), &[turn])];
        assert_eq!(items(&keys, &bones, &open), BTreeSet::from([Item::Key(bone.id()), Item::Key(turn.id())]));
        assert_eq!(items(&BTreeSet::new(), &bones, &open), BTreeSet::from([Item::Track(Of::Bone(3).id()), Item::Track(Of::Bone(7).id())]), "with no key, the bones");
    }
}
