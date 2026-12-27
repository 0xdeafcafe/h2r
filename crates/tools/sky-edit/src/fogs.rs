//! Air and mist to start from (docs/apps/studio/design/fog.md, "By the
//! hour"), and each as a picture. Their numbers are chosen.

use crate::air::{Beyond, Tint};
use crate::mist::{Plane, Sheets, Veils};
use crate::presets::{coloured, keyed};
use crate::{Colour, Fog, Number, Op, Pictures, Result, Sky, Vec3, bad, day, mix, mix3, scaled, smooth, unit};

/// A preset's mist: it lies over all of a level.
struct Lies {
    /// Up to here.
    up: Number,
    /// 0 is none of it, 1 all of it.
    amount: Number,
    sight: Number,
    colour: Colour,
    /// It thins out over this share of its height.
    soft: f32,
    moves: Moves,
}

/// How a preset's mist goes by, and the light it gives by itself: what a fog
/// volume draws and the game's own tags do not hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moves {
    /// 0 is even, 1 patches with clear air between them.
    pub torn: f32,
    /// How large a patch is, in world units.
    pub size: f32,
    /// Degrees.
    pub towards: f32,
    /// World units a second.
    pub speed: f32,
    pub glow: f32,
    /// How much of the light on it comes back, over its colour.
    pub takes: f32,
}

/// The ground a mist lies on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// Its lowest and its highest place.
    pub low: f32,
    pub high: f32,
}

/// Every preset by the name a panel shows.
pub const NAMES: [&str; 7] = ["dawn mist", "marsh", "graveyard", "blizzard", "dust", "Flood spores", "deep blue"];

/// A preset's air and its mist, over a ground.
fn made(name: &str, on: &Ground) -> Option<(Fog, Lies)> {
    let own = |c: Vec3| Tint::Own(c.into());
    let air = |starts: f32, full: f32, thickest: f32| Fog::everywhere("air", starts, full, thickest);
    let lies = |up: f32, colour: Vec3| Lies {
        up: (on.low + up).into(),
        amount: 1.0.into(),
        sight: 12.0.into(),
        colour: colour.into(),
        soft: 0.6,
        moves: Moves { torn: 0.35, size: 8.0, towards: 0.0, speed: 0.25, glow: 0.0, takes: 1.0 },
    };
    let moves = |torn: f32, size: f32, towards: f32, speed: f32| Moves { torn, size, towards, speed, glow: 0.0, takes: 1.0 };
    let over = |keys: &[(f64, f32)]| -> Number { keyed(&keys.iter().map(|k| (k.0, on.low + k.1)).collect::<Vec<_>>()) };
    Some(match name {
        "dawn mist" => {
            let colour: Colour = coloured(&[
                (4.5, [0.10, 0.14, 0.22]),
                (6.5, [0.62, 0.50, 0.42]),
                (8.5, [0.56, 0.60, 0.64]),
                (19.0, [0.30, 0.28, 0.34]),
                (22.0, [0.05, 0.07, 0.12]),
            ]);
            let mist = Lies {
                up: over(&[(4.5, 1.4), (6.5, 1.8), (9.5, 3.6), (11.0, 5.0), (19.0, 1.0)]),
                amount: keyed(&[
                    (1.0, 0.5),
                    (5.0, 0.85),
                    (6.5, 1.0),
                    (9.0, 0.45),
                    (11.0, 0.0),
                    (19.0, 0.0),
                    (22.0, 0.35),
                ]),
                sight: 14.0.into(),
                colour,
                moves: moves(0.5, 10.0, 40.0, 0.4),
                ..lies(1.8, [0.5; 3])
            };
            (air(15.0, 260.0, 0.4), mist)
        }
        "marsh" => {
            let mist = Lies {
                amount: keyed(&[(4.0, 1.0), (8.0, 0.55), (17.0, 0.55), (21.0, 1.0)]),
                sight: 10.0.into(),
                moves: moves(0.75, 5.0, 40.0, 0.2),
                ..lies(1.1, [0.21, 0.25, 0.15])
            };
            (Fog { colour: own([0.13, 0.16, 0.09]), ..air(4.0, 95.0, 0.78) }, mist)
        }
        // A brown haze over what is far, and green mist that is brightest on
        // the ground. Its moon is dim and orange: it takes more of that than
        // its colour says, and glows.
        "graveyard" => {
            let mist = Lies {
                sight: 18.0.into(),
                moves: Moves { glow: 1.25, takes: 5.0, ..moves(0.45, 12.0, 20.0, 0.25) },
                soft: 1.0,
                ..lies(2.6, [0.075, 0.125, 0.045])
            };
            (Fog { colour: own([0.065, 0.025, 0.032]), ..air(12.0, 190.0, 0.82) }, mist)
        }
        "blizzard" => {
            let mist = Lies {
                up: (on.high + 14.0).into(),
                soft: 0.2,
                sight: 42.0.into(),
                moves: moves(0.85, 7.0, 120.0, 9.0),
                ..lies(14.0, [0.72, 0.77, 0.83])
            };
            (Fog { colour: own([0.60, 0.66, 0.73]), ..air(0.0, 28.0, 0.95) }, mist)
        }
        "dust" => {
            let mist = Lies {
                up: over(&[(7.0, 3.0), (13.0, 8.0), (19.0, 3.0)]),
                amount: keyed(&[(6.0, 0.25), (13.0, 1.0), (19.0, 0.3)]),
                sight: 34.0.into(),
                moves: moves(0.8, 20.0, 75.0, 3.2),
                ..lies(6.0, [0.58, 0.41, 0.23])
            };
            let thickest = keyed(&[(6.0, 0.5), (13.0, 0.85), (19.0, 0.55)]);
            (Fog { colour: own([0.52, 0.36, 0.20]), thickest, ..air(6.0, 170.0, 0.8) }, mist)
        }
        "Flood spores" => {
            let mist =
                Lies { sight: 5.0.into(), moves: moves(0.85, 2.6, -60.0, 0.12), ..lies(0.6, [0.30, 0.29, 0.09]) };
            (Fog { colour: own([0.15, 0.16, 0.05]), ..air(3.0, 70.0, 0.86) }, mist)
        }
        "deep blue" => {
            let mist = Lies { sight: 12.0.into(), moves: moves(0.2, 14.0, 0.0, 0.05), ..lies(1.0, [0.10, 0.19, 0.38]) };
            let beyond = Beyond {
                colour: own([0.012, 0.035, 0.11]),
                starts: 90.0.into(),
                full: 420.0.into(),
                thickest: 0.92.into(),
            };
            (Fog { colour: own([0.05, 0.12, 0.28]), beyond: Some(beyond), ..air(10.0, 120.0, 0.5) }, mist)
        }
        _ => return None,
    })
}

