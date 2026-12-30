//! A sound's game destination, the level in which it is heard and its takes.

mod takes;

use std::collections::BTreeMap;

use content::package::short_path;
use dear_imgui_rs::{Key, TextureId, Ui};
use level_view::atlas::{Atlas, Frame, SIDE};
use sound_edit::{SoundKind, Target};

use super::{Held, act, ask, disc, edit, import, says_db};
use crate::app::audition::SoundTag;
use crate::app::mixes::{ByHand, Edit, KindDefaults, MixAction, heard_at};
use crate::app::shell::Doc;
use crate::app::{Action, App, tag_api};
use crate::ui::kit::audio::{DistanceHit, DistanceRings, Variation, VariationHit};
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::card::{self, Card};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, Combo, Number, Shown, TagField, TagHit, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::row::{Row, facts::kv};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::{bar, form, tabs, words};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

use takes::{DraftTakes, Plays, Takes};

pub(super) const KINDS: &str = "sound-kinds";
pub(super) const GAME: &str = "sound-in-game";
const METRES: f64 = 3.048;
const FAR: f32 = 10_000.0;
const PITCH: f32 = 24.0;
const GAIN: f32 = sound_edit::MAX_GAIN_DB as f32;
const REFERENCES: usize = 4;

#[derive(Default)]
pub(super) struct Game {
    views: BTreeMap<u64, View>,
    references: References,
    takes: Takes,
    draft: DraftTakes,
}

#[derive(Default)]
struct View {
    world: Option<u64>,
    frame: Option<Frame>,
    listener: Option<[f32; 2]>,
    replace: bool,
    path_draft: Option<(String, String)>,
    played_by: Option<(String, String)>,
    fold: [bool; 3],
    plays: Plays,
    variation_extent: Option<[f32; 2]>,
}

#[derive(Default)]
struct References {
    level: Option<(u64, String)>,
    tags: Vec<SoundTag>,
    settings: BTreeMap<String, KindDefaults>,
}

struct Kind {
    what: Option<SoundKind>,
    id: &'static str,
    words: &'static str,
    note: &'static str,
    icon: Icon,
}

const KINDS_SHOWN: [Kind; 9] = [
    Kind { what: Some(SoundKind::Gun), id: "gun", words: "A gun", note: "Loud, and carries a long way", icon: Icon::Weapon },
    Kind { what: Some(SoundKind::Footstep), id: "footsteps", words: "Footsteps", note: "Quiet, with many takes", icon: Icon::Players },
    Kind { what: Some(SoundKind::Speech), id: "speech", words: "A line of speech", note: "Moves the lips, hushes music", icon: Icon::Mic },
    Kind { what: Some(SoundKind::Loop), id: "loop", words: "A loop", note: "Goes round until it is stopped", icon: Icon::Loop },
    Kind { what: Some(SoundKind::Door), id: "door", words: "A door", note: "Comes from where it stands", icon: Icon::Door },
    Kind { what: Some(SoundKind::Impact), id: "hit", words: "A hit", note: "Short, and many at once", icon: Icon::Star },
    Kind { what: Some(SoundKind::Music), id: "music", words: "Music", note: "The same wherever you are", icon: Icon::Playlist },
    Kind { what: Some(SoundKind::Ui), id: "menu", words: "A menu", note: "Heard in menus, not in levels", icon: Icon::List },
    Kind { what: None, id: "other", words: "Something else", note: "Nothing filled in", icon: Icon::Sound },
];

fn kind_words(kind: Option<SoundKind>) -> &'static str {
    if kind == Some(SoundKind::Ambience) {
        return "Ambience";
    }
    KINDS_SHOWN.iter().find(|row| row.what == kind).map_or("Something else", |row| row.words)
}

fn report(app: &mut App, result: Result<(), String>) {
    if let Err(why) = result {
        app.error(&why);
    }
}

fn target(app: &App, id: u64) -> Option<Target> {
    let mix = app.mixes.get(id).ok()?;
    Some(mix.project().target.clone().unwrap_or_else(|| Target::new(&mix.new_path())))
}

fn set(cx: &mut Cx<'_, '_>, id: u64, target: Target, held: &mut Held) {
    cx.actions.push(edit(id, Edit::Target(Some(target)), Some(held.run())));
}

