//! Cleanup stays editable: the controls enable or disable the measured
//! suggestions in the take's effects stack and audition either version.

use dear_imgui_rs::{FocusedFlags, Key, Ui};
use sound_edit::fx::Effect;
use sound_edit::mix::Comparison;
use sound_edit::take::{Cleanup, CompSettings};

use crate::app::mixes::{CompareSide, Edit, EffectOp, MixAction, Whose};
use crate::ui::kit::button::{Button, Tone, Tool};
use crate::ui::kit::compare::waves::SoundWipe;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, button, form, tabs, words};
use crate::ui::screens::world::land;
use crate::ui::shell::Cx;

use super::super::{Held, act, ask, pressed};
use super::fact;

struct Applied {
    clip: u64,
    first: usize,
    profile: Cleanup,
}

pub(super) struct Clean {
    applied: Option<Applied>,
    open: [bool; 3],
    compare_open: bool,
    playing: Option<CompareSide>,
    playing_once: bool,
    side: CompareSide,
    match_level: bool,
    repeat: bool,
    divide: f32,
    measured: Option<(u64, Comparison)>,
    quiet_joins: bool,
    match_parts: bool,
    keep_takes: bool,
    place_track: Option<u64>,
    place_seconds: Option<f32>,
}

impl Default for Clean {
    fn default() -> Self {
        Self {
            applied: None, open: [true; 3], compare_open: true, playing: None,
            playing_once: false, side: CompareSide::After, match_level: true,
            repeat: false, divide: 0.5, measured: None,
            quiet_joins: true, match_parts: false, keep_takes: true,
            place_track: None, place_seconds: None,
        }
    }
}

impl Clean {
    pub fn profile(&self) -> Option<&Cleanup> {
        self.applied.as_ref().map(|one| &one.profile)
    }

    pub fn shows(&self, cx: &Cx<'_, '_>, id: u64) -> bool {
        self.compare_open && self.applied.as_ref().is_some_and(|one| cx.app.mixes.get(id).ok()
            .and_then(|mix| mix.project().clip(one.clip).ok())
            .and_then(|clip| clip.effects.slots.get(one.first..one.first + one.profile.effects.slots.len()))
            .is_some_and(|slots| slots.iter().zip(&one.profile.effects.slots).all(|(a, b)| a.effect == b.effect)))
    }

    pub fn settings(&self, cx: &Cx<'_, '_>, id: u64, source: Option<u64>, first: Option<u64>) -> CompSettings {
        let place = (self.place_track.is_some() || self.place_seconds.is_some()).then(|| {
            let mix = cx.app.mixes.get(id).ok()?;
            let track = self.place_track.or(source)?;
            let at = self.place_seconds.map(|s| super::super::tracks::frames(s, mix.rate())).or(first)?;
            Some((track, at))
        }).flatten();
        CompSettings { quiet_joins: self.quiet_joins, match_loudness: self.match_parts,
            discard_unused: !self.keep_takes, place, ..CompSettings::default() }
    }

