//! What the Pose stage's character stands against (docs/apps/studio/
//! pose-studio.md, "Background"): a studio sweep with the character's
//! contact shadow, a flat colour, a map's sky, a map's level, or nothing (a checker on the stage,
//! alpha 0 in `pose.render`). The game's frame clears to
//! [`Background::clear`]; the stage's backdrop pass
//! (`app::pose_backdrop_gpu`) then draws the background where the frame
//! holds nothing of the character.

use serde_json::{Value, json};

use crate::theme;

/// The kinds the Background card's switch offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A world-unit grid fading into a dark horizon.
    Grid,
    /// A floor curving into a wall, no horizon, the character's contact
    /// shadow on the floor.
    #[default]
    Studio,
    /// One colour.
    Colour,
    /// A map's own sky model, drawn by the game's sky stage around the
    /// character (`app::pose_stage`): the map `PoseStudio::sky` names, else
    /// the character's.
    Sky,
    /// A map's level, drawn by the game's renderer from the stage's camera
    /// carried to a spot of it, the character standing there lit by the
    /// level (`app::pose_level`): the map `PoseStudio::level` names, else
    /// the character's.
    Level,
    /// Nothing: a checker on the stage, alpha 0 in a picture.
    Transparent,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Grid, Kind::Studio, Kind::Colour, Kind::Sky, Kind::Level, Kind::Transparent];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Grid => "grid",
            Kind::Studio => "studio",
            Kind::Colour => "colour",
            Kind::Sky => "sky",
            Kind::Level => "level",
            Kind::Transparent => "transparent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Grid => "Grid",
            Kind::Studio => "Studio",
            Kind::Colour => "Colour",
            Kind::Sky => "Sky",
            Kind::Level => "Level",
            Kind::Transparent => "Transparent",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name || k.label().eq_ignore_ascii_case(name))
    }
}

/// The shared choice for object and effect previews.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    #[default]
    Grid,
    Plain,
    Level,
}

impl Backdrop {
    pub const ALL: [Self; 3] = [Self::Grid, Self::Plain, Self::Level];

    pub fn id(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Plain => "plain",
            Self::Level => "level",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.id().eq_ignore_ascii_case(id))
    }

    pub fn background(self) -> Background {
        match self {
            Self::Grid => Background::grid(),
            Self::Plain => Background::colour(STAGE),
            Self::Level => Background { kind: Kind::Level, ..Background::default() },
        }
    }

    pub fn ini(self) -> String {
        format!("[Studio][Preview]\nBackdrop={}\n\n", self.id())
    }

    pub fn from_ini(ini: &str) -> Self {
        let mut section = false;
        for line in ini.lines().map(str::trim) {
            if line.starts_with('[') {
                section = line == "[Studio][Preview]";
            } else if section && let Some(backdrop) = line.strip_prefix("Backdrop=") {
                return Self::parse(backdrop).unwrap_or_default();
            }
        }
        Self::default()
    }
}

/// The stage's own dark, the Colour kind's first chip and its default.
pub const STAGE: [f32; 3] = [theme::STAGE[0], theme::STAGE[1], theme::STAGE[2]];

/// The Preview shader and Try it map use the same grid. Strengths are
/// shares of the accent added to the dark background in gamma space.
pub(crate) mod grid {
    pub struct Lines {
        pub step: f32,
        pub width: f32,
        pub strength: f32,
    }

    pub const FINE: Lines = Lines { step: 1.0, width: 0.82, strength: 0.19 };
    pub const MAJOR: Lines = Lines { step: 10.0, width: 1.05, strength: 0.28 };
    pub const FLOOR: f32 = 0.023;
    pub const GLOW: f32 = 0.065;
    pub const FALLOFF: f32 = 11.0;
}

/// The Colour kind's chips: a name, its label and its colour (gamma
/// space), each plainly unlike the others (a black would read as the
/// stage's dark; the swatch picks one).
pub const CHIPS: [(&str, &str, [f32; 3]); 5] = [
    ("stage", "Stage dark", STAGE),
    ("grey", "Mid grey", [0.5, 0.5, 0.5]),
    ("white", "White", [1.0, 1.0, 1.0]),
    ("green", "Chroma green", [0.0, 0.69, 0.25]),
    ("blue", "Chroma blue", [0.0, 0.28, 0.73]),
];