fn select_kind(cx: &mut Cx<'_, '_>, id: u64, kind: Option<SoundKind>, reference: Option<&str>) {
    if reference.is_none() && (kind.is_none() || cx.app.shown_map_name().is_none()) {
        let result = cx.app.mix_declare_kind(id, kind);
        report(cx.app, result);
        if kind.is_some() {
            cx.app.info("Open a level to fill in this kind from a sound on the disc");
        }
        return;
    }
    if let Some(kind) = kind {
        let result = cx.app.mix_kind_defaults(kind, reference).and_then(|defaults| cx.app.mix_use_kind(id, &defaults, None));
        report(cx.app, result);
    }
}

impl References {
    fn refresh(&mut self, app: &App) {
        let level = app.shown_map_name().map(|name| (app.session.world_rev(), name.to_owned()));
        if self.level != level {
            *self = Self { level, ..Self::default() };
        }
        if self.level.is_some() && self.tags.is_empty()
            && let Ok(tags) = app.sound_tags()
        {
            self.tags = tags;
        }
    }

    fn matching(&self, kind: SoundKind) -> Vec<String> {
        self.tags.iter().filter(|tag| {
            ::workspace::import::class_name(tag.class).is_some_and(|class| kind.classes().contains(&class))
        }).map(|tag| tag.name.clone()).collect()
    }
}

impl Game {
    pub(super) fn kinds(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held) {
        let ui = cx.ui;
        let target = target(cx.app, id);
        let selection = target.as_ref().and_then(|t| t.kind);
        let reference = target.as_ref().and_then(|t| t.kind_reference.as_deref());
        self.references.refresh(cx.app);
        let mut picked = None;
        Area::here(ui, cx.room).scroll(ui, "##sound-what-is-it", |column| {
            for kind in KINDS_SHOWN {
                let key = format!("sound-kind-{}", kind.id);
                let pressed = column.put(|width| Card {
                    id: &key, tip: Tip::new(kind.words, kind.note), note: kind.note, picture: None,
                    icon: kind.icon, selected: selection == kind.what, off: None,
                }.choice(ui, width).clicked);
                if pressed {
                    picked = Some((kind.what, None));
                }
            }

            let Some(kind) = selection else { return };
            let candidates = self.references.matching(kind);
            column.put(|_| words::section(ui, "Set it like one in the game"));
            for path in candidates.iter().take(REFERENCES) {
                if !self.references.settings.contains_key(path)
                    && let Ok(defaults) = cx.app.mix_kind_defaults(kind, Some(path))
                {
                    self.references.settings.insert(path.clone(), defaults);
                }
                let defaults = self.references.settings.get(path);
                let distance = defaults.and_then(|d| d.distance).map_or(String::new(), |d| format!("{:.0} m", d[1] * METRES));
                let selected = reference == Some(path.as_str());
                let key = format!("sound-kind-reference-{path}");
                let tip = "Reads this sound's class, distances, variation and format from the open level";
                let off = defaults.filter(|d| d.format.is_none()).map(|_| "Studio writes Xbox ADPCM. Choose another reference.");
                if column.put(|_| Row::new(&key, disc::leaf(path)).note(&distance).icon(Icon::Sound)
                    .selected(selected, cx.focused).does(tip).off(off).show(ui).clicked)
                {
                    picked = Some((Some(kind), Some(path.clone())));
                }
            }
            column.put(|width| {
                let names: Vec<_> = candidates.iter().map(String::as_str).collect();
                let off = if self.references.level.is_none() {
                    Some("Open a level to find a reference on the disc")
                } else {
                    names.is_empty().then_some("This level has no sound of this kind")
                };
                if let Some(n) = Combo::new("sound-kind-find", Tip::new("Find another", "Find a sound of this kind in the open level"),
                    "Find another", width).off(off).choose(ui, &names, names.len())
                {
                    picked = Some((Some(kind), Some(candidates[n].clone())));
                }
            });
        });
        if let Some((kind, reference)) = picked {
            select_kind(cx, id, kind, reference.as_deref());
            let view = self.views.entry(id).or_default();
            view.frame = None;
            view.variation_extent = None;
        }
    }

