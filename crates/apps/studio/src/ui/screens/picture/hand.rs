//! The tool in hand and how it paints: its size, how much it puts down, its
//! edge, its brush, how it mixes, and the two colours. All of it stays from
//! one picture to the next.

use std::sync::Arc;

use bitmap_edit::{
    Across, Align, BlendMode, Channels, Content, CopyFrom, Document, Ink, LayerId, Node, NodeId, Paint, PaintBrush, Pressure, Target, Text, Tip,
};

use super::laid::Decal;
use super::stripe::Banding;
use crate::ui::kit::icon::Icon;

/// The narrowest and the widest brush, in pixels.
pub(super) const SIZES: [f32; 2] = [1.0, 1024.0];
/// How far apart the stamps of a stroke are, as a share of its size.
const APART: f32 = 0.1;
/// How far the smoother reads round a pixel for each pixel of its size.
const REACH: f32 = 0.08;
/// A brush's own picture, a side.
const TIP: u32 = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hold {
    Move,
    Box,
    Loop,
    Pick,
    #[default]
    Brush,
    Eraser,
    Copy,
    Fill,
    Smooth,
    Stripe,
    Decal,
    Text,
    Line,
}

/// A tool as the strip shows it.
pub(super) struct Face {
    pub hold: Hold,
    pub id: &'static str,
    pub icon: Icon,
    pub name: &'static str,
    pub does: &'static str,
    pub key: &'static str,
    /// What the status bar says while it is in hand.
    pub hint: &'static str,
}

const fn face(hold: Hold, id: &'static str, icon: Icon, name: &'static str, key: &'static str, does: &'static str, hint: &'static str) -> Face {
    Face { hold, id, icon, name, does, key, hint }
}

/// Every tool, in the strip's order, a group of them to a list.
pub(super) const FACES: [&[Face]; 3] = [
    &[
        face(Hold::Move, "picture-move", Icon::Select, "Move", "V", "Moves the layer, or what is selected of it", "Drag to move the layer, or what is selected of it. The arrows move it a pixel."),
        face(Hold::Box, "picture-box", Icon::Marquee, "Box", "M", "Selects a box", "Drag a box to select it. Shift adds to what is selected, Option takes away."),
        face(Hold::Loop, "picture-loop", Icon::Lasso, "Loop", "L", "Selects what you draw round", "Draw round what to select. Shift adds to what is selected, Option takes away."),
        face(Hold::Pick, "picture-pick", Icon::Eyedrop, "Pick a colour", "I", "Takes the colour under the pointer", "Press to take the colour under the pointer."),
    ],
    &[
        face(Hold::Brush, "picture-brush", Icon::Paint, "Brush", "B", "Paints along a drag. Hold it for the other brushes", "Drag to paint. Shift paints a straight line, Option picks a colour, [ and ] change the size."),
        face(Hold::Eraser, "picture-eraser", Icon::Eraser, "Eraser", "E", "Takes paint off the layer", "Drag to take paint off. Shift rubs along a straight line, [ and ] change the size."),
        face(Hold::Copy, "picture-copy", Icon::Clone, "Copy brush", "S", "Paints what is elsewhere in the picture", "Option and a press says where to copy from. Then drag to paint it."),
        face(Hold::Fill, "picture-fill", Icon::Fill, "Fill", "G", "Fills what is of one colour", "Press to fill what is of one colour. Shift drags a blend of the two colours."),
        face(Hold::Smooth, "picture-smooth", Icon::Smooth, "Smooth", "R", "Softens what it goes over", "Drag to soften. [ and ] change the size."),
    ],
    &[
        face(Hold::Stripe, "picture-stripe", Icon::Stripe, "Stripe", "U", "Lays bands round what wears the picture, across every piece they meet", "Press where a band goes. Drag a band along, or its edge to make it wider. Option and a press leaves a piece alone."),
        face(Hold::Decal, "picture-decal", Icon::Decal, "Decal", "D", "Puts a mark on: a number, a stripe, an emblem", "Press where the mark goes, then drag its corners to bend it to the panel."),
        face(Hold::Text, "picture-text", Icon::Text, "Text", "T", "Writes on the picture", "Press where the words start. A drag moves them."),
        face(Hold::Line, "picture-line", Icon::Path, "Line", "P", "Paints a straight line", "Drag a straight line. Shift keeps it level, upright or half way between."),
    ],
];