/// The Studio kind's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    /// The floor's colour, where the sweep is level.
    pub floor: [f32; 3],
    /// The backdrop's colour, where the sweep stands up behind.
    pub wall: [f32; 3],
    /// Off: the backdrop's colour alone, no floor and no shadow.
    pub floor_shown: bool,
    /// How dark the contact shadow is at its middle, 0 to 1.
    pub shadow: f32,
}

impl Default for Sweep {
    fn default() -> Self {
        Sweep { floor: [0.34, 0.35, 0.37], wall: [0.13, 0.14, 0.16], floor_shown: true, shadow: 0.6 }
    }
}

/// The stage's background: its kind and every kind's settings, so a
/// switch back finds them as they were.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Background {
    pub kind: Kind,
    /// The Colour kind's colour.
    pub colour: [f32; 3],
    pub sweep: Sweep,
    /// The Sky kind's turn: degrees about up added to the camera's way
    /// for the sky's own view, -180 to 180; `None` the way that sees most
    /// of the sky (`HostSky::best_yaw`).
    pub sky_turn: Option<f32>,
    /// The Level kind's facing: degrees about up the character faces in
    /// the level, -180 to 180; `None` the spot's own.
    pub level_facing: Option<f32>,
    /// Under the Level kind the character takes the level's light under
    /// its spot (`Rig::level`); off, the page's own rig.
    pub level_light: bool,
}

impl Default for Background {
    fn default() -> Self {
        Background { kind: Kind::Studio, colour: STAGE, sweep: Sweep::default(), sky_turn: None, level_facing: None, level_light: true }
    }
}

impl Background {
    /// A flat colour.
    pub fn colour(colour: [f32; 3]) -> Self {
        Background { kind: Kind::Colour, colour, ..Default::default() }
    }

    /// The preview grid's dark and line colour come from the component theme.
    pub fn grid() -> Self {
        Self { kind: Kind::Grid, ..Self::default() }
    }

    pub(crate) fn grid_colours() -> Sweep {
        let [r, g, b, _] = theme::ACCENT_BRIGHT;
        let [x, y, z, _] = theme::ACCENT_SOFT;
        Sweep { floor: [r, g, b], wall: [x * 0.30, y * 0.30, z * 0.30], floor_shown: true, shadow: 0.7 }
    }

    /// The colour the game's frame clears to, gamma space: the Colour
    /// kind's colour, the sweep's backdrop, and the stage's own under a sky
    /// (where it leaves a gap) and the checker.
    pub fn clear(&self) -> [f32; 3] {
        match self.kind {
            Kind::Colour => self.colour,
            Kind::Grid => Self::grid_colours().wall,
            Kind::Studio => self.sweep.wall,
            Kind::Sky | Kind::Level | Kind::Transparent => STAGE,
        }
    }

    /// [`Self::clear`] in the preview's terms.
    pub fn clear_f64(&self) -> [f64; 3] {
        self.clear().map(f64::from)
    }

    /// The chip the Colour kind's colour is, by name.
    pub fn chip(&self) -> Option<&'static str> {
        CHIPS.iter().find(|c| c.2 == self.colour).map(|c| c.0)
    }

    /// Every value in its range.
    pub fn clamped(mut self) -> Self {
        let unit = |c: [f32; 3]| c.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
        self.colour = unit(self.colour);
        self.sweep.floor = unit(self.sweep.floor);
        self.sweep.wall = unit(self.sweep.wall);
        self.sweep.shadow = if self.sweep.shadow.is_finite() { self.sweep.shadow.clamp(0.0, 1.0) } else { 0.0 };
        self.sky_turn = self.sky_turn.filter(|t| t.is_finite()).map(|t| (t + 180.0).rem_euclid(360.0) - 180.0);
        self.level_facing = self.level_facing.filter(|t| t.is_finite()).map(|t| (t + 180.0).rem_euclid(360.0) - 180.0);
        self
    }

    /// As `pose.background` and `pose.get` answer it.
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind.name(),
            "colour": self.colour,
            "chip": self.chip(),
            "floor": self.sweep.floor,
            "wall": self.sweep.wall,
            "floor_shown": self.sweep.floor_shown,
            "shadow": self.sweep.shadow,
            "sky_turn": self.sky_turn,
            "level_facing": self.level_facing,
            "level_light": self.level_light,
        })
    }
}