    /// The toolbar shares transport and the sound import with the Edit page.
    /// The caller switches to Record on the explicit record press.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held) -> bool {
        let ui = cx.ui;
        let play_off = cx.app.mixes.get(id).ok().filter(|mix| mix.end() == 0).map(|_| "Add a sound to hear it");
        let playing = cx.app.mix_playing() == Some(id);
        let maps = cx.app.mix_game_levels();
        let names = maps.iter().map(String::as_str).collect::<Vec<_>>();
        let level = cx.app.loaded_map().unwrap_or("Open a level");
        let on = names.iter().position(|name| *name == level).unwrap_or(names.len());
        let mut map = None;
        let mut play = false;
        let mut stop = false;
        let mut centre = false;
        let mut fit = false;
        let mut bring = false;
        let mut record = false;
        let bring_button = Button::new("sound-game-bring", "Bring in more takes", "Puts a WAV or a FLAC on the picked track").icon(Icon::Add);
        let record_button = Button::new("sound-game-record", "Record more", "Opens recording and asks for the microphone").icon(Icon::Record)
            .off(ByHand::of(cx.studio).is_none().then_some("The microphone needs a Studio window"));
        let right = bring_button.natural(ui) + record_button.natural(ui) + space::icon();
        bar::tools(ui, "sound-game-more", ui.content_region_avail()[0], right, |end, _| {
            bar::action_group_spaced(ui, space::icon(), |row| match end {
                bar::End::Left => {
                    play |= row.item(size::TOOL, |ui| Tool::new("sound-game-play", Icon::Play, "Play", "Plays the edit from the listening point")
                        .off(play_off).key(Bound::Own("Space")).show(ui));
                    stop |= row.item(size::TOOL, |ui| Tool::new("sound-game-stop", Icon::Stop, "Stop", "Stops the edit preview")
                        .off((!playing).then_some("The edit is stopped")).show(ui));
                    row.item(ui.calc_text_size("Seen in")[0], |ui| words::muted(ui, "Seen in"));
                    map = row.item(132.0, |ui| Combo::new("sound-game-level", Tip::new("Seen in", "Open a level to hear where this sound carries"),
                        level, 132.0).icon(Icon::Level).off(names.is_empty().then_some("Open a disc or a maps folder first")).choose(ui, &names, on)).or(map);
                    let no_level = cx.app.loaded_map().is_none().then_some("Open a level first");
                    centre |= row.item(size::TOOL, |ui| Tool::new("sound-game-centre", Icon::Target, "Centre on the sound", "Frames the source and its distance rings")
                        .off(no_level).show(ui));
                    fit |= row.item(size::TOOL, |ui| Tool::new("sound-game-fit", Icon::Fit, "Fit", "Fits the whole level in the view")
                        .off(no_level).show(ui));
                }
                bar::End::Right => {
                    bring = row.show(bring_button);
                    record = row.show(record_button);
                }
            });
        });
        if play {
            audition(cx, id);
        }
        if stop {
            cx.actions.push(act(MixAction::Stop { stay: false }));
        }
        if fit {
            self.views.entry(id).or_default().frame = Some(Frame::default());
        } else if centre {
            self.views.entry(id).or_default().frame = None;
        }
        if let Some(n) = map.filter(|n| *n != on) {
            cx.actions.extend(cx.app.mix_game_level_action(names[n]));
        }
        if bring {
            import(cx, id);
        }
        record
    }

    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let ui = cx.ui;
        self.views.retain(|mix, _| cx.app.mixes.get(*mix).is_ok());
        if cx.focused && !ui.io().want_text_input() && !ui.is_any_item_active()
            && !crate::ui::kit::keys::steering() && super::pressed(ui, Key::Space)
        {
            audition(cx, id);
        }
        let area = Area::here(ui, cx.room);
        let Some(level) = cx.app.loaded_map().map(str::to_owned) else {
            feedback::empty(ui, "sound-game-empty", Icon::Level, "Open a level", "The level from above shows how far away this sound can be heard", None, cx.room);
            return;
        };
        // Where a worker makes the plan, it is not made here as well.
        if cx.app.areas.rendered.pictures.pending {
            crate::perf::keep_drawing("the level's plan");
            feedback::empty(ui, "sound-game-empty", Icon::Level, "Drawing the level from above", "It is ready in a moment", None, cx.room);
            return;
        }
        cx.app.prepare_bsp_map();
        let Some(atlas) = cx.app.areas.rendered.pictures.atlas.clone().filter(|a| !a.parts.is_empty()) else {
            feedback::empty(ui, "sound-game-empty", Icon::Level, "Level picture unavailable", "There is no top-down map for this level", None, cx.room);
            return;
        };
        let reach = cx.app.mix_reach(id);
        let target = target(cx.app, id);
        let placed = target.as_ref().and_then(|target| {
            let view = self.views.entry(id).or_default();
            let choice = view.played_by.as_ref().filter(|(path, _)| path == &target.tag);
            app_placement(cx.app, choice.map(|(_, key)| key.as_str()))
        });
        let camera = cx.app.session.camera().eye();
        let world = cx.app.session.world_rev();
        let view = self.views.entry(id).or_default();
        if view.world != Some(world) {
            view.world = Some(world);
            view.frame = None;
            view.listener = None;
        }
        let source = atlas.project(placed.unwrap_or_else(|| {
            let inside = atlas.project(camera).iter().all(|v| (0.0..SIDE as f32).contains(v));
            if inside { camera } else { atlas.parts[0].eye }
        }));
        let fit = reach.filter(|[_, far]| far.is_finite() && *far > 0.0).map(|[_, far]| {
            let span = ((far * 2.5) as f32 * SIDE as f32 / atlas.span).clamp(1.0, SIDE as f32);
            Frame { min: source.map(|v| v - span * 0.5), span }
        }).unwrap_or_default();
        let frame = *view.frame.get_or_insert(fit);
        let scale = frame.span / area.width().min(area.height()).max(1.0);
        let units_per_pixel = scale * atlas.span / SIDE as f32;
        let middle = area.size().map(|v| v * 0.5);
        let pixel = |point: [f32; 2]| std::array::from_fn(|i| middle[i] + (point[i] - frame.min[i] - frame.span * 0.5) / scale);
        let point = |pixel: [f32; 2]| std::array::from_fn(|i| frame.min[i] + frame.span * 0.5 + (pixel[i] - middle[i]) * scale);
        let map_ready = draw_map(cx, area, &atlas, scale, pixel);
        let hint = match (map_ready, cx.app.mix_game_map_pending(), placed.is_some()) {
            (false, true, _) => "Preparing the level picture",
            (false, false, _) => "Level plan",
            (true, _, false) => "Audition point",
            (true, _, true) => "From above",
        };
        caption(ui, area, Stick::TopLeft, &format!("{level}   {hint}"));
        let Some(reach) = reach.filter(|[near, far]| near.is_finite() && far.is_finite() && *near >= 0.0 && *far >= *near)
            .map(|pair| pair.map(|v| v as f32)) else {
            caption(ui, area, Stick::BottomRight, "Choose a sound with measured distances to see its rings");
            return;
        };
        let away = cx.app.mixes.get(id).ok().and_then(|mix| mix.away);
        let listener = if let (Some(listener), Some(away)) = (view.listener, away) {
            let direction = [listener[0] - source[0], listener[1] - source[1]];
            let length = direction[0].hypot(direction[1]);
            if length > 0.0 {
                std::array::from_fn(|i| source[i] + direction[i] * (away as f32 / units_per_pixel) * scale / length)
            } else {
                listener
            }
        } else {
            let distance = away.map_or(0.0, |v| v as f32 / units_per_pixel * scale);
            [source[0] + distance, source[1]]
        };
        let source_px = pixel(source);
        let listener_px = pixel(listener);
        let rings = DistanceRings { id: "sound-game-rings", source: source_px, listener: listener_px, reach, units_per_pixel };
        if let Some(hit) = area.draw(ui, |area| rings.show(ui, area)).flatten() {
            match hit {
                DistanceHit::Reach(to) if let Some(target) = target.clone() => {
                    let distance = ordered_distance(to, reach).map(f64::from);
                    set(cx, id, Target { distance: Some(distance), ..target }, held);
                }
                DistanceHit::Listener(new) => {
                    let away = f64::from((new[0] - source_px[0]).hypot(new[1] - source_px[1]) * units_per_pixel);
                    view.listener = Some(point(new));
                    if let Ok(mix) = cx.app.mixes.get_mut(id) {
                        mix.away = Some(away);
                    }
                    cx.app.mix_follow(id);
                }
                _ => {}
            }
        }
        let text = if let Some(away) = away {
            let gain = heard_at(reach.map(f64::from), away);
            format!("You   {away:.1} units, {:.0}% of full volume", gain * 100.0)
        } else {
            "Drag yourself, or either ring".to_owned()
        };
        caption(ui, area, Stick::BottomRight, &text);
    }

    pub(super) fn properties(&mut self, cx: &mut Cx<'_, '_>, id: u64, held: &mut Held) {
        let ui = cx.ui;
        let Some(target) = target(cx.app, id) else { return };
        let view = self.views.entry(id).or_default();
        let own = cx.app.mix_own(id);
        let reach = cx.app.mix_reach(id);
        let class = target.class.as_deref().and_then(|class| ::workspace::import::class_of(class).ok())
            .or_else(|| own.as_ref().map(|own| own.info.class));
        let limits = class.and_then(|class| cx.app.mix_game_class_limits(class));
        let pitch = target.pitch_cents.or(own.as_ref().and_then(|o| o.info.playback).map(|p| p.pitch_cents))
            .map(|p| p.map(|x| f32::from(x) / 100.0));
        let volume = target.volume_db.or(own.as_ref().and_then(|o| o.info.playback).map(|p| {
            let gain = f64::from(p.gain_db);
            [gain, gain + f64::from(p.gain_range_db)]
        })).map(|v| v.map(|v| v as f32));
        let away = cx.app.mixes.get(id).ok().and_then(|m| m.away);
        let mix_gain = cx.app.mixes.get(id).ok().map_or(0.0, |m| m.project().gain_db);
        Area::here(ui, cx.room).scroll(ui, "##sound-game-properties", |col| {
            col.put(|_| {
                let options = [("Something plays it", "Shows the level tags that play this sound"), ("It replaces a sound", "Choose the existing sound to save over")];
                if let Some(on) = tabs::switch(ui, "sound-game-target-mode", &options, usize::from(view.replace)) {
                    view.replace = on == 1;
                }
                if view.replace {
                    replaces(cx, id, &target);
                } else {
                    used_by(cx, id, &target, view);
                }
                called(cx, id, &target, view);
            });
            col.put(|_| {
                let mut open = !view.fold[0];
                form::section(ui, "sound-game-kind-form", kind_words(target.kind), "", &mut open, || {
                    let back = Button::new("sound-game-back-to-kind", &format!("Back to {}’s own", kind_words(target.kind).to_lowercase()),
                        "Reads those settings again from a sound on the disc").tone(Tone::Ghost)
                        .off(if target.kind.is_none() { Some("Choose a kind in What is it?") }
                            else if cx.app.shown_map_name().is_none() { Some("Open a level to read the reference sound") }
                            else { None })
                        .show(ui);
                    if back {
                        select_kind(cx, id, target.kind, target.kind_reference.as_deref());
                        view.frame = None;
                        view.variation_extent = None;
                    }
                    let mut gain = mix_gain as f32;
                    if number(ui, "sound-game-volume", "Volume", "The level of the finished sound before its game variation", &mut gain, [-GAIN, GAIN], "dB") {
                        cx.actions.push(edit(id, Edit::Volume(f64::from(gain)), Some(held.run())));
                    }
                    distances(cx, id, &target, reach, held);
                    listener(cx, id, away, reach);
                    let at_once = limits.filter(|(limit, _)| *limit >= 0)
                        .map_or_else(|| "No limit read".to_owned(), |(limit, _)| format!("{limit} at most"));
                    readonly(ui, "sound-game-at-once", "At once", "This limit comes from the level's sound class", &at_once);
                });
                view.fold[0] = !open;
            });
            col.put(|width| {
                let mut open = !view.fold[1];
                form::section(ui, "sound-game-vary", "Never twice the same", "", &mut open, || {
                    if let (Some(pitch), Some(volume)) = (pitch, volume) {
                        let sample = cx.app.mix_game_variation(id);
                        let [pitch_extent, loudness_extent] = *view.variation_extent.get_or_insert_with(|| [
                            pitch.iter().fold(2.0_f32, |a, v| a.max(v.abs() * 1.4)),
                            volume.iter().fold(4.0_f32, |a, v| a.max(v.abs() * 1.4)),
                        ]);
                        let graph = Variation {
                            id: "sound-game-varies", pitch, loudness: volume,
                            pitch_extent, loudness_extent,
                            samples: sample.as_slice(),
                        };
                        if let Some(hit) = graph.show(ui, width) {
                            match hit {
                                VariationHit::Pitch(to) => pitch_edit(cx, id, &target, to, held),
                                VariationHit::Loudness(to) => volume_edit(cx, id, &target, to, held),
                            }
                        }
                    }
                    if let Some(mut range) = pitch {
                        if pair(ui, "sound-game-pitch-range", "Pitch", "The lowest and highest pitch the game draws", &mut range, PITCH, "st") {
                            pitch_edit(cx, id, &target, range, held);
                            view.variation_extent = None;
                        }
                    } else {
                        readonly(ui, "sound-game-pitch-range", "Pitch", "The lowest and highest pitch the game draws", "No reference yet");
                    }
                    if let Some(mut range) = volume {
                        if pair(ui, "sound-game-gain-range", "Volume", "The quietest and loudest gain the game draws", &mut range, GAIN, "dB") {
                            volume_edit(cx, id, &target, range, held);
                            view.variation_extent = None;
                        }
                    } else {
                        readonly(ui, "sound-game-gain-range", "Volume", "The quietest and loudest gain the game draws", "No reference yet");
                    }
                    let tip = Tip::new("Not twice running", "The game chooses which take plays next using the class's history setting");
                    if let Some((_, mut history)) = limits {
                        land::property(ui, "sound-game-no-repeat", tip, None, |_| {
                            button::toggle(ui, "sound-game-no-repeat", &tip, &mut history, false, Some("Set by this level's sound class"));
                        });
                    } else {
                        readonly(ui, "sound-game-no-repeat", tip.name, tip.does, "No class read");
                    }
                });
                view.fold[1] = !open;
            });
            col.put(|width| {
                let mut open = !view.fold[2];
                form::section(ui, "sound-game-check", "Check", "", &mut open, || {
                    let measured = cx.app.mixes.get(id).ok().and_then(|m| m.level()).map(|l| {
                        if l.peak > 0.0 { says_db(20.0 * f64::from(l.peak).log10()) } else { "Silent".to_owned() }
                    });
                    kv(ui, "Loudest", measured.as_deref().unwrap_or("Waiting for a reading"));
                    if let Some(own) = &own {
                        let bytes: u64 = own.info.ranges.iter().flatten().map(|permutation| u64::from(permutation.encoded_bytes)).sum();
                        let count = own.info.ranges.iter().map(Vec::len).sum::<usize>();
                        kv(ui, "On the disc", &format!("{:.1} MB, {count} takes", bytes as f64 / 1_000_000.0));
                    } else {
                        kv(ui, "On the disc", "No matching sound in this level");
                    }
                });
                view.fold[2] = !open;
                let doc = Doc::Sound(id);
                let off = cx.app.in_game_off(doc);
                if Button::new("sound-game-hear", "Hear it in the game",
                    "Plays the saved sound in the paired game, at the shown distance")
                    .big().tone(Tone::Primary).icon(Icon::Play).width(width).off(off.as_deref()).show(ui)
                {
                    #[cfg(feature = "native")]
                    cx.actions.push(Action::PreviewInGame(Some(doc)));
                }
            });
        });
    }


}

