//! The directional damage glow (docs/engine/native-render/ui/native-hud-overlay.md,
//! "The damage glow"): up to four soft round glows, one per recent hit,
//! summed as Halo 3's `chud_directional_damage` pixel shader sums its four
//! slots and capped at 0.3 alpha together. A HUD draws it when its
//! definition holds a bitmap widget of special type [`SPECIAL`] (the walk
//! never lays that widget out, `walk::target_shown`); each hit's values
//! are its damage effect's ([`Flash`]). Pure: the HUD draw
//! (`render_bridge::native_hud::damage_glow`) reads the hits, the effects,
//! the camera and the fade tables and builds the overlay from [`mesh`].
//!
//! The shader (V, `rasterizer\shaders\chud_directional_damage` on the
//! disc's maps; docs/games/h3/notes/2026-12-15-damage-feedback-evidence.md),
//! per slot with centre `c`, radius `r`, colour `rgb`, peak alpha `a` and
//! wash alpha `wash`:
//!
//! ```text
//! x = max(1 - |p - c| / r, 0);   w = (1 - cos(pi x)) / 2
//! alpha = w a + (1 - w) wash;    colour = alpha rgb   (premultiplied)
//! sum the slots; scale the sum so its alpha is at most CAP
//! ```
//!
//! What the shader does not settle is Design, not verified: how a hit's
//! side and its effect's `size`, `inner_scale` and `outer_scale` become a
//! slot's centre, radius and two alphas ([`Glow::of`]).

/// The bitmap special type that makes a HUD draw the glow. Clear of the
/// run from `walk::DEPLETION_METER` and of `walk::DEPLETION_GLOW`.
pub const SPECIAL: u16 = 0x0811;

/// The glows drawn at once: the shader's four slots.
pub const SLOTS: usize = 4;

/// The glows' summed alpha cap (the shader's `c255.x`).
pub const CAP: f32 = 0.3;

/// The grid the overlay is drawn as: the shader's value at each corner,
/// in between as the rasteriser blends it.
pub const COLUMNS: usize = 32;
pub const ROWS: usize = 24;

/// A damage effect's directional flash for one class (shielded or not):
/// its `jpt!`'s Halo 3 extension.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    /// Seconds; 0 or less: no glow.
    pub duration: f32,
    /// The fade's transition function (linear, late, very late, early,
    /// very early, cosine, zero, one).
    pub fade: u16,
    pub size: f32,
    pub inner: f32,
    pub outer: f32,
    /// Float ARGB, alpha first.
    pub colour: [f32; 4],
}

/// One slot, in the view's height units: the origin at the view's
/// centre, x right, y down, the view `aspect` wide and 1 high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub centre: [f32; 2],
    pub radius: f32,
    /// The alpha at the centre and outside the radius.
    pub peak: f32,
    pub wash: f32,
    pub rgb: [f32; 3],
}

/// How strong a flash is `age` seconds in: its fade's transition of the
/// part of its duration left (`shape(fade, x)`, 0 to 1), as Halo 2 fades
/// its screen flash (`0x00154481`: the transition of the ticks left over
/// the duration), 0 once it is over.
pub fn strength(flash: &Flash, age: f32, shape: impl Fn(u16, f32) -> f32) -> f32 {
    if !(flash.duration > 0.0) || !(age >= 0.0) || age >= flash.duration {
        return 0.0;
    }
    shape(flash.fade, 1.0 - age / flash.duration).clamp(0.0, 1.0)
}

/// A HUD's default glow: what a hit draws on a HUD holding the marker
/// when its damage effect carries no directional flash of its own (a
/// weapon of another game, or one whose effect names no damage response).
/// The game whose HUD writes the marker registers it at startup
/// ([`register_default`]; docs/dev/multi-game.md, "Seams"), so the HUD's
/// own game supplies the default for every other game's weapons.
pub trait DefaultGlow: Send + Sync {
    /// Its name, for the agent read (`hud.damage`).
    fn name(&self) -> &'static str;
    /// Whether it answers for a HUD whose marker has special type `special`.
    fn claims(&self, special: u16) -> bool;
    /// The flash for a shielded or an unshielded hit.
    fn flash(&self, shielded: bool) -> Flash;
}

static DEFAULTS: std::sync::RwLock<Vec<Box<dyn DefaultGlow>>> = std::sync::RwLock::new(Vec::new());

/// Registers a HUD game's default glow (the app's startup).
pub fn register_default(glow: Box<dyn DefaultGlow>) {
    DEFAULTS.write().unwrap_or_else(|e| e.into_inner()).push(glow);
}

/// The default flash for a hit on a HUD whose marker has special type
/// `special`, with the name of the default that gave it; `None` when no
/// registered default claims the marker.
pub fn default_for(special: u16, shielded: bool) -> Option<(&'static str, Flash)> {
    DEFAULTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|d| d.claims(special))
        .map(|d| (d.name(), d.flash(shielded)))
}

