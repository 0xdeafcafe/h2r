//! CE small props, traced from the original four-item concept in sheet
//! coordinates. Studio reference.brief, Jiralhanae and Covenant weapons,
//! no approved cards. Digest a9cee139baefef2c6bf978f6b47c9b01513e58ff06015ced8fe6cdebc968860c
//! Index e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855.

use super::{Face, Paint, Paint::*};

// A station joins two points on the outline. Its last number is the
// half-width perpendicular to the sheet. Turning the station makes the
// inside and outside of a bend travel different distances.
type Station = [i16; 5];
type Section = [[i16; 2]];
const ROUND: &[[i16; 2]; 8] = &[
    [-100, 0],
    [-71, 71],
    [0, 100],
    [71, 71],
    [100, 0],
    [71, -71],
    [0, -100],
    [-71, -71],
];
const PLATE: &Section = &[
    [-100, 0],
    [-88, 72],
    [-56, 100],
    [52, 93],
    [100, 58],
    [100, -58],
    [52, -93],
    [-56, -100],
    [-88, -72],
];
const GRIP: &Section = &[
    [-100, 0],
    [-74, 78],
    [0, 92],
    [67, 84],
    [100, 0],
    [67, -84],
    [0, -92],
    [-74, -78],
];
const RIDGE: &Section = &[
    [-100, 0],
    [-42, 100],
    [72, 80],
    [100, 0],
    [72, -80],
    [-42, -100],
];
const KEEL: &Section = &[
    [-100, 0],
    [-48, 89],
    [18, 100],
    [100, 0],
    [18, -100],
    [-48, -89],
];

fn loft(
    out: &mut Vec<Face>,
    section: &Section,
    center: i16,
    path: &[Station],
    finish: impl Fn(usize, usize) -> Paint,
) {
    let n = section.len();
    let ring = |[x, y, u, v, r]: Station| {
        section
            .iter()
            .map(|&[t, d]| {
                let a = f32::from(t + 100) / 200.;
                [
                    f32::from(x) + a * f32::from(u - x),
                    f32::from(y) + a * f32::from(v - y),
                    f32::from(center) + f32::from(d) * f32::from(r) / 100.,
                ]
            })
            .collect::<Vec<_>>()
    };
    let mut prev = ring(path[0]);
    for i in 1..n - 1 {
        out.push(Face {
            p: [prev[0], prev[i], prev[i + 1]],
            paint: finish(0, 0),
        });
    }
    for (band, &station) in path[1..].iter().enumerate() {
        let next = ring(station);
        for i in 0..n {
            let j = (i + 1) % n;
            let side = i.min(n - i - 1);
            out.push(Face {
                p: [prev[i], next[i], next[j]],
                paint: finish(band, side),
            });
            out.push(Face {
                p: [prev[i], next[j], prev[j]],
                paint: finish(band, side),
            });
        }
        prev = next;
    }
    for i in 1..n - 1 {
        out.push(Face {
            p: [prev[0], prev[i + 1], prev[i]],
            paint: finish(path.len() - 2, 0),
        });
    }
}

// Both lenses have their own recessed dark surround. Keep the front
// crystal shallow so the warm dot is also legible almost edge-on.
fn eyes(out: &mut Vec<Face>) {
    for side in [-1., 1.] {
        let ring = |rx: f32, ry: f32, z: f32| {
            ROUND.map(|[a, b]| {
                let x = f32::from(a) * rx / 100.;
                [
                    582. + x,
                    69. - f32::from(b) * ry / 100. - 0.19 * x,
                    (z - 0.27 * x) * side,
                ]
            })
        };
        let mut add = |mut p: [[f32; 3]; 3], paint| {
            if side < 0. {
                p.swap(1, 2);
            }
            out.push(Face { p, paint });
        };
        let mut prev = ring(17., 10., 9.);
        for i in 1..7 {
            add([prev[0], prev[i + 1], prev[i]], Obsidian);
        }
        for (layer, next) in [ring(21., 13., 36.), ring(13., 8., 39.), ring(9., 5., 42.)]
            .into_iter()
            .enumerate()
        {
            for i in 0..8 {
                let j = (i + 1) % 8;
                let paint = || match layer {
                    0 => Iron,
                    1 => Obsidian,
                    _ => Gold,
                };
                add([prev[i], prev[j], next[j]], paint());
                add([prev[i], next[j], next[i]], paint());
            }
            prev = next;
        }
        for i in 1..7 {
            add([prev[0], prev[i], prev[i + 1]], Amber);
        }
    }
}