fn audition(cx: &mut Cx<'_, '_>, id: u64) {
    if cx.app.mix_playing() == Some(id) {
        cx.actions.push(act(MixAction::Stop { stay: false }));
    } else {
        let result = cx.app.mix_game_audition(id);
        report(cx.app, result);
    }
}

fn app_placement(app: &App, choice: Option<&str>) -> Option<[f32; 3]> {
    if app.shown_map_name() != app.loaded_map() {
        return None;
    }
    let tag = tag_api::find_tag(app.shown_tags(), choice?)?;
    let marker = app.session.markers().iter().find(|m| {
        m.object == Some(tag)
    })?;
    Some(marker.position)
}

fn draw_map(cx: &mut Cx<'_, '_>, area: Area, atlas: &Atlas, scale: f32, pixel: impl Fn([f32; 2]) -> [f32; 2]) -> bool {
    let pictures = &cx.app.areas.rendered.pictures;
    area.paint(t::WELL);
    let (a, b) = area.corners();
    let mut textured = false;
    cx.ui.with_clip_rect(a, b, true, || {
        for (i, layer) in pictures.layers.iter().enumerate().take(atlas.parts.len()) {
            let key = format!("bsp/{i}/layer");
            let texture: Option<TextureId> = cx.studio.map_list.picture(cx.gpu, &key, &layer.data.image);
            let Some(texture) = texture else { continue };
            let offset = pixel(layer.data.frame.min);
            let min = std::array::from_fn(|k| a[k] + offset[k]);
            let max = min.map(|v| v + layer.data.frame.span / scale);
            card::picture::part(cx.ui, texture, [min, max], [[0.0; 2], [1.0; 2]], crate::theme::IMAGE);
            textured |= layer.data.textured;
        }
    });
    if !textured && cx.app.mix_game_map_pending() {
        crate::perf::keep_drawing("Sound level picture");
    }
    textured
}

