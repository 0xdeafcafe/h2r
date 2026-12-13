//! The lipsync face in the Sound window (docs/apps/studio/rich-editors.md,
//! "Lipsync face"): the **Actor** row above the mouth track, and a
//! close-up of the actor's head beside the track and its keys, its mouth
//! at the weight the curve gives at the playhead.
//!
//! The curve is the one the track and keys show this frame, a stroke or
//! a key being dragged included, so an edit shows on the face before it is
//! written. While the permutation plays the face follows the playhead;
//! otherwise **Tick** scrubs it. A drag on the face orbits it, the wheel
//! zooms, a double click goes back to the front. Pictures are
//! `App::lipsync_face`'s, drawn at twice the panel's pixels and filtered
//! down, one per aperture byte, kept for the bytes seen last. A take with
//! no mouth track, or an actor nothing can move, is said over the picture
//! ([`unavailable`]): a still head never reads as checked lip-sync.
use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use tags::sound::MOUTH_HZ;

use crate::app::App;
use crate::app::anim::mouth_weight;
use crate::app::lipsync_face::{Actor, ActorSource, FaceView};
use crate::theme::{self, icon};
use crate::viewport::Gpu;

/// The picker the **Actor** button opens.
const PICK: &str = "##lipsync-actor-pick";
/// Pictures kept, by byte, view and size.
const KEPT: usize = 48;
/// The gap between the track and the face, pixels.
pub const GAP: f32 = 12.0;

/// One picture's identity.
#[derive(Clone, Debug, PartialEq)]
struct ShotKey {
    map: Option<String>,
    actor: TagId,
    byte: Option<u8>,
    view: [u32; 3],
    size: [u32; 2],
}

/// One picture and what it says.
struct Shot {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    line: String,
    notes: Vec<String>,
    schematic: bool,
    /// What moves the mouth (`Drive::kind`).
    drive: &'static str,
}

struct Upload {
    id: ExternalTextureId,
    texture: wgpu::Texture,
    size: [u32; 2],
    from: Option<Arc<Shot>>,
}

/// The face's own state.
#[derive(Default)]
pub struct FaceUi {
    view: FaceView,
    /// **Tick**, while the permutation does not play.
    tick: i32,
    actors: Option<(Option<String>, usize, Vec<Actor>)>,
    implied: Option<((Option<String>, TagId), Option<(TagId, ActorSource)>)>,
    shots: Vec<(ShotKey, Result<Arc<Shot>, String>)>,
    upload: Option<Upload>,
}

impl FaceUi {
    /// Frees the uploaded picture.
    pub fn clear(&mut self, gpu: &mut Gpu<'_>) {
        if let Some(u) = self.upload.take() {
            let _ = gpu.renderer.unregister_external_texture(u.id);
        }
        self.shots.clear();
    }