impl Hold {
    pub(super) fn face(self) -> &'static Face {
        // Every tool has one: `every_tool_has_a_face_and_a_key_of_its_own`.
        FACES.iter().copied().flatten().find(|f| f.hold == self).unwrap_or(&FACES[1][0])
    }

    /// Whether what it puts down is read from the picture.
    pub(super) fn copies(self) -> bool {
        matches!(self, Hold::Copy | Hold::Smooth)
    }

    /// Whether it is dragged along the picture and leaves a mark.
    pub(super) fn strokes(self) -> bool {
        matches!(self, Hold::Brush | Hold::Eraser | Hold::Copy | Hold::Smooth | Hold::Line)
    }
}

/// A brush of the list.
#[derive(Clone, Debug)]
pub(super) struct Brush {
    pub name: String,
    pub does: &'static str,
    tip: Option<Arc<Tip>>,
    /// Its height as a share of its width, and its turn in degrees.
    round: f32,
    angle: f32,
    apart: f32,
    /// The edge it is best with, 0 to 1 soft.
    pub soft: Option<f32>,
}

impl Brush {
    fn round(name: &str, does: &'static str, soft: f32) -> Brush {
        Brush { name: name.to_owned(), does, tip: None, round: 1.0, angle: 0.0, apart: APART, soft: Some(soft) }
    }

    fn picture(name: &str, does: &'static str, apart: f32, cover: impl Fn(f32, f32, u32, u32) -> f32) -> Brush {
        let half = TIP as f32 * 0.5;
        let at = |n: u32| (n as f32 + 0.5 - half) / half;
        let bytes = (0..TIP * TIP).map(|i| (i % TIP, i / TIP)).map(|(x, y)| (cover(at(x), at(y), x, y).clamp(0.0, 1.0) * 255.0) as u8).collect();
        Brush { tip: Tip::new(TIP, TIP, bytes).ok().map(Arc::new), apart, soft: None, ..Brush::round(name, does, 0.0) }
    }

    /// One whose stamp is the picture `rgba`: dark paints, light does not.
    pub(super) fn of_picture(name: &str, [w, h]: [u32; 2], rgba: &[u8]) -> Result<Brush, String> {
        let tip = Tip::from_rgba(w, h, rgba).map_err(|e| e.to_string())?;
        Ok(Brush { tip: Some(Arc::new(tip)), apart: 0.25, soft: None, ..Brush::round(name, "Your own picture as a brush", 0.0) })
    }
}

/// A number from 0 to 1 that is always the same for one place.
fn grain(x: u32, y: u32, salt: u32) -> f32 {
    let mut n = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    n = (n ^ (n >> 12)).wrapping_mul(0x297A_2D39);
    (n ^ (n >> 15)) as f32 / u32::MAX as f32
}

/// The eight there are to start with.
fn brushes() -> Vec<Brush> {
    vec![
        Brush::round("Round", "An even brush with a soft edge", 0.5),
        Brush::round("Airbrush", "Soft all the way in", 1.0),
        Brush::round("Hard", "A clean edge", 0.0),
        Brush { round: 0.25, angle: -45.0, ..Brush::round("Flat", "Wide one way and thin the other", 0.2) },
        Brush::picture("Square", "A square, for panels and edges", 0.1, |_, _, _, _| 1.0),
        Brush::picture("Speckle", "Loose dots, for dirt and rust", 0.35, |x, y, i, j| {
            let edge = 1.0 - x.hypot(y);
            if edge > 0.0 && grain(i / 2, j / 2, 1) > 0.8 - 0.25 * edge { 1.0 } else { 0.0 }
        }),
        Brush::picture("Chalk", "Broken up, for worn paint", 0.15, |x, y, i, j| {
            let edge = ((1.0 - x.hypot(y)) * 6.0).clamp(0.0, 1.0);
            edge * if grain(i / 3, j, 2) > 0.45 { 0.9 } else { 0.12 }
        }),
        Brush::picture("Scratches", "Thin lines along the stroke, for wear", 0.08, |x, y, _, j| {
            let edge = ((1.0 - x.hypot(y)) * 4.0).clamp(0.0, 1.0);
            edge * if grain(0, j / 2, 3) > 0.82 { 1.0 } else { 0.0 }
        }),
    ]
}