fn caption(ui: &Ui, area: Area, stick: Stick, text: &str) {
    let pad = Pad::all(space::edge());
    area.inset(stick, [ui.calc_text_size(text)[0] + 2.0 * space::edge(), size::CHIP], pad).overlay(ui, |strip| {
        strip.paint(t::WINDOW).pad(Pad::sides(space::edge(), 0.0)).draw(ui, |cell| words::body(ui, words::fit(ui, text, cell.width())));
    });
}

fn ordered_distance(to: [f32; 2], from: [f32; 2]) -> [f32; 2] {
    const GAP: f32 = 0.05;
    let [near, far] = to;
    if near != from[0] {
        let far = far.clamp(GAP, FAR);
        [near.clamp(0.0, far - GAP), far]
    } else {
        let near = near.clamp(0.0, FAR - GAP);
        [near, far.clamp(near + GAP, FAR)]
    }
}

fn distances(cx: &mut Cx<'_, '_>, id: u64, target: &Target, reach: Option<[f64; 2]>, held: &mut Held) {
    let ui = cx.ui;
    for (i, key, name, does) in [
        (0, "sound-game-full", "Full to", "The sound is at full volume this close"),
        (1, "sound-game-silent", "Silent from", "The sound is silent from this distance"),
    ] {
        let Some(old) = reach.map(|r| r.map(|d| d as f32)) else {
            readonly(ui, key, name, does, "No distance on the disc");
            continue;
        };
        let mut to = old;
        let unit = format!("units, {:.0} m", f64::from(old[i]) * METRES);
        if number(ui, key, name, does, &mut to[i], [0.0, FAR], &unit) {
            let distance = ordered_distance(to, old).map(f64::from);
            set(cx, id, Target { distance: Some(distance), ..target.clone() }, held);
        }
    }
}

