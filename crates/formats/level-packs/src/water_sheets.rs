//! Water with a mesh of its own: the lakes, rivers and seas Studio lays on a
//! map's ground (docs/apps/studio/water-and-sky.md), in the document placed
//! rectangles are in (`crate::water_authored`).
//!
//! A [`Sheet`] is a body's triangles, what the water does at each corner
//! (how deep it is, how much of its waves and of its foam it has), and the
//! numbers it looks by. [`Mirror`] is the map's sky as a small cube, so the
//! water reflects the sky it is under where the frame gives it no
//! reflection of its own. The game's loader makes the renderer's look
//! (`game_render::water_authored`); nothing here draws.

use serde::{Deserialize, Serialize};

use crate::water_authored::Shore;
use crate::water_pack::{Surface, Vertex};

/// Most sheets one document holds.
pub const MAX_SHEETS: usize = 80;
/// Most triangles a sheet has. The renderer cuts them smaller where the eye
/// is near.
pub const MAX_TRIANGLES: usize = 16_384;
/// The furthest a corner may be from the origin, world units: a sea goes on
/// to the horizon.
pub const LIMIT: f32 = 100_000.0;
/// The most texels a side of a mirror's face has.
pub const MAX_SIDE: u32 = 128;

/// The games whose water a sheet can be drawn as.
pub const STYLES: [&str; 3] = ["halo1", "halo2", "halo3"];

/// The numbers a sheet looks by. Colours are in linear light.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetLook {
    /// A look of the level's own water by name, drawn in place of the
    /// numbers on a level that has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// The game whose water it is drawn as, one of [`STYLES`]; Halo 3's when
    /// not given. The others are flat and take only some of the numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// The colour of deep water, each 0 to 1.
    pub colour: [f32; 3],
    /// The depth at which hardly any of the bed shows, world units.
    pub clarity: f32,
    /// From trough to crest and from crest to crest, world units, and how
    /// fast crests go, world units a second.
    pub waves: [f32; 3],
    /// How strong the small ripples are, 0 to 1.
    pub ripples: f32,
    /// How much foam breaks on the crests, 0 to 1.
    pub crests: f32,
    /// How much of the sky it mirrors looked straight down on, 0 to 1.
    pub shine: f32,
}

/// What it is like with the eye under a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetUnder {
    /// How far one sees, world units.
    pub fog: f32,
    /// The colour it fades to, in linear light, each 0 to 1.
    pub colour: [f32; 3],
}

fn yes() -> bool {
    true
}

fn is_yes(v: &bool) -> bool {
    *v
}

/// One body of water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    /// Names it in the document: letters, digits, `-` and `_`.
    pub id: String,
    pub look: SheetLook,
    /// How far its pattern goes a second along its texture's u and v, world
    /// units.
    #[serde(default)]
    pub drift: [f32; 2],
    /// How it meets its bank. Not given, its corners say how much of the waves
    /// and of the foam it has, and there is no more to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shore: Option<Shore>,
    /// Whether things float in it, where its game's water has anything float.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub floats: bool,
    /// Not given, it is as under Halo 3's Last Resort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<SheetUnder>,
    /// Each corner: x, y, z, the depth under it, how much of the waves and
    /// how much foam it has (0 to 1), and its texture's u and v
    /// ([`crate::water_authored::UV_PER_UNIT`] a world unit).
    pub corners: Vec<[f32; 8]>,
    /// Counter-clockwise seen from above.
    pub triangles: Vec<[u32; 3]>,
}

/// A sky as a cube, for what the water reflects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mirror {
    /// Texels a side of a face.
    pub side: u32,
    /// The six faces, +x -x +y -y +z -z, rows from the top: three bytes a
    /// texel, the square root of its linear colour, as hex.
    pub faces: String,
    /// The way to the sun, for its glint; none with no sun up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<[f32; 3]>,
}

impl SheetLook {
    fn check(&self) -> Result<(), String> {
        let part = |what: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && v >= lo && v <= hi {
                Ok(())
            } else {
                Err(format!("{what} {v} is not between {lo} and {hi}"))
            }
        };
        if let Some(style) = self.style.as_deref().filter(|style| !STYLES.contains(style)) {
            return Err(format!("there is no water style {style:?}: halo1, halo2 or halo3"));
        }
        for v in self.colour {
            part("colour", v, 0.0, 1.0)?;
        }
        part("clarity", self.clarity, 0.01, 1_000.0)?;
        part("wave height", self.waves[0], 0.0, 16.0)?;
        part("wave length", self.waves[1], 0.1, 1_000.0)?;
        part("wave speed", self.waves[2], 0.0, 100.0)?;
        part("ripples", self.ripples, 0.0, 1.0)?;
        part("foam on crests", self.crests, 0.0, 1.0)?;
        part("shine", self.shine, 0.0, 1.0)
    }
}

