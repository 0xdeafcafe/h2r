//! A disc tag stays at its own address. Wave, Music and Lines share the
//! selected sound, takes and inspector. Only the sound in hand retains PCM.
use std::collections::BTreeMap;
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, StyleVar, Ui};
use map::{FourCC, TagId};
use tags::repo::TagKey;

use super::super::tag;
use super::tree::{Asked, Of};
use super::{PROPERTIES, side};
use crate::app::lsnd;
use crate::app::shell::{Doc, Page};
use crate::app::tag_doc::{Access, TagDoc};
use crate::app::App;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{Row, facts::kv};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::kit::{bar, form, words};
use crate::ui::shell::{Cx, Pane, Place};
use crate::ui::sound::{self, Bank, Read, SoundUi, Take};

pub(super) const TAKES: &str = "takes";
pub(super) const SOUND: &str = "sound-list";
#[cfg(feature = "native")]
const TIMELINE: &str = "timeline";
const DIALOGUE: FourCC = FourCC(*b"udlg");

pub(super) fn front(app: &App, page: Page) -> Option<&TagKey> {
    if matches!(page, Page::Link(_) | Page::Scripts | Page::Cinematics | Page::Sky | Page::Doc(Doc::Sound(_))) {
        return None;
    }
    let (link, key) = tag::front(app)?;
    (link.lens == "primary" && sound::group(key.group)).then_some(key)
}

pub(super) fn panes(app: &App) -> Vec<Pane> {
    let mut panes = vec![Pane::new(PROPERTIES, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0)];
    let key = front(app, app.front_page());
    if let Some(key) = key {
        let (title, icon) = match key.group {
            DIALOGUE => ("Lines", Icon::Mic),
            _ => ("Sound", Icon::Sound),
        };
        panes.push(Pane::new(SOUND, title, icon, Place::Left).size(size::LEFT.0));
        #[cfg(feature = "native")]
        if key.group == lsnd::LSND {
            panes.push(Pane::new(TIMELINE, "Timeline", Icon::Clock, Place::Foot).size(size::MUSIC_TIMELINE));
        }
        if !app.frame.aside_folded && tag::entry(app).is_some() {
            panes.extend(tag::side::panes(key.group, false).into_iter().filter(|p| p.id != "preview"));
        }
    }
    let height = match app.front_page() {
        Page::Doc(Doc::Sound(id)) if app.mixes.get(id).is_ok_and(|m| m.project().tracks.is_empty()) => size::FORM_INLINE_MIN,
        _ => size::SOUND_TAKES,
    };
    panes.push(Pane::new(TAKES, "Takes", Icon::Wave, Place::Foot).size(height));
    panes
}

pub(super) fn leaf(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// A vocalisation is a slot name and a salted sound handle. A null handle
/// means the character has no line for that slot (defs/udlg.txt).
struct Line {
    name: String,
    sound: TagId,
}

struct Dialogue {
    speaker: Option<String>,
    female: bool,
    lines: Vec<Line>,
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().expect("a whole field"))
}

fn dialogue(doc: &TagDoc, id: TagId) -> Result<Dialogue, String> {
    let t = doc.tag(id).ok_or("This level has no such dialogue")?;
    let head = doc.read(id, t.address, 24).ok_or("The dialogue header is missing from this level")?;
    let count = word(&head[12..]);
    if count > 4096 {
        return Err("The number of lines in this dialogue is too large to read".into());
    }
    let slots = if count == 0 { Vec::new() } else {
        doc.read(id, word(&head[16..]), count * 16).ok_or("The list of lines is missing from this level")?
    };
    let mut lines = Vec::new();
    for (n, row) in slots.chunks_exact(16).enumerate() {
        let sound = TagId(word(&row[12..]));
        if sound == TagId::NULL {
            continue;
        }
        let name = doc.string(word(&row[4..])).filter(|s| !s.is_empty()).map(|s| s.replace('_', " ")).unwrap_or_else(|| format!("Line {}", n + 1));
        lines.push(Line { name, sound });
    }
    let speaker = word(&head[20..]);
    let speaker = (speaker != 0).then(|| doc.string(speaker)).flatten().map(str::to_owned);
    Ok(Dialogue { speaker, female: word(&head[8..]) & 1 != 0, lines })
}