fn listener(cx: &mut Cx<'_, '_>, id: u64, away: Option<f64>, reach: Option<[f64; 2]>) {
    if reach.is_none() {
        readonly(cx.ui, "sound-game-heard", "Heard", "Listen to the sound at a distance", "No distance on the disc");
        return;
    }
    let mut distance = away.unwrap_or(0.0) as f32;
    if number(cx.ui, "sound-game-heard", "Heard", "How far from the source you listen", &mut distance, [0.0, FAR], "units") {
        if let Ok(mix) = cx.app.mixes.get_mut(id) {
            mix.away = Some(f64::from(distance));
        }
        cx.app.mix_follow(id);
    }
}

fn pitch_edit(cx: &mut Cx<'_, '_>, id: u64, target: &Target, to: [f32; 2], held: &mut Held) {
    let [lo, hi] = to.map(|v| (v.clamp(-PITCH, PITCH) * 100.0).round() as i16);
    let pitch_cents = Some([lo.min(hi), hi.max(lo)]);
    set(cx, id, Target { pitch_cents, ..target.clone() }, held);
}

fn volume_edit(cx: &mut Cx<'_, '_>, id: u64, target: &Target, to: [f32; 2], held: &mut Held) {
    let [lo, hi] = to.map(|v| f64::from(v.clamp(-GAIN, GAIN)));
    let volume_db = Some([lo.min(hi), hi.max(lo)]);
    set(cx, id, Target { volume_db, ..target.clone() }, held);
}