pub(super) fn pistol() -> Vec<Face> {
    let mut f = Vec::new();
    // The rear loop transitions from a wide neck to a narrow hook.
    loft(
        &mut f,
        GRIP,
        0,
        &[
            [489, 85, 537, 185, 31],
            [533, 58, 562, 188, 41],
            [569, 52, 566, 145, 40],
            [614, 57, 581, 122, 35],
            [648, 69, 605, 115, 33],
            [673, 82, 624, 121, 29],
            [686, 105, 633, 133, 26],
            [690, 123, 637, 150, 25],
            [682, 166, 633, 171, 24],
            [674, 194, 626, 188, 23],
            [661, 211, 614, 198, 22],
            [634, 227, 598, 211, 19],
            [614, 233, 595, 216, 14],
            [604, 231, 599, 222, 9],
        ],
        |band, side| match (band, side) {
            (0..=2, _) | (_, 3) => Obsidian,
            (3..=5, 0) => Violet,
            (_, 0 | 1) => Iron,
            _ => Grip,
        },
    );
    // The glow pinches in the middle of the open bite.
    loft(
        &mut f,
        KEEL,
        0,
        &[
            [524, 92, 408, 100, 14],
            [523, 112, 419, 114, 30],
            [515, 134, 434, 136, 36],
            [511, 152, 420, 159, 29],
            [510, 166, 410, 173, 14],
        ],
        |band, side| match (band, side) {
            (0 | 3, _) | (_, 0) => Gold,
            _ => Amber,
        },
    );
    // A swept ridge along the crown breaks into two short crests.
    loft(
        &mut f,
        PLATE,
        0,
        &[
            [329, 106, 327, 109, 5],
            [346, 83, 354, 112, 24],
            [389, 57, 392, 116, 43],
            [440, 40, 436, 114, 55],
            [478, 32, 478, 119, 61],
            [522, 27, 510, 136, 62],
            [558, 29, 546, 133, 56],
            [584, 42, 566, 93, 43],
            [615, 56, 601, 80, 26],
        ],
        |band, side| match (band, side) {
            (_, 4) | (5..=6, 3) => Obsidian,
            (7, 3) => Obsidian,
            _ => Claret,
        },
    );
    loft(
        &mut f,
        GRIP,
        0,
        &[
            [340, 170, 339, 173, 6],
            [377, 163, 352, 199, 28],
            [415, 158, 378, 217, 46],
            [460, 154, 406, 230, 55],
            [489, 144, 450, 232, 59],
            [507, 135, 492, 231, 58],
            [539, 136, 516, 228, 48],
            [552, 152, 542, 210, 34],
            [559, 176, 557, 192, 22],
        ],
        |band, side| match (band, side) {
            (6..=7, 0) => Obsidian,
            _ => Claret,
        },
    );
    for side in [-1, 1] {
        // Long cut line over the upper lip, carried around both cheeks.
        loft(
            &mut f,
            RIDGE,
            side * 37,
            &[
                [380, 83, 380, 88, 3],
                [436, 60, 440, 75, 21],
                [476, 40, 489, 60, 28],
                [509, 33, 517, 50, 18],
            ],
            |_, facet| if facet == 2 { Obsidian } else { Claret },
        );
        loft(
            &mut f,
            RIDGE,
            side * 39,
            &[
                [468, 70, 476, 79, 27],
                [511, 43, 519, 60, 27],
                [541, 36, 544, 51, 9],
            ],
            |_, facet| if facet == 2 { Obsidian } else { Claret },
        );
    }
    eyes(&mut f);
    f
}

