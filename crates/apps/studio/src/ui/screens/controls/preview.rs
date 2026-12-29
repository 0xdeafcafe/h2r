//! Try the selected cursor against a live menu without touching the
//! selection, edits or walk in Menus and HUD.

use std::sync::Arc;

use content::controls::{CursorSet, Headset, bake};
use dear_imgui_rs::TextureId;

use crate::app::map_pack::Picture;
use crate::controls_menu::Menu;
use crate::ui::kit::control_preview::{Canvas, Panel, Sprite};
use crate::ui::shell::Cx;

#[derive(Default)]
pub(super) struct Preview {
    menu: Menu,
    frame: Option<(u64, Arc<Picture>)>,
    aim: Option<[f32; 2]>,
    cursor: Option<CursorSet>,
    // At most two states for each surface, replaced together on an edit.
    art: [[Option<Art>; 2]; 2],
}

struct Art {
    picture: Arc<Picture>,
    side: f32,
    hot: [f32; 2],
}

fn stock(name: &str, pressed: bool) -> Option<&'static [u8]> {
    Some(match (name, pressed) {
        ("Human", false) => include_bytes!("../../../../../../../content/ui/art/cursor-dot-human.png"),
        ("Human", true) => include_bytes!("../../../../../../../content/ui/art/cursor-dot-human-pressed.png"),
        ("Covenant", false) => include_bytes!("../../../../../../../content/ui/art/cursor-dot-covenant.png"),
        ("Covenant", true) => include_bytes!("../../../../../../../content/ui/art/cursor-dot-covenant-pressed.png"),
        _ => return None,
    })
}

fn decode(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let (128, 128, rgba) = content::map_list::decode_image(bytes).map_err(|_| "Choose a readable cursor picture.")? else {
        return Err("Choose a 128 × 128 px cursor picture.".into());
    };
    Ok(rgba)
}

impl Art {
    fn new(set: &CursorSet, pressed: bool, headset: bool) -> Result<Self, String> {
        let (rgba, side, hot) = if headset {
            let rgba = match stock(&set.name, pressed) {
                Some(bytes) => decode(bytes)?,
                None => decode(&bake::headset_png(set, pressed)?)?,
            };
            (rgba, 0.0, [0.5; 2])
        } else if let Ok(rgba) = bake::desktop_rgba(set, pressed) {
            (rgba, 32.0, [8.0 / 128.0; 2])
        } else {
            // While the hot spot would clip, show the authored picture
            // intact. The inspector explains how to make it fit the game.
            let bytes = if pressed { &set.pressed } else { &set.rest };
            let hot = set.hot[usize::from(pressed && !set.same)].map(|v| v as f32 / 128.0);
            (decode(bytes)?, set.size as f32, hot)
        };
        let picture = Arc::new(Picture { width: 128, height: 128, rgba });
        Ok(Self { picture, side, hot })
    }
}

impl Preview {
    fn menu(&mut self, cx: &mut Cx<'_, '_>, canvas: &Canvas) -> Result<TextureId, String> {
        let (rev, rgba) = self.menu.draw(cx.app, canvas.aim, canvas.key)?;
        if self.frame.as_ref().is_none_or(|(last, _)| *last != rev) {
            if self.frame.is_some() && (canvas.aim.is_some() || canvas.key.is_some()) {
                // Only the picture itself shows it.
                crate::ui::kit::touch::acted("quick_options");
            }
            self.frame = Some((rev, Arc::new(Picture { width: 640, height: 480, rgba: rgba.to_vec() })));
        }
        let picture = &self.frame.as_ref().unwrap().1;
        cx.studio.map_list.picture(cx.gpu, "controls/quick", picture).ok_or_else(|| "Quick options could not be shown.".into())
    }

    fn sprite(&mut self, cx: &mut Cx<'_, '_>, set: &CursorSet, pressed: bool, vr: Option<&Headset>) -> Result<Option<Sprite>, String> {
        if vr.is_some_and(|p| !p.picture) {
            return Ok(None);
        }
        if self.cursor.as_ref() != Some(set) {
            self.cursor = Some(set.clone());
            self.art = Default::default();
        }
        let item = &mut self.art[usize::from(vr.is_some())][usize::from(pressed)];
        if item.is_none() {
            *item = Some(Art::new(set, pressed, vr.is_some())?);
        }
        let art = item.as_ref().unwrap();
        let key = if pressed { "controls/try-pressed" } else { "controls/try-rest" };
        let texture = cx.studio.map_list.picture(cx.gpu, key, &art.picture).ok_or("The cursor could not be shown.")?;
        Ok(Some(Sprite { texture, side: art.side, hot: art.hot }))
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, set: &CursorSet, pressed: bool, vr: Option<&Headset>, both: bool, size: [f32; 2]) {
        let panel = vr.map(|v| Panel {
            width_m: v.width_m,
            distance_m: v.distance_m,
            ray_width_m: v.ray_width_m,
            left: v.dominant_left,
            colour: v.colour,
            cursor_deg: v.cursor_deg,
            both,
        });
        let canvas = Canvas::take(cx.ui, size, panel);
        let menu = match self.menu(cx, &canvas) {
            Ok(texture) => texture,
            Err(why) => return canvas.unavailable(cx.ui, &why),
        };
        if let Some(at) = canvas.aim {
            self.aim = Some(at);
        } else if canvas.key.is_some() {
            self.aim = self.menu.focus();
        }
        let at = self.aim.unwrap_or([240.0, 141.0]);
        match self.sprite(cx, set, canvas.held || pressed, vr) {
            Ok(sprite) => canvas.show(cx.ui, menu, at, sprite),
            Err(why) => canvas.unavailable(cx.ui, &why),
        }
    }
}
