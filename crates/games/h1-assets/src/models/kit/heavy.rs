//! Brute Shot and Gravity Hammer. Stations are in the hybrid CE concept's
//! 1536 x 1024 space, with depth toward the viewer. Studio model brief
//! a9cee139baefef2c6bf978f6b47c9b01513e58ff06015ced8fe6cdebc968860c
//! (Jiralhanae and Covenant weapons, no approved cards).

use super::{Face, Paint, Paint::*};
use std::f32::consts::TAU;

type V = [f32; 3];

fn opposite([x, y, z]: V) -> V {
    [x, y, -z]
}

fn tri(m: &mut Vec<Face>, a: V, b: V, c: V, paint: Paint) {
    m.push(Face {
        p: [a, b, c],
        paint,
    });
}

fn quad(m: &mut Vec<Face>, a: V, b: V, c: V, d: V, paint: Paint) {
    tri(m, a, b, c, paint);
    tri(m, c, d, a, paint);
}

// Cross sections follow either the X or the Y axis. A solid may also
// follow a bent path, so determine winding once for the closed volume.
fn outward(faces: &mut [Face]) {
    let vol: f64 = faces
        .iter()
        .map(|f| {
            let [[a, b, c], [d, e, f], [g, h, i]] = f.p.map(|p| p.map(f64::from));
            a * (e * i - f * h) + b * (f * g - d * i) + c * (d * h - e * g)
        })
        .sum();
    if vol < 0. {
        for f in faces {
            f.p.swap(1, 2);
        }
    }
}

fn loft<const N: usize>(
    m: &mut Vec<Face>,
    rings: &[[V; N]],
    caps: [Paint; 2],
    finish: impl Fn(usize, usize) -> Paint,
) {
    let start = m.len();
    let first = rings[0];
    let last = rings[rings.len() - 1];
    for i in 2..N {
        tri(m, first[0], first[i], first[i - 1], caps[0]);
        tri(m, last[0], last[i - 1], last[i], caps[1]);
    }
    for (row, pair) in rings.windows(2).enumerate() {
        for i in 0..N {
            let j = (i + 1) % N;
            quad(
                m,
                pair[0][i],
                pair[0][j],
                pair[1][j],
                pair[1][i],
                finish(row, i),
            );
        }
    }
    outward(&mut m[start..]);
}

fn ridge([a, b, c]: [V; 3]) -> [V; 6] {
    [a, b, c, opposite(c), opposite(b), opposite(a)]
}

// A six-sided cross section between two profile rails. The points on
// the rails form opposing flats, with a raised ridge on either cheek.
fn band([a, b, c, d, w]: [f32; 5]) -> [V; 6] {
    ridge([
        [a, b, 0.58 * w],
        [(a + c) * 0.5, (b + d) * 0.5, w],
        [c, d, 0.58 * w],
    ])
}

// Narrow lights and inlays have nearly flat cheeks, so they stay legible
// against the peaks of the surrounding facets.
fn inlay([a, b, c, d, w]: [f32; 5]) -> [V; 6] {
    ridge([
        [a, b, w - 2.],
        [(a + c) * 0.5, (b + d) * 0.5, w],
        [c, d, w - 2.],
    ])
}

fn drum(m: &mut Vec<Face>) {
    // Both faces have six inset sockets. The sector boundaries share
    // exact vertices with the lip and central bowl, including the seam.
    let start = m.len();
    const N: usize = 18;
    let ring = |r: f32, z: f32| -> [V; N] {
        std::array::from_fn(|i| {
            let (s, c) = ((i as f32 - 1.5) * TAU / N as f32).sin_cos();
            [674. + r * c, 800. + r * s, z]
        })
    };
    let rim = ring(130., 103.);
    let rim_back = rim.map(opposite);
    for i in 0..N {
        let j = (i + 1) % N;
        quad(m, rim[i], rim_back[i], rim_back[j], rim[j], Obsidian);
    }
    let front = m.len();
    let outer = ring(117., 130.);
    let face = ring(98., 143.);
    let hub = ring(50., 143.);
    let bowl = ring(28., 120.);
    for i in 0..N {
        let j = (i + 1) % N;
        for (outer, inner, paint) in [
            (&rim, &outer, Obsidian),
            (&outer, &face, Iron),
            (&hub, &bowl, Obsidian),
        ] {
            quad(m, outer[i], outer[j], inner[j], inner[i], paint);
        }
        tri(m, bowl[i], bowl[j], [674., 800., 115.], Obsidian);
    }
    for sector in 0..6 {
        let i = sector * 3;
        let j = (i + 3) % N;
        let (s, c) = (sector as f32 * TAU / 6.).sin_cos();
        let middle = [674. + 76. * c, 800. + 76. * s, 143.];
        let border = [
            face[i],
            face[i + 1],
            face[i + 2],
            face[j],
            hub[j],
            hub[i + 2],
            hub[i + 1],
            hub[i],
        ];
        let inner = border.map(|[x, y, _]| {
            let (dx, dy) = (x - middle[0], y - middle[1]);
            let k = 11.5 / dx.hypot(dy);
            [middle[0] + dx * k, middle[1] + dy * k, 143.]
        });
        for a in 0..8 {
            let b = (a + 1) % 8;
            quad(m, border[a], border[b], inner[b], inner[a], Iron);
            tri(
                m,
                inner[a],
                inner[b],
                [middle[0], middle[1], 129.],
                Obsidian,
            );
        }
    }
    for i in front..m.len() {
        let [a, b, c] = m[i].p;
        tri(m, opposite(a), opposite(c), opposite(b), m[i].paint);
    }
    outward(&mut m[start..]);
}