    pub fn properties(&mut self, cx: &mut Cx<'_, '_>, id: u64, _held: &mut Held, selected: Option<u64>, joins: &mut f32, first: Option<u64>) {
        let ui = cx.ui;
        let Ok(mix) = cx.app.mixes.get(id) else { return };
        let project = mix.project().clone();
        let recording = cx.app.mix_recorder(id).is_some_and(|r| r.is_taking());
        let target = selected
            .or_else(|| cx.app.mix_recorder(id).and_then(|r| r.last_clip()))
            .and_then(|id| project.clip(id).ok().filter(|clip| clip.take))
            .or_else(|| project.tracks.iter().flat_map(|track| &track.clips).filter(|clip| clip.take).max_by_key(|clip| clip.id));
        let applied = self.applied.as_ref().filter(|one| Some(one.clip) == target.map(|clip| clip.id));
        let current = applied.and_then(|one| {
            let clip = project.clip(one.clip).ok()?;
            let slots = clip.effects.slots.get(one.first..one.first + one.profile.effects.slots.len())?;
            slots.iter().zip(&one.profile.effects.slots).all(|(a, b)| a.effect == b.effect).then_some(slots)
        });
        let shown = applied.filter(|_| current.is_some());
        let reset = shown.map(|one| one.clip);
        let revision = mix.revision;
        let mut clean = false;
        let mut put_back = false;
        let mut compare = false;
        let mut changed = Vec::new();
        let reason = recording.then_some("Stop the recording before cleaning it")
            .or(target.is_none().then_some("Choose a recorded take"));
        Area::here(ui, cx.room).scroll(ui, "##record-clean-properties", |column| {
            column.gap(space::ICON);
            clean = column.put(|width| Button::new("record-clean", "Clean it up", "Measure the take and put suggested effects on its own stack")
                .tone(Tone::Primary).width(width).off(reason.or(shown.is_some().then_some("This take is cleaned up already"))).show(ui));
            if shown.is_some() {
                column.put(|_| {
                    bar::action_group(ui, |row| {
                        compare = row.show(Button::new("record-show-comparison", if self.compare_open { "Cleaned up" } else { "Before and after" },
                            "Show the take beside the version before cleanup"));
                        put_back = row.show(Button::new("record-put-back-clean", "Put it all back", "Remove the cleanup effects from this take in one undoable edit")
                            .icon(Icon::Undo).off(reason));
                    });
                });
            }
            column.put(|_| form::section(ui, "record-clean-details", "What it did", "", &mut self.open[0], || {
                if let (Some(one), Some(slots)) = (shown, current) {
                    for (n, slot) in slots.iter().enumerate() {
                        let group = one.first + n;
                        let (name, value) = match slot.effect {
                            Effect::HumRemoval { hz, .. } => ("Hum", format!("{hz:.0} Hz measured")),
                            Effect::NoiseRemoval { .. } => ("Hiss", one.profile.hiss_db.map_or_else(|| "No measurement".into(), |db| format!("{db:.1} dB floor"))),
                            Effect::ClickRemoval { .. } => ("Clicks", "Click filter".into()),
                            Effect::NormaliseLoudness { .. } => ("Level", self.measured.as_ref().filter(|(rev, _)| *rev == revision).and_then(|(_, level)| level.after.lufs)
                                .map_or_else(|| "Play to measure".into(), |after| format!("{after:.1} LUFS"))),
                            _ => continue,
                        };
                        let id = format!("record-clean-{group}");
                        let mut enabled = slot.on;
                        let tip = Tip::new(name, "Turn this cleanup effect on or off");
                        land::property(ui, &id, tip, None, |width| {
                            bar::action_group(ui, |row| {
                                let key = format!("{id}-on");
                                row.item(size::TOOL, |ui| button::check(ui, &key, &Tip::new("", tip.does), &mut enabled, false, reason));
                                let value = crate::ui::kit::field::Shown::new(&id, tip, &value, (width - size::TOOL - space::ICON).max(1.0));
                                value.show(ui);
                            });
                        });
                        if enabled != slot.on {
                            changed.push((one.clip, group, enabled));
                        }
                    }
                    fact(ui, "record-clean-room", "Room", "No room correction measured");
                    words::muted(ui, "Learnt from the quietest part of the take.");
                } else {
                    words::muted(ui, "Choose a take and clean it up to see the measurement.");
                }
            }));
            column.put(|_| form::section(ui, "record-clean-joins", "Best parts", "", &mut self.open[1], || {
                land::number(ui, "record-join-ms", Tip::new("Joins", "How long each chosen part fades at a source change"), 20.0, joins,
                    |field| field.ends([0.0, 100.0]).step(0.5, 0).unit("ms"));
                if let Some(pick) = land::one_of(ui, "record-join-where", Tip::new("Where", "Find a quiet join within a few milliseconds, or use the marked time"),
                    &["At the quietest point", "At the marked point"], usize::from(!self.quiet_joins)) {
                    self.quiet_joins = pick == 0;
                }
                button::check(ui, "record-part-loudness", &Tip::new("Same loudness across the parts", "Measure the chosen parts and bring them down to the quietest one"),
                    &mut self.match_parts, false, None);
            }));
            column.put(|_| form::section(ui, "record-clean-then", "Then", "", &mut self.open[2], || {
                let names = std::iter::once("Same track").chain(project.tracks.iter().map(|track| track.name.as_str())).collect::<Vec<_>>();
                let on = self.place_track.and_then(|id| project.tracks.iter().position(|track| track.id == id)).map_or(0, |index| index + 1);
                if let Some(pick) = land::choice(ui, "record-clean-destination", Tip::new("Goes on to", "The track that plays the chosen parts"), &names, on) {
                    self.place_track = pick.checked_sub(1).map(|index| project.tracks[index].id);
                }
                if let Some(first) = first.or_else(|| target.map(|clip| clip.at)) {
                    let usual = first as f32 / project.rate as f32;
                    let mut at = self.place_seconds.unwrap_or(usual);
                    if land::number(ui, "record-clean-start", Tip::new("Starts at", "The place for the first part"), usual, &mut at,
                        |field| field.step(0.01, 2).unit("s"))
                    {
                        self.place_seconds = (at.is_finite() && at != usual).then_some(at.max(0.0));
                    }
                } else {
                    fact(ui, "record-clean-start", "Starts at", "Choose a take");
                }
                button::check(ui, "record-clean-keep", &Tip::new("Keep the takes in the package", "Keep unused alternate takes behind the chosen parts for more editing"),
                    &mut self.keep_takes, false, None);
            }));
        });

        if clean && let Some(target) = target {
            let first = target.effects.slots.len();
            match cx.app.mix_take_clean(id, target.id, true) {
                Ok(profile) if profile.effects.slots.is_empty() => cx.app.info("No cleanup effects were suggested for this take"),
                Ok(profile) => {
                    self.applied = Some(Applied { clip: target.id, first, profile });
                    self.compare_open = true;
                    self.measured = None;
                }
                Err(why) => cx.app.error(why),
            }
        }
        if compare {
            self.compare_open = true;
        }
        if put_back && let Some(clip) = reset {
            match cx.app.mix_take_reset_cleanup(id, clip) {
                Ok(_) => self.compare_open = false,
                Err(why) => cx.app.error(why),
            }
        }
        for (clip, index, enabled) in changed {
            ask(cx, id, Edit::Effect { on: Whose::Clip(clip), op: EffectOp::Set { index, effect: None, on: Some(enabled) } });
        }
    }

