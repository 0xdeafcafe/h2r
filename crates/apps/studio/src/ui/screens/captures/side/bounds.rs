//! A scrub previews a clip's range in Properties until the pointer is released.

use dear_imgui_rs::{Key as K, MouseButton, Ui};

use crate::app::App;
use crate::app::films::{self, ClipRow, FilmRow, Key};
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Number;
use crate::ui::kit::{form::Property, number};
use crate::ui::kit::tips::{Bound, Tip};

use super::fact;

#[derive(Default)]
pub(super) struct Bounds {
    clip: Option<Key>,
    /// Keep keyboard focus through a trim, whose saved key includes its bounds.
    scope: i32,
    frame: Option<usize>,
    scrub: Option<(usize, f32)>,
    problem: Option<String>,
}

impl Bounds {
    pub(super) fn show(&mut self, app: &mut App, ui: &Ui, clip: &ClipRow, film: Option<&FilmRow>) {
        let key = Key::of_clip(clip);
        let frame = ui.frame_count();
        if self.clip.as_ref() != Some(&key) || self.frame != Some(frame.saturating_sub(1)) {
            self.clip = Some(key);
            self.scope = self.scope.wrapping_add(1);
            self.scrub = None;
            self.problem = None;
        }
        self.frame = Some(frame);
        let _scope = ui.push_id(self.scope);

        let saved = [clip.clip.from_tick, clip.clip.to_tick];
        let length = film.map(|f| f.length_ticks).filter(|length| *length > 0);
        let limit = length.unwrap_or(saved[1]);
        let tps = f64::from(clip.tps.max(1));
        let seconds = |tick| (tick as f64 / tps) as f32;
        let held = ui.is_mouse_down(MouseButton::Left);
        let cancel_scrub = self.scrub.is_some() && ui.is_key_pressed(K::Escape);
        let mut preview = saved;
        let mut commit = saved;
        for (end, (id, field, name, does, [min, max])) in [
            ("captures-clip-from", "captures-clip-from-field", "Start", "Where in the film the clip starts", [0, saved[1].min(limit).saturating_sub(1)]),
            ("captures-clip-to", "captures-clip-to-field", "End", "Where in the film the clip ends", [saved[0].saturating_add(1), limit]),
        ].into_iter().enumerate() {
            let note = if end == 1 && length.is_none() {
                "The film's length is unavailable. The end can be shortened."
            } else {
                ""
            };
            let tip = Tip::new(name, does).note(self.problem.as_deref().unwrap_or(note)).key(Bound::Focused("↑ / ↓"));
            let scrub = self.scrub.filter(|(which, _)| *which == end);
            let mut value = scrub.map_or_else(|| seconds(saved[end]), |(_, value)| value);
            let mut changed = false;
            let mut text_edit = false;
            let off = (min > max || (min == max && saved[end] == min)).then_some("There is no room to move this end");
            let hit = Property { id, tip, fixed: true, off, ..Property::default() }.show(ui, |w, _| {
                changed = Number::new(field, tip, w)
                    .step(0.1, 2)
                    .unit("s")
                    .ends([seconds(min), seconds(max)])
                    .off(off)
                    .show_meter(ui, &mut value, None);
                text_edit = ui.is_item_deactivated() || ui.is_item_active();
            });
            if hit.edit {
                number::focus_number(ui, &format!("##{field}"));
                crate::perf::keep_drawing("focus the clip time");
            }
            if cancel_scrub || off.is_some() || (!changed && scrub.is_none()) {
                continue;
            }
            let tick = ((f64::from(value) * tps).round() as u64).clamp(min, max);
            preview[end] = tick;
            if held && (scrub.is_some() || !text_edit) {
                self.scrub = Some((end, value));
            } else {
                self.scrub = None;
                commit[end] = tick;
            }
        }
        if cancel_scrub {
            self.scrub = None;
            interact::consume_escape();
        }
        if commit != saved {
            match app.films.trim_clip(&clip.root, &clip.clip, commit[0], commit[1]) {
                Ok(row) => {
                    self.clip = Some(Key::of_clip(&row));
                    self.problem = None;
                }
                Err(why) => {
                    self.problem = Some(why);
                    preview = saved;
                }
            }
        }
        let duration = preview[1].saturating_sub(preview[0]) as f64 / tps;
        fact(ui, "captures-clip-long", "Length", "How long it plays", &films::clock(duration));
        if self.problem.is_some() {
            feedback::explain(ui, Level::Warning, "The clip could not be trimmed. Point at either time for details.", ui.content_region_avail()[0]);
        }
    }
}