/// Which layer a stroke goes on, worked out from the one that is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum On {
    Pixels(NodeId),
    /// The layer's mask, which it may have to be given first.
    Mask(NodeId),
    /// A layer that is not there yet, over the picked one. It paints the
    /// fourth channel when `fourth`.
    New { fourth: bool },
}

/// What is seen of the picture and picked in it, for [`On::of`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Seen<'a> {
    pub layers: &'a [Arc<Node>],
    pub active: usize,
    /// The lowest layer is the disc's, and is not painted.
    pub disc: bool,
    /// The alpha is a channel of its own.
    pub apart: bool,
    /// The fourth channel is what shows.
    pub fourth: bool,
    /// The picked layer's mask is what is painted.
    pub mask: bool,
}

impl On {
    pub(super) fn of(hold: Hold, seen: &Seen<'_>) -> On {
        let Some(node) = seen.layers.get(seen.active) else { return On::New { fourth: false } };
        if seen.mask && node.mask.is_some() {
            return On::Mask(node.id);
        }
        let wants_fourth = seen.apart && seen.fourth;
        let locked = seen.disc && seen.active == 0;
        // Cutting a hole in the disc's own picture hides that part of it.
        if locked && !seen.apart && (hold == Hold::Eraser || seen.fourth) {
            return On::Mask(node.id);
        }
        let pixels = matches!(node.content, Content::Pixels(_));
        // What is copied from bumps is directions, not how far they stand out.
        let fits = !(node.relief && hold.copies());
        if !locked && pixels && fits && node.fourth == wants_fourth {
            return On::Pixels(node.id);
        }
        // The nearest one over it that does take the paint.
        let over = seen.layers.iter().enumerate().skip(1).rev();
        let mut fits = over.filter(|(_, n)| wants_fourth && n.fourth && matches!(n.content, Content::Pixels(_)));
        fits.next().map_or(On::New { fourth: wants_fourth }, |(_, n)| On::Pixels(n.id))
    }
}

/// Where the copy brush reads: picture `at` of `tag`, and how far from the
/// pointer once a stroke was begun.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    pub tag: String,
    pub image: LayerId,
    pub at: [f32; 2],
    pub off: Option<[f32; 2]>,
}

impl Source {
    /// Where it reads for a pointer at `p`.
    pub(super) fn from(&self, p: [f32; 2]) -> [f32; 2] {
        self.off.map_or(self.at, |off| [0, 1].map(|i| p[i] + off[i]))
    }
}

pub(super) struct Hand {
    pub hold: Hold,
    /// In pixels.
    pub size: f32,
    /// How much one pass puts down, and how soft the edge is, 0 to 1.
    pub flow: f32,
    pub soft: f32,
    pub mix: BlendMode,
    pub across: Across,
    pub brushes: Vec<Brush>,
    pub brush: usize,
    /// The one that paints, and the one behind it.
    pub colours: [[u8; 3]; 2],
    /// The same two while what they paint is greys alone (a glow, bumps),
    /// or while it is not: they are put away for each other.
    pub others: [[u8; 3]; 2],
    pub greys: bool,
    /// How unlike the pixel pressed on the fill still fills, 0 to 1, and
    /// whether only what is joined to it.
    pub unlike: f32,
    pub joined: bool,
    pub from: Option<Source>,
    /// What the stripe tool lays.
    pub banding: Banding,
    /// The mark the Decal tool puts on, and what it says when it is a
    /// number.
    pub decal: Decal,
    pub number: String,
    /// What the text tool writes, and how high, in pixels.
    pub words: String,
    pub letters: f32,
}