/// Where a hit's glow sits: the point on the view's edge in the direction
/// the hit came from. `from` is that direction in the camera's axes
/// (right, up, forward); only right and up place it. A hit from straight
/// ahead, behind, above or below (no right or up) sits at the centre.
pub fn centre(from: [f32; 3], aspect: f32) -> [f32; 2] {
    let (x, y) = (from[0], -from[1]);
    let len = (x * x + y * y).sqrt();
    if !(len > 1e-4) {
        return [0.0, 0.0];
    }
    let (dx, dy) = (x / len, y / len);
    let half = [aspect * 0.5, 0.5];
    let reach = |d: f32, h: f32| if d.abs() > 1e-6 { h / d.abs() } else { f32::INFINITY };
    let t = reach(dx, half[0]).min(reach(dy, half[1]));
    [dx * t, dy * t]
}

impl Glow {
    /// The slot a hit makes at strength `strength` ([`strength`]): at
    /// [`centre`], the radius `size` view heights, the peak alpha
    /// `colour.a * inner * strength` and the wash `colour.a * outer *
    /// strength`. Design, not verified: the producer that fills the
    /// shader's slots from `size`, `inner_scale` and `outer_scale` was not
    /// read.
    pub fn of(flash: &Flash, strength: f32, from: [f32; 3], aspect: f32) -> Option<Glow> {
        let a = flash.colour[0] * strength;
        if !(a > 0.0) || !(flash.size > 0.0) {
            return None;
        }
        Some(Glow {
            centre: centre(from, aspect),
            radius: flash.size,
            peak: a * flash.inner,
            wash: a * flash.outer,
            rgb: [flash.colour[1], flash.colour[2], flash.colour[3]],
        })
    }
}

/// The shader's colour at `p` (view height units): premultiplied RGB and
/// alpha, the slots summed and capped at [`CAP`].
pub fn colour_at(p: [f32; 2], glows: &[Glow]) -> [f32; 4] {
    let mut sum = [0.0f32; 4];
    for g in glows.iter().take(SLOTS) {
        if !(g.radius > 0.0) {
            continue;
        }
        let d = ((p[0] - g.centre[0]).powi(2) + (p[1] - g.centre[1]).powi(2)).sqrt();
        let x = (1.0 - d / g.radius).max(0.0);
        let w = (1.0 - (std::f32::consts::PI * x).cos()) * 0.5;
        let alpha = w * g.peak + (1.0 - w) * g.wash;
        for (s, c) in sum.iter_mut().zip(g.rgb) {
            *s += alpha * c;
        }
        sum[3] += alpha;
    }
    if sum[3] > CAP {
        let s = CAP / sum[3];
        sum = sum.map(|v| v * s);
    }
    sum
}

/// [`colour_at`] as a vertex colour for alpha blending: straight RGB and
/// alpha. No alpha: transparent black.
pub fn straight(c: [f32; 4]) -> [f32; 4] {
    if c[3] > 0.0 { [c[0] / c[3], c[1] / c[3], c[2] / c[3], c[3]] } else { [0.0; 4] }
}

