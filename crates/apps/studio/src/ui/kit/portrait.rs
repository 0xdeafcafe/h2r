//! The hardware the game is built for, drawn: a phone with a tablet, an Apple TV,
//! a headset alone and beside a Mac, and a console, with the mark of who
//! makes each. Coordinates are in a 130 × 75 design space, including the
//! contact shadow. What it stands on has a fill of its own.

use dear_imgui_rs::{DrawListMut, DrawSegmentCount, Ui};

use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{aside, end_at, mid, text, touch};
use crate::theme::{self, DeviceMark, Fonts, illustration_ink as ink};

/// A piece of hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Portrait {
    Mobile,
    Television,
    Headset,
    /// A headset that shows what a Mac sends it.
    Viewer,
    Console,
}

impl Portrait {
    pub(crate) const ALL: [Portrait; 5] = [Portrait::Mobile, Portrait::Television, Portrait::Headset, Portrait::Viewer, Portrait::Console];
}

/// The head over a maker's hardware: its mark and its name. The tooltip
/// says whose mark it is (THIRD_PARTIES.md, "Studio device marks").
pub(crate) fn maker(ui: &Ui, fonts: &Fonts, mark: DeviceMark, words: &str, owner: &str) {
    const MARK: f32 = 18.0;
    let [x, y] = ui.cursor_screen_pos();
    let does = format!("The mark is a trademark of {owner}, from Simple Icons. It implies no endorsement");
    aside(ui, || touch(ui, &format!("##maker-{words}"), [ui.content_region_avail()[0].max(1.0), size::BAND], &Tip::new(words, &does)));
    mark.draw(ui, fonts, [x + space::EDGE, mid(y, size::BAND, MARK)]);
    let at = x + space::EDGE + MARK + space::ICON;
    text(ui, &theme::paint(), at, y, size::BAND, f32::MAX, t::DIM, words);
    end_at(ui, [x, y + size::BAND]);
}

type Point = [f32; 2];
const INK: u32 = 0x07101c;
const WHITE: u32 = 0xf5fbff;
const STEEL: u32 = 0x8ca5b9;

/// Draw it in the middle of `size` about `center`, as large as it fits.
pub(crate) fn draw(ui: &Ui, portrait: Portrait, center: Point, size: Point, selected: bool) {
    let scale = (size[0] / 130.).min(size[1] / 75.);
    if scale <= 0. {
        return;
    }
    let list = ui.get_window_draw_list();
    let art = Art {
        list: &list,
        origin: [center[0] - 65. * scale, center[1] - 37.5 * scale],
        scale,
        light: if selected { 0x78ffda } else { 0x75cee6 },
        rim: if selected { 0xc3ffed } else { 0xb9ccd9 },
    };
    match portrait {
        Portrait::Mobile => art.mobile(),
        Portrait::Television => art.tv(),
        Portrait::Headset => art.headset(),
        Portrait::Viewer => art.viewer(),
        Portrait::Console => art.xbox(),
    }
}

#[derive(Clone, Copy)]
struct Art<'a> {
    list: &'a DrawListMut<'a>,
    origin: Point,
    scale: f32,
    light: u32,
    rim: u32,
}

