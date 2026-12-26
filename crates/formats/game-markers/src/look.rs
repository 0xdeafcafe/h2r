//! Colours, straight-alpha opacities and dimensions of the Forge and Studio markers.
//! Lengths are in world units unless expressed as a fraction of a marker.

/// The shared colour set of Forge and Studio (docs/apps/studio/view-gameplay-objects.md,
/// "Colour", decision 4): the Okabe-Ito swatches (Okabe and Ito, "Color
/// Universal Design", 2002), which stay apart for the common colour-vision
/// deficiencies. Every colour in this file is display sRGB, 0 to 1, with
/// straight alpha: a drawer hands it to an sRGB target as it is, or decodes
/// it once with [`to_linear`] for a linear one.
pub mod set {
    pub const ORANGE: [f32; 3] = [0.902, 0.624, 0.0];
    pub const SKY_BLUE: [f32; 3] = [0.337, 0.706, 0.914];
    pub const BLUISH_GREEN: [f32; 3] = [0.0, 0.620, 0.451];
    pub const YELLOW: [f32; 3] = [0.941, 0.894, 0.259];
    pub const BLUE: [f32; 3] = [0.0, 0.447, 0.698];
    pub const VERMILION: [f32; 3] = [0.835, 0.369, 0.0];
    pub const REDDISH_PURPLE: [f32; 3] = [0.8, 0.475, 0.655];
    /// The swatches, in the order above.
    pub const ALL: [[f32; 3]; 7] = [
        ORANGE,
        SKY_BLUE,
        BLUISH_GREEN,
        YELLOW,
        BLUE,
        VERMILION,
        REDDISH_PURPLE,
    ];
}

/// The marker hues as Studio's UI reads them, on its glyphs, kind chips
/// and kind tiles (docs/apps/studio/design-standards.md, "Type glyphs"):
/// each [`set`] hue lifted only where it is under 4.5:1 on a card
/// (display sRGB `#272F3B`), and its soft fill, the hue at 18 % on the
/// canvas (`#1D232D`), pre-mixed. The viewport keeps [`set`] as it is.
/// A hue is a glyph's, never a surface's or a line of text's; only
/// [`BLUE`](ui::BLUE) stays under 4.5:1 on a card (4.4:1), and a glyph
/// needs 3:1.
pub mod ui {
    /// Sound, collision, physics, decals.
    pub const PINK: [f32; 3] = rgb(217, 136, 180);
    pub const PINK_SOFT: [f32; 3] = rgb(63, 53, 69);
    /// Bitmaps and lights.
    pub const YELLOW: [f32; 3] = super::set::YELLOW;
    pub const YELLOW_SOFT: [f32; 3] = rgb(67, 70, 49);
    /// Models, skies, HUD, UI, globals, cinematics.
    pub const SKY: [f32; 3] = super::set::SKY_BLUE;
    pub const SKY_SOFT: [f32; 3] = rgb(39, 61, 79);
    /// Shaders, scenarios, BSPs, devices.
    pub const GREEN: [f32; 3] = rgb(29, 184, 138);
    pub const GREEN_SOFT: [f32; 3] = rgb(29, 62, 62);
    /// Weapons, equipment, animations, game types.
    pub const ORANGE: [f32; 3] = super::set::ORANGE;
    pub const ORANGE_SOFT: [f32; 3] = rgb(65, 57, 37);
    /// Vehicles.
    pub const BLUE: [f32; 3] = rgb(61, 155, 219);
    pub const BLUE_SOFT: [f32; 3] = rgb(35, 57, 76);
    /// Bipeds, characters, effects.
    pub const VERMILION: [f32; 3] = rgb(240, 122, 43);
    pub const VERMILION_SOFT: [f32; 3] = rgb(67, 51, 45);
    /// Scenery, crates, strings, anything unclassified.
    pub const STEEL: [f32; 3] = rgb(201, 209, 220);
    pub const STEEL_SOFT: [f32; 3] = rgb(60, 66, 77);

    const fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
        [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
    }
}

/// A display sRGB colour in linear light, for a drawer that blends in
/// linear light.
pub fn to_linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// The eight teams' stand-ins, in Halo 2's team order (red, blue, yellow,
/// green, purple, orange, brown, pink), for a drawer with no map: the
/// nearest swatch of [`set`] where one is near, ours for brown and pink.
/// The map's own team colours replace them; the pips
/// ([`crate::Marker::pips`]) tell the teams apart without hue.
pub const TEAMS: [[f32; 3]; 8] = [
    set::VERMILION,
    set::BLUE,
    set::YELLOW,
    set::BLUISH_GREEN,
    set::REDDISH_PURPLE,
    set::ORANGE,
    [0.55, 0.36, 0.22],
    [0.98, 0.62, 0.80],
];
/// No team: the blue of Halo 3 Forge's spawn discs and plasma boundaries
/// (decision 6), the sky blue of [`set`].
pub const NEUTRAL: [f32; 3] = set::SKY_BLUE;
/// Scenery and crates: a light grey, outside the set.
pub const SCENERY: [f32; 3] = [0.86, 0.86, 0.86];