struct View {
    line: usize,
    piece: (usize, usize),
    find: String,
    wave: SoundUi,
    selected: Option<TagId>,
    music: crate::ui::kit::timeline::Span,
    arrangement: super::pieces::Arrangement,
    wave_lanes: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            line: 0,
            piece: (0, 0),
            find: String::new(),
            wave: SoundUi::default(),
            selected: None,
            music: crate::ui::kit::timeline::Span::editor_ruler(size::LEFT.0),
            arrangement: super::pieces::Arrangement::default(),
            wave_lanes: false,
        }
    }
}

#[derive(Default)]
pub(super) struct Disc {
    beside: tag::side::Panes,
    folded: [bool; 4],
    // Keep only small navigation state when switching tabs, never decoded samples.
    saved: BTreeMap<String, View>,
    address: String,
    map: Option<(u64, Option<String>)>,
    view: View,
    frame: Option<usize>,
    root: Option<TagId>,
    mark: Option<u64>,
    dialogue: Option<Dialogue>,
    music: Option<lsnd::Looping>,
    issue: Option<String>,
    read: Option<Read>,
    waves: super::pieces::Waves,
    picked_wave: Option<(Take, super::pieces::Peaks)>,
    audition: Option<(usize, usize)>,
    counts: super::pieces::Counts,
    tree: super::tree::Tree,
    drawing: super::wave::Drawing,
}

#[cfg(test)]
pub(super) fn recorded_lines(doc: &TagDoc, id: TagId) -> usize {
    dialogue(doc, id).map_or(0, |d| d.lines.iter().filter(|l| available(doc, l.sound)).count())
}

fn available(doc: &TagDoc, id: TagId) -> bool {
    doc.tag(id).is_some_and(|t| t.group == lsnd::SND && !matches!(t.access, Access::None(_)))
}

impl Disc {
    /// Resolve the tag once before whichever of its parts the shell draws first.
    fn ready(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(key) = front(cx.app, cx.page).cloned() else { return };
        let address = key.to_string();
        let map = cx.app.art_map();
        if self.address != address || self.map.as_ref() != Some(&map) {
            self.view.arrangement.drop_thumbnails(cx);
            if self.map.as_ref() != Some(&map) {
                self.saved.clear();
                self.map = Some(map);
            } else {
                self.view.wave.playing_from = None;
                self.saved.insert(self.address.clone(), std::mem::take(&mut self.view));
            }
            self.view = self.saved.remove(&address).unwrap_or_default();
            self.address = address;
            self.root = None;
            self.frame = None;
            self.read = None;
            self.music = None;
            self.dialogue = None;
            self.issue = None;
            self.waves.clear();
            self.counts.clear();
            self.picked_wave = None;
            self.audition = None;
        }
        let frame = cx.ui.frame_count();
        if self.frame == Some(frame) {
            return;
        }
        self.frame = Some(frame);
        let t = tag::entry(cx.app).cloned();
        let id = t.as_ref().filter(|t| !matches!(t.access, Access::None(_))).map(|t| t.id);
        let mark = id.map(|id| cx.app.shown_tags().draft_mark(id));
        if let Some(t) = &t {
            cx.studio.tags.begin(cx.app, t);
            cx.studio.tags.data_active = false;
            self.beside.sync(cx, t);
        }
        if (self.root, self.mark) != (id, mark) {
            self.root = id;
            self.mark = mark;
            self.read = None;
            self.music = None;
            self.dialogue = None;
            self.issue = None;
            if let Some(id) = id {
                let doc = cx.app.shown_tags();
                match key.group {
                    DIALOGUE => match dialogue(doc, id) {
                        Ok(d) => {
                            if self.view.line >= d.lines.len() || self.view.selected.is_none() {
                                self.view.line = d.lines.iter().position(|l| available(doc, l.sound)).unwrap_or(0);
                            }
                            self.dialogue = Some(d);
                        }
                        Err(why) => self.issue = Some(why),
                    },
                    lsnd::LSND => match lsnd::read(doc, id) {
                        Ok(music) => {
                            super::pieces::ensure(&music, &mut self.view.piece);
                            self.music = Some(music);
                        }
                        Err(why) => self.issue = Some(why),
                    },
                    _ => {}
                }
            }
        }
        if id.is_none() && key.group != lsnd::SND {
            self.issue = Some(match t.and_then(|t| t.elsewhere) {
                Some(map) => format!("Open {map} to read this tag. This level only has its name."),
                None => "Open a level containing this tag to read its sounds. Used by lists the levels that refer to it.".into(),
            });
        }
        let selected = match key.group {
            DIALOGUE => self.dialogue.as_ref().and_then(|d| d.lines.get(self.view.line)).map(|l| l.sound),
            lsnd::LSND => self.music.as_ref().and_then(|m| super::pieces::sound(m, self.view.piece)),
            _ => id,
        };
        if self.view.selected != selected {
            if self.view.wave.playing_from.is_some() && cx.app.mix_playing().is_none() {
                cx.app.sound_stop();
            }
            self.view.selected = selected;
            self.view.wave.select_take((0, 0));
            self.read = None;
        }
        if self.issue.is_some() {
            return;
        }
        if !matches!(self.read, Some(Read::Ready(_) | Read::Failed(_))) {
            let read = match selected {
                Some(id) => super::pieces::read(cx.app, id),
                None if key.group == lsnd::SND => sound::held(cx.app, &key),
                None if key.group == DIALOGUE => Read::Failed("This character has no recorded lines in this level".into()),
                None => Read::Failed("This looping sound has no assigned pieces in this level".into()),
            };
            if let Read::Ready(bank) = &read {
                if bank.at(self.view.wave.pick).is_none() || (self.view.wave.pick == (0, 0) && bank.clip((0, 0)).is_err()) {
                    self.view.wave.select_take(bank.first().unwrap_or_default());
                }
                self.drawing = Default::default();
            }
            self.picked_wave = None;
            if matches!(read, Read::Loading(_)) {
                crate::perf::keep_drawing("sound");
            }
            self.read = Some(read);
        }
        if let Some(music) = &self.music {
            super::pieces::collect(cx.app, music, self.view.piece, self.read.as_ref(), &mut self.waves, &mut self.counts);
            if let Some(piece) = self.audition && !matches!(self.read, Some(Read::Loading(_))) {
                self.audition = None;
                if piece == self.view.piece && let Some(b) = self.bank() {
                    super::wave::play(cx.app, &b, selected, &mut self.view.wave, true);
                }
            }
        }
    }