pub(super) fn shot() -> Vec<Face> {
    let mut m = Vec::new();
    // Tapered claret belly, buried beneath the flared upper shell.
    let belly = [
        [110., 810., 128., 843., 18.],
        [220., 756., 227., 872., 53.],
        [427., 712., 410., 911., 77.],
        [568., 691., 521., 918., 86.],
        [705., 677., 641., 941., 92.],
        [838., 708., 787., 912., 70.],
        [849., 746., 820., 802., 43.],
    ]
    .map(band);
    loft(&mut m, &belly, [Obsidian, Iron], |i, j| match (i, j) {
        (_, 2) => Obsidian,
        (5, _) => Iron,
        (_, 1 | 3) => Obsidian,
        _ => Claret,
    });
    // The gold band is part of the skin. It follows the shell over
    // the top and around both sides, including the angled front lip.
    let shell = [
        [[101., 813., 9.], [103., 816., 17.], [118., 831., 10.]],
        [[130., 776., 25.], [150., 813., 48.], [154., 846., 33.]],
        [[292., 699., 43.], [222., 813., 76.], [232., 852., 65.]],
        [[398., 670., 50.], [291., 811., 92.], [281., 855., 73.]],
        [[456., 658., 54.], [344., 800., 98.], [331., 842., 81.]],
        [[512., 651., 54.], [474., 771., 106.], [497., 810., 84.]],
        [[595., 644., 58.], [551., 695., 106.], [563., 746., 90.]],
        [[686., 642., 58.], [658., 664., 98.], [675., 695., 81.]],
        [[778., 652., 52.], [754., 678., 91.], [764., 714., 78.]],
        [[848., 700., 40.], [815., 739., 81.], [820., 789., 55.]],
    ]
    .map(ridge);
    loft(&mut m, &shell, [Claret, Iron], |i, j| match (i, j) {
        (3, _) => Gold,
        (_, 2) => Obsidian,
        (0..=2, 1 | 3) => Obsidian,
        (0..=2, _) => Claret,
        (8, _) => Iron,
        (_, 1 | 3) => Obsidian,
        _ => Violet,
    });

    // Silver keel with a narrow cutting silhouette and a broad spine.
    let keel = [
        [[125., 840., 7.], [130., 847., 9.], [142., 858., 2.]],
        [[226., 843., 52.], [166., 882., 40.], [202., 911., 4.]],
        [[303., 868., 68.], [258., 924., 57.], [296., 956., 6.]],
        [[403., 901., 78.], [360., 950., 69.], [423., 990., 7.]],
        [[516., 903., 82.], [513., 970., 71.], [524., 993., 6.]],
        [[582., 921., 71.], [606., 963., 58.], [661., 972., 4.]],
        [[675., 923., 58.], [703., 950., 41.], [754., 937., 3.]],
        [[777., 913., 19.], [767., 926., 17.], [758., 935., 2.]],
    ]
    .map(ridge);
    loft(&mut m, &keel, [Steel, Steel], |_, j| match j {
        5 => Edge,
        2 => Obsidian,
        _ => Steel,
    });

    let loop_grip = [
        [817., 692., 795., 794., 42.],
        [941., 721., 894., 775., 42.],
        [975., 775., 915., 789., 41.],
        [934., 902., 893., 865., 37.],
        [844., 929., 859., 886., 33.],
        [821., 918., 831., 892., 27.],
    ]
    .map(band);
    loft(&mut m, &loop_grip, [Iron, Steel], |i, j| match (i, j) {
        (_, 2) => Grip,
        (2, _) => Grip,
        (_, 5) => Violet,
        _ => Iron,
    });
    let carry = [
        [403., 687., 474., 690., 41.],
        [496., 574., 518., 618., 29.],
        [531., 574., 531., 618., 28.],
        [538., 574., 538., 618., 31.],
        [558., 574., 558., 618., 29.],
        [583., 574., 583., 618., 30.],
        [610., 574., 610., 618., 29.],
        [638., 574., 638., 618., 30.],
        [662., 574., 662., 618., 28.],
        [692., 574., 666., 618., 30.],
        [776., 664., 693., 663., 41.],
    ]
    .map(band);
    loft(&mut m, &carry, [Grip, Grip], |i, j| match (i, j) {
        (2 | 4 | 6, _) => Grip,
        (_, 5) => Violet,
        (_, 2) => Obsidian,
        _ => Iron,
    });
    let badge = [[434., 637., 404., 678., 69.], [491., 635., 501., 672., 70.]].map(inlay);
    loft(&mut m, &badge, [Claret, Claret], |_, _| Claret);
    let light = [[447., 648., 438., 663., 73.], [480., 647., 482., 660., 74.]].map(inlay);
    loft(&mut m, &light, [Gold, Gold], |_, _| Amber);
    drum(&mut m);
    m
}

