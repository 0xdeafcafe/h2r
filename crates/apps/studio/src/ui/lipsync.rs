//! The lipsync keys under the Sound window's mouth track
//! (docs/apps/studio/rich-editors.md, "Lipsync"): the curve's keys as
//! points on their own track on the same time axis, a strip of mouth-shape
//! glyphs under it, and **Auto from audio**.
//!
//! A click on the key track adds a key there, a drag moves one, a right
//! click removes one; each is one `App::lipsync_set` on release, one mouth
//! redraw (one undo step of the sound's document). **Auto from audio** runs
//! `App::lipsync_auto` on the permutation's audio, a said line of the
//! Voices batch for this sound, or a picked file. The agent API's
//! `lipsync.*` calls the same methods.
use dear_imgui_rs::{MouseButton, Ui};
use map::TagId;
use sound_edit::lipsync::{AutoOptions, Key, Shape};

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
    /// The key being dragged (its index, `None` for one the press adds)
    /// and where it is now.
    drag: Option<(Option<usize>, Key)>,
    /// **Auto from audio** classes ticks (off: loudness alone).
    pub phonemes: bool,
    pub problem: Option<String>,
    pub note: Option<String>,
}

impl KeysUi {
    pub fn new() -> Self {
        Self { phonemes: true, ..Self::default() }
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
    let l = app.lipsync_read(id, range, permutation, None).ok()?;
    let ticks = l.curve.len();
    if ticks == 0 {
        return None;
    }
    let remove = if l.keys.len() > 1 { "Right-click to remove a key." } else { "Keep at least one key." };
    let count = l.keys.len();
    let noun = if count == 1 { "key" } else { "keys" };
    crate::ui::controls::note(ui, &format!("{count} {noun} · Click to add, drag to move. {remove}"), None);
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##lipsync-keys", [width, KEYS_HEIGHT]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let [mx, my] = ui.io().mouse_pos();
    let at = |k: &Key| [origin[0] + (k.tick as f32 + 0.5) * tick_w, origin[1] + (1.0 - k.value) * KEYS_HEIGHT];
    let tick_at = |x: f32| (((x - origin[0]) / tick_w) as isize).clamp(0, ticks as isize - 1) as usize;
    let value_at = |y: f32| (1.0 - (y - origin[1]) / KEYS_HEIGHT).clamp(0.0, 1.0);
    let near = l.keys.iter().position(|k| {
        let [x, y] = at(k);
        (x - mx).hypot(y - my) <= GRAB
    });
    let mut keys = l.keys.clone();
    let mut write = None;
    if active && ui.is_mouse_down(MouseButton::Left) {
        // A press on a key takes it; a press on empty track adds one there.
        let index = match st.drag {
            Some((index, _)) => index,
            None => near,
        };
        st.drag = Some((index, Key { tick: tick_at(mx), value: value_at(my) }));
    } else if let Some((index, key)) = st.drag.take() {
        let done = match index {
            Some(i) => sound_edit::lipsync::move_key(&mut keys, i, key.tick, key.value).map(drop),
            None => sound_edit::lipsync::add_key(&mut keys, key).map(drop),
        };
        match done {
            Ok(()) => write = Some(keys.clone()),
            Err(e) => st.problem = Some(e),
        }
    }
    if hovered
        && ui.is_mouse_clicked(MouseButton::Right)
        && let Some(i) = near
        && keys.len() > 1
    {
        let _ = sound_edit::lipsync::remove_key(&mut keys, i);
        write = Some(keys.clone());
    }
    // The track: the keys joined, the one dragged where it is now.
    let mut shown = keys.clone();
    let mut dragged = None;
    if let Some((index, k)) = st.drag {
        match index {
            Some(i) if i < shown.len() => shown[i] = k,
            _ => shown.push(k),
        }
        shown.sort_by_key(|k| k.tick);
        dragged = shown.iter().position(|s| *s == k);
    }
    let dragging = st
        .drag
        .is_some()
        .then(|| sound_edit::lipsync::curve_from_keys(&shown, ticks).ok())
        .flatten();
    let dl = ui.get_window_draw_list();
    dl.add_rect(origin, [origin[0] + width, origin[1] + KEYS_HEIGHT], theme::RAISED)
        .filled(true)
        .build();
    for pair in shown.windows(2) {
        dl.add_line(at(&pair[0]), at(&pair[1]), theme::DIM).build();
    }
    for (i, k) in shown.iter().enumerate() {
        let hot = if dragged.is_some() { dragged == Some(i) } else { Some(i) == near };
        let colour = if hot { theme::WIDGET_FOCUS } else { theme::ACCENT };
        dl.add_circle(at(k), KEY_R, colour).filled(true).build();
    }
    // The glyph strip: each tick's mouth shape, its height the jaw's.
    let g = ui.cursor_screen_pos();
    ui.dummy([width, GLYPH_HEIGHT]);
    let mid = g[1] + GLYPH_HEIGHT * 0.5;
    for (tick, shape) in l.shapes.iter().enumerate() {
        let h = glyph(*shape) * (GLYPH_HEIGHT - 2.0) * 0.5;
        let x = g[0] + tick as f32 * tick_w;
        dl.add_rect([x + 0.5, mid - h], [x + tick_w.max(1.5) - 0.5, mid + h], theme::OK)
            .rounding(2.0)
            .filled(true)
            .build();
    }
    drop(dl);
    if let Some(keys) = write {
        match app.lipsync_set(id, range, permutation, &keys) {
            Ok(_) => st.problem = None,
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
    let options = AutoOptions { gain: 1.0, smoothing: 0.3, phonemes: st.phonemes };
    let mut source = None;
    let off = ui.begin_disabled_with_cond(!decoded);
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
        && let Some(path) = rfd::FileDialog::new()
            .set_title("Draw the mouth from a WAV or FLAC file")
            .add_filter("Audio", &["wav", "flac"])
            .pick_file()
    {
        source = Some(AutoSource::File(path));
    }
    if let Some(source) = source {
        match app.lipsync_auto(id, range, permutation, &source, &options) {
            Ok((w, a)) => {
                st.problem = None;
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
    dragging
}
