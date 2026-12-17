//! The lipsync keys under the Sound window's mouth track
//! (docs/apps/studio/rich-editors.md, "Lipsync"): the curve's keys as
//! points on their own track on the same time axis, a strip of mouth-shape
//! glyphs under it, and **Auto from audio**.
//!
//! Click selects, double-click adds, drag moves, right-click or Delete
//! removes. A completed edit is one `App::lipsync_set` on release, one mouth
//! redraw (one undo step of the sound's document). **Auto from audio** runs
//! `App::lipsync_auto` on the permutation's audio, a said line of the
//! Voices batch for this sound, or a picked file. The agent API's
//! `lipsync.*` calls the same methods.
use std::sync::Arc;

use dear_imgui_rs::{Key as Shortcut, MouseButton, Ui};
use map::TagId;
use sound_edit::lipsync::{AutoOptions, Key, Shape};

use super::cinematic_curves::{delete_pressed, pointer_allowed};
use crate::app::App;
use crate::app::lipsync::AutoSource;
use crate::theme;

/// The key track's height, pixels.
const KEYS_HEIGHT: f32 = 40.0;
/// The glyph strip's height, pixels.
const GLYPH_HEIGHT: f32 = 14.0;
/// A key's radius, and how near the pointer must be to take it.
const KEY_R: f32 = 4.0;
const GRAB: f32 = 7.0;

/// The keys track's own state.
#[derive(Default)]
pub struct KeysUi {
    /// A mouth redraw can change the sparse keys even at the same length.
    source: Option<Arc<[u8]>>,
    selected: Option<usize>, // tick, never a position in a regenerated list
    drag: Option<Drag>,
    /// **Auto from audio** classes ticks (off: loudness alone).
    pub phonemes: bool,
    pub problem: Option<String>,
    pub note: Option<String>,
}

impl KeysUi {
    pub fn new() -> Self {
        Self {
            phonemes: true,
            ..Self::default()
        }
    }
    pub(super) fn reset_take(&mut self) {
        *self = Self {
            phonemes: self.phonemes,
            ..Self::default()
        };
    }

    fn observe(&mut self, curve: &Arc<[u8]>) {
        if self.source.as_ref().is_some_and(|source| source != curve) {
            self.reset_take();
        }
        self.source = Some(Arc::clone(curve));
    }

    fn press(&mut self, hit: Option<Key>, pointer: Key, double: bool) {
        self.selected = hit.map(|key| key.tick);
        self.drag = match hit {
            Some(key) => Some(Drag::Move(key)),
            None if double => Some(Drag::Add(pointer)),
            None => None,
        };
    }

