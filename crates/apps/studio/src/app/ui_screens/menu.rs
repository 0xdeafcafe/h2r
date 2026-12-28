//! The main menu's screens as elements (docs/apps/studio/main-menu.md):
//! what the UI Screens tool shows of a retail screen of `mainmenu.map`, or
//! of the in-game map ([`super::ingame`]), listed for the Main menu lens
//! and `menu.read`.
//!
//! - **Elements** are the widgets of the edited view
//!   ([`UiScreens::edit_view`]): each one's text, rect, position and size
//!   in UI units, and the bitmap tag and image a picture draws. Edits go
//!   through the tool's own [`super::edit::EditAction`]s, so the picture
//!   redraws with every edit as the window's do.
//! - **Model scenes** are the pane's `wgit` model scene blocks
//!   ([`tui::ModelScene`]): scenario objects the game renders into a
//!   viewport. The picture is CPU drawn, so a scene is listed and its
//!   viewport outlined; the 3D scene switch ([`super::scene`]) renders it.
//! - **Background** is the game shell background screen drawn under every
//!   shell screen ([`preview::BACKGROUND_TAG`]) and the menu scenario the
//!   game renders behind it ([`MENU_SCENARIO`]), black until the 3D scene
//!   is on.

use crate::app::screen_kit::ui_kit::preview::{self, Disc};
use crate::app::screen_kit::ui_kit::view::{Kind, Opener, Widget};
use serde_json::{Value, json};
use tags::ui as tui;

use super::scene::SceneView;
use super::{Pick, UiScreens, place_of};

/// The main menu's screen tag: what `menu.read` shows by default.
pub const MAIN_MENU_TAG: &str = Opener::MAIN_MENU.tag;
/// The scenario whose 3D scene the game renders behind the main menu.
pub const MENU_SCENARIO: &str = r"scenarios\ui\mainmenu\mainmenu";
/// The pane the picture draws (`Disc::render_retail`: pane 0).
pub const PANE: usize = 0;

/// One element of the screen shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: String,
    /// `title`, `text`, `button`, `bitmap`, `list`, `table`, `scene` or
    /// `art`: the id's block name when it has one, else the widget's kind.
    pub kind: String,
    pub text: Option<String>,
    /// `top, left, bottom, right` in UI units (Y up, centre origin).
    pub rect: [i16; 4],
    /// The engine font index a text draws in.
    pub font: Option<i16>,
    /// The bitmap tag (a path of `mainmenu.map`) and image a picture
    /// draws, when the disc has it.
    pub bitmap: Option<(String, i16)>,
    /// 0: hidden.
    pub alpha: u8,
}

impl Element {
    /// The element of widget `w`, with the bitmap its art resolves to.
    pub fn of(w: &Widget, bitmap: Option<(String, i16)>) -> Element {
        let block = w.id.split('.').next().unwrap_or("");
        let kind = match (&w.kind, block) {
            (_, "title" | "text" | "button" | "bitmap" | "list" | "table") => block.to_owned(),
            (Kind::Text { .. }, _) => "text".to_owned(),
            (Kind::Art { .. }, _) => "art".to_owned(),
            (Kind::Scene3d { .. }, _) => "scene".to_owned(),
        };
        let (text, font) = match &w.kind {
            Kind::Text { text, font, .. } => (Some(text.clone()), Some(*font)),
            Kind::Scene3d { name } => (Some(name.clone()), None),
            Kind::Art { .. } => (None, None),
        };
        Element {
            id: w.id.clone(),
            kind,
            text,
            rect: w.rect,
            font,
            bitmap,
            alpha: w.alpha,
        }
    }

    /// The top left corner in UI units: `[left, top]`.
    pub fn position(&self) -> [i16; 2] {
        [self.rect[1], self.rect[0]]
    }

    /// Width and height in UI units.
    pub fn size(&self) -> [i32; 2] {
        let [top, left, bottom, right] = self.rect.map(i32::from);
        [right - left, top - bottom]
    }

    /// The rect in pixels of a 640 by 480 frame: `x, y, width, height`.
    pub fn pixels(&self) -> [i32; 4] {
        let [top, left, bottom, right] = self.rect.map(i32::from);
        [320 + left, 240 - top, right - left, top - bottom]
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "text": self.text,
            "rect": self.rect,
            "position": self.position(),
            "size": self.size(),
            "pixels": self.pixels(),
            "font": self.font,
            "bitmap": self.bitmap.as_ref().map(|(tag, image)| json!({"tag": tag, "image": image})),
            "hidden": self.alpha == 0,
        })
    }
}