    fn bank(&self) -> Option<Arc<Bank>> {
        match &self.read {
            Some(Read::Ready(b)) => Some(b.clone()),
            _ => None,
        }
    }

    fn missing(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let why = match (&self.issue, &self.read) {
            (Some(why), _) | (_, Some(Read::Failed(why))) => why.as_str(),
            (_, Some(Read::Loading(what))) => {
                crate::ui::states::loading_step(ui, what);
                return;
            }
            _ => "The sound is not available in this level",
        };
        problem(ui, why);
        if Button::new("sound-read-again", "Try again", "Reads this sound from the disc again").show(ui) {
            self.retry(cx.app);
        }
    }

    fn retry(&mut self, app: &mut App) {
        if let Some(id) = self.view.selected {
            self.waves.remove(&id);
            app.sound_read_again(id);
        }
        #[cfg(feature = "native")]
        if let Some((_, key)) = tag::front(app) {
            let key = self.view.selected.and_then(|id| app.shown_tags().tag(id)).map(|t| TagKey::new(t.group, &t.name)).unwrap_or_else(|| key.clone());
            app.sound_held_again(&key);
        }
        self.mark = None;
        self.read = None;
    }

    pub(super) fn note(&self, id: &str) -> Option<String> {
        match id {
            TAKES => self.bank().map(|b| b.rows.len().to_string()),
            SOUND => self.dialogue.as_ref().map(|d| d.lines.len().to_string()),
            _ => self.beside.note(id),
        }
    }