    /// Only a changed, released draft may reach the sound document.
    fn draft(
        &mut self,
        keys: &mut Vec<Key>,
        delta: [f32; 2],
        ticks: usize,
        tick_w: f32,
        release: bool,
    ) -> Option<(usize, bool)> {
        let drag = if release { self.drag.take() } else { self.drag }?;
        match drag.preview(keys, delta, ticks, tick_w) {
            Ok(tick) => tick.map(|tick| (tick, release)),
            Err(why) => {
                if release {
                    self.problem = Some(why);
                }
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Move(Key),
    Add(Key),
}

impl Drag {
    /// The pointer moves relative to the grab, so a click off the exact
    /// centre of a key cannot nudge it or redraw a reduced curve.
    fn preview(
        self,
        keys: &mut Vec<Key>,
        [dx, dy]: [f32; 2],
        ticks: usize,
        tick_w: f32,
    ) -> Result<Option<usize>, String> {
        let key = match self {
            Self::Move(key) | Self::Add(key) => key,
        };
        let tick = key
            .tick
            .saturating_add_signed((dx / tick_w).round() as isize)
            .min(ticks - 1);
        let value = (key.value - dy / KEYS_HEIGHT).clamp(0.0, 1.0);
        match self {
            Self::Move(_) if key.tick == tick && key.value == value => return Ok(None),
            Self::Move(_) => {
                let index = keys
                    .binary_search_by_key(&key.tick, |k| k.tick)
                    .map_err(|_| "The key changed during the drag".to_owned())?;
                sound_edit::lipsync::move_key(keys, index, tick, value)?;
            }
            Self::Add(_) => {
                sound_edit::lipsync::add_key(keys, Key { tick, value })?;
            }
        }
        Ok(Some(tick))
    }
}

/// A shape's glyph height, of the strip's.
fn glyph(shape: Shape) -> f32 {
    match shape {
        Shape::Closed => 0.1,
        Shape::Narrow => 0.35,
        Shape::Mid => 0.65,
        Shape::Open => 1.0,
    }
}

/// The key track, the glyph strip and **Auto from audio**, for
/// permutation `(range, permutation)` of `id` (`name` its path), `width`
/// wide with `tick_w` pixels a tick, the curve's own audio `decoded`.
/// Gives the curve the keys draw while one is dragged, for the face.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    ui: &Ui,
    app: &mut App,
    st: &mut KeysUi,
    id: TagId,
    name: &str,
    (range, permutation): (usize, usize),
    width: f32,
    tick_w: f32,
    decoded: bool,
) -> Option<Vec<u8>> {
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    let Ok(l) = app.lipsync_read(id, range, permutation, None) else {
        st.reset_take();
        return None;
    };
    st.observe(&l.curve);
    let ticks = l.curve.len();
    if ticks == 0 || tick_w <= 0.0 {
        st.drag = None;
        return None;
    }
    // A byte-level redraw can reduce away an added or moved key.
    if st
        .selected
        .is_some_and(|tick| l.keys.binary_search_by_key(&tick, |k| k.tick).is_err())
    {
        st.selected = None;
    }
    let count = l.keys.len();
    let noun = if count == 1 { "key" } else { "keys" };
    let remove = if count > 1 {
        "Delete or right-click to remove."
    } else {
        "Keep at least one key."
    };
    crate::ui::controls::note(
        ui,
        &format!(
            "{count} {noun} · Click to select, double-click to add, drag to move. Esc cancels. {remove}"
        ),
        None,
    );
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##lipsync-keys", [width, KEYS_HEIGHT]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let [mx, my] = ui.io().mouse_pos();
    let at = |k: &Key| {
        [
            origin[0] + (k.tick as f32 + 0.5) * tick_w,
            origin[1] + (1.0 - k.value) * KEYS_HEIGHT,
        ]
    };
    let tick_at =
        |x: f32| (((x - origin[0]) / tick_w) as isize).clamp(0, ticks as isize - 1) as usize;
    let value_at = |y: f32| (1.0 - (y - origin[1]) / KEYS_HEIGHT).clamp(0.0, 1.0);
    let near = l
        .keys
        .iter()
        .copied()
        .filter_map(|key| {
            let [x, y] = at(&key);
            let distance = (x - mx).hypot(y - my);
            (distance <= GRAB).then_some((key, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(key, _)| key);

    let captured = app.pairing.input.captured();
    let allowed = pointer_allowed(ui, captured);
    let release = ui.is_item_deactivated() && ui.is_mouse_released(MouseButton::Left);
    let cancel = !allowed || ui.is_key_pressed_with_repeat(Shortcut::Escape, false);
    if cancel || (!active && !release) {
        st.drag = None;
    } else if active && ui.is_mouse_clicked(MouseButton::Left) {
        let pointer = Key {
            tick: tick_at(mx),
            value: value_at(my),
        };
        st.press(near, pointer, ui.is_mouse_double_clicked(MouseButton::Left));
    }
    let mut shown = l.keys;
    let mut selected = st.selected;
    let mut write = false;
    let mut changed = false;
    if st.drag.is_some() {
        let delta = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 3.0);
        if let Some((tick, commit)) = st.draft(&mut shown, delta, ticks, tick_w, release) {
            selected = Some(tick);
            changed = true;
            write = commit;
        }
    } else if !cancel && hovered && count > 1 && !ui.is_any_item_active() {
        let remove = if ui.is_mouse_clicked(MouseButton::Right) {
            near.map(|key| key.tick)
        } else if delete_pressed(ui, hovered, captured) {
            selected
        } else {
            None
        };
        if let Some(tick) = remove
            && let Ok(i) = shown.binary_search_by_key(&tick, |k| k.tick)
            && sound_edit::lipsync::remove_key(&mut shown, i).is_ok()
        {
            selected = None;
            write = true;
            changed = true;
        }
    }
    let mut preview = if changed {
        match sound_edit::lipsync::curve_from_keys(&shown, ticks) {
            Ok(curve) => Some(curve),
            Err(why) => {
                st.problem = Some(why);
                None
            }
        }
    } else {
        None
    };
    let dl = ui.get_window_draw_list();
    dl.add_rect(
        origin,
        [origin[0] + width, origin[1] + KEYS_HEIGHT],
        theme::RAISED,
    )
    .filled(true)
    .build();
    for pair in shown.windows(2) {
        dl.add_line(at(&pair[0]), at(&pair[1]), theme::DIM).build();
    }
    for k in &shown {
        let picked = selected == Some(k.tick);
        let hot = hovered && near == Some(*k);
        if picked {
            dl.add_circle(at(k), KEY_R + 2.0, theme::WIDGET_FOCUS)
                .build();
        }
        let colour = if hot || picked {
            theme::WIDGET_FOCUS
        } else {
            theme::ACCENT
        };
        dl.add_circle(at(k), KEY_R, colour).filled(true).build();
    }
    // The glyph strip: each tick's mouth shape, its height the jaw's.
    let g = ui.cursor_screen_pos();
    ui.dummy([width, GLYPH_HEIGHT]);
    let mid = g[1] + GLYPH_HEIGHT * 0.5;
    for (tick, shape) in l.shapes.iter().enumerate() {
        let h = glyph(*shape) * (GLYPH_HEIGHT - 2.0) * 0.5;
        let x = g[0] + tick as f32 * tick_w;
        dl.add_rect(
            [x + 0.5, mid - h],
            [x + tick_w.max(1.5) - 0.5, mid + h],
            theme::OK,
        )
        .rounding(2.0)
        .filled(true)
        .build();
    }
    drop(dl);
    if write
        && let Some(curve) = preview.take()
        && curve.as_slice() != l.curve.as_ref()
    {
        match app.lipsync_set(id, range, permutation, &shown) {
            Ok(_) => {
                st.source = Some(curve.into());
                st.selected = selected;
                st.problem = None;
                st.note = None;
            }
            Err(e) => st.problem = Some(e.to_string()),
        }
    }
    // Auto from audio.
    let line = app
        .sound_lines(name)
        .iter()
        .find(|r| r.said.is_some())
        .map(|r| r.id);
    crate::ui::controls::toggle(ui, "Phonemes", "lipsync-phonemes", &mut st.phonemes);
    super::sound::track_same_line(ui, origin[0] + width, "Auto from audio");
    let options = AutoOptions {
        gain: 1.0,
        smoothing: 0.3,
        phonemes: st.phonemes,
    };
    let mut source = None;
    let off = theme::off_if(ui, !decoded, "The sound is not decoded yet");
    if crate::theme::ButtonKind::Secondary.draw(ui, "Auto from audio##lipsync-auto") {
        source = Some(AutoSource::Sound);
    }
    drop(off);
    if let Some(row) = line {
        super::sound::track_same_line(ui, origin[0] + width, "Auto from the new line");
        if crate::theme::ButtonKind::Secondary.draw(ui, "Auto from the new line##lipsync-line") {
            source = Some(AutoSource::Line(row));
        }
    }
    super::sound::track_same_line(ui, origin[0] + width, "Auto from a file…");
    if crate::theme::ButtonKind::Secondary.draw(ui, "Auto from a file…##lipsync-file")
        && let Some(path) = crate::ui::file_dialog::FileDialog::new()
            .set_title("Draw the mouth from a WAV or FLAC file")
            .add_filter("Audio", &["wav", "flac"])
            .pick_file()
    {
        source = Some(AutoSource::File(path));
    }
    if let Some(source) = source {
        match app.lipsync_auto(id, range, permutation, &source, &options) {
            Ok((w, a)) => {
                st.reset_take();
                st.note = Some(format!("drew {} ticks by {}", w.ticks, a.method));
            }
            Err(e) => st.problem = Some(e.to_string()),
        }
    }
    if let Some(n) = &st.note {
        ui.text_disabled(n);
    }
    if let Some(p) = &st.problem {
        crate::ui::states::failed(ui, "The keys were not written", p);
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Key = Key {
        tick: 0,
        value: 0.0,
    };
    const LAST: Key = Key {
        tick: 8,
        value: 1.0,
    };
    const KEY: Key = Key {
        tick: 2,
        value: 0.5,
    };

    #[test]
    fn click_only_selects_and_double_click_adds_once() {
        let mut st = KeysUi::new();
        let mut keys = vec![FIRST, LAST];
        st.press(Some(FIRST), KEY, false);
        assert_eq!(st.selected, Some(0));
        assert_eq!(st.draft(&mut keys, [0.; 2], 9, 5., true), None);
        st.press(None, KEY, false);
        assert!(st.selected.is_none());
        assert_eq!(st.draft(&mut keys, [0.; 2], 9, 5., true), None);
        assert_eq!(keys, [FIRST, LAST]);
        st.press(None, KEY, true);
        assert_eq!(st.draft(&mut keys, [0.; 2], 9, 5., true), Some((2, true)));
        assert_eq!(keys, [FIRST, KEY, LAST]);
        assert_eq!(st.draft(&mut keys, [0.; 2], 9, 5., true), None);
    }

    #[test]
    fn drag_previews_relative_to_the_grab_and_writes_only_on_release() {
        let mut st = KeysUi::new();
        let source = vec![FIRST, KEY, LAST];
        st.press(Some(KEY), FIRST, false);
        for release in [false, true] {
            let mut keys = source.clone();
            assert_eq!(
                st.draft(&mut keys, [5., -10.], 9, 5., release),
                Some((3, release))
            );
            assert_eq!(
                keys[1],
                Key {
                    tick: 3,
                    value: 0.75
                }
            );
        }
        assert!(st.drag.is_none());
        st.press(Some(KEY), KEY, false);
        let mut keys = source.clone();
        assert_eq!(st.draft(&mut keys, [30., 0.], 9, 5., true), None);
        assert!(st.problem.is_some());
        assert_eq!(keys, source);
    }

    #[test]
    fn a_new_take_or_replaced_curve_forgets_old_gestures_but_keeps_phonemes() {
        let mut st = KeysUi::new();
        st.observe(&Arc::from([0, 128, 255]));
        for reset in [false, true] {
            st.phonemes = reset;
            st.press(Some(FIRST), FIRST, false);
            st.problem = Some("old error".into());
            st.note = Some("old note".into());
            if reset {
                st.reset_take();
            } else {
                st.observe(&Arc::from([0, 64, 255]));
            }
            assert!(st.selected.is_none() && st.drag.is_none());
            assert!(st.note.is_none() && st.problem.is_none());
            assert_eq!(st.phonemes, reset);
        }
    }
}
