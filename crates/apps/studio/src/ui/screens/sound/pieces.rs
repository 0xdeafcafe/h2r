//! The arrangement on the disc. Rehearsal has its own clock in the Timeline
//! dock: repeating a piece there never repeats it in the source arrangement.
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dear_imgui_rs::TextureId;

use map::TagId;
use tags::repo::TagKey;
use sound_edit::Looping;
use crate::app::{App, lsnd, map_pack::Picture, mixes::MixAction, tag_doc::Access, tags_side::waveform};
use crate::ui::kit::graph::{Canvas, Dot, End, Hit as GraphHit, Node, View, Wire};
use crate::ui::kit::{
    button::Button, icon::Icon, row::facts::kv, timeline::{Clock, Clip, Hit, Item, Span, Timeline, Track, Wave, ink},
    tokens::size, touch::scroll, words,
};
use crate::ui::shell::Cx;
use crate::ui::sound::{self, Read, Take};
use super::disc;

type Pick = (usize, usize);
pub(super) type Peaks = Result<(f64, Vec<[f32; 2]>), String>;
pub(super) type Waves = BTreeMap<TagId, Peaks>;
/// How many takes each sound that was read has.
pub(super) type Counts = BTreeMap<TagId, usize>;
const DETAIL: usize = usize::MAX;
const PIECES: [&str; 7] = ["Start", "Loop", "End", "Into the other loop", "Other loop", "Back again", "Other end"];

pub(super) struct Arrangement {
    view: View,
    track: Option<usize>,
    texture_prefix: String,
    thumbnails: Vec<Option<(u64, Arc<Picture>)>>,
}

impl Default for Arrangement {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { view: View::walking(), track: None, texture_prefix: format!("sound-loop-node/{id}/"), thumbnails: Vec::new() }
    }
}

pub(super) fn sound(m: &lsnd::Looping, (i, p): Pick) -> Option<TagId> {
    let id = if i == DETAIL { m.details.get(p)?.sound } else { *m.tracks.get(i)?.pieces.get(p)? };
    (id != TagId::NULL).then_some(id)
}

fn assigned(m: &lsnd::Looping) -> impl Iterator<Item = (Pick, TagId)> + '_ {
    let tracks = m.tracks.iter().flat_map(|t| t.pieces.iter().enumerate().map(move |(n, &id)| ((t.index, n), id)));
    tracks.chain(m.details.iter().map(|d| ((DETAIL, d.index), d.sound))).filter(|(_, id)| *id != TagId::NULL)
}

pub(super) fn ensure(m: &lsnd::Looping, pick: &mut Pick) {
    if sound(m, *pick).is_none() {
        *pick = assigned(m).next().map(|(p, _)| p).unwrap_or_default();
    }
}

pub(super) fn read(app: &mut App, id: TagId) -> Read {
    let Some(t) = app.shown_tags().tag(id) else { return Read::Failed("This level refers to a recording that is missing".into()) };
    if t.group != lsnd::SND {
        return Read::Failed("The reference in this level does not point to a sound".into());
    }
    if matches!(t.access, Access::None(_)) {
        let key = TagKey::new(t.group, t.name.clone());
        return sound::held(app, &key);
    }
    sound::read(app, id)
}

pub(super) fn measure(read: &Read, take: Take) -> Option<Peaks> {
    let bank = match read {
        Read::Ready(b) => b,
        Read::Loading(_) => return None,
        Read::Failed(why) => return Some(Err(why.clone())),
    };
    Some(bank.clip(take).map(|c| {
        let ms = c.frames() as f64 * 1000.0 / f64::from(c.rate.max(1));
        (ms, c.peaks(1024).into_iter().map(|v| v.map(|x| f32::from(x) / 32768.0)).collect())
    }).map_err(str::to_owned))
}

