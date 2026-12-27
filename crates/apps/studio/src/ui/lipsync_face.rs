//! The lipsync face in the Sound window (docs/apps/studio/rich-editors.md,
//! "Lipsync face"): the **Actor** row above the mouth track, and a
//! close-up of the actor's head beside the track and its keys, its mouth
//! at the weight the curve gives at the playhead.
//!
//! The curve is the one the track and keys show this frame, a stroke or
//! a key being dragged included, so an edit shows on the face before it is
//! written. While the permutation plays the face follows the playhead;
//! otherwise **Tick** scrubs it. A drag on the face orbits it, the wheel
//! zooms, a double click goes back to the front. Only a take with mouth
//! data reaches this panel. Keep a single live render target on the GPU.
use dear_imgui_rs::{ListClipper, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use tags::sound::MOUTH_HZ;

use crate::app::App;
use crate::app::anim::{GraphKey, mouth_weight};
use crate::app::lipsync_face::{Actor, ActorSource, FaceRenderer, FaceView, MAX_DRAWN, PORTRAIT_PX};
use crate::theme::{self, icon};
use crate::ui::controls::{self, MenuItem};
use crate::viewport::Gpu;

/// Double the physical panel resolution, bounded even on tiny and high-DPI panels.
fn render_size(width: f32, scale: f32) -> [u32; 2] {
    let px = (width * scale.max(1.0) * 2.0).ceil() as u32;
    [px.clamp(PORTRAIT_PX, MAX_DRAWN); 2]
}

/// The gap between the track and the face, pixels.
pub const GAP: f32 = 12.0;

/// One picture's identity.
#[derive(Clone, Debug, PartialEq)]
struct ShotKey {
    actor: GraphKey,
    byte: Option<u8>,
    view: [u32; 3],
    size: [u32; 2],
    lit: bool,
}

/// One picture and what it says.
struct Shot {
    line: String,
    notes: Vec<String>,
    schematic: bool,
    /// What moves the mouth (`Drive::kind`).
    drive: &'static str,
}

struct Upload {
    id: ExternalTextureId,
    renderer: FaceRenderer,
}

/// The face's own state.
#[derive(Default)]
pub struct FaceUi {
    view: FaceView,
    /// **Tick**, while the permutation does not play.
    tick: i32,
    query: String,
    actors: Option<(GraphKey, usize, Vec<Actor>)>,
    implied: Option<(GraphKey, Option<(TagId, ActorSource)>)>,
    shown: Option<(ShotKey, Result<Shot, String>)>,
    upload: Option<Upload>,
    visible: bool,
}

impl FaceUi {
    /// Frees the uploaded picture.
    pub fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(u) = self.upload.take() {
            let _ = gpu.renderer.unregister_external_texture(u.id);
        }
        self.shown = None;
    }

    /// The sound can disappear without drawing another take (closing a
    /// tab, switching lenses, or opening an entirely different tool).
    pub(super) fn end_frame(&mut self, gpu: &mut Gpu<'_>) {
        // Switching takes invalidates the shot before the next draw. The
        // texture may still be registered if Wave closes in the same frame.
        if !std::mem::take(&mut self.visible) {
            self.clear(gpu);
        }
    }

    pub(super) fn reset_take(&mut self) {
        self.tick = 0;
        self.view = FaceView::default();
        self.shown = None;
    }

    /// `actor`'s head from the front with its mouth shut, for a picture
    /// `side` points wide on a display of `scale`: the picture and its size
    /// in pixels, or why it does not draw.
    pub(super) fn portrait(&mut self, app: &mut App, gpu: &mut Gpu<'_>, actor: TagId, side: f32, scale: f32) -> Result<(TextureId, [u32; 2]), String> {
        self.visible = true;
        self.view = FaceView::default();
        let size = render_size(side, scale);
        let view = [self.view.yaw.to_bits(), self.view.pitch.to_bits(), self.view.zoom.to_bits()];
        let key = ShotKey { actor: app.anim_graph_key(actor), byte: None, view, size, lit: app.lit() };
        if self.shown.as_ref().is_none_or(|(k, _)| *k != key) {
            let shot = self.draw(app, gpu, actor, 0.0, size);
            self.shown = Some((key, shot));
        }
        if let Some((_, Err(why))) = &self.shown {
            return Err(why.clone());
        }
        let upload = self.upload.as_ref().ok_or("the picture is gone")?;
        Ok((upload.id.texture_id(), size))
    }

    fn draw(
        &mut self,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actor: TagId,
        weight: f32,
        size: [u32; 2],
    ) -> Result<Shot, String> {
        let face = app
            .face_pose_with(actor, weight, None, true)
            .map_err(|e| e.to_string())?;
        let model = face
            .pose
            .model
            .as_ref()
            .ok_or_else(|| face.pose.notes.join(" · "))?;
        if !self
            .upload
            .as_ref()
            .is_some_and(|u| u.renderer.matches(model, size))
        {
            self.clear(gpu);
            let renderer = FaceRenderer::new(gpu.device, gpu.queue, model, size);
            let view = renderer.texture().create_view(&Default::default());
            let id = gpu
                .renderer
                .register_external_texture(&view)
                .map_err(|_| "Could not display the character preview".to_owned())?;
            self.upload = Some(Upload { id, renderer });
        }
        let upload = self.upload.as_mut().expect("registered above");
        upload.renderer.set_lit(app.lit());
        upload.renderer.render(gpu.device, gpu.queue, model, &self.view);
        Ok(Shot {
            line: face.talk,
            schematic: face.drive.schematic(),
            drive: face.drive.kind(),
            notes: face.pose.notes,
        })
    }

    fn actors(&mut self, app: &App) -> &[Actor] {
        let key = (app.anim_graph_key(TagId::NULL), app.shown_tags().tags().len());
        if self
            .actors
            .as_ref()
            .is_none_or(|(m, n, _)| (m, *n) != (&key.0, key.1))
        {
            self.actors = Some((key.0, key.1, app.lipsync_actors()));
        }
        self.actors.as_ref().map_or(&[][..], |(_, _, a)| a.as_slice())
    }

    /// The actor shown for `sound` and why: the chosen one, else the one
    /// the sound implies (read once per sound).
    fn actor(&mut self, app: &App, sound: TagId) -> Option<(TagId, ActorSource)> {
        if let Some(id) = app.lipsync_chosen_actor(sound) {
            return Some((id, ActorSource::Chosen));
        }
        let key = app.anim_graph_key(sound);
        if self.implied.as_ref().map(|i| &i.0) != Some(&key) {
            self.implied = Some((key, app.lipsync_implied_actor(sound)));
        }
        self.implied.as_ref().and_then(|i| i.1)
    }
}