/// A preset's mist over a whole level, all day long.
#[derive(Clone, Debug, PartialEq)]
pub struct Daily {
    pub height: Number,
    /// In linear light.
    pub colour: Colour,
    pub sight: Number,
    /// 0 is none of it, 1 all of it. Less of it is mist one sees further in.
    pub amount: Number,
    pub thickest: f32,
    pub deep: f32,
    pub sheets: Option<Sheets>,
    pub moves: Moves,
}

impl Daily {
    /// The hour there is most of it.
    fn fullest(&self) -> f32 {
        self.amount.curve().map_or(12.0, |c| {
            let most = c.keys().iter().max_by(|a, b| a.value.total_cmp(&b.value));
            most.map_or(12.0, |k| k.at as f32)
        })
    }
}

/// A preset's mist, laid on a ground.
pub fn mist(name: &str, on: &Ground) -> Result<Daily> {
    let (_, lies) = made(name, on).ok_or_else(|| unknown(name))?;
    let Moves { torn, size, speed, .. } = lies.moves;
    let mut mist = Daily {
        height: lies.up,
        colour: lies.colour,
        sight: lies.sight,
        amount: lies.amount,
        thickest: 0.95,
        deep: 0.0,
        sheets: (torn >= 0.5).then_some(Sheets { amount: 0.6 * torn, far: 2.0 * size, speed }),
        moves: lies.moves,
    };
    // It is whole some way under the lowest ground.
    mist.deep = (lies.soft * (day::at(&mist.height, mist.fullest()) - on.low + 2.0)).max(0.2);
    Ok(mist)
}

/// A preset's mist as it is at the hour there is most of it.
pub fn plane(name: &str, on: &Ground) -> Result<Plane> {
    let mist = mist(name, on)?;
    let hour = mist.fullest();
    Ok(Plane {
        height: day::at(&mist.height, hour),
        colour: day::at(&mist.colour, hour),
        thickest: mist.thickest,
        sight: day::at(&mist.sight, hour),
        deep: mist.deep,
        sheets: mist.sheets,
    })
}

/// A preset's air.
pub fn air(name: &str) -> Result<Fog> {
    let ground = Ground { low: 0.0, high: 0.0 };
    made(name, &ground).map(|(air, _)| air).ok_or_else(|| unknown(name))
}

fn unknown(name: &str) -> crate::Error {
    bad("fog", format!("there is no preset {name:?}: {}", NAMES.join(", ")))
}

