//! The loading screen as package data (`content/ui/primitives/loading.yaml`,
//! docs/rewrites/ui-prim/ui-primitives.md, "The loading screen"): a UI primitive doc
//! whose one part is the `loading.composite` engine effect. The package
//! places the effect and gives its placement values (the wordmark's
//! offset, the bands' table); this module lays the doc out through
//! `ui_prim` and draws the effect with [`super::plan_with`]. The doc is
//! baked into the binary and parsed once.

use std::sync::OnceLock;

use frame_scene::{Overlay, OverlayError, OverlayGlyph, OverlayModelView};
use ui_prim::doc::{Justify, Op};
use ui_prim::{Bounds, Host, NoValues, Primitive, Value};

use super::{Bitmaps, CANVAS, Frame, Layout, ROWS};

/// The package's loading screen.
pub const SOURCE: &str = include_str!("../../../../../../content/ui/primitives/loading.yaml");
/// The engine effect the screen places.
pub const EFFECT: &str = "loading.composite";
/// Retail's screen id for it (`0xd1`).
pub const RETAIL_SCREEN: u32 = 0xd1;

/// A parsed loading screen: its doc and the effect's placement values.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub doc: Primitive,
    pub layout: Layout,
}

/// `src` as a loading screen, or the finding that refuses it.
pub fn parse(src: &str) -> Result<Screen, String> {
    let doc = Primitive::parse(src).map_err(|f| f.to_string())?;
    if let Some(f) = doc.check().first() {
        return Err(f.to_string());
    }
    if doc.retail_screen != Some(RETAIL_SCREEN) {
        return Err(format!("retail-screen: {:?}, not {RETAIL_SCREEN}", doc.retail_screen));
    }
    let (path, params) = doc
        .walk()
        .into_iter()
        .find_map(|p| match &p.op {
            Op::Effect { name, params, .. } if name == EFFECT => Some((p.path.clone(), params.clone())),
            _ => None,
        })
        .ok_or_else(|| format!("no `{EFFECT}` effect"))?;
    let layout = layout(&params, &format!("{path}.params"))?;
    Ok(Screen { doc, layout })
}

/// The effect's `params` as the draw's placement values.
pub fn layout(params: &Value, path: &str) -> Result<Layout, String> {
    let logo_offset = params
        .get("logo-offset")
        .and_then(Value::as_i64)
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| format!("{path}.logo-offset: a whole number of pixels"))?;
    // The ring maths (`super::ring`, `super::row_phase`) is per row of
    // retail's three; another count is not a placement value.
    let rings = params.get("rings").and_then(Value::as_u64);
    if rings != Some(u64::from(ROWS)) {
        return Err(format!("{path}.rings: {rings:?}, the draw has {ROWS} rows"));
    }
    let list = params
        .get("bands")
        .and_then(Value::as_sequence)
        .ok_or_else(|| format!("{path}.bands: a list of {{ offset, speed }}"))?;
    let mut bands = Vec::with_capacity(list.len());
    for (n, band) in list.iter().enumerate() {
        let at = format!("{path}.bands.{n}");
        let offset = band
            .get("offset")
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| format!("{at}.offset: a whole number of pixels"))?;
        let speed = band.get("speed").and_then(Value::as_f64).ok_or_else(|| format!("{at}.speed: widths a second"))?;
        bands.push((offset, speed as f32));
    }
    Ok(Layout { logo_offset, bands })
}

static SCREEN: OnceLock<Option<Screen>> = OnceLock::new();

/// The baked screen, parsed once; `None` (a gap, logged once) when it does
/// not parse, and then nothing draws.
pub fn screen() -> Option<&'static Screen> {
    SCREEN
        .get_or_init(|| match parse(SOURCE) {
            Ok(s) => Some(s),
            Err(e) => {
                crate::gap::once(format_args!("loading: the package's loading screen: {e}"));
                None
            }
        })
        .as_ref()
}

/// The composite drawn as the effect, onto the list the doc lowers into.
struct Composite<'a> {
    frame: &'a Frame,
    art: &'a Bitmaps,
    first_frame: bool,
    layout: &'a Layout,
}

impl Host for Composite<'_> {
    fn bitmap(&mut self, _: &str) -> Option<u32> {
        None
    }

    fn glyphs(&mut self, _: u16, _: &str, _: Bounds, _: Justify) -> Option<Vec<OverlayGlyph>> {
        None
    }

    fn model(&mut self, _: &str) -> Option<OverlayModelView> {
        None
    }

    fn effect(&mut self, name: &str, _: &Value, rect: Bounds, list: &mut Overlay) -> Result<bool, OverlayError> {
        if name != EFFECT {
            return Ok(false);
        }
        let plan = super::plan_with(self.frame, self.art, self.first_frame, [rect.x0, rect.x1, rect.y0, rect.y1], self.layout)?;
        if list.is_empty() {
            *list = plan;
        } else {
            list.append(&plan)?;
        }
        Ok(true)
    }

    fn gap(&mut self, what: &str) {
        crate::gap::once(format_args!("loading: {what}"));
    }
}