    fn actors(&mut self, app: &App) -> &[Actor] {
        let key = (app.shown_map_name().map(str::to_owned), app.shown_tags().tags().len());
        if self.actors.as_ref().is_none_or(|(m, n, _)| (m, *n) != (&key.0, key.1)) {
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
        let key = (app.shown_map_name().map(str::to_owned), sound);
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
        (false, false) if curve.iter().all(|&b| b == 0) => {
            Some("The mouth track is flat: the mouth stays shut")
        }
        (false, false) => None,
    }
}

/// The face column's width for `avail` pixels of room: none when there is
/// too little to put it beside the track (it then draws under it).
pub fn beside(avail: f32) -> f32 {
    if avail >= 720.0 { (avail * 0.36).clamp(260.0, 560.0) } else { 0.0 }
}

/// The **Actor** row: the actor shown for `sound`, a picker of the map's
/// bipeds and characters, and why it is the one. Gives the actor.
pub fn actor_row(ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, st: &mut FaceUi, sound: TagId) -> Option<TagId> {
    let shown = st.actor(app, sound);
    let actors = st.actors(app).to_vec();
    let label = |id: TagId| {
        actors
            .iter()
            .find(|a| a.tag == id && a.character.is_none())
            .map_or_else(|| format!("{:#010x}", id.0), Actor::label)
    };
    ui.align_text_to_frame_padding();
    ui.text("Actor");
    ui.same_line();
    let text = shown.map_or_else(|| "None".to_owned(), |(id, _)| label(id));
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{text}##lipsync-actor")) {
        ui.open_popup(PICK);
    }
    if let Some((_, why)) = shown {
        ui.same_line();
        ui.text_disabled(match why {
            ActorSource::Chosen => "chosen",
            ActorSource::Dialogue => "its dialogue says this sound",
            ActorSource::Path => "named in the sound's path",
        });
    }
    let mut pick: Option<Option<TagId>> = None;
    if let Some(_popup) = ui.begin_popup(PICK) {
        let chosen = app.lipsync_chosen_actor(sound);
        if ui
            .selectable_config("From the sound##lipsync-actor-implied")
            .selected(chosen.is_none())
            .build()
        {
            pick = Some(None);
        }
        if actors.is_empty() {
            ui.text_disabled("This scenario has no bipeds.");
        }
        for (i, a) in actors.iter().enumerate() {
            let picked = chosen == Some(a.tag) && a.character.is_none();
            if ui
                .selectable_config(format!("{}##lipsync-actor-{i}", a.label()))
                .selected(picked)
                .build()
            {
                pick = Some(Some(a.tag));
            }
            if ui.is_item_hovered() {
                ui.tooltip_text(match &a.character {
                    Some(c) => format!("{c} \u{b7} bipd:{}", a.name),
                    None => format!("bipd:{}", a.name),
                });
            }
        }
    }
    if let Some(pick) = pick {
        if let Err(e) = app.lipsync_choose_actor(sound, pick) {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
        }
        st.clear(gpu);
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
    let width = width.max(96.0);
    let ms = match playing {
        Some(ms) => {
            st.tick = (ms * u64::from(MOUTH_HZ) / 1000).min(i32::MAX as u64) as i32;
            ms
        }
        None => (st.tick.max(0) as u64 * 1000).div_ceil(u64::from(MOUTH_HZ)),
    };
    let w = mouth_weight(curve, ms);
    let scale = ui.io().display_framebuffer_scale()[0].max(1.0);
    let px = (width * scale).round() as u32;
    let size = [px, px];
    let key = ShotKey {
        map: app.shown_map_name().map(str::to_owned),
        actor,
        byte: w.byte,
        view: [st.view.yaw.to_bits(), st.view.pitch.to_bits(), st.view.zoom.to_bits()],
        size,
    };
    let at = match st.shots.iter().position(|(k, _)| *k == key) {
        Some(i) => i,
        None => {
            let shot = app
                .lipsync_face(actor, w.weight, None, &st.view, size, Some((gpu.device, gpu.queue)))
                .map(|s| {
                    let drive = &s.face.drive;
                    Arc::new(Shot {
                        line: format!(
                            "{}  {}  framed on {}{}",
                            drive.kind(),
                            s.face.talk,
                            s.framing.node().unwrap_or("the top"),
                            if s.gpu { "" } else { "  (CPU)" }
                        ),
                        schematic: drive.schematic(),
                        drive: drive.kind(),
                        notes: s.notes.clone(),
                        width: s.width,
                        height: s.height,
                        rgba: s.rgba,
                    })
                })
                .map_err(|e| e.to_string());
            if st.shots.len() >= KEPT {
                st.shots.remove(0);
            }
            st.shots.push((key, shot));
            st.shots.len() - 1
        }
    };
    let shot = match &st.shots[at].1 {
        Ok(s) => Arc::clone(s),
        Err(e) => {
            ui.text_colored(theme::WARN, format!("{} {e}", icon::ALERT));
            return;
        }
    };
    let Some(id) = upload(gpu, st, &shot) else {
        ui.text_disabled("The face did not upload.");
        return;
    };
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
    dl.add_image(id, origin, [origin[0] + width, origin[1] + width], [0.0, 0.0], [1.0, 1.0], [1.0; 4]);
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
        if w.byte.is_none() { "  (past the curve: closed)" } else { "" }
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

/// `shot` in the window's one face texture, made again for a new size.
fn upload(gpu: &mut Gpu<'_>, st: &mut FaceUi, shot: &Arc<Shot>) -> Option<dear_imgui_rs::TextureId> {
    let size = [shot.width, shot.height];
    if shot.rgba.len() != (size[0] * size[1] * 4) as usize || size.contains(&0) {
        return None;
    }
    if let Some(u) = &st.upload
        && u.size == size
        && u.from.as_ref().is_some_and(|f| Arc::ptr_eq(f, shot))
    {
        return Some(u.id.texture_id());
    }
    if st.upload.as_ref().is_some_and(|u| u.size != size)
        && let Some(old) = st.upload.take()
    {
        let _ = gpu.renderer.unregister_external_texture(old.id);
    }
    let extent = wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    };
    if st.upload.is_none() {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lipsync face"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Dear ImGui takes texels as sRGB-encoded already, as the
            // pictures are (`ui::map_list`).
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id = gpu.renderer.register_external_texture(&view).ok()?;
        st.upload = Some(Upload {
            id,
            texture,
            size,
            from: None,
        });
    }
    let u = st.upload.as_mut()?;
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &u.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &shot.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * size[0]),
            rows_per_image: Some(size[1]),
        },
        extent,
    );
    u.from = Some(Arc::clone(shot));
    Some(u.id.texture_id())
}

#[cfg(test)]
mod tests {
    use super::*;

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
