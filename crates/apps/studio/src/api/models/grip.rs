//! `model.grip_draft`: the VR grip tool's Draft
//! (docs/apps/studio/agent-api/agent-api-models.md; benches.md, "One shape").
//!
//! The weapon is drawn as `model.render` draws it, its first-person model
//! and the player's hands (or, with `scene: "third_person"`, on a biped's
//! hand), from a side camera and a top camera that frame the model and the
//! grip's points. The two pictures sit side by side in one PNG, and the grip's
//! marks (`app::grip_draft`: the barrel axis, the muzzle on the model, the
//! hand box and thumb, the contact, the arms) are painted over them through
//! each camera's own projection. The grip is the one in the call, so an edit
//! not yet saved is drawn.

use std::path::PathBuf;

use agent_proto::RpcError;
use scenario_edit::geometry::Camera;
use scenario_edit::native_view::preview::{self, Matrix, Piece};
use serde_json::{Value, json};
use studio_proto::code;
use vr_grip::VrGripDoc;

use super::{BACKGROUND, Models, P, camera_json, err, failed, find_tag, piece_json, reason, size};
use crate::App;
use crate::app::grip_draft::{Draft, Points};

/// A picture's size when the call names none, for each of the two views.
const VIEW: [u32; 2] = [480, 360];

/// The pixel of `p` seen by `camera`, in a picture of `size` whose left edge
/// is `left`. Behind the camera, or off the projection, is NaN (the mark is
/// not drawn).
fn project(camera: &Camera, [w, h]: [u32; 2], left: f32, p: [f32; 3]) -> [f32; 2] {
    let m = camera.view_proj(w as f32 / h.max(1) as f32);
    let v = [p[0], p[1], p[2], 1.0];
    let clip: [f32; 4] = std::array::from_fn(|r| (0..4).map(|c| m[c][r] * v[c]).sum());
    if clip[3] <= 1e-6 {
        return [f32::NAN; 2];
    }
    [
        left + (clip[0] / clip[3] * 0.5 + 0.5) * w as f32,
        (0.5 - clip[1] / clip[3] * 0.5) * h as f32,
    ]
}

/// Two cameras on `bounds`: the side view looks along +y with x to the right,
/// the top view looks down with x to the right and y up.
fn cameras(bounds: ([f32; 3], [f32; 3])) -> [Camera; 2] {
    let yaw = -std::f32::consts::FRAC_PI_2;
    [
        preview::framing(bounds, yaw, 0.0),
        preview::framing(bounds, yaw, 1.45),
    ]
}

impl Models {
    pub(super) fn grip_draft(&mut self, app: &mut App, p: &P) -> Result<Value, RpcError> {
        let grip: VrGripDoc = serde_json::from_value(p.get("grip").cloned().ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                "grip is required: the VR grip document",
            )
        })?)
        .map_err(|e| err(code::INVALID_PARAMS, format!("grip: {e}")))?;
        let scene_view = match p.opt_str("scene")?.unwrap_or("first_person") {
            v @ ("first_person" | "third_person") => v,
            other => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("scene: first_person or third_person, not {other:?}"),
                ));
            }
        };
        let view_size = match p.get("size") {
            Some(_) => size(p)?,
            None => VIEW,
        };
        let [w, h] = view_size;
        let o = self.open.as_mut().expect("ensure opened a map");
        let drawn = o.read_drawn(app)?;
        let o = self.open();
        let weapon = find_tag(o.drawn(), p.str("tag")?)?;
        let stem = grip_stem(&grip.weapon);
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => studio_proto::output_dir()
                .join("model")
                .join(format!("{stem}_grip_draft.png")),
        };
        super::super::docs::outside_git(&out)?;
        // The model and the cameras, before any GPU is asked for.
        let scene = o.scene(drawn, p, weapon, scene_view, view_size)?;
        let identity = Matrix::IDENTITY;
        // The grip's frame is the weapon's root: where the model is placed
        // (a biped's hand, for third person), the grip's points go with it.
        let root = if scene_view == "third_person" {
            scene.pieces.last().map(|(_, at)| *at).unwrap_or(identity)
        } else {
            identity
        };
        let points = Points::of(&grip);
        let placed: Vec<(&Piece, _)> = scene.pieces.iter().map(|(pc, at)| (pc, *at)).collect();
        let (mut lo, mut hi) = preview::placed_bounds(&placed).ok_or_else(|| {
            reason(
                code::REFUSED,
                "model_empty",
                "the weapon's model has no extent to frame",
            )
        })?;
        for pt in points.all() {
            let q = root.point(pt);
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let cams = cameras((lo, hi));

        let gpu = self
            .gpu
            .get_or_insert_with(|| super::Gpu::new().map_err(|e| format!("{e:#}")));
        let gpu = match gpu {
            Ok(g) => g,
            Err(e) => return Err(err(code::NO_GPU, format!("no renderer here: {e}"))),
        };
        let mut rows: Vec<Vec<u8>> = Vec::new();
        for camera in &cams {
            let texture = preview::render(
                &gpu.device,
                &gpu.queue,
                &placed,
                camera,
                view_size,
                BACKGROUND,
                true,
            );
            rows.push(
                crate::headless::read_texture(&gpu.device, &gpu.queue, &texture).map_err(failed)?,
            );
        }
        // The two pictures side by side.
        let mut rgba = Vec::with_capacity(rows.iter().map(Vec::len).sum());
        for y in 0..h as usize {
            for view in &rows {
                rgba.extend_from_slice(&view[y * w as usize * 4..(y + 1) * w as usize * 4]);
            }
        }
        let model_pixels = rows
            .iter()
            .map(|r| preview::covered(r, BACKGROUND))
            .sum::<usize>();
        let total = [w * 2, h];
        let marks = Draft::over(&grip, &|view, pt| {
            project(
                &cams[view.min(1)],
                view_size,
                view as f32 * w as f32,
                root.point(pt),
            )
        })
        .ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!(
                    "the grip has no Draft: {}",
                    grip.check().err().unwrap_or_default()
                ),
            )
        })?;
        marks.paint(&mut rgba, total);
        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        }
        crate::headless::write_png(&out, &rgba, total[0], total[1]).map_err(failed)?;
        let mut notes = scene.notes;
        if model_pixels == 0 {
            notes.push("the weapon's model is not in either picture".to_owned());
        }
        let ctx = self.open().drawn();
        Ok(json!({
            "path": out.display().to_string(),
            "width": total[0],
            "height": total[1],
            "views": ["side", "top"],
            "scene": scene_view,
            "model_pixels": model_pixels,
            "pieces": scene.pieces.iter().map(|(pc, _)| piece_json(ctx, pc)).collect::<Vec<_>>(),
            "cameras": cams.iter().map(camera_json).collect::<Vec<_>>(),
            "notes": notes,
        }))
    }
}

/// A file stem for the weapon's tag path.
fn grip_stem(weapon: &str) -> String {
    weapon
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("weapon")
        .to_owned()
}