/// The screen drawn over the view `rect` (left, right, top, bottom, as
/// [`super::plan`] takes it).
pub fn draw(screen: &Screen, frame: &Frame, art: &Bitmaps, first_frame: bool, rect: [f32; 4]) -> Result<Overlay, OverlayError> {
    let [left, right, top, bottom] = rect;
    let mut host = Composite { frame, art, first_frame, layout: &screen.layout };
    ui_prim::render(&screen.doc, CANVAS, Bounds::new(left, top, right, bottom), &NoValues, &mut host)
}

#[cfg(test)]
mod tests {
    use super::super::{Art, Layout, plan, plan_with};
    use super::*;

    fn art(tag: u32, images: &[[f32; 2]]) -> Option<Art> {
        Some(Art { tag, images: images.to_vec() })
    }

    /// Invented tags: sizes unlike the disc's, so a size the draw ignored
    /// would show.
    fn bitmaps() -> Bitmaps {
        Bitmaps {
            background: art(0xe001_0001, &[[640.0, 480.0]]),
            rings: art(0xe002_0002, &[[256.0, 256.0], [200.0, 180.0]]),
            sweep: art(0xe003_0003, &[[1280.0, 480.0]]),
            logo: art(0xe004_0004, &[[300.0, 61.0]]),
            strips: art(0xe005_0005, &[[64.0, 8.0], [64.0, 12.0], [128.0, 6.0], [32.0, 4.0], [64.0, 10.0]]),
        }
    }

    #[test]
    fn the_package_screen_holds_the_retail_values() {
        let screen = parse(SOURCE).unwrap();
        assert_eq!(screen.layout, Layout::retail());
        assert_eq!(screen.doc.id, "loading");
        assert!(screen.doc.part("composite").is_some());
        assert_eq!(super::screen(), Some(&screen));
    }

    /// The identity check: the package's screen, laid out and lowered
    /// through the primitives, is the retail draw item for item, at every
    /// stage of a load, on the first frame and after, over the whole canvas
    /// and a widget's view, with art missing or not. The disc check is
    /// `tests/loading_differential.rs`,
    /// `package_loading_screen_matches_the_original_frame`.
    #[test]
    fn the_package_screen_draws_what_retail_draws() {
        let screen = parse(SOURCE).unwrap();
        let full = bitmaps();
        let some = Bitmaps { logo: None, sweep: None, ..bitmaps() };
        let mut frames = 0;
        for art in [&full, &some, &Bitmaps::default()] {
            for (fade, now) in [(0.0, 0.0), (0.2, 1.5), (0.5, 12.0), (0.875, 20.25), (1.0, 31.0)] {
                let phases = std::array::from_fn(|row| super::super::row_phase(0.4, 0.0, now, row as u32));
                let frame = Frame::new(fade, phases, now, [0.2, 0.4, 0.6]);
                for first_frame in [true, false] {
                    for rect in [[0.0, 640.0, 0.0, 480.0], [64.0, 576.0, 48.0, 432.0], [0.0, 0.0, 0.0, 0.0]] {
                        let want = plan(&frame, art, first_frame, rect).unwrap();
                        let got = draw(&screen, &frame, art, first_frame, rect).unwrap();
                        assert_eq!(got, want, "fade {fade} first {first_frame} rect {rect:?}");
                        frames += 1;
                    }
                }
            }
        }
        assert_eq!(frames, 90);
    }

    #[test]
    fn the_package_owns_the_placement_values() {
        let moved = SOURCE.replace("offset: 58,", "offset: 40,").replace("logo-offset: -14", "logo-offset: -20");
        let screen = parse(&moved).unwrap();
        let layout = Layout { logo_offset: -20, bands: [(40, 0.01)].into_iter().chain(Layout::retail().bands.into_iter().skip(1)).collect() };
        assert_eq!(screen.layout, layout);
        let frame = Frame::new(0.3, [0.0; 3], 4.0, [1.0; 3]);
        let rect = [0.0, 640.0, 0.0, 480.0];
        let got = draw(&screen, &frame, &bitmaps(), false, rect).unwrap();
        assert_eq!(got, plan_with(&frame, &bitmaps(), false, rect, &layout).unwrap());
        assert_ne!(got, plan(&frame, &bitmaps(), false, rect).unwrap());
    }

    #[test]
    fn a_screen_the_draw_cannot_take_is_refused_by_name() {
        for (from, to, says) in [
            ("rings: 3", "rings: 4", "rings"),
            ("logo-offset: -14", "logo-offset: high", "logo-offset"),
            ("retail-screen: 209", "retail-screen: 11", "retail-screen"),
            ("name: loading.composite", "name: loading.other", "no `loading.composite`"),
            ("speed: 0.02", "speed: fast", "bands.4.speed"),
        ] {
            let src = SOURCE.replace(from, to);
            assert_ne!(src, SOURCE, "{from}");
            let e = parse(&src).unwrap_err();
            assert!(e.contains(says), "{from}: {e}");
        }
    }
}
