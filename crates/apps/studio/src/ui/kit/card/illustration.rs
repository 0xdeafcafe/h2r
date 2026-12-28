//! Original pictures for cards that have no preview. The art has its own
//! palette and a common canvas, like the photographs beside it.

use dear_imgui_rs::Ui;

use crate::theme::{self, Paint};
use crate::ui::kit::icon::{self, Icon};

struct Canvas<'a> {
    draw: &'a Paint,
    origin: [f32; 2],
    scale: f32,
}

fn colour(rgb: u32) -> [f32; 4] {
    let [_, r, g, b] = rgb.to_be_bytes();
    theme::rgb(r, g, b)
}

impl Canvas<'_> {
    fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.origin[0] + x * self.scale, self.origin[1] + y * self.scale]
    }

    fn rect(&self, a: [f32; 2], b: [f32; 2], rgb: u32) {
        self.draw.add_rect(self.at(a), self.at(b), colour(rgb)).filled(true).build();
    }

    fn circle(&self, at: [f32; 2], r: f32, rgb: u32) {
        self.draw.add_circle(self.at(at), r * self.scale, colour(rgb)).filled(true).build();
    }

    fn trace(&self, points: &[[f32; 2]], weight: f32, rgb: u32) {
        let points = points.iter().map(|&p| self.at(p)).collect();
        self.draw.add_polyline(points, colour(rgb)).thickness((weight * self.scale).max(0.75)).build();
    }
}

pub(super) fn draw(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], icon: Icon) {
    let (top, foot) = match icon {
        Icon::Level | Icon::Building => (0x41778f, 0x234338),
        Icon::Sky | Icon::Fog => (0x414d80, 0xa45556),
        Icon::Sound | Icon::Mic => (0x243b57, 0x142436),
        Icon::Film | Icon::Paint | Icon::Picture => (0x4a496d, 0x25273f),
        Icon::Controller | Icon::Headset => (0x274d5a, 0x152c38),
        _ => (0x435972, 0x213045),
    };
    dl.add_rect_down(a, b, colour(top), colour(foot));
    let [w, h] = [b[0] - a[0], b[1] - a[1]];
    let scale = (w / 96.0).min(h / 54.0);
    if scale <= 0.0 {
        return;
    }
    let _clip = dl.clip(a, b);
    let c = Canvas { draw: dl, origin: [a[0] + (w - 96.0 * scale) * 0.5, a[1] + (h - 54.0 * scale) * 0.5], scale };
    match icon {
        Icon::Level | Icon::Building | Icon::Sky | Icon::Fog => landscape(&c, icon),
        Icon::Vehicle | Icon::Weapon => model(&c),
        Icon::Paint | Icon::Picture => colours(&c),
        Icon::Sound | Icon::Mic => audio(&c, icon == Icon::Mic),
        Icon::Film => film(&c),
        Icon::Controller | Icon::Headset => hud(&c),
        Icon::Rules | Icon::Script | Icon::Playlist => rules(&c),
        _ => {
            c.trace(&[[9.0, 20.0], [9.0, 9.0], [20.0, 9.0]], 1.0, 0x91bbd7);
            c.trace(&[[76.0, 45.0], [87.0, 45.0], [87.0, 34.0]], 1.0, 0x91bbd7);
            c.circle([48.0, 27.0], 20.0, 0x202c3e);
            icon::draw_at(ui, icon, c.at([33.0, 12.0]), 30.0 * scale, 1.0);
        }
    }
}

fn landscape(c: &Canvas<'_>, icon: Icon) {
    let sky = matches!(icon, Icon::Sky | Icon::Fog);
    c.circle([68.0, 18.0], 10.0, if sky { 0xffc28a } else { 0xf8dba4 });
    c.trace(
        &[[0.0, 40.0], [18.0, 25.0], [29.0, 27.0], [41.0, 18.0], [58.0, 35.0], [75.0, 30.0], [96.0, 37.0]],
        7.0,
        if sky { 0x4d3e61 } else { 0x376459 },
    );
    c.trace(&[[0.0, 47.0], [24.0, 40.0], [47.0, 45.0], [68.0, 39.0], [96.0, 45.0]], 8.0, if sky { 0x302d49 } else { 0x2a5541 });
    if sky {
        c.trace(&[[6.0, 32.0], [37.0, 32.0], [52.0, 34.0], [86.0, 34.0]], 2.0, 0xd69597);
        c.trace(&[[43.0, 43.0], [67.0, 43.0], [78.0, 41.0], [96.0, 41.0]], 1.5, 0xa5779e);
    } else if icon == Icon::Building {
        c.rect([26.0, 21.0], [67.0, 44.0], 0x735546);
        c.rect([32.0, 18.0], [61.0, 25.0], 0xd9ae85);
        c.rect([21.0, 26.0], [32.0, 44.0], 0xc49970);
        c.rect([41.0, 29.0], [54.0, 44.0], 0x2a3c42);
        c.rect([67.0, 36.0], [76.0, 45.0], 0xd9ae85);
    } else {
        c.trace(&[[45.0, 44.0], [57.0, 44.0], [69.0, 50.0], [95.0, 52.0]], 3.0, 0x80b9ac);
        c.trace(&[[22.0, 36.0], [22.0, 20.0], [34.0, 24.0], [22.0, 28.0]], 2.0, 0xffc279);
    }
}