/// The reader has one pending slot. Never evict the request that is still
/// reading the picked piece. Other pieces keep just peaks and exact length.
pub(super) fn collect(app: &mut App, m: &lsnd::Looping, pick: Pick, selected: Option<&Read>, waves: &mut Waves, counts: &mut Counts) {
    let mut count = |id: TagId, read: &Read| if let Read::Ready(bank) = read { counts.insert(id, bank.rows.len()); };
    if let (Some(id), Some(read)) = (sound(m, pick), selected) {
        if matches!(read, Read::Loading(_)) { return; }
        count(id, read);
        if let std::collections::btree_map::Entry::Vacant(slot) = waves.entry(id)
            && let Some(result) = measure(read, (0, 0))
        {
            slot.insert(result);
        }
    }
    if let Some((_, id)) = assigned(m).find(|(_, id)| !waves.contains_key(id)) {
        let read = read(app, id);
        count(id, &read);
        if let Some(answer) = measure(&read, (0, 0)) { waves.insert(id, answer); }
        crate::perf::keep_drawing("music");
    }
}

fn name(i: usize, words: &str, kind: &str) -> String {
    if words.is_empty() { format!("{kind} {}", i + 1) } else { words.replace('_', " ") }
}

/// A row of the tree a loop has at the left: a track, one of its pieces, or
/// what plays over it now and then.
pub(super) struct TreeRow {
    pub id: String,
    pub words: String,
    pub note: String,
    pub does: String,
    pub icon: Icon,
    /// A piece, under its track.
    pub leaf: bool,
    /// What a press on it picks.
    pub pick: Option<Pick>,
}

/// How many takes there are of sound `id`, once it is read.
fn takes(counts: &Counts, id: TagId) -> usize {
    counts.get(&id).copied().unwrap_or(1)
}

/// The rows of `m`: each track with its pieces, then what plays now and then.
pub(super) fn rows(app: &App, m: &lsnd::Looping, waves: &Waves, counts: &Counts, mut each: impl FnMut(TreeRow)) {
    let leaf = |pick: Pick, id: TagId, what: String| {
        let path = app.shown_tags().tag(id).map_or("Missing recording", |t| t.name.as_str());
        let note = match (takes(counts, id), waves.get(&id)) {
            (_, Some(Err(_))) => "Can't play".into(),
            (_, None) => "Reading".into(),
            (1, Some(Ok((ms, _)))) => format!("{:.1} s", ms * 0.001),
            (n, _) => format!("{n} takes"),
        };
        TreeRow { id: format!("sound-piece-{}-{}", pick.0, pick.1), words: disc::leaf(path).to_owned(), note, does: format!("{what}: {path}"), icon: Icon::Sound, leaf: true, pick: Some(pick) }
    };
    for t in &m.tracks {
        let first = t.pieces.iter().position(|p| *p != TagId::NULL).map(|p| (t.index, p));
        each(TreeRow {
            id: format!("sound-track-{}", t.index),
            words: name(t.index, &t.name, "Track"),
            note: format!("track {}", t.index + 1),
            does: "Shows this track's pieces and the way through them".into(),
            icon: Icon::Wave,
            leaf: false,
            pick: first,
        });
        for (p, &id) in t.pieces.iter().enumerate().filter(|(_, id)| **id != TagId::NULL) {
            each(leaf((t.index, p), id, PIECES[p].to_owned()));
        }
    }
    let details: Vec<_> = m.details.iter().filter(|d| d.sound != TagId::NULL).collect();
    each(TreeRow {
        id: "sound-now-and-then".into(),
        words: "Now and then".into(),
        note: if details.is_empty() { "none".into() } else { details.len().to_string() },
        does: "Sounds that play over the loop now and then".into(),
        icon: Icon::Clock,
        leaf: false,
        pick: details.first().map(|d| (DETAIL, d.index)),
    });
    for d in details {
        each(leaf((DETAIL, d.index), d.sound, name(d.index, &d.name, "Sound")));
    }
}

fn lanes(m: &lsnd::Looping) -> Vec<(String, Vec<Pick>)> {
    let mut rows = Vec::new();
    for t in &m.tracks {
        let title = name(t.index, &t.name, "Track");
        for (suffix, pieces) in [("", &[0, 1, 2][..]), (" · Other", &[3, 4, 6]), (" · Back", &[5])] {
            let picks: Vec<_> = pieces.iter().filter(|&&p| t.pieces[p] != TagId::NULL).map(|&p| (t.index, p)).collect();
            if !picks.is_empty() { rows.push((format!("{title}{suffix}"), picks)); }
        }
    }
    for d in &m.details {
        if d.sound != TagId::NULL { rows.push((name(d.index, &d.name, "Sound"), vec![(DETAIL, d.index)])); }
    }
    rows
}

