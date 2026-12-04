//! Conversion from guest pixel coordinates to the physical raster grid.

/// The renderer's window-coordinate shift for a window `window` pixels across on a
/// target `target` pixels across, in window pixels: `(2 s - 1) / (4 s)`
/// for `s = target / window`, 0 when they are equal.
///
/// At 1x a pixel is sampled at its centre, and D3D-convention geometry puts
/// edges (and a 1:1 copy's texel corners) exactly there, so the tie rules
/// decide. With the shift the `s x s` host pixels of a guest pixel sample
/// it at offsets `(k + 1/4) / s` from its centre, `k = 0..s`: all inside
/// `[0, 1)`, none on the tie. An edge on a guest pixel centre then covers
/// whole blocks, as it covers whole pixels at 1x (top-left rule included),
/// and a 1:1 point-sampled copy reads the texel 1x reads.
pub fn window_shift(window: u32, target: u32) -> f32 {
    if window == 0 || window >= target {
        return 0.0;
    }
    let s = target as f32 / window as f32;
    (2.0 * s - 1.0) / (4.0 * s)
}

/// Independent host / guest raster ratios. Reduced fractions make identical
/// grids compare equal across render targets of different sizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderScale {
    numer: [u32; 2],
    denom: [u32; 2],
}

impl RenderScale {
    pub const ONE: Self = Self { numer: [1; 2], denom: [1; 2] };

    pub fn between(guest: (u32, u32), host: (u32, u32)) -> Option<Self> {
        fn gcd(mut a: u32, mut b: u32) -> u32 {
            while b != 0 { (a, b) = (b, a % b); }
            a
        }
        if [guest.0, guest.1, host.0, host.1].contains(&0) { return None; }
        let (x, y) = (gcd(guest.0, host.0), gcd(guest.1, host.1));
        Some(Self { numer: [host.0 / x, host.1 / y], denom: [guest.0 / x, guest.1 / y] })
    }

    /// Render a 640x480 Xbox frame at this physical output size.
    pub fn for_output(width: u32, height: u32) -> Result<Self, String> {
        Self::between((640, 480), (width, height)).ok_or_else(|| "zero-sized render target".into())
    }

    fn edge(self, pos: u32, axis: usize) -> u32 {
        let den = u64::from(self.denom[axis]);
        let scaled = (u64::from(pos) * u64::from(self.numer[axis]) + den / 2) / den;
        scaled.min(u64::from(u32::MAX)) as u32
    }

    pub fn size(self, width: u32, height: u32) -> (u32, u32) {
        (self.edge(width, 0).max(1), self.edge(height, 1).max(1))
    }

    /// Scale half-open edges independently; adjacent pieces still share
    /// their boundary when a guest coordinate lands between host pixels.
    pub fn rect(self, x: u32, y: u32, w: u32, h: u32) -> [u32; 4] {
        let (left, top) = (self.edge(x, 0), self.edge(y, 1));
        [left, top, self.edge(x.saturating_add(w), 0) - left,
            self.edge(y.saturating_add(h), 1) - top]
    }

    /// This grid drawn at `factor` (0 to 1] of its size on each axis, in
    /// 64ths, and never below the guest's own size (a grid that minifies is
    /// not one a scene replays on, [`Self::replayable`]). A factor of 1 or
    /// more, or one that is not a number, is `self`.
    pub fn scaled_by(self, factor: f32) -> Self {
        fn gcd(mut a: u32, mut b: u32) -> u32 {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        }
        if !(factor > 0.0 && factor < 1.0) {
            return self;
        }
        const STEPS: u32 = 64;
        let n = ((factor * STEPS as f32).round() as u32).clamp(1, STEPS);
        let mut out = self;
        for i in 0..2 {
            let (num, den) = (self.numer[i] * n, self.denom[i] * STEPS);
            let g = gcd(num, den).max(1);
            (out.numer[i], out.denom[i]) = if num < den { (1, 1) } else { (num / g, den / g) };
        }
        out
    }

    pub fn shift(self) -> [f32; 2] {
        std::array::from_fn(|i| window_shift(self.denom[i], self.numer[i]))
    }

    /// Map physical extents back to guest pixels. For a surface this grid
    /// was created from, the inverse is exact.
    pub fn inverse(self) -> Self { Self { denom: self.numer, numer: self.denom } }

    pub fn magnified(self) -> bool {
        (0..2).any(|i| self.numer[i] > self.denom[i])
    }

    pub fn uniform_integer(self) -> Option<u32> {
        (self.denom == [1, 1] && self.numer[0] == self.numer[1]).then_some(self.numer[0])
    }

    /// The grid a `width x height` level drawn at this scale lands on: its
    /// own rounded size over its guest size. A level whose edges round
    /// gets its own reduced ratio; at a whole number it is `self`.
    pub fn level(self, width: u32, height: u32) -> Option<Self> {
        Self::between((width, height), self.size(width, height))
    }

    /// Neither axis minifies or magnifies past `max`: the grids a sealed
    /// scene replays on (docs/rewrites/frame-scene/frame-scene.md, slice 8).
    pub fn replayable(self, max: u32) -> bool {
        (0..2).all(|i| {
            self.denom[i] <= self.numer[i]
                && u64::from(self.numer[i]) <= u64::from(self.denom[i]) * u64::from(max)
        })
    }

    /// The grids a display can have: no axis minifies, no axis magnifies
    /// past `2 * max`, and the pixel count stays within `max * max` times
    /// the guest's. A wide window (5120x1440 is 8x across and 3x down) is
    /// in, where [`Self::replayable`] would refuse its 8x axis.
    pub fn replayable_display(self, max: u32) -> bool {
        let axes = (0..2).all(|i| {
            self.denom[i] <= self.numer[i]
                && u64::from(self.numer[i]) <= 2 * u64::from(self.denom[i]) * u64::from(max)
        });
        let area = u128::from(self.numer[0]) * u128::from(self.numer[1]);
        let guest = u128::from(self.denom[0]) * u128::from(self.denom[1]);
        axes && area <= guest * u128::from(max) * u128::from(max)
    }