/// The ops that give `sky` a preset's air in place of all its fog. The rest
/// of the sky stays.
pub fn give(sky: &Sky, name: &str) -> Result<Vec<Op>> {
    let air = air(name)?;
    let mut out: Vec<Op> = sky.fog.iter().map(|f| Op::Remove { id: f.id.clone() }).collect();
    // A layer may have the name.
    let id = if sky.layer(&air.id).is_some() { format!("{}-1", air.id) } else { air.id.clone() };
    out.push(Op::PutFog { fog: Fog { id, ..air }, at: None });
    Ok(out)
}

/// The valley a preset's picture shows: how high its ground is.
fn valley(x: f32, y: f32) -> f32 {
    let across = y + 9.0 * (x * 0.045).sin();
    let sides = 13.0 * smooth((across.abs() - 7.0) / 34.0);
    let knolls = 1.6 * ((x * 0.21).sin() * (y * 0.17 + 1.0).cos() + 0.5 * (x * 0.53 + y * 0.31).sin());
    let back = 16.0 * smooth((x - 60.0) / 60.0);
    sides + knolls * smooth(across.abs() / 14.0) + back
}

pub(crate) const VALLEY: Ground = Ground { low: 0.0, high: 16.0 };

/// A preset's air and level mist at an hour, seen over a small valley, four
/// bytes a pixel from the top left.
pub fn picture(name: &str, hour: f32, width: usize, height: usize) -> Result<Vec<u8>> {
    let mut sky = Sky { layers: Vec::new(), ..Sky::default() };
    for op in give(&sky, name)? {
        sky.apply(&op)?;
    }
    shown(&sky, Some(&plane(name, &VALLEY)?), hour, width, height)
}

/// The valley under a sky's own fog and a level mist.
pub(crate) fn shown(sky: &Sky, mist: Option<&Plane>, hour: f32, width: usize, height: usize) -> Result<Vec<u8>> {
    let now = sky.drawn(hour, 0.0, Pictures::default())?;
    let light = now.light();
    let veils = Veils { mists: mist.map(Plane::veil).into_iter().collect(), ..now.veils() };
    // The air ends at the sky; mist stands before it.
    let before_sky = Veils { airs: Vec::new(), ..veils.clone() };
    let eye = [-34.0, 2.0, 5.2];
    let wide = width as f32 / height.max(1) as f32;
    let mut out = Vec::with_capacity(4 * width * height);
    for row in 0..height {
        for column in 0..width {
            let right = (2.0 * (column as f32 + 0.5) / width as f32 - 1.0) * 0.55 * wide;
            let up = (1.0 - 2.0 * (row as f32 + 0.5) / height as f32) * 0.55 - 0.12;
            let to = unit([1.0, -right, up]);
            let ground = meets(eye, to);
            let far = ground.unwrap_or(600.0);
            let place: Vec3 = std::array::from_fn(|a| eye[a] + to[a] * far);
            let bare = if ground.is_some() {
                let slope =
                    |dx: f32, dy: f32| valley(place[0] + dx, place[1] + dy) - valley(place[0] - dx, place[1] - dy);
                let facing = unit([-slope(0.3, 0.0) / 0.6, -slope(0.0, 0.3) / 0.6, 1.0]);
                let grass = mix3([0.16, 0.18, 0.09], [0.24, 0.21, 0.16], smooth((1.0 - facing[2]) * 4.0));
                let lit = light.on(facing);
                std::array::from_fn(|c| grass[c] * lit[c])
            } else {
                now.colour_without_sun(to)
            };
            let before = if ground.is_some() { &veils } else { &before_sky };
            let (fog, hides) = before.between(eye, place, 0.0);
            let seen = mix3(bare, fog, hides);
            out.extend(scaled(seen.map(|v| v.max(0.0).powf(1.0 / 2.2).min(1.0)), 255.0).map(|v| v.round() as u8));
            out.push(255);
        }
    }
    Ok(out)
}

/// How far off a line from an eye meets the valley.
fn meets(eye: Vec3, to: Vec3) -> Option<f32> {
    let over = |far: f32| eye[2] + to[2] * far - valley(eye[0] + to[0] * far, eye[1] + to[1] * far);
    let mut last = 0.0;
    let mut far = 0.5;
    while far < 170.0 {
        if over(far) <= 0.0 {
            for _ in 0..8 {
                let middle = mix(last, far, 0.5);
                if over(middle) <= 0.0 { far = middle } else { last = middle }
            }
            return Some(far);
        }
        last = far;
        far += (over(far) * 0.5).clamp(0.2, 4.0);
    }
    None
}