impl Arrangement {
    pub(super) fn drop_thumbnails(&mut self, cx: &mut Cx<'_, '_>) {
        if !self.thumbnails.is_empty() {
            cx.studio.map_list.forget(cx.gpu, &self.texture_prefix);
            self.thumbnails.clear();
        }
    }

    fn thumbnail(&mut self, cx: &mut Cx<'_, '_>, n: usize, peaks: &[[f32; 2]], colour: [f32; 4]) -> Option<TextureId> {
        let bytes = |ink| crate::theme::look_colour(ink).map(|v| (v * 255.0).round() as u8);
        let back = bytes(crate::ui::kit::tokens::WELL);
        let ink = bytes(colour);
        let mut stamp = DefaultHasher::new();
        back.hash(&mut stamp);
        ink.hash(&mut stamp);
        for pair in peaks {
            pair.map(f32::to_bits).hash(&mut stamp);
        }
        let stamp = stamp.finish();
        let tile = &mut self.thumbnails[n];
        if tile.as_ref().is_none_or(|(was, _)| *was != stamp) {
            let peaks: Vec<_> = peaks.iter().map(|pair| pair.map(|v| (v * 32768.0) as i16)).collect();
            let [width, height] = [shader_edit::canvas::WIDTH as u32, shader_edit::canvas::PICTURE as u32];
            *tile = Some((stamp, Arc::new(waveform::picture_in(&peaks, width, height, back, ink))));
        }
        let (_, picture) = tile.as_ref()?;
        cx.studio.map_list.picture(cx.gpu, &format!("{}{n}", self.texture_prefix), picture)
    }

