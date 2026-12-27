//! Air and mist to start from (docs/apps/studio/design/fog.md, "By the
//! hour"), and each as a picture. Their numbers are chosen.

use crate::air::{Beyond, Shape, Tint};
use crate::mist::{Drift, Mist, Patches, Plans, Veils};
use crate::presets::{coloured, keyed};
use crate::{Colour, Fog, Number, Op, Pictures, Result, Sky, Vec3, bad, mix, mix3, scaled, smooth, unit};

/// The ground a mist lies on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    /// Its middle and its size, seen from above.
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// Its lowest and its highest place.
    pub low: f32,
    pub high: f32,
}

/// Every preset by the name a panel shows.
pub const NAMES: [&str; 6] = ["dawn mist", "marsh", "blizzard", "dust", "Flood spores", "deep blue"];

/// A preset's air and its mist, over a ground.
fn made(name: &str, on: &Ground) -> Option<(Fog, Mist)> {
    let own = |c: Vec3| Tint::Own(c.into());
    let air = |starts: f32, full: f32, thickest: f32| Fog::everywhere("air", starts, full, thickest);
    // Its floor is under all of the ground, so none of it hangs.
    let lies = |up: f32| {
        let shape = Shape::Rectangle { at: on.at, size: on.size.map(|v| v.max(1.0)), turn: 0.0 };
        Mist::new("mist", shape, on.low - 2.0, on.low + up)
    };
    let own_way = |towards: f32, speed: f32| Drift::Own { towards, speed };
    let patches = |torn: f32, size: f32| Patches { torn, size, seed: 1 };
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
            let mist = Mist {
                ceiling: over(&[(4.5, 1.4), (6.5, 1.8), (9.5, 3.6), (11.0, 5.0), (19.0, 1.0)]),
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
                colour: Tint::Own(colour),
                patches: patches(0.5, 10.0),
                drift: Drift::Wind(0.15),
                ..lies(1.8)
            };
            (air(15.0, 260.0, 0.4), mist)
        }
        "marsh" => {
            let mist = Mist {
                amount: keyed(&[(4.0, 1.0), (8.0, 0.55), (17.0, 0.55), (21.0, 1.0)]),
                sight: 10.0.into(),
                colour: own([0.21, 0.25, 0.15]),
                patches: patches(0.75, 5.0),
                drift: own_way(40.0, 0.2),
                ..lies(1.1)
            };
            (Fog { colour: own([0.13, 0.16, 0.09]), ..air(4.0, 95.0, 0.78) }, mist)
        }
        "blizzard" => {
            let mist = Mist {
                ceiling: (on.high + 14.0).into(),
                top: 0.2,
                sight: 42.0.into(),
                colour: own([0.72, 0.77, 0.83]),
                patches: patches(0.85, 7.0),
                drift: own_way(120.0, 9.0),
                ..lies(14.0)
            };
            (Fog { colour: own([0.60, 0.66, 0.73]), ..air(0.0, 28.0, 0.95) }, mist)
        }
        "dust" => {
            let mist = Mist {
                ceiling: over(&[(7.0, 3.0), (13.0, 8.0), (19.0, 3.0)]),
                amount: keyed(&[(6.0, 0.25), (13.0, 1.0), (19.0, 0.3)]),
                sight: 34.0.into(),
                colour: own([0.58, 0.41, 0.23]),
                patches: patches(0.8, 20.0),
                drift: own_way(75.0, 3.2),
                ..lies(6.0)
            };
            let thickest = keyed(&[(6.0, 0.5), (13.0, 0.85), (19.0, 0.55)]);
            (Fog { colour: own([0.52, 0.36, 0.20]), thickest, ..air(6.0, 170.0, 0.8) }, mist)
        }
        "Flood spores" => {
            let mist = Mist {
                sight: 5.0.into(),
                colour: own([0.30, 0.29, 0.09]),
                patches: patches(0.85, 2.6),
                drift: own_way(-60.0, 0.12),
                ..lies(0.6)
            };
            (Fog { colour: own([0.15, 0.16, 0.05]), ..air(3.0, 70.0, 0.86) }, mist)
        }
        "deep blue" => {
            let mist = Mist {
                sight: 12.0.into(),
                colour: own([0.10, 0.19, 0.38]),
                patches: patches(0.2, 14.0),
                drift: own_way(0.0, 0.05),
                ..lies(1.0)
            };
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

/// The ops that give `sky` a preset's air and mist in place of all it has,
/// over a ground. The rest of the sky stays.
pub fn give(sky: &Sky, name: &str, on: &Ground) -> Result<Vec<Op>> {
    let (air, mist) =
        made(name, on).ok_or_else(|| bad("fog", format!("there is no preset {name:?}: {}", NAMES.join(", "))))?;
    let ids = sky.fog.iter().map(|f| &f.id).chain(sky.mist.iter().map(|m| &m.id));
    let mut out: Vec<Op> = ids.map(|id| Op::Remove { id: id.clone() }).collect();
    // A layer may have the name.
    let id = |id: String| if sky.layer(&id).is_some() { format!("{id}-1") } else { id };
    out.push(Op::PutFog { fog: Fog { id: id(air.id.clone()), ..air }, at: None });
    out.push(Op::PutMist { mist: Mist { id: id(mist.id.clone()), ..mist }, at: None });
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

const VALLEY: Ground = Ground { at: [30.0, 0.0], size: [190.0, 130.0], low: 0.0, high: 16.0 };

/// A preset at an hour, seen over a small valley, four bytes a pixel from the
/// top left.
pub fn picture(name: &str, hour: f32, width: usize, height: usize) -> Result<Vec<u8>> {
    let mut sky = Sky { layers: Vec::new(), ..Sky::default() };
    for op in give(&sky, name, &VALLEY)? {
        sky.apply(&op)?;
    }
    shown(&sky, hour, width, height)
}

/// The valley under a sky's own fog and mist.
fn shown(sky: &Sky, hour: f32, width: usize, height: usize) -> Result<Vec<u8>> {
    let now = sky.drawn(hour, 0.0, Pictures::default())?;
    let light = now.light();
    let veils: Veils = now.veils(&mut Plans::default());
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