fn haft(m: &mut Vec<Face>) {
    // Octagonal grip. The wrap seams slope from cheek to cheek while the
    // bright ferrules and broad facets at the foot stay square.
    let profile = [
        (256., 24., Iron),
        (282., 25., Violet),
        (293., 31., Iron),
        (305., 24., Iron),
        (323., 24., Obsidian),
        (331., 20., Grip),
        (354., 19., Obsidian),
        (356., 20., Grip),
        (377., 19., Obsidian),
        (379., 20., Grip),
        (404., 18., Steel),
        (407., 21., Iron),
        (418., 18., Iron),
        (556., 18., Steel),
        (560., 22., Iron),
        (570., 22., Grip),
        (595., 20., Obsidian),
        (598., 21., Grip),
        (621., 20., Obsidian),
        (624., 21., Grip),
        (648., 20., Obsidian),
        (651., 21., Grip),
        (675., 20., Steel),
        (678., 22., Iron),
        (695., 19., Grip),
        (723., 18., Obsidian),
        (725., 20., Grip),
        (748., 19., Steel),
        (750., 21., Iron),
        (762., 18., Iron),
        (874., 18., Violet),
        (880., 23., Iron),
        (903., 23., Steel),
        (912., 23., Claret),
        (926., 36., Steel),
        (946., 48., Iron),
        (986., 27., Grip),
        (991., 14., Obsidian),
    ];
    let rings = profile.map(|(y, r, _)| {
        std::array::from_fn::<_, 8, _>(|j| {
            let (s, c) = ((j as f32 + 0.5) * TAU / 8.).sin_cos();
            let r = r / (TAU / 16.).cos();
            let rise = if (340.0..400.0).contains(&y)
                || (580.0..670.0).contains(&y)
                || (710.0..740.0).contains(&y)
            {
                -4. * c
            } else {
                0.
            };
            [1214. + r * c, y + rise, r * s]
        })
    });
    loft(m, &rings, [Iron, Obsidian], |i, _| profile[i].2);

    let guard = [
        [1220., 754., 1220., 775., 11.],
        [1271., 758., 1256., 778., 13.],
        [1287., 782., 1264., 788., 13.],
        [1287., 870., 1264., 863., 13.],
        [1272., 892., 1256., 872., 13.],
        [1220., 895., 1220., 874., 11.],
    ]
    .map(band);
    loft(m, &guard, [Iron, Iron], |_, j| match j {
        5 | 0 | 4 => Steel,
        2 => Obsidian,
        _ => Iron,
    });
}

