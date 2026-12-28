//! An object picture for an agent, or for a file: drawn as a screen's is,
//! on a device of its own, and read back. The call waits for what a screen
//! waits frames for: the level's light, the objects and their pipelines.

use std::sync::{Arc, Mutex};

use crate::app::pose_background::Backdrop;
use crate::app::pose_level::preview_level;
use std::time::Duration;

use scenario_edit::MapSource;
use scenario_edit::render::lock;
use serde_json::{Value, json};

use super::shared::{Missed, NO_TABLES, Of, Read, Shared};
use super::{Shot, Stood, picture_texture};
use crate::api::doing::doing;
use crate::app::object_light::Brightness;
use crate::app::object_lights::Light;
use crate::app::App;
use crate::app::picture_lacks;
use crate::app::tag_browse::ShownMap;

/// How long the objects' pipelines may take, a frame every [`WARM_STEP`]:
/// 30 s.
const WARM_FRAMES: usize = 1500;
const WARM_STEP: Duration = Duration::from_millis(20);
/// How many reads are kept, the last used last: a run of pictures is mostly
/// of one or two objects.
const KEPT: usize = 4;

/// The device of the pictures that are read back.
pub(super) struct Offscreen {
    ctx: Option<Result<gfx::GfxContext, String>>,
    shared: Shared,
    kept: Vec<Arc<Read>>,
}

impl Default for Offscreen {
    fn default() -> Self {
        // One is drawn at a time, so none waits at another size.
        Self { ctx: None, shared: Shared::of_sizes(1), kept: Vec::new() }
    }
}

/// A picture read back.
#[derive(Debug)]
pub(crate) struct Still {
    /// Opaque, a row after another from the top.
    pub rgba: Vec<u8>,
    pub size: [u32; 2],
    /// The light it stands in, by name; none by its base maps alone.
    pub light: Option<String>,
    pub brightness: Option<Brightness>,
    pub brightness_used: Option<f32>,
    /// What of the objects it lacks, each named in full.
    pub left_out: Vec<String>,
    /// The time on the clock of what moves in it, and how long the slowest of
    /// that takes to come round; none when nothing in it moves.
    pub seconds: f64,
    pub swing: Option<f64>,
}

/// How a call asks for its picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub size: [u32; 2],
    /// The quick one, by the base maps alone.
    pub plain: bool,
    /// The time on the clock of what moves in it.
    pub seconds: f64,
}

/// Why a picture is plain that a call asked to be.
pub(crate) const ASKED_PLAIN: &str = "it was asked for plain";