impl Default for Hand {
    fn default() -> Self {
        Self {
            hold: Hold::default(),
            size: 36.0,
            flow: 1.0,
            soft: 0.5,
            mix: BlendMode::Normal,
            across: Across::default(),
            brushes: brushes(),
            brush: 0,
            colours: [[0x56, 0x63, 0x4a], [0x1e, 0x1e, 0x1e]],
            others: [[0xff; 3], [0; 3]],
            greys: false,
            unlike: 0.1,
            joined: true,
            from: None,
            banding: Banding::default(),
            decal: Decal::default(),
            number: "7".to_owned(),
            words: "Text".to_owned(),
            letters: 32.0,
        }
    }
}

impl Hand {
    pub(super) fn swap(&mut self) {
        self.colours.swap(0, 1);
    }

    /// Has the two greys in hand, or the two colours: white and black at
    /// first, and then what was chosen last.
    pub(super) fn paints_greys(&mut self, greys: bool) {
        if self.greys != greys {
            self.greys = greys;
            std::mem::swap(&mut self.colours, &mut self.others);
        }
    }

    /// One step wider or narrower, as `]` and `[` go.
    pub(super) fn wider(&mut self, by: i32) {
        let step = (self.size * 0.1).round().max(1.0);
        self.size = (self.size + step * by as f32).round().clamp(SIZES[0], SIZES[1]);
    }

    pub(super) fn softer(&mut self, by: f32) {
        self.soft = ((self.soft + by) * 20.0).round().clamp(0.0, 20.0) / 20.0;
    }

    /// Takes brush `n` of the list, with the edge it is best with.
    pub(super) fn take(&mut self, n: usize) {
        if let Some(brush) = self.brushes.get(n) {
            self.brush = n;
            self.soft = brush.soft.unwrap_or(self.soft);
        }
    }

    /// Whether the soft edge is this brush's to have.
    pub(super) fn has_edge(&self) -> bool {
        self.brushes.get(self.brush).is_none_or(|b| b.tip.is_none())
    }

    pub(super) fn colour(&self) -> [u8; 4] {
        let [r, g, b] = self.colours[0];
        [r, g, b, 255]
    }

    /// How far the smoother reads round each pixel.
    fn reach(&self) -> u32 {
        ((self.size * REACH).round() as u32).clamp(1, 16)
    }

    /// The stroke of the tool in hand on layer `layer` of `doc`. `from` is
    /// where a copy begins to read.
    pub(super) fn paint(&self, doc: &Document, layer: NodeId, target: Target, from: Option<[f32; 2]>) -> Paint {
        let brush = &self.brushes[self.brush.min(self.brushes.len() - 1)];
        let ink = match self.hold {
            Hold::Eraser => Ink::Erase,
            Hold::Copy => from.map_or(Ink::Colour, |at| Ink::Clone { from: CopyFrom::Picture, at }),
            Hold::Smooth => Ink::Soften { from: CopyFrom::Picture, radius: self.reach() },
            _ => Ink::Colour,
        };
        // The lowest layer holds the alpha that is not how clear it is:
        // paint of its colour leaves it.
        let lowest = doc.is_apart() && doc.nodes().first().is_some_and(|n| n.id == layer);
        Paint {
            layer,
            target,
            ink,
            brush: PaintBrush {
                size: self.size,
                hardness: 1.0 - self.soft,
                flow: self.flow,
                spacing: brush.apart,
                roundness: brush.round,
                angle: brush.angle,
                pressure: Pressure { flow: true, ..Pressure::default() },
                colour: self.colour(),
                blend: if self.hold == Hold::Eraser { BlendMode::Normal } else { self.mix },
                channels: if lowest { Channels { a: false, ..Channels::ALL } } else { Channels::ALL },
                across: self.across,
                tip: brush.tip.clone(),
                ..PaintBrush::default()
            },
        }
    }