impl Sheet {
    pub(crate) fn check(&self) -> Result<(), String> {
        let id = &self.id;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("{id:?} cannot name water: letters, digits, '-' and '_'"));
        }
        self.look.check().map_err(|e| format!("{id}: {e}"))?;
        self.shore.map_or(Ok(()), |shore| shore.check()).map_err(|e| format!("{id}: {e}"))?;
        if let Some(under) = &self.under {
            let fits = (0.01..=1_000.0).contains(&under.fog) && under.colour.iter().all(|v| (0.0..=1.0).contains(v));
            if !fits {
                return Err(format!("{id}: under water one sees 0.01 to 1000 units, to a colour of 0 to 1 each"));
            }
        }
        if self.triangles.is_empty() || self.triangles.len() > MAX_TRIANGLES {
            return Err(format!("{id}: {} triangles, not 1 to {MAX_TRIANGLES}", self.triangles.len()));
        }
        if !self.corners.iter().flatten().chain(&self.drift).all(|v| v.is_finite() && v.abs() <= LIMIT) {
            return Err(format!("{id}: a number is not within {LIMIT}"));
        }
        if self.triangles.iter().flatten().any(|&i| i as usize >= self.corners.len()) {
            return Err(format!("{id}: a triangle names a corner that is not there"));
        }
        Ok(())
    }

    /// The renderer's surface under look `look`, an index into the pack's
    /// looks. `amplitude` is the look's at full waves (water value 0). Water
    /// values 6 and 7 are how much of the waves and of the foam a corner
    /// has, as a look whose shape map is a ramp of the two reads them.
    pub fn surface(&self, look: u16, amplitude: f32) -> Surface {
        let sub = |a: [f32; 8], b: [f32; 8]| -> [f32; 8] { std::array::from_fn(|i| a[i] - b[i]) };
        let mut up = vec![[0.0f32; 3]; self.corners.len()];
        let mut along = up.clone();
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.corners[i as usize]);
            let (p, q) = (sub(b, a), sub(c, a));
            let n = cross([p[0], p[1], p[2]], [q[0], q[1], q[2]]);
            // The way u grows, weighed by the triangle's area.
            let area = p[6] * q[7] - q[6] * p[7];
            let s = if area < 0.0 { -1.0 } else { 1.0 };
            let u: [f32; 3] = std::array::from_fn(|i| s * (p[i] * q[7] - q[i] * p[7]));
            for &i in t {
                for k in 0..3 {
                    up[i as usize][k] += n[k];
                    along[i as usize][k] += u[k];
                }
            }
        }
        let vertices = self.corners.iter().zip(up).zip(along).map(|((c, n), u)| {
            let normal = unit(n, [0.0, 0.0, 1.0]);
            // Square to the normal, whatever the texture does.
            let over = u[0] * normal[0] + u[1] * normal[1] + u[2] * normal[2];
            let tangent = unit(std::array::from_fn(|i| u[i] - normal[i] * over), [1.0, 0.0, 0.0]);
            let side = cross(normal, tangent);
            let [x, y, z, depth, waves, foam, u, v] = *c;
            Vertex {
                position: [x, y, z],
                uv: [u, v],
                normal,
                tangent,
                binormal: side.map(|v| -v),
                lightmap: [0.0; 2],
                water: [
                    amplitude,
                    depth.max(0.0),
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    waves.clamp(0.0, 1.0),
                    foam.clamp(0.0, 1.0),
                    0.0,
                ],
            }
        });
        Surface { look, page: -1, cluster: 0, vertices: vertices.collect(), triangles: self.triangles.clone() }
    }
}