/// Why the face does not show this take's lip-sync, `drive` being what
/// moves the actor's mouth (`Drive::kind`).
pub fn unavailable(curve: &[u8], drive: &str) -> Option<&'static str> {
    let still = drive == "none";
    match (curve.is_empty(), still) {
        (true, true) => Some("No mouth track \u{b7} Actor cannot animate"),
        (true, false) => Some("No mouth track on this take: the mouth stays shut"),
        (false, true) => Some("Actor cannot animate: no talk overlay or jaw"),
        (false, false) if curve.iter().all(|&b| b == 0) => Some("The mouth track is flat: the mouth stays shut"),
        (false, false) => None,
    }
}

/// The face column's width for `avail` pixels of room: none when there is
/// too little to put it beside the track (it then draws under it).
pub fn beside(avail: f32) -> f32 {
    if avail >= 720.0 {
        (avail * 0.40).clamp(288.0, 720.0)
    } else {
        0.0
    }
}

/// The **Actor** row: the actor shown for `sound`, a picker of the map's
/// bipeds and characters, and why it is the one. Gives the actor.
pub fn actor_row(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FaceUi, sound: TagId) -> Option<TagId> {
    let shown = st.actor(app, sound);
    let text = shown.map_or_else(
        || "Choose actor".to_owned(),
        |(id, _)| {
            st.actors(app)
                .iter()
                .find(|a| a.tag == id && a.character.is_none())
                .map_or_else(|| format!("{:#010x}", id.0), Actor::label)
        },
    );
    ui.align_text_to_frame_padding();
    ui.text("Actor");
    ui.same_line();
    let mut pick = None;
    if let Some(_popup) = controls::field_menu(ui, &text, "lipsync-actor", "Choose a speaker for this sound") {
        let chosen = app.lipsync_chosen_actor(sound);
        let width = controls::dialog_width(ui, 440.0);
        let opened = ui.is_window_appearing();
        if opened {
            st.query.clear();
            ui.set_keyboard_focus_here();
        }
        let changed = theme::search(
            ui,
            "actor-search",
            "Find an actor by name or path",
            &mut st.query,
            width,
        );
        let auto = MenuItem::new(
            (),
            "actor-auto",
            icon::SOUND,
            "From the sound",
            "Match dialogue first, then the sound path",
        )
        .current(chosen.is_none());
        if controls::rich_row(ui, &auto, width) {
            pick = Some(None);
        }
        let query = st.query.trim().to_ascii_lowercase();
        let actors = st.actors(app);
        let hits: Vec<_> = actors
            .iter()
            .filter(|a| {
                query.is_empty()
                    || a.name.to_ascii_lowercase().contains(&query)
                    || a.character
                        .as_ref()
                        .is_some_and(|p| p.to_ascii_lowercase().contains(&query))
            })
            .collect();
        if hits.is_empty() {
            ui.text_disabled(if actors.is_empty() {
                "No actors in this scenario"
            } else {
                "No matching actors"
            });
        } else {
            let pitch = theme::MENU_ROW_H;
            theme::bounded_list(ui, "##actors", width, pitch, hits.len(), 7, || {
                if opened || changed {
                    let at = hits
                        .iter()
                        .position(|a| chosen == Some(a.tag) && a.character.is_none())
                        .unwrap_or(0);
                    ui.set_scroll_y(((at as f32 + 0.5) * pitch - ui.window_size()[1] * 0.5).max(0.0));
                }
                let visible = ListClipper::new(hits.len()).items_height(pitch).begin(ui);
                for i in visible.iter() {
                    let actor = hits[i];
                    let current = chosen == Some(actor.tag) && actor.character.is_none();
                    let row = MenuItem::new(
                        (),
                        format!("actor-{i}"),
                        if current { icon::CHECK } else { icon::USERS },
                        actor.label(),
                        actor.character.as_deref().unwrap_or(&actor.name),
                    )
                    .current(current);
                    if controls::rich_row(ui, &row, ui.content_region_avail()[0]) {
                        pick = Some(Some(actor.tag));
                    }
                }
            });
        }
        if pick.is_some() {
            ui.close_current_popup();
        }
    }
    if let Some((_, why)) = shown {
        let source = match why {
            ActorSource::Chosen => "Manual",
            ActorSource::Dialogue => "From dialogue",
            ActorSource::Path => "From sound path",
        };
        controls::same_line_with_room(ui, ui.calc_text_size(source)[0]);
        ui.text_disabled(source);
    }
    if let Some(pick) = pick {
        if let Err(e) = app.lipsync_choose_actor(sound, pick) {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
        }
        st.clear(gpu);
        st.view = FaceView::default();
        return st.actor(app, sound).map(|a| a.0);
    }
    shown.map(|a| a.0)
}