    pub(super) fn text(&self, at: [f32; 2]) -> Text {
        Text { text: self.words.clone(), at, size: self.letters, colour: self.colour(), align: Align::Left, tracking: 0.0, leading: None }
    }
}

/// A mix by its plain name.
pub(super) fn mix_words(mode: BlendMode) -> &'static str {
    match mode {
        BlendMode::Normal => "Normal",
        BlendMode::Dissolve => "Scattered",
        BlendMode::Darken => "Only darker",
        BlendMode::Multiply => "Darker",
        BlendMode::ColourBurn => "Burn",
        BlendMode::LinearBurn => "Burn evenly",
        BlendMode::DarkerColour => "The darker colour",
        BlendMode::Lighten => "Only lighter",
        BlendMode::Screen => "Lighter",
        BlendMode::ColourDodge => "Dodge",
        BlendMode::LinearDodge => "Add",
        BlendMode::LighterColour => "The lighter colour",
        BlendMode::Overlay => "Overlay",
        BlendMode::SoftLight => "Soft light",
        BlendMode::HardLight => "Hard light",
        BlendMode::VividLight => "Vivid light",
        BlendMode::LinearLight => "Even light",
        BlendMode::PinLight => "Pin light",
        BlendMode::HardMix => "Hard mix",
        BlendMode::Difference => "Difference",
        BlendMode::Exclusion => "Soft difference",
        BlendMode::Hue => "Hue only",
        BlendMode::Saturation => "Saturation only",
        BlendMode::Colour => "Colour only",
        BlendMode::Luminosity => "Light only",
    }
}

#[cfg(test)]
mod tests {
    use bitmap_edit::{Canvas, Change, MaskStart, Place, Sample};

    use super::*;

    fn doc() -> (Document, NodeId, NodeId) {
        let mut d = Document::open("image", Canvas::new(16, 16, [40, 40, 40, 255]).unwrap());
        let base = d.nodes()[0].id;
        let paint = d.add_layer("Paint", Place::Top).unwrap();
        (d, base, paint)
    }