/// A picture with a transparent background from two frames of the same
/// draw, one cleared black (`black`) and one white (`white`), RGBA: a
/// pixel's alpha is one less how much of the clear shows through it (the
/// most any channel moved, against how far the clear itself moved: the
/// pixels where it moved most, which the frame's post may have taken off
/// pure black and white), its colour what it holds over black less the
/// clear's share, undone by that alpha. A translucent part (a visor) keeps
/// its share.
pub fn matte(black: &[u8], white: &[u8]) -> Vec<u8> {
    let pairs = || black.chunks_exact(4).zip(white.chunks_exact(4));
    // Per channel, the clear over black and over white: the pixel where
    // the two frames are furthest apart.
    let mut clear = [(0u8, 255u8); 3];
    let mut far = [0u8; 3];
    for (b, w) in pairs() {
        for k in 0..3 {
            let d = w[k].saturating_sub(b[k]);
            if d > far[k] {
                far[k] = d;
                clear[k] = (b[k], w[k]);
            }
        }
    }
    let mut out = Vec::with_capacity(black.len());
    for (b, w) in pairs() {
        let through = (0..3)
            .map(|k| f32::from(w[k].saturating_sub(b[k])) / f32::from(far[k].max(1)))
            .fold(0.0f32, f32::max)
            .min(1.0);
        let alpha = 1.0 - through;
        if alpha <= 0.5 / 255.0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for k in 0..3 {
            let held = f32::from(b[k]) - f32::from(clear[k].0) * through;
            out.push((held / alpha).round().clamp(0.0, 255.0) as u8);
        }
        out.push((alpha * 255.0).round() as u8);
    }
    out
}