impl Art<'_> {
    fn at(self, [x, y]: Point) -> Point {
        [self.origin[0] + x * self.scale, self.origin[1] + y * self.scale]
    }

    fn inset(self, origin: Point, scale: f32) -> Self {
        Self { origin: self.at(origin), scale: self.scale * scale, ..self }
    }

    fn rect(self, a: Point, b: Point, radius: f32, color: u32) {
        self.list.add_rect(self.at(a), self.at(b), ink(color)).rounding(radius * self.scale).filled(true).build();
    }

    fn line(self, a: Point, b: Point, width: f32, color: u32) {
        self.list.add_line(self.at(a), self.at(b), ink(color)).thickness(width * self.scale).build();
    }

    fn oval(self, center: Point, rx: f32, ry: f32, color: u32) {
        self.list.add_ellipse_filled(
            self.at(center),
            [rx * self.scale, ry * self.scale],
            ink(color),
            0.,
            DrawSegmentCount::AUTO,
        );
    }

    fn shadow(self, center: Point, width: f32) {
        for (radius, height, alpha) in [(1., 4., 0.18), (0.8, 2.5, 0.32)] {
            self.list.add_ellipse_filled(
                self.at(center),
                [width * radius * self.scale, height * self.scale],
                theme::faded(theme::SHADOW, alpha),
                0.,
                DrawSegmentCount::AUTO,
            );
        }
    }

    fn wash(self, a: Point, b: Point, top: u32, bottom: u32) {
        let (top, bottom) = (ink(top), ink(bottom));
        self.list.add_rect_filled_multicolor(self.at(a), self.at(b), top, top, bottom, bottom);
    }

    /// Closed silhouette, each segment given by two controls and its endpoint.
    fn shape(self, start: Point, curves: &[[f32; 6]], color: u32) {
        self.list.path_line_to(self.at(start));
        for &[a, b, c, d, x, y] in curves {
            self.list.path_bezier_cubic_curve_to(
                self.at([a, b]),
                self.at([c, d]),
                self.at([x, y]),
                DrawSegmentCount::AUTO,
            );
        }
        self.list.path_fill_concave(ink(color));
    }

    // A small landscape shared by the glass displays. Two mountain ridges
    // meet a bright horizon, with the foreground reflected in the water.
    fn display(self, [x, y]: Point, w: f32, h: f32) {
        let p = |u: f32, v: f32| self.at([x + u * w, y + v * h]);
        let quad = |a: Point, b: Point, c: Point, d: Point, color| {
            self.list.add_quad_filled(p(a[0], a[1]), p(b[0], b[1]), p(c[0], c[1]), p(d[0], d[1]), ink(color));
        };
        self.list.add_rect_filled_multicolor(
            p(0., 0.),
            p(1., 0.63),
            ink(0x25397f),
            ink(0x075486),
            ink(self.light),
            ink(0x59b8dc),
        );
        self.oval([x + 0.7 * w, y + 0.39 * h], 0.13 * h.min(w), 0.13 * h.min(w), 0xcafff4);
        self.wash([x, y + 0.62 * h], [x + w, y + h], self.light, 0x154674);
        quad([0., 0.45], [0.2, 0.32], [0.63, 0.63], [0., 0.63], 0x326994);
        quad([0.46, 0.63], [0.89, 0.42], [1., 0.48], [1., 0.63], 0x206184);
        quad([0., 0.53], [0.28, 0.62], [0.57, 0.72], [0., 0.89], 0x173556);
        quad([0.22, 1.], [0.82, 0.75], [1., 0.7], [1., 1.], 0x102749);
        for (u, v, length) in [(0.57, 0.66, 0.22), (0.64, 0.71, 0.1), (0.49, 0.79, 0.12)] {
            self.line([x + u * w, y + v * h], [x + (u + length) * w, y + v * h], 0.7, 0xbafffb);
        }
    }

    fn mobile(self) {
        self.shadow([64., 68.], 52.);
        self.rect([28., 6.], [113., 64.], 6., STEEL);
        self.rect([28., 5.], [113., 62.5], 6., self.rim);
        self.rect([29., 6.], [112., 62.], 5., INK);
        self.display([33., 10.], 75., 48.);
        self.oval([70., 8.], 0.9, 0.9, 0x324b68);
        self.line([60., 60.], [81., 60.], 0.8, STEEL);
        // Polished phone lip, volume rocker, island and home indicator.
        self.rect([15., 20.], [42., 70.], 6., self.rim);
        self.rect([14., 32.], [16., 39.], 1., STEEL);
        self.rect([16., 21.], [41., 69.], 5., INK);
        self.display([18., 24.], 21., 42.);
        self.rect([24., 24.5], [33., 27.], 1.3, INK);
        self.line([24., 64.], [33., 64.], 1., WHITE);
    }

    fn monitor(self) {
        self.rect([55., 46.], [65., 61.], 1., STEEL);
        self.wash([55., 49.], [65., 60.], 0x2a405a, 0xb2c7da);
        self.rect([41., 60.], [79., 63.], 1.5, self.rim);
        self.rect([13., 4.], [107., 54.], 3., STEEL);
        self.rect([14., 5.], [106., 53.], 2., INK);
        self.display([16., 7.], 88., 43.);
        self.line([56., 51.5], [64., 51.5], 0.9, self.light);
    }

    fn tv(self) {
        self.shadow([65., 68.], 54.);
        self.monitor();
        // The puck's top is wider than its front edge.
        self.rect([22., 50.], [68., 69.], 6., 0x070f19);
        self.rect([22., 48.], [68., 63.], 6., 0x667e91);
        self.rect([23., 49.], [67., 63.], 6., 0x283945);
        self.oval([45., 55.], 6., 3.4, 0x15242f);
        self.oval([49., 51.5], 1.5, 0.8, 0x8ba2b2);
        self.line([26., 64.], [62., 64.], 0.8, 0x304457);
        self.oval([61., 66.], 1., 1., self.light);
        // Silver remote with a circular clickpad and inset thumb rocker.
        self.rect([94., 22.], [111., 70.], 4., 0x627a90);
        self.rect([94., 21.], [110., 69.], 4., self.rim);
        self.oval([102., 30.], 6.5, 6.5, INK);
        self.oval([102., 30.], 4.5, 4.5, 0x506477);
        self.oval([102., 30.], 3.6, 3.6, 0x1d2c39);
        for row in 0..4 {
            self.oval([99., 41. + 7. * row as f32], 2.1, 2.1, INK);
        }
        self.oval([105., 41.], 2.1, 2.1, INK);
        self.rect([103., 46.], [107., 61.], 2., INK);
        self.line([104., 49.], [106., 49.], 0.8, WHITE);
        self.line([104., 57.], [106., 57.], 0.8, WHITE);
    }

    fn arc(self, [a, b, c, d]: [Point; 4], width: f32, color: u32) {
        self.list
            .add_bezier_curve(self.at(a), self.at(b), self.at(c), self.at(d), ink(color))
            .thickness(width * self.scale)
            .build();
    }

    fn headset(self) {
        self.shadow([65., 68.], 49.);
        // The fabric band sweeps behind the facial interface.
        let band = [[17., 39.], [18., 1.], [112., 1.], [113., 39.]];
        self.arc(band, 10., 0x849bad);
        self.arc(band, 6., self.rim);
        self.rect([56., 4.], [74., 26.], 4., 0x90a6ba);
        self.rect([58., 4.], [72., 23.], 3., 0xe4edf3);
        self.rect([58., 10.], [72., 14.], 1., STEEL);
        self.rect([20., 17.], [110., 59.], 18., 0x384457);
        self.rect([11., 28.], [119., 48.], 8., STEEL);
        self.rect([11., 28.], [119., 44.], 8., 0xeaf4fa);
        // The visor's lower edge rolls back under the front plate.
        let face = [
            [24., 23., 39., 19., 65., 19.],
            [91., 19., 106., 23., 109., 36.],
            [113., 55., 103., 66., 85., 64.],
            [77., 63., 73., 60., 65., 60.],
            [57., 60., 53., 63., 45., 64.],
            [27., 66., 17., 55., 20.6, 38.],
        ];
        self.inset([0., 3.], 1.).shape([21., 36.], &face, 0x748da4);
        self.shape([21., 36.], &face, 0xd4e3ee);
        self.arc([[23., 36.], [28., 15.], [102., 15.], [107., 36.]], 2., WHITE);
        self.shape(
            [23., 37.],
            &[[28., 16., 102., 16., 107., 37.], [106., 46., 73., 43., 57., 45.], [42., 46., 28., 48., 23., 40.]],
            0xeef6fa,
        );
        for x in [39., 65., 91.] {
            self.rect([x - 5.8, 27.], [x + 5.8, 55.], 6., 0x9fb5c7);
            self.rect([x - 5., 28.], [x + 5., 54.], 5., INK);
            for y in [34., 48.] {
                self.oval([x, y], 3.3, 3.3, 0x283f57);
                self.oval([x, y], 2.3, 2.3, 0x0e203a);
                self.oval([x - 0.9, y - 1.], 1., 1., self.light);
            }
        }
        self.oval([53., 34.], 1.1, 1.1, 0x477489);
        self.line([31., 58.], [38., 60.], 1.5, 0x486278);
        self.line([92., 60.], [99., 58.], 1.5, 0x486278);
    }

    fn viewer(self) {
        self.shadow([47., 54.], 37.);
        self.inset([-4., 1.], 0.84).monitor();
        // Two transmission arcs bridge the monitor and the closer visor.
        self.arc([[97., 10.], [108., 11.], [114., 17.], [115., 26.]], 2.5, self.light);
        self.arc([[97., 17.], [103., 18.], [107., 21.], [108., 27.]], 2.5, self.light);
        self.oval([98., 26.], 2.6, 2.6, self.light);
        self.inset([41., 25.], 0.68).headset();
    }

    fn xbox(self) {
        self.shadow([65., 68.], 49.);
        // Perspective top grille, a silver rim on the lit face and a
        // recessed disc slot down the left edge of the console.
        let quad =
            |a, b, c, d, color| self.list.add_quad_filled(self.at(a), self.at(b), self.at(c), self.at(d), ink(color));
        quad([23., 10.], [60., 4.], [76., 10.], [39., 17.], 0x627988);
        quad([23., 10.], [39., 17.], [39., 69.], [23., 62.], 0x182734);
        quad([39., 17.], [76., 10.], [76., 62.], [39., 69.], 0x32495a);
        self.line([23., 10.], [23., 62.], 1., 0x526c80);
        self.line([39., 17.], [39., 68.], 1., 0x5d7888);
        self.line([39., 17.], [75., 10.], 0.9, self.rim);
        for i in 0..7 {
            for j in 0..4 {
                let x = 28. + i as f32 * 4.8 + j as f32 * 3.5;
                let y = 10.3 - i as f32 * 0.8 + j as f32 * 1.5;
                self.oval([x, y], 1.8, 0.84, if (i + j) % 3 == 0 { 0x132f31 } else { 0x53ec99 });
            }
        }
        self.rect([44., 42.], [46., 61.], 1., INK);
        self.oval([45., 39.], 1., 1., self.light);

        // Sculpted grips, asymmetric thumb sticks, cross and four face buttons.
        self.rect([65., 35.], [78., 41.], 3., 0x72879c);
        self.rect([94., 35.], [107., 41.], 3., 0x72879c);
        let pad = [
            [64., 37., 71., 36., 78., 38.],
            [83., 39., 89., 39., 94., 38.],
            [101., 36., 108., 37., 110., 44.],
            [113., 52., 117., 68., 111., 69.],
            [105., 71., 102., 59., 96., 59.],
            [89., 59., 83., 59., 76., 59.],
            [70., 59., 67., 71., 61., 69.],
            [55., 68., 59., 52., 61.3, 46.],
        ];
        self.inset([0., 2.], 1.).shape([62., 44.], &pad, 0x617a90);
        self.shape([62., 44.], &pad, 0xdceaf1);
        for p in [[71., 46.], [93., 54.]] {
            self.oval(p, 4.6, 4.6, 0xa2b8c8);
            self.oval(p, 3.8, 3.8, INK);
            self.oval([p[0], p[1] - 0.7], 2.6, 2.6, 0x3d5467);
        }
        self.rect([76., 50.], [79., 58.], 0.6, INK);
        self.rect([73.5, 52.5], [81.5, 55.5], 0.6, INK);
        self.oval([86., 43.], 2.6, 2.6, INK);
        self.oval([86., 43.], 1.3, 1.3, self.light);
        for (x, y, c) in [(101., 42., 0xffd772), (105., 46., 0xff735e), (101., 50., 0x5bdd93), (97., 46., 0x44c5ff)] {
            self.oval([x, y], 2., 2., INK);
            self.oval([x, y], 1.1, 1.1, c);
        }
    }
}