    fn seen(d: &Document, active: usize) -> Seen<'_> {
        Seen { layers: d.nodes(), active, disc: true, apart: d.is_apart(), fourth: false, mask: false }
    }

    #[test]
    fn every_tool_has_a_face_and_a_key_of_its_own() {
        use Hold::{Box as Marquee, Brush, Copy, Decal, Eraser, Fill, Line, Loop, Move, Pick, Smooth, Stripe, Text};
        let all = [Move, Marquee, Loop, Pick, Brush, Eraser, Copy, Fill, Smooth, Stripe, Decal, Text, Line];
        let mut keys: Vec<_> = all.iter().map(|h| h.face()).map(|f| f.key).collect();
        assert!(all.iter().all(|h| h.face().hold == *h));
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all.len());
    }

    #[test]
    fn the_discs_own_picture_is_never_painted() {
        let (mut d, base, paint) = doc();
        assert_eq!(On::of(Hold::Brush, &seen(&d, 1)), On::Pixels(paint));
        assert_eq!(On::of(Hold::Brush, &seen(&d, 0)), On::New { fourth: false });
        assert_eq!(On::of(Hold::Eraser, &seen(&d, 0)), On::Mask(base), "a hole is cut in its mask");
        let own = Seen { disc: false, ..seen(&d, 0) };
        assert_eq!(On::of(Hold::Brush, &own), On::Pixels(base), "one of our own is painted");
        d.add_mask(paint, MaskStart::RevealAll).unwrap();
        assert_eq!(On::of(Hold::Brush, &Seen { mask: true, ..seen(&d, 1) }), On::Mask(paint));
    }

    #[test]
    fn the_fourth_channel_has_layers_of_its_own() {
        let (mut d, base, paint) = doc();
        d.set_apart(true);
        let shine = Seen { fourth: true, ..seen(&d, 1) };
        assert_eq!(On::of(Hold::Brush, &shine), On::New { fourth: true });
        let id = d.add_layer("Shine", Place::Top).unwrap();
        d.set(id, Change::Fourth(true)).unwrap();
        assert_eq!(On::of(Hold::Brush, &Seen { fourth: true, ..seen(&d, 1) }), On::Pixels(id));
        assert_eq!(On::of(Hold::Brush, &seen(&d, 1)), On::Pixels(paint));
        assert_eq!(On::of(Hold::Brush, &seen(&d, 2)), On::New { fourth: false }, "colour does not go on it");
        assert_eq!(On::of(Hold::Eraser, &seen(&d, 0)), On::New { fourth: false }, "its alpha is no hole");
        let hand = Hand::default();
        assert!(!hand.paint(&d, base, Target::Pixels, None).brush.channels.a);
        assert!(hand.paint(&d, paint, Target::Pixels, None).brush.channels.a);
    }

    #[test]
    fn what_is_copied_of_bumps_goes_on_no_relief() {
        let (mut d, _, paint) = doc();
        d.set(paint, Change::Relief(true)).unwrap();
        assert_eq!(On::of(Hold::Brush, &seen(&d, 1)), On::Pixels(paint));
        assert_eq!(On::of(Hold::Eraser, &seen(&d, 1)), On::Pixels(paint));
        for hold in [Hold::Copy, Hold::Smooth] {
            assert_eq!(On::of(hold, &seen(&d, 1)), On::New { fourth: false });
        }
    }

    #[test]
    fn the_colours_wait_while_greys_are_painted() {
        let mut hand = Hand::default();
        let colours = hand.colours;
        hand.paints_greys(true);
        assert_eq!(hand.colours, [[0xff; 3], [0; 3]]);
        hand.swap();
        hand.paints_greys(false);
        hand.paints_greys(false);
        assert_eq!(hand.colours, colours);
        hand.paints_greys(true);
        assert_eq!(hand.colours, [[0; 3], [0xff; 3]], "as they were left");
    }

    #[test]
    fn every_brush_paints_and_paints_the_same_twice() {
        let mut hand = Hand { size: 12.0, ..Hand::default() };
        assert_eq!(hand.brushes.len(), 8);
        for n in 0..hand.brushes.len() {
            hand.take(n);
            let went = || {
                let (mut d, _, paint) = doc();
                let paint = hand.paint(&d, paint, Target::Pixels, None);
                let done = d.stroke(&paint, &[Sample::from([4.0, 8.0]), Sample::from([12.0, 8.0])]).unwrap();
                (done, d.composite())
            };
            let (changed, picture) = went();
            assert!(changed > 4, "{} painted {changed}", hand.brushes[n].name);
            assert_eq!(went().1, picture);
        }
    }

    #[test]
    fn the_keys_step_the_size_and_the_edge() {
        let mut hand = Hand { size: 3.0, soft: 0.95, ..Hand::default() };
        hand.wider(1);
        assert_eq!(hand.size, 4.0);
        hand.size = 200.0;
        hand.wider(-1);
        assert_eq!(hand.size, 180.0);
        hand.size = 1.0;
        hand.wider(-1);
        assert_eq!(hand.size, 1.0);
        hand.softer(0.1);
        assert_eq!(hand.soft, 1.0);
        hand.swap();
        assert_eq!(hand.colour(), [0x1e, 0x1e, 0x1e, 255]);
    }

    #[test]
    fn a_copy_keeps_its_distance_from_the_pointer() {
        let mut from = Source { tag: String::new(), image: LayerId::default(), at: [10.0, 20.0], off: None };
        assert_eq!(from.from([50.0, 50.0]), [10.0, 20.0]);
        from.off = Some([-40.0, -30.0]);
        assert_eq!(from.from([60.0, 55.0]), [20.0, 25.0]);
    }
}