fn model(c: &Canvas<'_>) {
    c.trace(&[[10.0, 45.0], [85.0, 45.0]], 1.0, 0x70849b);
    c.trace(
        &[[22.0, 35.0], [28.0, 23.0], [42.0, 23.0], [50.0, 15.0], [64.0, 15.0], [75.0, 29.0], [82.0, 29.0], [82.0, 36.0]],
        3.0,
        0xb9dbd2,
    );
    c.rect([18.0, 29.0], [83.0, 39.0], 0x4e9588);
    c.rect([51.0, 20.0], [63.0, 26.0], 0x8dbab2);
    for x in [32.0, 70.0] {
        c.circle([x, 39.0], 8.0, 0x1b2532);
        c.circle([x, 39.0], 3.0, 0xcbdecd);
    }
}

fn colours(c: &Canvas<'_>) {
    for (n, rgb) in [0x73c3b9, 0x83a6df, 0xcc838e, 0xf3b772].into_iter().enumerate() {
        let x = 14.0 + n as f32 * 17.0;
        let y = 12.0 + n as f32 * 3.0;
        c.rect([x, y], [x + 17.0, y + 24.0], rgb);
    }
    c.trace(&[[38.0, 45.0], [76.0, 10.0], [81.0, 8.0]], 3.0, 0xfdf4dc);
}

fn audio(c: &Canvas<'_>, voice: bool) {
    let (left, right) = if voice { (51.0, 89.0) } else { (8.0, 88.0) };
    c.trace(&[[left, 38.0], [right, 38.0]], 1.0, 0x657d96);
    let amplitudes = [2.0, 5.0, 12.0, 7.0, 15.0, 10.0, 7.0, 11.0, 8.0, 5.0, 7.0, 4.0, 5.0, 3.0, 2.0, 1.0];
    for (n, peak) in amplitudes.into_iter().enumerate() {
        let x = left + (right - left) * n as f32 / 15.0;
        c.trace(&[[x, 27.0 - peak], [x, 27.0 + peak * 0.75]], 2.0, if voice { 0xf4af97 } else { 0x78dfd0 });
    }
    if voice {
        c.circle([29.0, 26.0], 19.0, 0xb76578);
        c.trace(
            &[[15.0, 27.0], [23.0, 23.0], [29.0, 24.0], [35.0, 23.0], [43.0, 27.0], [36.0, 32.0], [23.0, 32.0], [15.0, 27.0]],
            2.5,
            0xffccd0,
        );
        c.trace(&[[17.0, 27.0], [41.0, 27.0]], 2.0, 0x522d49);
    }
}

fn film(c: &Canvas<'_>) {
    for (x, rgb) in [(12.0, 0x8fa6e2), (38.0, 0xc88fb3), (64.0, 0xf0ac86)] {
        c.rect([x, 10.0], [x + 20.0, 29.0], rgb);
        c.trace(&[[x + 2.0, 26.0], [x + 8.0, 19.0], [x + 13.0, 23.0], [x + 18.0, 19.0]], 2.0, 0x44496b);
        c.rect([x, 40.0], [x + 24.0, 45.0], rgb);
    }
    c.trace(&[[49.0, 34.0], [49.0, 49.0]], 1.5, 0xfff0ce);
}

fn hud(c: &Canvas<'_>) {
    c.trace(&[[24.0, 12.0], [10.0, 12.0], [10.0, 23.0]], 2.0, 0x8ff7c8);
    c.trace(&[[72.0, 42.0], [86.0, 42.0], [86.0, 31.0]], 2.0, 0x8ff7c8);
    c.draw.add_circle(c.at([48.0, 27.0]), 8.0 * c.scale, colour(0x9ae5dc)).filled(false).thickness(c.scale).build();
    c.circle([48.0, 27.0], 2.0, 0xe7fff1);
    c.rect([58.0, 12.0], [86.0, 16.0], 0x83d5cc);
    c.rect([10.0, 38.0], [31.0, 42.0], 0x83d5cc);
}

fn rules(c: &Canvas<'_>) {
    c.rect([19.0, 8.0], [77.0, 46.0], 0x213248);
    for (y, end, rgb) in [(18.0, 64.0, 0x92d9be), (27.0, 58.0, 0xf4c885), (36.0, 70.0, 0x9fbbee)] {
        c.circle([28.0, y], 2.5, rgb);
        c.rect([36.0, y - 1.0], [end, y + 1.0], rgb);
    }
}