/// The glow over the view `rect` (left, top, right, bottom, pixels) as a
/// grid of [`COLUMNS`] by [`ROWS`] cells: each cell's four corners
/// (top left, top right, bottom right, bottom left) as (pixel, straight
/// RGBA). A cell clear at all four corners is left out.
pub fn mesh(rect: [f32; 4], glows: &[Glow]) -> Vec<[([f32; 2], [f32; 4]); 4]> {
    let [left, top, right, bottom] = rect;
    let (w, h) = (right - left, bottom - top);
    if !(w > 0.0 && h > 0.0) || glows.is_empty() {
        return Vec::new();
    }
    let corner = |i: usize, j: usize| {
        let px = [left + w * i as f32 / COLUMNS as f32, top + h * j as f32 / ROWS as f32];
        let p = [(px[0] - left - w * 0.5) / h, (px[1] - top - h * 0.5) / h];
        (px, straight(colour_at(p, glows)))
    };
    let mut row = (0..=COLUMNS).map(|i| corner(i, 0)).collect::<Vec<_>>();
    let mut out = Vec::new();
    for j in 0..ROWS {
        let next = (0..=COLUMNS).map(|i| corner(i, j + 1)).collect::<Vec<_>>();
        for i in 0..COLUMNS {
            let cell = [row[i], row[i + 1], next[i + 1], next[i]];
            if cell.iter().any(|c| c.1[3] > 0.0) {
                out.push(cell);
            }
        }
        row = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `impact_bullet_slow`'s shielded class (V midship `drdf`).
    const BULLET: Flash = Flash { duration: 0.5, fade: 3, size: 0.35, inner: 0.4, outer: 0.05, colour: [0.5, 0.0, 0.5, 0.75] };
    /// `explosion_small`, both classes (V midship `drdf`).
    const EXPLOSION: Flash = Flash { duration: 1.2, fade: 3, size: 0.5, inner: 0.35, outer: 0.1, colour: [1.0, 0.9, 0.0, 0.0] };

    #[test]
    fn a_flash_fades_by_its_transition_and_ends_at_its_duration() {
        let linear = |_: u16, t: f32| t;
        assert_eq!(strength(&BULLET, 0.0, linear), 1.0);
        assert_eq!(strength(&BULLET, 0.25, linear), 0.5);
        assert_eq!(strength(&BULLET, 0.5, linear), 0.0, "over at its duration");
        assert_eq!(strength(&BULLET, -0.1, linear), 0.0);
        assert_eq!(strength(&Flash { duration: 0.0, ..BULLET }, 0.0, linear), 0.0, "no duration, no glow");
    }

    struct Claims(u16);
    impl DefaultGlow for Claims {
        fn name(&self) -> &'static str {
            "test"
        }
        fn claims(&self, special: u16) -> bool {
            special == self.0
        }
        fn flash(&self, shielded: bool) -> Flash {
            if shielded { BULLET } else { EXPLOSION }
        }
    }

    #[test]
    fn a_hit_with_no_flash_of_its_own_takes_the_default_its_huds_marker_claims() {
        register_default(Box::new(Claims(0x7777)));
        assert_eq!(default_for(0x7777, true), Some(("test", BULLET)));
        assert_eq!(default_for(0x7777, false).map(|d| d.1), Some(EXPLOSION));
        assert!(default_for(0x7778, true).is_none(), "a marker nothing claims has no default");
    }

    #[test]
    fn a_glow_sits_on_the_view_edge_on_the_hits_side() {
        let a = 4.0 / 3.0;
        assert_eq!(centre([1.0, 0.0, 0.0], a), [a / 2.0, 0.0], "from the right");
        assert_eq!(centre([0.0, -1.0, 0.3], a), [0.0, 0.5], "from below: the bottom edge (y down)");
        assert_eq!(centre([0.0, 0.0, -1.0], a), [0.0, 0.0], "from straight behind: the centre");
        let c = centre([1.0, 1.0, 0.0], a);
        assert!((c[1] + 0.5).abs() < 1e-6 && (c[0] - 0.5).abs() < 1e-6, "{c:?}: up and right meets the top edge first");
    }

    #[test]
    fn the_slots_sum_as_the_shader_and_cap_at_three_tenths() {
        let g = Glow::of(&BULLET, 1.0, [0.0, -1.0, 0.0], 4.0 / 3.0).unwrap();
        assert_eq!(g.centre, [0.0, 0.5]);
        // At the centre: the peak, 0.5 * 0.4 of the colour.
        let c = colour_at([0.0, 0.5], &[g]);
        assert!((c[3] - 0.2).abs() < 1e-6, "{c:?}");
        assert!((c[1] - 0.1).abs() < 1e-6 && (c[2] - 0.15).abs() < 1e-6 && c[0] == 0.0, "{c:?}: premultiplied blue");
        // Past the radius: the wash.
        let c = colour_at([0.0, -0.5], &[g]);
        assert!((c[3] - 0.025).abs() < 1e-6, "{c:?}");
        // An explosion's peak (0.35) alone is past the cap.
        let e = Glow::of(&EXPLOSION, 1.0, [0.0, -1.0, 0.0], 4.0 / 3.0).unwrap();
        let c = colour_at([0.0, 0.5], &[g, e]);
        assert!((c[3] - CAP).abs() < 1e-6, "{c:?}");
        let s = straight(c);
        assert!(s[0] > 0.0 && s[2] > 0.0, "{s:?}: red and blue together");
        // A fifth slot is not drawn.
        let five = [g; 5];
        assert_eq!(colour_at([0.0, 0.5], &five), colour_at([0.0, 0.5], &five[..4]));
        assert!(Glow::of(&BULLET, 0.0, [1.0, 0.0, 0.0], 1.0).is_none(), "spent");
    }

    #[test]
    fn the_mesh_covers_the_view_with_the_shaders_corners() {
        let g = Glow::of(&BULLET, 1.0, [0.0, -1.0, 0.0], 4.0 / 3.0).unwrap();
        let cells = mesh([0.0, 0.0, 640.0, 480.0], &[g]);
        // The wash is above 0 everywhere: every cell is drawn.
        assert_eq!(cells.len(), COLUMNS * ROWS);
        let bottom_middle = cells.iter().flat_map(|c| c.iter()).find(|(p, _)| *p == [320.0, 480.0]).unwrap();
        assert!((bottom_middle.1[3] - 0.2).abs() < 1e-6, "{bottom_middle:?}: the peak at the bottom edge's middle");
        assert!(mesh([0.0, 0.0, 640.0, 480.0], &[]).is_empty());
    }
}