impl Mirror {
    /// From six faces of `side`, each texel's linear colour.
    pub fn new(side: u32, faces: &[[f32; 3]], sun: Option<[f32; 3]>) -> Result<Mirror, String> {
        let mut text = String::with_capacity(faces.len() * 6);
        for v in faces.iter().flatten() {
            let byte = (v.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
            text.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            text.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
        }
        let out = Mirror { side, faces: text, sun };
        out.bytes().map(|_| out)
    }

    /// The faces' bytes, three a texel; refused when they are not six whole
    /// faces.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        if !(1..=MAX_SIDE).contains(&self.side) || !self.side.is_power_of_two() {
            return Err(format!("the mirror's side is {}, not a power of two up to {MAX_SIDE}", self.side));
        }
        let want = 6 * 3 * (self.side * self.side) as usize;
        let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
        let out: Option<Vec<u8>> =
            self.faces.as_bytes().chunks(2).map(|c| Some(digit(c[0])? * 16 + digit(*c.get(1)?)?)).collect();
        match out {
            Some(out) if out.len() == want => Ok(out),
            _ => Err(format!("the mirror's faces are not {want} bytes of hex")),
        }
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3], other: [f32; 3]) -> [f32; 3] {
    let long = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if long > 1e-9 { v.map(|c| c / long) } else { other }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::water_authored::Doc;

    fn look() -> SheetLook {
        SheetLook {
            material: None,
            style: None,
            colour: [0.01, 0.07, 0.09],
            clarity: 4.0,
            waves: [0.2, 6.0, 2.0],
            ripples: 0.5,
            crests: 0.0,
            shine: 0.03,
        }
    }

    /// A square of two triangles going down to the north, whose u goes west.
    fn sheet() -> Sheet {
        let corner = |x: f32, y: f32| [x, y, 5.0 - x * 0.1, 1.0 + x, 0.5, 0.25, y * 0.5, -x * 0.5];
        Sheet {
            id: "beck".into(),
            look: look(),
            drift: [0.0, 1.5],
            shore: Some(Shore { foam: 0.5, ..Shore::default() }),
            floats: true,
            under: None,
            corners: vec![corner(0.0, 0.0), corner(4.0, 0.0), corner(4.0, 2.0), corner(0.0, 2.0)],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }
    }

    #[test]
    fn a_sheet_goes_through_its_document() {
        let sky = Mirror::new(2, &[[0.25, 0.5, 1.0]; 24], Some([0.0, 0.0, 1.0])).expect("a mirror");
        assert_eq!(sky.bytes().expect("bytes")[..3], [128, 180, 255]);
        let doc = Doc { sheets: vec![sheet()], sky: Some(sky), ..Doc::default() };
        doc.check().expect("a document");
        assert_eq!(Doc::parse(&doc.to_yaml().expect("text")).expect("read"), doc);
    }

    #[test]
    fn a_surface_faces_up_and_its_frame_follows_its_texture() {
        let s = sheet().surface(3, 0.4);
        assert_eq!((s.look, s.page, s.vertices.len(), s.triangles.len()), (3, -1, 4, 2));
        for v in &s.vertices {
            assert!(v.normal[2] > 0.99 && v.normal[0] > 0.09, "{:?}", v.normal);
            assert!((v.tangent[1] - 1.0).abs() < 1e-5, "u goes west: {:?}", v.tangent);
            // `side`, what v goes along, is the binormal turned round.
            assert!(v.binormal[0] > 0.99, "v goes south: {:?}", v.binormal);
            assert_eq!((v.water[0], v.water[6], v.water[7]), (0.4, 0.5, 0.25));
        }
        assert_eq!(s.vertices[1].water[1], 5.0);
    }

    #[test]
    fn what_does_not_hold_together_is_refused_by_name() {
        let bad = |change: &dyn Fn(&mut Sheet)| {
            let mut s = sheet();
            change(&mut s);
            Doc { sheets: vec![s], ..Doc::default() }.check().expect_err("refused")
        };
        assert!(bad(&|s| s.triangles[0][1] = 9).contains("beck"));
        assert!(bad(&|s| s.corners[2][0] = f32::NAN).contains("beck"));
        assert!(bad(&|s| s.look.clarity = 0.0).contains("clarity"));
        assert!(bad(&|s| s.id = "a b".into()).contains("a b"));
        assert!(Doc { sheets: vec![sheet(), sheet()], ..Doc::default() }.check().is_err(), "one id twice");
        assert!(Mirror { side: 2, faces: "00ff".into(), sun: None }.bytes().is_err());
        assert!(Mirror { side: 3, faces: String::new(), sun: None }.bytes().is_err());
    }
}