fn number(ui: &Ui, key: &str, name: &str, does: &str, value: &mut f32, range: [f32; 2], unit: &str) -> bool {
    let tip = Tip::new(name, does);
    let mut hit = false;
    land::property(ui, key, tip, None, |width| {
        hit = Number::new(key, tip, width).ends(range).step(0.05, 1).unit(unit).show(ui, value);
    });
    hit && value.is_finite()
}

fn pair(ui: &Ui, key: &str, name: &str, does: &str, values: &mut [f32; 2], extent: f32, unit: &str) -> bool {
    let tip = Tip::new(name, does);
    let [lower, upper] = *values;
    let mut changed = false;
    land::property(ui, key, tip, None, |width| {
        layout::across(ui, [width, size::field()], &[Len::REST, Len::Is(14.0), Len::REST], space::icon(), |n, cell| {
            if n == 1 {
                words::muted(ui, "to");
            } else {
                let i = n / 2;
                let id = format!("{key}-{i}");
                let ends = if i == 0 { [-extent, upper.clamp(-extent, extent)] } else { [lower.clamp(-extent, extent), extent] };
                let end = if i == 0 { "The lowest value the game draws" } else { "The highest value the game draws" };
                changed |= Number::new(&id, Tip::new(name, end), cell.width()).ends(ends).step(0.05, 1).unit(unit).show(ui, &mut values[i]);
            }
        });
    });
    changed && values.iter().all(|v| v.is_finite())
}

fn readonly(ui: &Ui, key: &str, name: &str, does: &str, value: &str) {
    let tip = Tip::new(name, does);
    land::property(ui, key, tip, None, |width| {
        Shown::new(key, tip, value, width).show(ui);
    });
}