    pub(super) fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let before = (self.view.line, self.view.piece);
        match id {
            SOUND => self.list(cx),
            #[cfg(feature = "native")]
            TIMELINE => {
                if let (Some(root), Some(_)) = (self.root, &self.music) {
                    super::pieces::timeline(cx, root, &mut self.view.piece, &self.waves);
                } else {
                    self.missing(cx);
                }
            }
            TAKES => match self.bank() {
                Some(b) => super::wave::takes(cx, &b, self.view.selected, &mut self.view.wave),
                None => self.missing(cx),
            },
            PROPERTIES => scroll(cx.ui, "##sound-properties", cx.room, || self.properties(cx)),
            _ => if let Some(t) = tag::entry(cx.app).cloned() {
                self.beside.draw(id, cx, &t);
            },
        }
        if before != (self.view.line, self.view.piece) {
            self.frame = None;
        }
    }

    fn list(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(d) = &self.dialogue {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            crate::ui::kit::layout::pane_search(ui, cx.room[0], |area| {
                search(ui, "sound-lines-search", Tip::new("Search lines", "Finds a vocalisation or a sound by name"), "Search lines", &mut self.view.find, area.width())
            });
            let query = self.view.find.trim().to_lowercase();
            let doc = cx.app.shown_tags();
            let found: Vec<_> = d.lines.iter().enumerate().filter(|(_, l)| {
                query.is_empty() || l.name.to_lowercase().contains(&query) || doc.tag(l.sound).is_some_and(|t| t.name.to_lowercase().contains(&query))
            }).collect();
            let room = [cx.room[0], (cx.room[1] - size::PANE_SEARCH).max(size::ROW)];
            scroll(ui, "##sound-lines", room, || {
                if found.is_empty() {
                    words::wrapped(ui, if query.is_empty() { "This character has no recorded lines" } else { "No lines match this search" });
                }
                let seen = ListClipper::new(found.len()).items_height(size::ROW).begin(ui);
                for i in seen.iter() {
                    let (n, l) = found[i];
                    let path = doc.tag(l.sound).map(|t| t.name.as_str()).unwrap_or("The sound is missing from this level");
                    if Row::new(&format!("sound-line-{n}"), &l.name).icon(Icon::Mic).selected(n == self.view.line, cx.focused).does(path).show(ui).clicked {
                        self.view.line = n;
                    }
                }
            });
            return;
        }
        let Some((_, key)) = tag::front(cx.app).map(|(l, k)| (l, k.clone())) else { return };
        let bank = self.bank();
        let of = match &self.music {
            Some(music) => Of::Loop { music, pick: self.view.piece, waves: &self.waves, counts: &self.counts },
            None => Of::Takes { bank: bank.as_deref(), pick: self.view.wave.pick },
        };
        let heard = super::wave::playing(cx.app, self.view.selected, &self.view.wave);
        match self.tree.draw(cx, &key, self.root, &of, &self.beside, heard) {
            Some(Asked::Take(take)) => super::wave::choose(cx.app, self.view.selected, &mut self.view.wave, take),
            Some(Asked::Piece(piece)) => self.view.piece = piece,
            // A piece is read before it is heard.
            Some(Asked::Play) if self.music.is_some() && !heard => self.audition = Some(self.view.piece),
            Some(Asked::Play) => if let Some(bank) = &bank {
                super::wave::play(cx.app, bank, self.view.selected, &mut self.view.wave, true);
            },
            Some(Asked::Replace) => if let Some(id) = self.view.selected {
                sound::pick_replacement(cx.app, &mut self.view.wave, id);
            },
            None => {}
        }
        if self.audition.is_some() { self.frame = None; }
    }

    fn properties(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if let Some(d) = &self.dialogue {
            words::section(ui, "Dialogue");
            if let Some(s) = &d.speaker { kv(ui, "Speaker", s); }
            kv(ui, "Voice", if d.female { "Female" } else { "Male" });
            if let Some(l) = d.lines.get(self.view.line) { kv(ui, "Line", &l.name); }
        }
        if let Some(id) = self.view.selected && (self.music.is_some() || self.dialogue.is_some())
            && let Some(t) = cx.app.shown_tags().tag(id)
            && crate::ui::kit::row::facts::kv_link(ui, "sound-open", "Sound", leaf(&t.name))
        {
            crate::ui::tags::go_to_tag(cx.app, id, cx.actions);
        }
        if let (Some(root), Some(music)) = (self.root, &self.music) {
            super::pieces::properties(cx, root, music, &mut self.view.piece, self.view.wave.pick);
        }
        let Some(bank) = self.bank() else { return self.missing(cx) };
        let st = &mut self.view.wave;
        if let Some(map) = &bank.held {
            feedback::explain(ui, Level::Info, &format!("Read from {map}. Open that level to edit this sound."), ui.content_region_avail()[0]);
        }
        if let Some(why) = &st.problem { problem(ui, why); }
        if let Some(n) = bank.at(st.pick) {
            let (r, p) = st.pick;
            let info = &bank.info.ranges[r][p];
            let cells = sound::row_cells(&bank.rows[n], false);
            if band(ui, "sound-take-band", "This take", &mut self.folded[0]) {
                let name = super::wave::take_name(&bank, st.pick);
                let volume = format!("{:+.1} dB", info.gain_db);
                let played = super::wave::played(info.skip_fraction);
                let stored = format!("{} bytes in {} chunks", info.encoded_bytes, info.chunks);
                for (id, label, value) in [
                    ("sound-take-name", "Name", name.as_str()),
                    ("sound-take-volume", "Volume", &volume),
                    ("sound-take-played", "Played", &played),
                    ("sound-take-length", "Length", &cells.length),
                    ("sound-take-storage", "On disc", &stored),
                ] {
                    sound_fact(ui, id, label, value);
                }
                if bank.rows[n].levels.is_ok() {
                    sound_fact(ui, "sound-take-loudness", "Loudness", &format!("{} LUFS", cells.loudness));
                    sound_fact(ui, "sound-take-peak", "Peak", &format!("{} dBFS", cells.peak));
                    if let Some(why) = &cells.clipped { words::warning(ui, why); }
                } else {
                    problem(ui, &cells.loudness);
                }
                if let Some(t) = cells.mouth { sound_fact(ui, "sound-take-mouth", "Mouth", &t); }
                if bank.held.is_none() && let Some(id) = self.view.selected {
                    replacement(cx, st, id);
                    #[cfg(feature = "native")]
                    if (self.dialogue.is_some() || sound::is_dialogue(&bank.info, &bank.rows))
                        && let Some(path) = cx.app.shown_tags().tag(id).map(|t| t.name.clone())
                    {
                        sound::new_line(ui, cx.app, &path);
                    }
                }
            }
        }
        let info = &bank.info;
        if band(ui, "sound-kind-band", "The sound", &mut self.folded[1]) {
            let kind = side::class_words(info.class);
            let other = || ::workspace::import::class_name(info.class).map(|s| s.replace('_', " ")).unwrap_or_else(|| format!("Class {}", info.class));
            sound_fact(ui, "sound-kind", "Kind", &if kind == "Another kind" { other() } else { kind.to_owned() });
            if let Some(p) = info.playback {
                sound_fact(ui, "sound-volume", "Volume", &format!("{:+.1} dB", p.gain_db));
                sound_fact(ui, "sound-varies", "Varies by", &format!("{:.1} dB", p.gain_range_db));
                sound_fact(ui, "sound-pitch", "Pitch", &format!("{:+} to {:+} cents", p.pitch_cents[0], p.pitch_cents[1]));
            } else {
                words::wrapped(ui, "This sound has no playback settings of its own.");
            }
        }
        if let Some(p) = info.playback
            && band(ui, "sound-distance-band", "How far it carries", &mut self.folded[2])
        {
            for (id, name, value, flag) in [
                ("sound-full-up-to", "Full up to", p.distance[0], 0x400),
                ("sound-gone-at", "Gone at", p.distance[1], 0x800),
            ] {
                let value = if info.flags & flag != 0 { "Set by the kind of sound".into() } else { format!("{value:.1} units") };
                sound_fact(ui, id, name, &value);
            }
        }
        if band(ui, "sound-disc-band", "On the disc", &mut self.folded[3]) {
            let rate = info.sample_rate.map_or_else(|| "Unknown rate".into(), |hz| format!("{hz} Hz"));
            sound_fact(ui, "sound-disc-format", "Kept as", &format!("{rate}, {}, {}", info.encoding, sound::compression_words(&info.compression)));
            if info.max_play_time_ms > 0 {
                sound_fact(ui, "sound-disc-play-time", "Longest play", &format!("{:.2} s", info.max_play_time_ms as f64 * 0.001));
            }
            sound_fact(ui, "sound-disc-flags", "Flags", &sound::flag_words(info.flags));
            tips::says(ui, format!("{:#06x}", info.flags));
        }
    }

    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.ready(cx);
        let Some(link) = tag::front(cx.app).map(|(l, _)| l.clone()) else { return };
        bar::ends(cx.ui, cx.room[0], size::TOOL, |end| match end {
            bar::End::Left => {
                if self.music.is_some() {
                    let views = [("Graph", "Shows the paths through the loop"), ("Waves", "Shows the waveforms along each path")];
                    if let Some(n) = crate::ui::kit::tabs::switch(cx.ui, "sound-loop-view", &views, usize::from(self.view.wave_lanes)) {
                        self.view.wave_lanes = n == 1;
                    }
                    bar::gap(cx.ui);
                }
                #[cfg(feature = "native")]
                if let (Some(id), Some(_)) = (self.root, &self.music) {
                    super::pieces::tools(cx, id, &mut self.view.piece);
                    bar::gap(cx.ui);
                }
                if let Some(bank) = self.bank() {
                    super::wave::tools(cx, &bank, self.view.selected, &mut self.view.wave, self.music.is_some(), self.dialogue.is_some());
                }
            }
            bar::End::Right => tag::bar::whole(cx, &link, self.root),
        });
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>) {
        crate::ui::interact::panel(cx.ui, crate::ui::interact::Panel::Page);
        self.ready(cx);
        if let Some(music) = &self.music {
            if self.waves.is_empty() && matches!(self.read, Some(Read::Loading(_))) {
                return self.missing(cx);
            }
            let pick = self.view.piece;
            let take = self.view.wave.pick;
            if take == (0, 0) {
                self.picked_wave = None;
            } else if self.picked_wave.as_ref().is_none_or(|(t, _)| *t != take) {
                self.picked_wave = self.read.as_ref().and_then(|r| super::pieces::measure(r, take)).map(|w| (take, w));
            }
            let shown = self.picked_wave.as_ref().map(|(_, w)| w);
            let play = if self.view.wave_lanes {
                super::pieces::document(cx, music, &mut self.view.piece, &mut self.view.music, &self.waves, shown)
            } else {
                self.view.arrangement.draw(cx, music, &mut self.view.piece, &self.waves, &self.counts, shown)
            };
            if play {
                self.audition = Some(self.view.piece);
            }
            if self.view.piece != pick || self.audition.is_some() {
                self.frame = None;
                crate::perf::keep_drawing("music");
            }
            return;
        }
        let Some(bank) = self.bank() else { return self.missing(cx) };
        if let Err(why) = bank.clip(self.view.wave.pick) {
            problem(cx.ui, why);
            if Button::new("sound-clip", "Try again", "Reads the takes from the disc again").show(cx.ui) {
                self.retry(cx.app);
            }
            return;
        }
        super::wave::transport(cx, &bank, self.view.selected, &mut self.view.wave);
        let whole = cx.room;
        cx.room[1] = (whole[1] - size::PANE_TOOLS).max(size::WAVE_TRACK);
        self.drawing.show(cx, &bank, self.view.selected, &mut self.view.wave);
        cx.room = whole;
    }
}