    pub fn comparison(&mut self, cx: &mut Cx<'_, '_>, id: u64, room: [f32; 2]) {
        let ui = cx.ui;
        let Some(clip_id) = self.applied.as_ref().map(|one| one.clip) else { return };
        let playing_now = self.playing.is_some() && cx.app.mix_playing() == Some(id);
        self.playing_once |= playing_now;
        let looped = self.playing_once && !playing_now && self.repeat;
        if self.playing_once && !playing_now {
            self.playing_once = false;
            self.playing = None;
        }
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let mut listen = None;
        let mut stop = false;
        let mut rewind = false;
        dock.top(size::PANE_TITLE, |area| {
            use crate::ui::kit::pane::{PaneHit, Pin, Title};
            if (Title { id: "record-compare-title", words: "Before and after", focused: true,
                pin: Pin::None, menu: false, closes: true, moves: false, fills: false, key: Bound::None,
            }).show(ui, area.width()) == Some(PaneHit::Close) {
                self.compare_open = false;
                stop = self.playing.take().is_some();
            }
        });
        dock.top(size::TOOL + space::ICON, |area| {
            bar::pane_header(ui, area.width(), || {
                if Tool::new("record-compare-start", Icon::Back, "Go to the start", "Play the chosen side from the beginning").show(ui) {
                    listen = Some(self.side);
                    rewind = true;
                }
                bar::next(ui);
                if playing_now {
                    stop |= Tool::new("record-compare-stop", Icon::Stop, "Stop", "Stop the comparison").show(ui);
                } else if Tool::new("record-compare-play", Icon::Play, "Play", "Play the chosen side").show(ui) {
                    listen = Some(self.side);
                }
                bar::next(ui);
                if Tool::new("record-compare-repeat", Icon::Repeat, "Again", "Play this side repeatedly").switch(self.repeat).show(ui) {
                    self.repeat = !self.repeat;
                }
                bar::next(ui);
                let before = matches!(self.side, CompareSide::Before);
                if let Some(n) = tabs::segmented_tips(ui, &["After", "Before"], &["Hear the cleaned take", "Hear the original take"], "record-compare-side", usize::from(before)) {
                    self.side = if n == 1 { CompareSide::Before } else { CompareSide::After };
                    listen = Some(self.side);
                }
                bar::next(ui);
                let old_match = self.match_level;
                button::check(ui, "record-compare-match", &Tip::new("Same loudness for both", "Match the playback levels using their measured loudness"),
                    &mut self.match_level, false, None);
                if self.match_level != old_match && playing_now {
                    listen = Some(self.side);
                }
            });
        });
        if ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) && !ui.io().want_text_input()
            && !ui.io().key_ctrl() && !ui.io().key_super() && pressed(ui, Key::B)
        {
            self.side = match self.side { CompareSide::Before => CompareSide::After, CompareSide::After => CompareSide::Before };
            listen = Some(self.side);
        }
        if playing_now && cx.app.mixes.get(id).is_ok_and(|mix| mix.behind() == 0
            && self.measured.as_ref().is_some_and(|(revision, _)| *revision != mix.revision))
        {
            listen = Some(self.side);
        }
        if stop {
            cx.actions.push(act(MixAction::Stop { stay: true }));
            self.playing = None;
            self.playing_once = false;
        } else if let Some(side) = listen.or_else(|| looped.then_some(self.side)) {
            let from = (playing_now && !rewind).then(|| cx.app.mix_head(id));
            match cx.app.mix_take_compare(id, clip_id, from, Some(side), self.match_level) {
                Ok(measured) => {
                    self.playing = Some(side);
                    self.playing_once = playing_now;
                    self.measured = cx.app.mixes.get(id).ok().map(|mix| (mix.revision, measured));
                }
                Err(why) => cx.app.error(why),
            }
        }
        if !self.compare_open {
            return;
        }