pub(super) fn spiker() -> Vec<Face> {
    let mut f = Vec::new();
    // Separate leading teeth, inset into a dark faceted boss.
    loft(
        &mut f,
        ROUND,
        0,
        &[
            [349, 355, 350, 407, 30],
            [365, 336, 365, 430, 47],
            [401, 335, 401, 435, 50],
            [477, 344, 469, 431, 41],
        ],
        |band, side| {
            if band == 0 && side < 2 {
                Iron
            } else {
                Obsidian
            }
        },
    );
    for y in [353, 392] {
        loft(
            &mut f,
            RIDGE,
            0,
            &[
                [274, y - 7, 273, y + 7, 11],
                [333, y - 19, 333, y + 13, 22],
                [363, y - 26, 363, y + 19, 27],
                [380, y - 23, 380, y + 17, 25],
            ],
            |_, side| if side == 2 { Obsidian } else { Claret },
        );
    }

    // Folded lower shell. The shelf at the back follows the underside
    // of the barrel-shaped accent, leaving daylight round the handle.
    loft(
        &mut f,
        PLATE,
        0,
        &[
            [410, 357, 450, 434, 35],
            [466, 329, 474, 468, 55],
            [534, 311, 492, 487, 65],
            [569, 306, 555, 487, 62],
            [592, 369, 608, 485, 58],
            [642, 370, 662, 415, 44],
            [762, 367, 773, 399, 40],
            [805, 371, 811, 382, 29],
        ],
        |band, side| match (band, side) {
            (_, 4) | (5..=6, 3) => Obsidian,
            (4..=6, 0) => Obsidian,
            _ => Claret,
        },
    );

    // Rounded bands in an open pocket. The little steps on each band
    // catch the top light from the side and the player's view.
    loft(
        &mut f,
        ROUND,
        0,
        &[
            [578, 315, 578, 371, 30],
            [602, 308, 602, 379, 43],
            [614, 310, 614, 377, 48],
            [630, 310, 630, 377, 48],
            [649, 310, 649, 377, 48],
            [679, 309, 679, 377, 48],
            [698, 309, 698, 377, 48],
            [711, 309, 711, 377, 48],
            [735, 315, 735, 372, 34],
        ],
        |band, _| match band {
            2 | 4 | 6 => Iron,
            3 | 5 => Claret,
            _ => Obsidian,
        },
    );
    loft(
        &mut f,
        RIDGE,
        0,
        &[
            [550, 292, 553, 325, 45],
            [604, 285, 611, 321, 58],
            [710, 286, 705, 319, 55],
            [763, 326, 723, 340, 54],
            [781, 336, 729, 372, 51],
            [811, 377, 763, 387, 43],
        ],
        |_, side| if side == 2 { Obsidian } else { Iron },
    );
    loft(
        &mut f,
        PLATE,
        0,
        &[
            [357, 328, 362, 360, 43],
            [367, 321, 374, 362, 52],
            [411, 315, 405, 363, 56],
            [422, 313, 416, 396, 60],
            [506, 300, 510, 384, 66],
            [554, 292, 546, 329, 60],
            [603, 285, 599, 322, 51],
        ],
        |_, side| match side {
            0 | 1 => Violet,
            4 => Obsidian,
            _ => Iron,
        },
    );
    loft(
        &mut f,
        GRIP,
        0,
        &[
            [799, 371, 714, 397, 37],
            [816, 395, 750, 410, 35],
            [812, 411, 761, 419, 32],
            [837, 477, 771, 456, 34],
            [780, 518, 753, 481, 29],
            [725, 521, 716, 498, 21],
            [718, 520, 711, 504, 13],
        ],
        |_, side| match side {
            0 | 1 => Iron,
            3 => Obsidian,
            _ => Grip,
        },
    );

    // Small amber spurs rising directly out of the folded upper shell.
    for [x, y] in [[514, 279], [593, 271]] {
        loft(
            &mut f,
            RIDGE,
            0,
            &[
                [x - 37, y + 28, x - 31, y + 37, 10],
                [x, y, x + 7, y + 33, 28],
                [x + 40, y + 18, x + 39, y + 28, 9],
            ],
            |band, side| match (band, side) {
                (1, _) => Claret,
                (_, 0 | 2) => Gold,
                _ => Amber,
            },
        );
    }

    // The two tusks sweep forward on either side of the shell, with
    // the far one mounted higher, as in the silhouette study.
    for [z, dy, dx] in [[-33, 0, 0], [34, 32, 19]] {
        loft(
            &mut f,
            KEEL,
            z,
            &[
                [224 + dx, 423 + dy, 223 + dx, 425 + dy, 1],
                [261 + dx, 433 + dy, 250 + dx, 449 + dy, 8],
                [301 + dx, 439 + dy, 291 + dx, 467 + dy, 13],
                [363 + dx, 440 + dy, 354 + dx, 479 + dy, 18],
                [406 + dx, 433 + dy, 415 + dx, 476 + dy, 20],
                [452 + dx, 420 + dy, 470 + dx, 466 + dy, 22],
                [502 + dx, 403 + dy, 522 + dx, 450 + dy, 24],
            ],
            |_, side| match side {
                0 => Edge,
                1 => Steel,
                _ => Iron,
            },
        );
    }
    f
}