    /// The main and alternate paths of the track in hand. A missing
    /// transition goes directly to the next assigned piece. Details have
    /// their own clock and sit apart from the two paths.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, m: &lsnd::Looping, pick: &mut Pick, waves: &Waves, counts: &Counts, chosen: Option<&Peaks>) -> bool {
        const PLACES: [[f32; 2]; 7] = [
            [32.0, 44.0], [320.0, 44.0], [608.0, 44.0],
            [32.0, 318.0], [320.0, 318.0], [420.0, 182.0], [608.0, 318.0],
        ];
        let track = if pick.0 == DETAIL { 0 } else { pick.0 };
        if self.track.replace(track) != Some(track) {
            self.view = View::walking();
        }
        let pieces: Vec<_> = assigned(m).filter(|(p, _)| p.0 == track || p.0 == DETAIL).collect();
        if pieces.is_empty() {
            self.drop_thumbnails(cx);
            crate::ui::kit::feedback::empty(cx.ui, "sound-loop-empty", Icon::Sound, "No pieces in this loop", "", None, cx.room);
            return false;
        }
        let names: Vec<_> = pieces.iter().map(|&((i, p), _)| {
            if i == DETAIL {
                name(p, &m.details[p].name, "Sound")
            } else {
                ["Start", "Main loop", "End", "Into the other", "Other loop", "Back again", "End of the other"][p].to_owned()
            }
        }).collect();
        let selected = *pick;
        let measure = |piece: Pick, id: TagId| {
            if piece == selected { chosen.or_else(|| waves.get(&id)) } else { waves.get(&id) }
        };
        let notes: Vec<_> = pieces.iter().map(|&(piece, id)| {
            match measure(piece, id) {
                Some(Ok(_)) if takes(counts, id) > 1 => format!("{} takes", takes(counts, id)),
                Some(Ok((ms, _))) => format!("{:.1} s", ms * 0.001),
                Some(Err(why)) => why.clone(),
                None => String::new(),
            }
        }).collect();
        let leaves: Vec<_> = pieces.iter().map(|&(_, id)| cx.app.shown_tags().tag(id).map(|t| disc::leaf(&t.name).to_owned()).unwrap_or_default()).collect();
        let dot = |colour| Dot { name: "", does: "A path through the loop", colour, joined: true, ..Dot::default() };
        if self.thumbnails.len() > pieces.len() {
            self.drop_thumbnails(cx);
        }
        self.thumbnails.resize_with(pieces.len(), || None);
        let nodes: Vec<_> = pieces.iter().enumerate().map(|(n, &(piece @ (i, p), sound))| {
            let detail = i == DETAIL;
            let colour = if !detail && p >= 3 { ink::THING } else { ink::SOUND };
            let at = if detail { [32.0 + (p % 3) as f32 * 288.0, 430.0 + (p / 3) as f32 * 112.0] } else { PLACES[p] };
            let picture = match measure(piece, sound) {
                Some(Ok((_, peaks))) => Some(self.thumbnail(cx, n, peaks, colour)),
                Some(Err(_)) => None,
                None => Some(None),
            };
            Node {
                id: n as u32, at, icon: Icon::Sound, name: &names[n],
                does: "Pick this piece. Double click to hear it", picture, screen: false, middle: false,
                takes: if detail { Vec::new() } else { vec![Dot { name: &leaves[n], ..dot(colour) }] },
                gives: vec![Dot { name: &notes[n], ..dot(colour) }], wrong: None, off: false,
            }
        }).collect();
        let routes: [&[usize]; 4] = [&[0, 1, 2], &[1, 3, 4], &[4, 6], &[4, 5, 1]];
        let mut wires = Vec::new();
        for route in routes {
            let route: Vec<_> = route.iter().filter_map(|&p| pieces.iter().position(|&(of, _)| of == (track, p))).collect();
            for edge in route.windows(2) {
                let from = End { node: edge[0] as u32, row: 0, gives: true };
                let to = End { node: edge[1] as u32, row: 0, gives: false };
                if !wires.iter().any(|w: &Wire<'_>| w.from == from && w.to == to) {
                    wires.push(Wire { from, to, bends: &[], broken: false, words: "" });
                }
            }
        }
        if let Some(i) = pieces.iter().position(|&(p, _)| p == *pick)
            && !self.view.picked.contains(&(i as u32))
        {
            self.view.pick([i as u32]);
        }
        let canvas = Canvas { id: "sound-loop-graph", nodes: &nodes, wires: &wires, groups: &[], joins: &|_, _| Err("The paths follow the sound's loop settings".into()), off: None };
        let ui = cx.ui;
        let mut play = cx.focused && !ui.is_any_item_active() && ui.is_key_pressed(dear_imgui_rs::Key::Space);
        for hit in canvas.show(ui, cx.room, &mut self.view) {
            let id = match hit {
                GraphHit::Picked => self.view.picked.first().copied(),
                GraphHit::Picture(id) => {
                    play = true;
                    Some(id)
                }
                _ => None,
            };
            if let Some(&(piece, _)) = id.and_then(|id| pieces.get(id as usize)) {
                *pick = piece;
            }
        }
        play
    }
}