fn band(ui: &Ui, id: &str, name: &str, folded: &mut bool) -> bool {
    let mut open = !*folded;
    form::band(ui, id, name, "", &mut open);
    *folded = !open;
    open
}

fn sound_fact(ui: &Ui, id: &str, name: &str, value: &str) {
    super::super::parts::fact(ui, id, name, value, value);
}

pub(super) fn problem(ui: &Ui, why: &str) {
    let lower = why.to_lowercase();
    let words = if lower.contains("executable") || lower.contains(".xbe") {
        "This recording needs the audio tables in the game's executable. Open the full disc to hear it.".into()
    } else if lower.contains("shared") {
        "The recording is in a shared map. Open the disc or the folder containing the level and its shared maps.".into()
    } else if lower.contains("codec") || lower.contains("compression") || lower.contains("decoder") {
        "Studio cannot decode this recording's audio format.".into()
    } else {
        crate::plain::from_game(why)
    };
    feedback::explain(ui, Level::Warning, &words, ui.content_region_avail()[0]);
    tips::says(ui, why);
}

fn replacement(cx: &mut Cx<'_, '_>, st: &mut SoundUi, id: TagId) {
    let ui = cx.ui;
    if Button::new("sound-replace", "Replace…", "Replaces this take with a WAV or FLAC in the package").icon(Icon::FolderOpen).show(ui) {
        sound::pick_replacement(cx.app, st, id);
    }
    if let Some(w) = cx.app.sound_replacement(id, st.pick.0, st.pick.1)
        && Button::new("sound-replacement", "Play replacement", "Hears the package file instead of the disc take").icon(Icon::Play).show(ui)
    {
        let clip = crate::app::audition::Clip { rate: w.rate, channels: w.channels, pcm: w.pcm.clone().into() };
        if let Err(e) = cx.app.sound_play_clip(&clip) {
            st.problem = Some(e.to_string());
        }
    }
    let ready = sound::in_game(cx.app, id);
    if Button::new("sound-in-game", "Preview in game", "Plays this sound in the running game after the package is built")
        .off(ready.as_ref().err().map(String::as_str)).key(sound::in_game_key(cx.app, id)).show(ui)
        && let Ok(action) = ready
    {
        cx.actions.push(action);
    }
    if let Some(note) = &st.note { words::note(ui, note, Some(crate::theme::OK)); }
}