        dock.fill(|area| {
            let w = area.width().clamp(8.0, 1200.0) as usize;
            let h = (area.height() - 64.0).clamp(8.0, 300.0) as usize;
            let head = cx.app.mix_head(id);
            let Ok(mix) = cx.app.mixes.get_mut(id) else { return };
            let Ok(clip) = mix.project().clip(clip_id) else { return };
            let (at, frames) = (clip.at, clip.frames());
            let playhead = playing_now.then(|| head.saturating_sub(at) as f32 / frames.max(1) as f32);
            let before = mix.take_raw_peaks(clip_id, w).unwrap_or_default();
            let after = mix.columns(clip_id, 0.0, frames as f64, w);
            let spectra = [true, false].map(|original| {
                let pic = mix.take_picture(clip_id, original, [w, h])?;
                let key = format!("record-spectra-{id}-{original}");
                let texture = cx.studio.map_list.picture(cx.gpu, &key, &pic)?;
                Some((texture, [pic.width, pic.height]))
            });
            SoundWipe { peaks: [&before, &after], spectra, head: playhead }.show(ui, "record-compare-wipe", area.size(), &mut self.divide);
            if self.measured.as_ref().is_some_and(|(_, measured)| !measured.matched) && self.match_level {
                feedback::message(ui, Level::Info, "The take is too quiet or too short to match loudness", area.width());
            }
        });
    }
}