pub(super) fn hammer() -> Vec<Face> {
    let mut m = Vec::new();
    haft(&mut m);
    let socket = [
        [[1142., 145., 34.], [1214., 132., 54.], [1296., 116., 31.]],
        [[1151., 211., 37.], [1214., 190., 59.], [1260., 199., 36.]],
        [[1179., 242., 23.], [1200., 232., 41.], [1250., 238., 24.]],
        [[1188., 284., 13.], [1205., 282., 30.], [1240., 284., 13.]],
    ]
    .map(ridge);
    loft(&mut m, &socket, [Obsidian, Iron], |_, j| match j {
        2 | 5 => Obsidian,
        _ => Iron,
    });

    // The silver hook has a swept central rib and thins to a point.
    let hook = [
        [[1262., 112., 17.], [1317., 95., 39.], [1376., 83., 6.]],
        [[1255., 175., 22.], [1291., 140., 35.], [1341., 143., 5.]],
        [[1261., 204., 14.], [1280., 190., 31.], [1320., 195., 5.]],
        [[1270., 258., 8.], [1282., 241., 21.], [1301., 267., 4.]],
        [[1270., 305., 4.], [1278., 298., 11.], [1285., 314., 2.]],
        [[1266., 352., 0.6], [1268., 349., 1.5], [1270., 345., 0.5]],
    ]
    .map(ridge);
    loft(&mut m, &hook, [Iron, Edge], |_, j| match j {
        2 => Edge,
        5 => Iron,
        _ => Steel,
    });
    let crown = [
        [[1121., 49., 29.], [1119., 134., 53.], [1127., 223., 41.]],
        [[1199., 52., 37.], [1194., 104., 64.], [1196., 188., 50.]],
        [[1248., 34., 37.], [1240., 65., 69.], [1209., 160., 54.]],
        [[1307., 22., 25.], [1296., 74., 66.], [1272., 146., 45.]],
        [[1379., 56., 17.], [1364., 67., 44.], [1316., 112., 34.]],
        [[1408., 87., 6.], [1409., 90., 12.], [1363., 99., 10.]],
    ]
    .map(ridge);
    loft(&mut m, &crown, [Iron, Obsidian], |i, j| match (i, j) {
        (_, 2) => Obsidian,
        (_, 5) => Iron,
        (0..=1, 0 | 4) => Violet,
        _ => Iron,
    });

    // Three projecting red steps share a continuous dark-red spine.
    let spine = [
        [1085., 60., 1056., 241., 33.],
        [1143., 27., 1127., 231., 73.],
        [1167., 26., 1152., 238., 58.],
        [1202., 52., 1163., 214., 40.],
    ]
    .map(band);
    loft(&mut m, &spine, [Claret, Obsidian], |i, j| match (i, j) {
        (3, _) | (_, 2) => Obsidian,
        _ => Claret,
    });
    for step in [
        [
            [[1075., 42., 22.], [1047., 82., 38.], [1056., 111., 29.]],
            [[1131., 27., 58.], [1098., 72., 69.], [1115., 101., 63.]],
            [[1154., 34., 52.], [1136., 66., 61.], [1134., 98., 56.]],
        ],
        [
            [[1062., 106., 22.], [1038., 141., 39.], [1049., 171., 29.]],
            [[1118., 97., 52.], [1094., 131., 68.], [1113., 161., 62.]],
            [[1135., 95., 48.], [1134., 124., 59.], [1131., 158., 55.]],
        ],
        [
            [[1053., 165., 20.], [1041., 198., 39.], [1056., 241., 30.]],
            [[1114., 157., 53.], [1094., 190., 66.], [1118., 230., 62.]],
            [[1133., 155., 48.], [1130., 186., 59.], [1128., 232., 52.]],
        ],
    ] {
        let teeth = step.map(ridge);
        loft(&mut m, &teeth, [Claret, Obsidian], |i, j| match (i, j) {
            (0, 1 | 3) | (_, 2) => Obsidian,
            _ => Claret,
        });
    }

    let cheek = [
        [1166., 89., 1142., 201., 73.],
        [1241., 64., 1196., 177., 71.],
    ]
    .map(band);
    loft(&mut m, &cheek, [Iron, Iron], |_, j| match j {
        5 | 0 | 4 => Violet,
        2 => Obsidian,
        _ => Iron,
    });
    let bezel = [
        [1159., 112., 1154., 165., 76.],
        [1200., 99., 1199., 147., 76.],
    ]
    .map(inlay);
    loft(&mut m, &bezel, [Obsidian, Obsidian], |_, _| Obsidian);
    for n in 0..3 {
        let x = 1164. + n as f32 * 11.;
        let y = 119. - n as f32 * 4.;
        let window = [
            [x, y, x - 1., y + 32., 79.],
            [x + 6., y - 2., x + 5., y + 29., 79.],
        ]
        .map(inlay);
        loft(&mut m, &window, [Gold, Gold], |_, _| Amber);
    }
    m
}