/// A teleporter's sending end: amber.
pub const SENDER: [f32; 3] = set::ORANGE;
/// A teleporter's receiving end: the travel blue.
pub const RECEIVER: [f32; 3] = set::SKY_BLUE;
pub const WEAPON: [f32; 3] = set::ORANGE;
pub const VEHICLE: [f32; 3] = set::BLUE;
pub const EQUIPMENT: [f32; 3] = set::ORANGE;
/// A trigger volume: information, the sky blue of the set.
pub const TRIGGER: [f32; 3] = set::SKY_BLUE;
/// Danger: a kill volume, told from a trigger by its hatched faces. Its
/// zone draws muted ([`ZONE_KILL_MUTE`]).
pub const KILL: [f32; 3] = set::VERMILION;
/// A soft boundary (a soft kill or soft ceiling): a warning, the orange
/// of the set.
pub const SOFT: [f32; 3] = set::ORANGE;
/// A BSP switch: a trigger, told from one by the arrow on its top.
pub const BSP_SWITCH: [f32; 3] = set::SKY_BLUE;
/// An invisible barrier (a collision-only surface): a cool neutral
/// grey, outside the set, as [`SCENERY`] is.
pub const BARRIER: [f32; 3] = [0.58, 0.66, 0.74];
/// Where a wave arrives: travel.
pub const DROP: [f32; 3] = set::SKY_BLUE;
pub const COVER: [f32; 3] = set::BLUISH_GREEN;
/// The siege labels.
pub const SIEGE: [f32; 3] = set::REDDISH_PURPLE;
/// Sound scenery and decals.
pub const SOUND: [f32; 3] = set::REDDISH_PURPLE;
/// Machines, doors and controls.
pub const DEVICE: [f32; 3] = set::BLUISH_GREEN;

/// The colour family of a placement (docs/apps/studio/view-gameplay-objects.md,
/// "Colour"): what a hovered model box and a legend take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    /// Player starts: the team's colour, else [`NEUTRAL`].
    Start,
    /// Owned objectives: the team's colour, else [`NEUTRAL`].
    Objective,
    Item,
    Vehicle,
    Device,
    /// Teleporters, lifts and drops.
    Travel,
    Trigger,
    Danger,
    Sound,
    Scenery,
}

impl Family {
    /// The family's own colour: [`NEUTRAL`] for the families whose colour is
    /// their team's.
    pub const fn colour(self) -> [f32; 3] {
        match self {
            Self::Start | Self::Objective => NEUTRAL,
            Self::Item => WEAPON,
            Self::Vehicle => VEHICLE,
            Self::Device => DEVICE,
            Self::Travel => RECEIVER,
            Self::Trigger => TRIGGER,
            Self::Danger => KILL,
            Self::Sound => SOUND,
            Self::Scenery => SCENERY,
        }
    }
}

/// The dark fringe drawn under an expanded (hovered or selected) wire, so
/// it stands off a bright surface: this colour at [`FRINGE_ALPHA`],
/// [`FRINGE_WIDTH`] pixels past each side of the wire. Subtle: a shadow
/// under the outline, not a second dark outline.
pub const FRINGE: [f32; 3] = [0.02, 0.02, 0.03];
pub const FRINGE_ALPHA: f32 = 0.45;
pub const FRINGE_WIDTH: f32 = 1.0;

/// The alpha of a glyph: a filled shape that carries meaning without hue
/// (a spawn's chevron, a pip, an item's start cone). Full alpha marks a
/// face as a glyph. Studio draws resting glyphs in this solid colour.
pub const GLYPH_ALPHA: f32 = 1.0;

/// Team pips (docs/apps/studio/view-gameplay-objects.md, "Colour"): team
/// n draws n + 1 small diamonds in a row across the floor behind the
/// marker, so a team reads without its hue. Half the diamond's width.
pub const PIP: f32 = 0.035;
/// The distance between pip centres.
pub const PIP_STEP: f32 = 0.09;
/// How far behind the marker's body the row of pips lies.
pub const PIP_GAP: f32 = 0.1;

/// A kill volume's hatched top: diagonal lines this alpha, their spacing a
/// half of [`grid_step`] of the top's longer side.
pub const HATCH_ALPHA: f32 = 0.6;