/// One model scene block of a pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub pane: usize,
    pub index: usize,
    /// The scenario objects it renders, by name.
    pub objects: Vec<String>,
    /// The block's second name list.
    pub secondary: Vec<String>,
    pub camera: [f32; 3],
    pub camera_scale: [f32; 3],
    pub fov: f32,
    /// `top, left, bottom, right` in UI units.
    pub viewport: [i16; 4],
    pub flags: u32,
    /// Its place among the pane's bitmaps: lower is drawn first.
    pub bias: i16,
}

impl Scene {
    /// The viewport's width and height in pixels; `None` when it has none
    /// or is past the 640 by 480 frame's own size.
    pub fn pixels(&self) -> Option<[u32; 2]> {
        let [top, left, bottom, right] = self.viewport.map(i32::from);
        let size = [u32::try_from(right - left).ok()?, u32::try_from(top - bottom).ok()?];
        ((1..=640).contains(&size[0]) && (1..=480).contains(&size[1])).then_some(size)
    }

    /// `drawn`: the picture shows it rendered.
    pub fn json(&self, drawn: bool) -> Value {
        json!({
            "id": format!("scene.{}", self.index),
            "pane": self.pane,
            "index": self.index,
            "objects": self.objects,
            "secondary_objects": self.secondary,
            "camera": self.camera,
            "camera_scale": self.camera_scale,
            "fov": self.fov,
            "viewport": self.viewport,
            "flags": self.flags,
            "render_depth_bias": self.bias,
            "drawn": if drawn { "rendered" } else { "outline" },
        })
    }
}

fn rect(r: tui::Rect) -> [i16; 4] {
    [r.top, r.left, r.bottom, r.right]
}

/// Every model scene of `screen`'s panes, pane by pane.
pub fn scenes(screen: &tui::Screen) -> Vec<Scene> {
    screen
        .panes
        .iter()
        .enumerate()
        .flat_map(|(pane, p)| {
            p.model_scenes.iter().enumerate().map(move |(index, s)| Scene {
                pane,
                index,
                objects: s.objects.iter().map(tui::ObjectName::as_str).collect(),
                secondary: s.secondary_objects.iter().map(tui::ObjectName::as_str).collect(),
                camera: s.camera,
                camera_scale: s.camera_scale,
                fov: s.fov,
                viewport: rect(s.viewport),
                flags: s.flags,
                bias: s.render_depth_bias,
            })
        })
        .collect()
}

/// What a retail screen holds past its widgets: its model scenes, the
/// bitmaps it preloads, its shader bitmaps, and the shell background.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    pub tag: String,
    pub panes: usize,
    pub scenes: Vec<Scene>,
    /// Bitmap tags loaded with the screen.
    pub preload: Vec<String>,
    /// Bitmaps drawn through a shader: tag and viewport, pane by pane.
    pub shader_bitmaps: Vec<(usize, String, [i16; 4])>,
    /// The game shell background's bitmaps: tag, image and top left.
    pub background: Vec<(String, i16, [i16; 2])>,
    /// An in-game screen: no shell and no 3D scene is under it.
    pub in_game: bool,
}

impl Extras {
    /// Read from the disc's copy of `tag` (`None`: no such screen).
    pub fn read(disc: &Disc, tag: &str) -> Option<Extras> {
        let screen = disc.retail_screen(tag)?;
        let name = |r: tui::TagRef| disc.tag_name(r).unwrap_or_else(|| "(none)".to_owned());
        let shader_bitmaps: Vec<(usize, String, [i16; 4])> = screen
            .panes
            .iter()
            .enumerate()
            .flat_map(|(pane, p)| {
                p.shader_bitmaps
                    .iter()
                    .map(move |s| (pane, s.bitmap, rect(s.rect)))
            })
            .map(|(pane, r, at)| (pane, name(r), at))
            .collect();
        let background: Vec<(String, i16, [i16; 2])> = disc
            .background
            .panes
            .first()
            .map(|p| {
                p.bitmaps
                    .iter()
                    .map(|b| (name(b.bitmap), b.image, [b.top_left.x, b.top_left.y]))
                    .collect()
            })
            .unwrap_or_default();
        Some(Extras {
            tag: tag.to_owned(),
            panes: screen.panes.len(),
            scenes: scenes(&screen),
            preload: screen.preload_bitmaps.iter().map(|r| name(*r)).collect(),
            shader_bitmaps,
            in_game: background.is_empty(),
            background,
        })
    }