fn called(cx: &mut Cx<'_, '_>, id: u64, target: &Target, view: &mut View) {
    let ui = cx.ui;
    let tip = Tip::new("Called", "The sound tag's path. Press Return to keep it.").note(&target.tag);
    let mut words = view.path_draft.as_ref().filter(|(old, _)| old == &target.tag)
        .map_or_else(|| short_path(&target.tag).to_owned(), |(_, pending)| pending.clone());
    let mut finished = None;
    let mut changed = false;
    land::property(ui, "sound-game-called", tip, None, |width| {
        changed = TextField::new("sound-game-called", tip, "sounds\\my_sound", width).show(ui, &mut words);
        finished = crate::ui::kit::rename::finish(ui, true);
    });
    if let Some(keep) = finished {
        view.path_draft = None;
        let tag = words.trim().replace('/', "\\");
        if keep && !tag.is_empty() && tag != target.tag && tag != short_path(&target.tag) {
            let next = Target { tag, range: 0, permutation: 0, ..target.clone() };
            ask(cx, id, Edit::Target(Some(next)));
        }
    } else if changed {
        view.path_draft = Some((target.tag.clone(), words));
    }
}

fn replaces(cx: &mut Cx<'_, '_>, id: u64, target: &Target) {
    let ui = cx.ui;
    let tip = Tip::new("Sound", "The sound this edit replaces. Drag a sound here from the Library.");
    let mut hit = None;
    let class = if target.looping.is_some() { "lsnd" } else { "snd!" };
    land::property(ui, "sound-game-replaces", tip, None, |width| {
        hit = TagField { id: "sound-game-replaces", tip, icon: Icon::Sound, path: &target.tag, class, missing: false,
            takes: &["snd!", "lsnd"], width, change: Change::None, off: None }.show(ui);
    });
    match hit {
        Some(TagHit::Pick) => cx.show_pane("library"),
        Some(TagHit::Open) => cx.actions.extend(tag_api::find_tag(cx.app.shown_tags(), &format!("{class}:{}", target.tag)).map(Action::OpenTagBeside)),
        Some(TagHit::Clear) => ask(cx, id, Edit::Target(None)),
        Some(TagHit::Drop(path)) => {
            let looping = tag_api::find_tag(cx.app.shown_tags(), &format!("lsnd:{path}"))
                .and_then(|tag| crate::app::mixes::rounds(cx.app.shown_tags(), tag).first().map(|r| r.into));
            ask(cx, id, Edit::Target(Some(Target { looping, ..Target::new(&path) })));
        }
        None => {}
    }
}

fn used_by(cx: &mut Cx<'_, '_>, id: u64, target: &Target, view: &mut View) {
    let ui = cx.ui;
    let uses = cx.app.mix_game_uses(id);
    let tip = Tip::new("Played by", "Choose a tag that references this sound from the open disc.");
    let known = uses.as_ref().map(Vec::as_slice).unwrap_or_default();
    let shown = view.played_by.as_ref().filter(|(key, _)| key == &target.tag)
        .and_then(|(_, from)| known.iter().position(|name| name == from));
    let selected = shown.or_else(|| (known.len() == 1).then_some(0));
    if shown.is_none() && let Some(n) = selected {
        view.played_by = Some((target.tag.clone(), known[n].clone()));
    }
    let names = known.iter().map(|name| disc::leaf(name)).collect::<Vec<_>>();
    let name = selected.and_then(|index| names.get(index)).copied().unwrap_or("Choose what plays it");
    let off = uses.as_ref().err().map(String::as_str).or_else(|| names.is_empty().then_some("No tag on the disc references this sound"));
    let mut picked = None;
    land::property(ui, "sound-game-played-by", tip, None, |width| {
        picked = Combo::new("sound-game-played-by", tip, name, width).off(off)
            .choose(ui, &names, selected.unwrap_or(names.len()));
    });
    if let Some(n) = picked {
        view.played_by = Some((target.tag.clone(), known[n].clone()));
        view.frame = None;
    }
    let event = (|| {
        let device = view.played_by.as_ref().and_then(|(_, from)| tag_api::find_tag(cx.app.shown_tags(), from))?;
        let sound = tag_api::find_tag(cx.app.shown_tags(), &format!("snd!:{}", target.tag))?;
        let events = cx.app.mix_game_device_events(device, sound);
        (!events.is_empty()).then(|| events.join(", "))
    })();
    readonly(ui, "sound-game-when", "When", "The event belongs to the tag that plays this sound", event.as_deref().unwrap_or("No device event read"));
}