/// What a call's answer says of its picture: the light it stands in, why it
/// is plain, what it lacks, and the time in it. `got` is none for a call that
/// has no picture.
pub(crate) fn told(got: Option<&Result<Still, String>>) -> [(&'static str, Value); 7] {
    let still = got.and_then(|got| got.as_ref().ok());
    let plain = got.and_then(|got| got.as_ref().err());
    [
        ("light", json!(still.and_then(|still| still.light.as_ref()))),
        ("plain", json!(plain)),
        ("left_out", json!(still.map_or(&[][..], |still| &still.left_out[..]))),
        ("seconds", json!(still.map(|still| still.seconds))),
        ("swing", json!(still.and_then(|still| still.swing))),
        ("brightness", still.and_then(|still| still.brightness).map_or(Value::Null, Brightness::json)),
        ("brightness_used", json!(still.and_then(|still| still.brightness_used))),
    ]
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `stood` as `shot` has them, the first the object the picture is of:
    /// of the map `own` names (by a number no other map has), else of the
    /// shown map with its unsaved edits.
    pub(crate) fn object_still(&mut self, own: Option<(u64, MapSource)>, stood: &[Stood], shot: &Shot) -> Result<Still, String> {
        let backdrop = shot.backdrop.unwrap_or(self.model_view.backdrop);
        if !shot.flat && self.preview_light_needs_level(backdrop, self.preview_light.picked.as_deref()) {
            let _step = doing("reading the level light for the picture");
            self.wait_object_lights();
        }
        let light = self.object_light_for(backdrop, self.preview_light.picked.as_deref());
        self.object_still_in(own, stood, shot, (light, self.preview_light.brightness))
    }

    pub(crate) fn object_still_in(
        &mut self,
        own: Option<(u64, MapSource)>,
        stood: &[Stood],
        shot: &Shot,
        (light, brightness): (Light, Brightness),
    ) -> Result<Still, String> {
        let first = stood.first().ok_or("there is nothing to draw")?.object;
        if self.session.scene_palette.is_none() {
            return Err(NO_TABLES.to_owned());
        }
        let shown = own.is_none();
        let (of, map) = match own {
            Some((number, source)) => (Of::Own(number), ShownMap::of(source)),
            None => {
                let of = self.shown_objects();
                let map = self.grown_shown_map()?.with_shapes(of.shapes().cloned());
                (of, map)
            }
        };
        let made = self.object_pictures.offscreen.ctx.get_or_insert_with(|| {
            gfx::GfxContext::headless().map_err(|e| format!("no renderer here: {e}"))
        });
        let ctx = made.clone()?;
        let mut objects: Vec<_> = stood.iter().map(|s| s.object).collect();
        objects.sort_unstable_by_key(|tag| tag.0);
        objects.dedup();
        let kept = &mut self.object_pictures.offscreen.kept;
        let read = match kept.iter().position(|read| read.holds(&of, &objects)) {
            Some(at) => kept.remove(at),
            None => {
                let _step = doing("reading the object for the game's renderer");
                self.read_objects_now(of, map, objects, &ctx)?
            }
        };
        let offscreen = &mut self.object_pictures.offscreen;
        if offscreen.kept.len() >= KEPT {
            offscreen.kept.remove(0);
        }
        offscreen.kept.push(Arc::clone(&read));
        let whole = read.got().ok_or("its read did not finish")??;
        let brightness_used = {
            let whole = lock(&whole);
            whole.draws(first)?;
            brightness.resolve(whole.auto_brightness(first))
        };
        if shown {
            self.paint_objects(&whole, &ctx.queue, true);
        }
        let level = if shot.backdrop == Some(Backdrop::Level) {
            Some(Arc::new(Mutex::new(preview_level(self, &ctx)?()?)))
        } else { None };
        let lighting = self.preview_lighting();
        let offscreen = &mut self.object_pictures.offscreen;
        let _step = doing("making the object's pipelines and its picture");
        let key = light.key(brightness_used, shot.flat);
        let mut take = || offscreen.shared.take(&ctx, &whole, stood, shot, key, level.as_ref(), lighting).map_err(Missed::why);
        let mut taken = take()?;
        let mut frames = 1;
        while taken.warming {
            if frames == WARM_FRAMES {
                return Err("its pipelines did not finish compiling in 30 s".to_owned());
            }
            std::thread::sleep(WARM_STEP);
            taken = take()?;
            frames += 1;
        }
        let texture = picture_texture(&ctx.device, taken.size, wgpu::TextureUsages::COPY_SRC);
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        taken.encode(&ctx.device, &mut encoder, &texture.create_view(&Default::default()));
        ctx.queue.submit([encoder.finish()]);
        let rgba = crate::headless::read_texture(&ctx.device, &ctx.queue, &texture)
            .map_err(|e| format!("the picture did not read back: {e:#}"))?;
        Ok(Still {
            rgba,
            size: taken.size,
            light: (!shot.flat).then_some(light.name),
            brightness: (!shot.flat).then_some(brightness),
            brightness_used: (!shot.flat).then_some(brightness_used),
            left_out: picture_lacks::texts(&taken.left_out),
            seconds: shot.seconds.unwrap_or(0.0),
            swing: lock(&whole).swing(stood),
        })
    }
}