/// The face of `actor` for `curve` (the curve shown this frame), `width`
/// wide: at the playhead `playing` (ms) gives, else at **Tick**.
#[allow(clippy::too_many_arguments)]
pub fn face(
    ui: &Ui,
    app: &mut App,
    gpu: &mut Gpu<'_>,
    st: &mut FaceUi,
    actor: TagId,
    curve: &[u8],
    playing: Option<u64>,
    width: f32,
) {
    st.visible = true;
    let width = width.max(1.0);
    let ms = match playing {
        Some(ms) => {
            st.tick = (ms * u64::from(MOUTH_HZ) / 1000).min(i32::MAX as u64) as i32;
            ms
        }
        None => (st.tick.max(0) as u64 * 1000).div_ceil(u64::from(MOUTH_HZ)),
    };
    let w = mouth_weight(curve, ms);
    let scale = ui.io().display_framebuffer_scale()[0].max(1.0);
    let size = render_size(width, scale);
    let key = ShotKey {
        actor: app.anim_graph_key(actor),
        byte: w.byte,
        view: [
            st.view.yaw.to_bits(),
            st.view.pitch.to_bits(),
            st.view.zoom.to_bits(),
        ],
        size,
        lit: app.lit(),
    };
    if st.shown.as_ref().is_none_or(|(k, _)| *k != key) {
        let shot = st.draw(app, gpu, actor, w.weight, size);
        st.shown = Some((key, shot));
    }
    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
    let shot = match &st.shown.as_ref().expect("render attempted").1 {
        Ok(s) => s,
        Err(e) => {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
            return;
        }
    };
    let id = st.upload.as_ref().expect("rendered").id.texture_id();
    if let Some(why) = unavailable(curve, shot.drive) {
        ui.text_colored(theme::WARN, format!("{} {why}", icon::ALERT));
        ui.text_disabled("Pick another take or actor to check lip-sync.");
    }
    // The picture, with orbit and zoom on it.
    let origin = ui.cursor_screen_pos();
    ui.invisible_button("##lipsync-face", [width, width]);
    let hovered = ui.is_item_hovered();
    let active = ui.is_item_active();
    let dl = ui.get_window_draw_list();
    dl.add_image(
        id,
        origin,
        [origin[0] + width, origin[1] + width],
        [0.0, 0.0],
        [1.0, 1.0],
        [1.0; 4],
    );
    if shot.schematic {
        dl.add_text([origin[0] + 6.0, origin[1] + 6.0], theme::WARN, "schematic jaw");
    }
    drop(dl);
    if active && ui.is_mouse_dragging(MouseButton::Left) {
        let [dx, dy] = ui.io().mouse_delta();
        st.view.yaw -= dx * 0.01;
        st.view.pitch = (st.view.pitch + dy * 0.01).clamp(-1.4, 1.4);
    }
    let wheel = ui.io().mouse_wheel();
    if hovered && wheel != 0.0 {
        st.view.zoom = (st.view.zoom * (1.0 - wheel * 0.1)).clamp(0.2, 8.0);
    }
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        st.view = FaceView::default();
    }
    if hovered {
        ui.tooltip_text("Drag to orbit, scroll to zoom, double click for the front");
    }
    ui.text_disabled(format!(
        "weight {:.2}  tick {} of {}{}",
        w.weight,
        w.tick,
        w.ticks,
        if w.byte.is_none() {
            "  (past the curve: closed)"
        } else {
            ""
        }
    ));
    ui.text_disabled(&shot.line);
    for note in &shot.notes {
        ui.text_disabled(note);
    }
    if playing.is_none() && !curve.is_empty() {
        ui.set_next_item_width(width);
        ui.slider_i32("##lipsync-face-tick", &mut st.tick, 0, curve.len() as i32 - 1);
        if ui.is_item_hovered() {
            ui.tooltip_text("The tick the face shows while the sound is not playing");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_scales_to_the_display_and_resets_between_takes() {
        assert_eq!(render_size(288.0, 1.0), [1080; 2]);
        assert_eq!(render_size(600.0, 2.0), [2400; 2]);
        assert_eq!(render_size(900.0, 4.0), [MAX_DRAWN; 2]);
        assert_eq!(beside(719.0), 0.0);
        assert_eq!(beside(720.0), 288.0);
        let mut ui = FaceUi::default();
        ui.tick = 100;
        ui.view.yaw = 1.0;
        ui.reset_take();
        assert_eq!(ui.tick, 0);
        assert_eq!(ui.view, FaceView::default());
    }

    #[test]
    fn a_take_or_actor_that_cannot_show_lipsync_is_said() {
        assert_eq!(
            unavailable(&[], "none"),
            Some("No mouth track \u{b7} Actor cannot animate")
        );
        assert!(unavailable(&[], "talk").is_some_and(|w| w.starts_with("No mouth track")));
        assert!(unavailable(&[9, 20], "none").is_some_and(|w| w.starts_with("Actor cannot")));
        assert!(unavailable(&[0, 0], "talk").is_some_and(|w| w.contains("flat")));
        assert_eq!(unavailable(&[0, 200], "talk"), None);
        assert_eq!(unavailable(&[0, 200], "jaw"), None);
    }
}