    /// The model scenes of the pane the picture draws.
    pub fn shown_scenes(&self) -> impl Iterator<Item = &Scene> {
        self.scenes.iter().filter(|s| s.pane == PANE)
    }

    /// `view`: what of the 3D scene the picture holds.
    pub fn json(&self, view: &SceneView) -> Value {
        let pane: Vec<Scene> = self.shown_scenes().cloned().collect();
        let drawn = |s: &Scene| {
            let shown = pane.iter().position(|p| p == s).is_some_and(|i| view.shown(&self.tag, &pane, i));
            view.on && shown && view.drawn(s)
        };
        json!({
            "tag": self.tag,
            "panes": self.panes,
            "pane_drawn": PANE,
            "model_scenes": self.scenes.iter().map(|s| s.json(drawn(s))).collect::<Vec<_>>(),
            "preload_bitmaps": self.preload,
            "shader_bitmaps": self.shader_bitmaps.iter().map(|(pane, tag, r)| json!({"pane": pane, "bitmap": tag, "rect": r})).collect::<Vec<_>>(),
            "background": if self.in_game { Value::Null } else { json!({
                "screen": preview::BACKGROUND_TAG,
                "bitmaps": self.background.iter().map(|(tag, image, at)| json!({"bitmap": tag, "image": image, "top_left": at})).collect::<Vec<_>>(),
                "scenario": MENU_SCENARIO,
                "scenario_drawn": view.on && view.backdrop().is_some(),
            }) },
        })
    }
}

impl UiScreens {
    /// The elements of the screen shown, in the view's order (empty when
    /// nothing is drawn, or the disc's bytes for it are on their way).
    pub fn menu_elements(&mut self) -> Vec<Element> {
        let Some(view) = self.edit_view().cloned() else {
            return Vec::new();
        };
        let read = self.drawn(("a screen's pictures", 0), |s| {
            let disc = s.shown_disc();
            let element = |w: &Widget| {
                let bitmap = match (&w.kind, disc) {
                    (Kind::Art { art, .. }, Some(d)) => d.art_bitmap(art),
                    _ => None,
                };
                Element::of(w, bitmap)
            };
            Ok(view.widgets.iter().map(element).collect())
        });
        read.and_then(Result::ok).unwrap_or_default()
    }