/// The one ring of a spawn disc inside its outer rim (Halo 3 Forge's
/// concentric rings, cut to one so a disc stays a light bullseye), and
/// the faint disc it bounds at the centre.
pub const SPAWN_RING: f32 = 0.1;
/// The filled chevron out of the spawn disc's front: its back corners at
/// this distance from the centre, its notch and its tip further out.
pub const SPAWN_CHEVRON: [f32; 3] = [0.28, 0.32, 0.42];
/// The chevron's half width at its back corners.
pub const SPAWN_CHEVRON_HALF: f32 = 0.11;
/// An initial spawn's plasma rings above the disc: (height, radius),
/// inside the disc's rim.
pub const START_RINGS: [(f32, f32); 3] = [(0.25, 0.21), (0.5, 0.18), (0.75, 0.15)];
/// An initial spawn's light column: its radius.
pub const START_COLUMN: f32 = 0.08;

/// The small start-location cone at an item spawner's home (Halo 3
/// Forge's "little blue cone", about a grenade): radius and height.
pub const START_CONE: [f32; 2] = [0.05, 0.12];

/// The small stake at the centre of a hill, territory or site (Halo 3
/// Forge's ground marker): half its square foot and its height.
pub const STAKE: [f32; 2] = [0.08, 0.4];

/// Half the span of a compact Studio point glyph, or the radius of its item pad.
pub const REST_RADIUS: f32 = 0.12;
/// The floor tick beyond a resting spawn arrow's nose.
pub const REST_FACING_TICK: f32 = 0.08;

pub const RING_SEGMENTS: usize = 32;
/// A pad's radius: under a player's footprint (a player stands 0.7 tall),
/// the size of Sapien's and Forge's small floor markers.
pub const PAD_RADIUS: f32 = 0.22;
/// A spawn disc's radius: a player's footprint.
pub const SPAWN_RADIUS: f32 = 0.25;
/// A round wall's posts stand at every this many points of its outline:
/// four on a 32-point circle, so a zone reads as a shell, not a cage.
pub const ROUND_POST_STEP: usize = 8;
/// Lower end of the short sign stem above the player hologram.
pub const SPAWN_STEM_Z: f32 = 0.76;
pub const DROP_ARROW_TOP: f32 = 1.20;
pub const RIM_INNER_FRACTION: f32 = 0.84;
pub const RIM_EDGE_ALPHA: f32 = 0.72;
pub const RIM_INNER_ALPHA: f32 = 0.08;
pub const WALL_LOW: f32 = 0.30;
pub const WALL_HIGH: f32 = 0.04;
pub const WALL_POST_ALPHA: f32 = 0.22;
/// A volume's floor grid in the edit form.
pub const GRID_ALPHA: f32 = 0.32;
pub const GRID_STEP: f32 = 0.5;
/// At most this many cells across the longer side of a zone.
pub const GRID_MAX_CELLS: usize = 24;
/// Fraction of the reticle length from the back corners to the tip.
pub const CHEVRON_DEPTH: f32 = 0.42;
pub const CHEVRON_HALF_WIDTH: f32 = 0.34;
pub const HELD_ALPHA: f32 = 0.45;

/// An area's floor outline at rest (`area_look`, "Rest"): a hairline,
/// quiet beside the scene, with no faces under it.
pub const AREA_REST_EDGE: f32 = 0.3;
/// A filtered-in area's floor outline: firm, short of the edit form's
/// full line.
pub const AREA_FIRM_EDGE: f32 = 0.85;
/// The glow band inside an area's outline (`area_look::band`): its width
/// in world units and its alpha at the outline, falling to nothing at its
/// inner edge. Narrow when filtered in, wider in the edit form, widest and
/// brightest live in a running game.
pub const AREA_BAND_FILTERED: [f32; 2] = [0.25, 0.2];
pub const AREA_BAND_EDIT: [f32; 2] = [0.4, 0.28];
pub const AREA_BAND_ACTIVE: [f32; 2] = [0.6, 0.45];
/// The most of the radius of the circle with an area's floor its band
/// takes, so a small area keeps an open middle.
pub const AREA_BAND_MAX: f32 = 0.3;
/// A zone's look in each state (`volume_look`, "Zone states"), indexed
/// rest, filtered, hover, selected. The edge outline's alpha.
pub const ZONE_EDGE: [f32; 4] = [0.45, 0.8, 1.0, 1.0];
/// A zone face's alpha at its edges; it falls to nothing a band in, so a
/// face is lit only round its rim and never reads as a solid block.
pub const ZONE_FACE: [f32; 4] = [0.07, 0.1, 0.14, 0.16];
/// How far a face's glow reaches in from its edges, in world units.
pub const ZONE_BAND: [f32; 4] = [0.5, 0.6, 0.8, 0.8];
/// A kill zone's diagonal hatch: the lines' alpha.
pub const ZONE_HATCH: [f32; 4] = [0.1, 0.14, 0.2, 0.2];
/// How far the edges' colour goes toward white: none at rest and
/// filtered, brighter on hover, white when selected.
pub const ZONE_LIFT: [f32; 4] = [0.0, 0.0, 0.35, 1.0];
/// The most of a face's shorter side its glow band takes from each edge,
/// so a thin face keeps a clear middle.
pub const ZONE_BAND_MAX: f32 = 0.3;
/// No zone face is brighter than this, in any state.
pub const ZONE_FACE_MAX: f32 = 0.25;
/// A kill zone's faces, hatch and resting edges draw at this share of the
/// state's alpha: danger, but muted.
pub const ZONE_KILL_MUTE: f32 = 0.8;
/// The hatch's spacing in world units, widened on a large face so the
/// longer side has at most [`ZONE_HATCH_MAX`] lines across it.
pub const ZONE_HATCH_STEP: f32 = 0.5;
pub const ZONE_HATCH_MAX: f32 = 48.0;
/// A zone edge behind the scene (Studio's level view): dashed, each dash
/// [`ZONE_DASH`] pixels of every period, at this share of its alpha.
pub const ZONE_HIDDEN: f32 = 0.35;
/// The hidden edge's dash: (period, dash) in pixels.
pub const ZONE_DASH: [f32; 2] = [8.0, 4.5];
/// An invisible barrier's faces in Studio's collision layer: as faint as
/// a resting zone's rim.
pub const BARRIER_FACE: f32 = 0.07;