    /// Shadow maps are square and follow the nearest integral vertical scale.
    pub fn vertical_rounded(self) -> u32 { self.edge(1, 1).max(1) }
}

impl From<u32> for RenderScale {
    fn from(scale: u32) -> Self { Self { numer: [scale.max(1); 2], denom: [1; 2] } }
}

impl std::fmt::Display for RenderScale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (w, h) = self.size(640, 480);
        write!(f, "{w}x{h}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_round_shared_edges_instead_of_widths() {
        let grid = RenderScale::between((4, 4), (10, 7)).unwrap();
        assert_eq!(grid.rect(0, 0, 1, 1), [0, 0, 3, 2]);
        assert_eq!(grid.rect(1, 1, 1, 1), [3, 2, 2, 2]);
        assert_eq!(grid.rect(2, 2, 2, 2), [5, 4, 5, 3]);
        for (w, h) in [(5120, 2880), (3440, 1440), (1280, 800), (301, 199), (1, 1)] {
            let grid = RenderScale::for_output(w, h).unwrap();
            assert_eq!(grid.rect(0, 0, 640, 480), [0, 0, w, h]);
            assert_eq!(grid.inverse().size(w, h), (640, 480));
        }
    }

    #[test]
    fn a_scaled_grid_is_a_fraction_of_the_size_and_never_under_the_guests() {
        let grid = RenderScale::for_output(1920, 1440).unwrap();
        assert_eq!(grid.size(640, 480), (1920, 1440));
        let half = grid.scaled_by(0.5);
        assert_eq!(half.size(640, 480), (960, 720));
        assert!(half.replayable(8));
        assert_eq!(grid.scaled_by(1.0), grid);
        assert_eq!(grid.scaled_by(2.0), grid);
        assert_eq!(grid.scaled_by(f32::NAN), grid);
        assert_eq!(grid.scaled_by(0.0), grid);
        // Below the guest's own size it stops at the guest's.
        assert_eq!(RenderScale::from(2).scaled_by(0.25), RenderScale::ONE);
    }

    #[test]
    fn a_level_keeps_the_ratio_its_rounded_edges_give_it() {
        for s in 1..=4 {
            assert_eq!(
                RenderScale::from(s).level(640, 480),
                Some(RenderScale::from(s))
            );
            assert_eq!(RenderScale::from(s).level(7, 3), Some(RenderScale::from(s)));
        }
        let grid = RenderScale::for_output(960, 720).unwrap();
        assert_eq!(grid.level(640, 480), Some(grid));
        assert_eq!(grid.level(320, 240), Some(grid));
        // 3 * 3/2 = 4.5 rounds to 5: a level of its own.
        assert_eq!(grid.size(3, 3), (5, 5));
        assert_eq!(grid.level(3, 3), RenderScale::between((3, 3), (5, 5)));
        assert_ne!(grid.level(3, 3), Some(grid));
        assert_eq!(grid.level(0, 3), None);
    }

    #[test]
    fn replayable_grids_magnify_up_to_the_limit() {
        assert!(RenderScale::ONE.replayable(4));
        assert!(RenderScale::from(4).replayable(4));
        assert!(!RenderScale::from(5).replayable(4));
        assert!(RenderScale::for_output(1366, 768).unwrap().replayable(4));
        assert!(RenderScale::for_output(2560, 1440).unwrap().replayable(4));
        assert!(!RenderScale::for_output(320, 240).unwrap().replayable(4));
        assert!(!RenderScale::for_output(1280, 400).unwrap().replayable(4));
        assert!(!RenderScale::for_output(2561, 480).unwrap().replayable(4));
    }

    #[test]
    fn ultrawide_outputs_are_replayable_displays() {
        for (w, h) in [(3440, 1440), (5120, 1440), (3840, 1080), (2560, 1440), (1280, 960)] {
            let grid = RenderScale::for_output(w, h).unwrap();
            assert!(grid.replayable_display(6), "{w}x{h}");
        }
        // 640x480 to 3440x1440 is 43/8 across and 3 down, not a whole scale.
        let wide = RenderScale::for_output(3440, 1440).unwrap();
        assert_eq!(wide.uniform_integer(), None);
        assert_eq!(wide.size(640, 480), (3440, 1440));
        // 5120x1440 is 8x across: past the 6x axis of `replayable`.
        let super_wide = RenderScale::for_output(5120, 1440).unwrap();
        assert!(!super_wide.replayable(6));
        assert_eq!(super_wide.size(640, 480), (5120, 1440));
        assert!(!RenderScale::for_output(320, 240).unwrap().replayable_display(6));
        assert!(!RenderScale::for_output(1280, 400).unwrap().replayable_display(6));
        assert!(!RenderScale::for_output(7680, 4320).unwrap().replayable_display(6));
        assert!(!RenderScale::for_output(8960, 480).unwrap().replayable_display(6));
    }

    #[test]
    fn guest_positions_take_the_half_pixel_shift_of_each_axis() {
        let grid = RenderScale::between((4, 4), (10, 7)).unwrap();
        assert_eq!(grid.shift(), [0.4, 2.5 / 7.0]);
        assert_eq!(RenderScale::between((4, 4), (8, 4)).unwrap().shift(), [0.375, 0.0]);
        assert_eq!(RenderScale::ONE.shift(), [0.0; 2]);
    }
}