/// The maps whose skies the Sky kind offers (`maps`: each file name and
/// title, `App::pose_sky_maps`), a group per kind of map (Campaign: a name
/// led by its mission's number; Multiplayer; Other: the main menu), each
/// in the source's order, those whose words all match `query` in the
/// title or the file name (any case); the shared resource maps, which
/// have no scenario, left out. Empty groups are left out too.
pub fn sky_groups<'a>(maps: &'a [(String, String)], query: &str) -> Vec<(&'static str, Vec<(&'a str, &'a str)>)> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut groups: Vec<(&'static str, Vec<(&'a str, &'a str)>)> = vec![("Campaign", Vec::new()), ("Multiplayer", Vec::new()), ("Other", Vec::new())];
    for (stem, title) in maps {
        let lower = stem.to_lowercase();
        let hay = format!("{lower} {}", title.to_lowercase());
        if lower.contains("shared") || !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let group = if lower.starts_with(|c: char| c.is_ascii_digit()) {
            0
        } else if lower == "mainmenu" {
            2
        } else {
            1
        };
        groups[group].1.push((stem.as_str(), title.as_str()));
    }
    groups.retain(|g| !g.1.is_empty());
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backdrop_survives_settings_round_trips() {
        for backdrop in Backdrop::ALL {
            let ini = format!("[Window][Tags]\nBackdrop=other\n{}[Studio][Layout]\nBackdrop=other", backdrop.ini());
            assert_eq!(Backdrop::from_ini(&ini), backdrop);
            assert_eq!(Backdrop::parse(backdrop.id()), Some(backdrop));
        }
        assert_eq!(Backdrop::from_ini("[Studio][Preview]\nBackdrop=obsolete"), Backdrop::Grid);
        assert_eq!(Backdrop::from_ini("[Studio][Tags]\nBackdrop=plain"), Backdrop::Grid);
    }

    #[test]
    fn kinds_parse_by_name_or_label_and_the_clear_follows_the_kind() {
        assert_eq!(Kind::parse("transparent"), Some(Kind::Transparent));
        assert_eq!(Kind::parse("Colour"), Some(Kind::Colour));
        assert_eq!(Kind::parse("Sky"), Some(Kind::Sky));
        assert_eq!(Kind::parse("Level"), Some(Kind::Level));
        assert_eq!(Kind::parse("space"), None);
        assert_eq!(Background { kind: Kind::Level, level_facing: Some(270.0), ..Background::default() }.clamped().level_facing, Some(-90.0));
        let b = Background::default();
        assert_eq!(b.kind, Kind::Studio);
        assert_eq!(b.clear(), b.sweep.wall);
        let c = Background::colour(CHIPS[3].2);
        assert_eq!((c.clear(), c.chip()), (CHIPS[3].2, Some("green")));
        let wild = Background { colour: [2.0, -1.0, f32::NAN], sweep: Sweep { shadow: 3.0, ..Sweep::default() }, ..b }.clamped();
        assert_eq!((wild.colour, wild.sweep.shadow), ([1.0, 0.0, 0.0], 1.0));
    }

    #[test]
    fn the_matte_keeps_opaque_pixels_clears_the_background_and_halves_a_half_glass() {
        // An opaque olive pixel, the background, and a 50% grey glass.
        let black = [100, 120, 60, 255, 0, 0, 0, 255, 64, 64, 64, 255];
        let white = [100, 120, 60, 255, 255, 255, 255, 255, 192, 192, 192, 255];
        let m = matte(&black, &white);
        assert_eq!(&m[0..4], &[100, 120, 60, 255]);
        assert_eq!(&m[4..8], &[0, 0, 0, 0]);
        assert_eq!(m[11], 127, "{:?}", &m[8..12]);
        assert!(m[8].abs_diff(128) <= 1, "the glass's own colour: {:?}", &m[8..12]);
    }

    #[test]
    fn the_skies_group_campaign_multiplayer_and_the_menu_and_leave_the_shared_maps_out() {
        let maps: Vec<(String, String)> = [
            ("mainmenu", "Main menu"),
            ("shared", "Shared"),
            ("single_player_shared", "Single-player shared"),
            ("01a_tutorial", "The Armory"),
            ("lockout", "Lockout"),
            ("03a_oldmombasa", "Outskirts"),
            ("ascension", "Ascension"),
        ]
        .map(|(s, t)| (s.to_owned(), t.to_owned()))
        .to_vec();
        let stems = |g: Vec<(&'static str, Vec<(&str, &str)>)>| g.into_iter().map(|(n, m)| (n, m.into_iter().map(|(s, _)| s.to_owned()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let g = sky_groups(&maps, "");
        assert_eq!(g[0].1[0], ("01a_tutorial", "The Armory"), "each with its title");
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(stems(g), vec![("Campaign", own(&["01a_tutorial", "03a_oldmombasa"])), ("Multiplayer", own(&["lockout", "ascension"])), ("Other", own(&["mainmenu"]))]);
        assert_eq!(stems(sky_groups(&maps, "MOMBASA")), vec![("Campaign", own(&["03a_oldmombasa"]))], "by the file name");
        assert_eq!(stems(sky_groups(&maps, "outskirts")), vec![("Campaign", own(&["03a_oldmombasa"]))], "by the title");
        assert!(sky_groups(&maps, "nowhere").is_empty());
    }

    #[test]
    fn the_matte_measures_the_clear_as_the_frame_left_it() {
        // The post took the clear to 4 over black and 250 over white: the
        // background is still alpha 0 and the opaque pixel still opaque.
        let black = [100, 120, 60, 255, 4, 4, 4, 255];
        let white = [100, 120, 60, 255, 250, 250, 250, 255];
        let m = matte(&black, &white);
        assert_eq!(&m[0..4], &[100, 120, 60, 255]);
        assert_eq!(&m[4..8], &[0, 0, 0, 0]);
    }
}