/// How bright a hill's retail strip draws (`hill_strip::intensity`) at
/// rest, filtered in and in the edit form (hover and selection); live it
/// is the retail strip, 1. The strip's alpha is scaled by it, and the
/// retail shader scales its colour by that alpha.
pub const HILL_STRIP_REST: f32 = 0.35;
pub const HILL_STRIP_FILTERED: f32 = 0.6;
pub const HILL_STRIP_EDIT: f32 = 0.85;

/// A boundary drawn as in the game (`boundary`), at rest, filtered in, in
/// the edit form and live. The strip's alpha: brighter at rest than
/// [`HILL_STRIP_REST`], since here the material is the marker.
pub const BOUNDARY_STRIP: [f32; 4] = [0.75, 0.85, 0.9, 1.0];
/// A hill's colour with nobody in it, or both sides: the grey `0x002be3b0`
/// gives (`0x004409f4`).
pub const HILL_UNHELD: [f32; 3] = [0.5; 3];
/// The goal ring's colour (`0x00244470`).
pub const GOAL_RING: [f32; 3] = [1.0; 3];
/// The ground edge's alpha.
pub const BOUNDARY_EDGE: [f32; 4] = [0.6, 0.85, 1.0, 1.0];
/// The inner edge of a spawn zone, over the outer one's alpha.
pub const BOUNDARY_INNER: f32 = 0.45;
/// The ground glow's width inside the outline and its alpha there.
pub const BOUNDARY_GLOW: [[f32; 2]; 4] = [[0.45, 0.22], [0.5, 0.28], [0.5, 0.3], [0.6, 0.45]];
/// The alpha of the strip's top in a focused boundary's outline, whose foot
/// is full, and of the hairlines at the heights a selected area reaches.
pub const BOUNDARY_TOP: f32 = 0.4;
pub const BOUNDARY_REACH: f32 = 0.3;
/// How far the glow reaches outside the outline, over its width inside.
pub const BOUNDARY_SPILL: f32 = 0.5;
/// The upright glow's alpha at the ground, drawn where no strip is.
pub const BOUNDARY_WALL: [f32; 4] = [0.22, 0.26, 0.28, 0.34];
/// The same glow made from a strip's own vertices
/// (`hill_strip::glow_colour`): its alpha at the ground over the strip's.
pub const BOUNDARY_WALL_OF_STRIP: f32 = 0.3;

/// Keep square cells on both axes. Small zones have at least four cells on their longer
/// side, and a full-map trigger costs no more lines than a room-sized one.
pub(crate) fn grid_step(long_side: f32) -> f32 {
    GRID_STEP
        .min(long_side / 4.0)
        .max(long_side / GRID_MAX_CELLS as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_size_scales_at_both_ends_of_the_authored_range() {
        assert_eq!(grid_step(0.5), 0.125);
        assert_eq!(grid_step(8.0), GRID_STEP);
        assert_eq!(grid_step(120.0), 5.0);
    }

    #[test]
    fn held_opacity_preserves_rim_and_wall_contrast() {
        for (edge, inner) in [(RIM_EDGE_ALPHA, RIM_INNER_ALPHA), (WALL_LOW, WALL_HIGH)] {
            let held_edge = edge * HELD_ALPHA;
            assert!(inner * HELD_ALPHA > 0.0);
            assert!(held_edge > inner * HELD_ALPHA && held_edge < edge);
            assert!(edge <= 1.0);
        }
    }
}