    /// What the retail screen shown holds past its widgets, read once per
    /// screen from the disc. `None` for a screen of ours or without the
    /// disc.
    pub fn menu_extras(&mut self) -> Option<&Extras> {
        let Some(Pick::Retail { tag, .. }) = self.pick.clone() else {
            return None;
        };
        if self.menu.as_ref().is_none_or(|e| !e.tag.eq_ignore_ascii_case(&tag)) {
            let read = self.drawn(("what a screen holds", place_of(&tag)), |s| Ok(s.disc_of(&tag).and_then(|d| Extras::read(d, &tag))));
            self.menu = read.and_then(Result::ok).flatten();
        }
        self.menu.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::screen_kit::ui_kit::view::{Art, Justify, Layer};

    fn widget(id: &str, kind: Kind) -> Widget {
        Widget {
            id: id.to_owned(),
            rect: [100, -200, 60, 40],
            layer: Layer::Content,
            alpha: 255,
            kind,
        }
    }

    #[test]
    fn an_element_takes_its_kind_from_the_block_its_id_names() {
        let text = Kind::Text {
            text: "CAMPAIGN".into(),
            font: 4,
            caption_scale: None,
            justify: Justify::Left,
            colour: [255, 255, 255],
        };
        let e = Element::of(&widget("button.0", text.clone()), None);
        assert_eq!(e.kind, "button");
        assert_eq!(e.text.as_deref(), Some("CAMPAIGN"));
        assert_eq!(e.font, Some(4));
        assert_eq!(Element::of(&widget("hint", text), None).kind, "text");
        let art = Kind::Art {
            art: Art::Solid { rgba: [0, 0, 0, 255] },
            size: [240, 40],
        };
        let e = Element::of(&widget("bitmap.2", art.clone()), Some((r"ui\bitmaps\logo".into(), 3)));
        assert_eq!(e.kind, "bitmap");
        assert_eq!(e.bitmap, Some((r"ui\bitmaps\logo".to_owned(), 3)));
        assert_eq!(Element::of(&widget("halo", art), None).kind, "art");
    }

    #[test]
    fn an_elements_place_is_in_ui_units_and_pixels() {
        let e = Element::of(
            &widget("text.1", Kind::Scene3d { name: "earth".into() }),
            None,
        );
        assert_eq!(e.position(), [-200, 100]);
        assert_eq!(e.size(), [240, 40]);
        assert_eq!(e.pixels(), [120, 140, 240, 40]);
        let j = e.json();
        assert_eq!(j["position"], json!([-200, 100]));
        assert_eq!(j["bitmap"], Value::Null);
        assert_eq!(j["hidden"], false);
    }

    /// An invented screen with two model scenes on its second pane. The
    /// fields are `tags::ui::ModelScene`'s (read from the engine's
    /// constructor `0x002b0b5e`).
    #[test]
    fn model_scenes_are_listed_pane_by_pane_with_their_viewports() {
        let mut earth = [0u8; 0x20];
        earth[..5].copy_from_slice(b"earth");
        let scene = tui::ModelScene {
            flags: 2,
            animation: tui::AnimationRef(0),
            unknown_06: 0,
            render_depth_bias: 0,
            unknown_0a: 0,
            objects: vec![tui::ObjectName(earth)],
            secondary_objects: Vec::new(),
            camera_scale: [1.0, 1.0, 1.0],
            camera: [0.0, -4.0, 1.5],
            fov: 70.0,
            viewport: tui::Rect { top: 200, left: -300, bottom: -100, right: 300 },
            unknown_40: [0; 12],
        };
        let pane = |scenes: Vec<tui::ModelScene>| tui::Pane {
            flags: 0,
            animation: tui::AnimationRef(0),
            buttons: Vec::new(),
            lists: Vec::new(),
            text_blocks: Vec::new(),
            bitmaps: Vec::new(),
            model_scenes: scenes,
            shader_bitmaps: Vec::new(),
            tables: Vec::new(),
        };
        let screen = tui::Screen {
            flags: 0,
            screen_id: 1,
            unknown_06: 0,
            unknown_08: [0.0; 4],
            strings: tui::TagRef { group: tui::STRINGS, id: None },
            panes: vec![pane(Vec::new()), pane(vec![scene.clone(), scene])],
            shape_group: 0,
            unknown_2a: 0,
            header: tags::StringId::EMPTY,
            string_lists: Vec::new(),
            preload_bitmaps: Vec::new(),
            unknown_40: [0; 0x28],
        };
        let found = scenes(&screen);
        assert_eq!(found.len(), 2);
        assert_eq!((found[1].pane, found[1].index), (1, 1));
        assert_eq!(found[0].objects, ["earth"]);
        assert_eq!(found[0].viewport, [200, -300, -100, 300]);
        let extras = Extras { tag: "t".into(), panes: 2, scenes: found, ..Extras::default() };
        assert_eq!(extras.shown_scenes().count(), 0, "pane 0 has none");
        let j = extras.json(&SceneView::default());
        assert_eq!(j["model_scenes"][0]["drawn"], "outline");
        assert_eq!(j["model_scenes"][0]["id"], "scene.0");
        assert_eq!(j["model_scenes"][0]["fov"], 70.0);
        assert_eq!(j["background"]["scenario_drawn"], false);
        assert_eq!(extras.scenes[0].pixels(), Some([600, 300]));
        assert_eq!(Scene { viewport: [0, 0, 0, 10], ..extras.scenes[0].clone() }.pixels(), None, "no height");
        assert_eq!(Scene { viewport: [400, 0, -400, 10], ..extras.scenes[0].clone() }.pixels(), None, "past the frame");
    }

    /// The main menu on the owner's disc: its elements carry their texts
    /// and bitmaps, and the extras read (model scenes may be none).
    #[test]
    #[ignore = "needs the owner's disc image (H2_DISC)"]
    fn the_main_menu_on_the_disc_lists_its_elements() {
        let iso = std::env::var_os("H2_DISC")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso")
            });
        let mut s = UiScreens::default();
        s.set_disc(Some(&iso));
        assert!(s.has_disc(), "{:?}", s.disc_error());
        s.select(Pick::retail(MAIN_MENU_TAG)).unwrap();
        let elements = s.menu_elements();
        assert!(!elements.is_empty(), "the main menu has widgets");
        assert!(elements.iter().any(|e| e.bitmap.is_some()), "a picture names its bitmap");
        let extras = s.menu_extras().expect("the screen decodes").clone();
        assert!(extras.panes >= 1);
        println!("{}", serde_json::to_string_pretty(&extras.json(&SceneView::default())).unwrap());
    }
}