pub(super) fn document(cx: &mut Cx<'_, '_>, m: &lsnd::Looping, pick: &mut Pick, span: &mut Span, waves: &Waves, chosen: Option<&Peaks>) -> bool {
    let selected = *pick;
    let peaks = |piece: Pick, id: TagId| if selected == piece { chosen.or_else(|| waves.get(&id)) } else { waves.get(&id) };
    let rows = lanes(m);
    let mut length = 0.0_f32;
    let mut index = Vec::new();
    let mut tracks = Vec::new();
    let high = ((cx.room[1] - size::RULER) / rows.len().max(1) as f32).clamp(size::WAVE_TRACK, 176.0);
    for (n, (name, picks)) in rows.iter().enumerate() {
        let mut clips = Vec::new();
        let mut from = 0.0;
        for &piece in picks {
            let Some(id) = sound(m, piece) else { continue };
            let Some(Ok((ms, columns))) = peaks(piece, id) else { continue };
            let to = from + (*ms * 0.001) as f32;
            index.push(piece);
            clips.push(Clip {
                id: index.len() as u32, name: if piece.0 == DETAIL { name } else { PIECES[piece.1] },
                does: "Pick this piece to see its takes. Double click to hear it", from, to,
                wave: Some(Wave { over: [from, to], columns, picture: None }), colour: ink::SOUND,
                ..Default::default()
            });
            from = to;
        }
        length = length.max(from);
        tracks.push(Track { id: n as u32 + 1, name, high, icon: Some(Icon::Sound), clips, ..Default::default() });
    }
    if let Some(Err(why)) = sound(m, *pick).and_then(|id| peaks(*pick, id)) {
        disc::problem(cx.ui, why);
    }
    if index.is_empty() {
        if rows.is_empty() { words::wrapped(cx.ui, "This looping sound has no assigned pieces."); }
        else if waves.is_empty() { crate::ui::states::loading_step(cx.ui, "Reading the music"); }
        return false;
    }
    if !span.held() && let Some(n) = index.iter().position(|p| p == pick) {
        let item = Item::Clip(n as u32 + 1);
        if !span.picked.contains(&item) { span.pick(item); }
    }
    let timeline = Timeline {
        id: "sound-pieces", length, step: 0.001, tracks: &tracks, clock: Clock::Seconds,
        marks: &[], range: None, snap: false, takes: None, off: None,
    };
    let get = |n: u32| index.get(n.checked_sub(1)? as usize).copied();
    let mut play = false;
    for hit in timeline.show(cx.ui, cx.ui.content_region_avail().map(|n| n.max(1.0)), span) {
        match hit {
            Hit::Picked => if let Some(p) = span.picked.iter().find_map(|&item| match item {
                Item::Clip(n) => get(n),
                Item::Track(n) => rows.get(n.checked_sub(1)? as usize)?.1.first().copied(),
                _ => None,
            }) { *pick = p; },
            Hit::Open(Item::Clip(n)) => if let Some(p) = get(n) {
                *pick = p;
                play = true;
            },
            Hit::Play => play = true,
            _ => {}
        }
    }
    play
}

#[cfg(feature = "native")]
pub(super) fn tools(cx: &mut Cx<'_, '_>, id: TagId, pick: &mut Pick) {
    cx.studio.music.tools(cx.ui, cx.app, id, pick);
}

#[cfg(feature = "native")]
pub(super) fn timeline(cx: &mut Cx<'_, '_>, id: TagId, pick: &mut Pick, waves: &Waves) {
    cx.studio.music.timeline(cx.ui, cx.app, id, pick, waves);
}

pub(super) fn properties(cx: &mut Cx<'_, '_>, root: TagId, m: &lsnd::Looping, pick: &mut Pick, take: Take) {
    let ui = cx.ui;
    let (i, p) = *pick;
    let into = if i == DETAIL {
        let Some(d) = m.details.get(p) else { return };
        words::section(ui, "Occasional sound");
        kv(ui, "Between plays", &format!("{:.1} to {:.1} s", d.period[0], d.period[1]));
        kv(ui, "Volume", &format!("{:+.1} dB", d.gain_db));
        Looping::detail(p)
    } else {
        let Some(t) = m.tracks.get(i) else { return };
        #[cfg(not(feature = "native"))]
        {
            words::section(ui, name(i, &t.name, "Track"));
            kv(ui, "Volume", &format!("{:+.1} dB", t.gain_db));
            kv(ui, "Fade in", &format!("{:.2} s", t.fade_in));
            kv(ui, "Fade out", &format!("{:.2} s", t.fade_out));
            kv(ui, "Crossfade", &format!("{:.2} s", t.crossfade));
            kv(ui, "Other fade", &format!("{:.2} s", t.alt_fade_out));
        }
        #[cfg(feature = "native")]
        cx.studio.music.properties(ui, cx.app, root, pick);
        if p == 5 { Looping::way_out(i) } else {
            if t.pieces[if p >= 3 { 4 } else { 1 }] == TagId::NULL { return; }
            Looping::track(i, p >= 3)
        }
    };
    let single = i == DETAIL || p == 5;
    let title = if single { "Open on tracks" } else { "Edit the whole loop" };
    if Button::new("sound-whole-loop", title, "Opens the pieces together on editable tracks with their package destination").show(ui) {
        let take = if single || matches!(p, 1 | 4) { take.1 } else { 0 };
        cx.actions.push(super::act(MixAction::Loop { tag: root, into, take }));
    }
}
