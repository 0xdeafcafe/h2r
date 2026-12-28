//! Draws the ground tool's work as pictures, without the game or a graphics
//! card: every style of new ground, what erosion does, and the hand tools.
//!
//!     cargo run --release -p ground-edit --example draw -- [FOLDER] [WORD]
//!
//! With no folder it writes to `$RUSH_KEEP/ground`; with a word, only the
//! pictures with it in their name. Under each style it prints how well the
//! ground plays. Colours are plain averages chosen here, nothing of the
//! game's. Two things stand in each picture to judge its size by: red, a
//! person 0.7 world units tall; orange, a Warthog's length, 2 world units.
//! Both sizes are near, not measured.

mod caption;
mod jpeg;
mod measure;
mod scene;

use std::error::Error;
use std::path::{Path, PathBuf};

use ground_edit::regenerate::RISES;
use ground_edit::{
    Area, Brush, By, Erode, Extrude, Ground, Look, Mirror, Offer, Op, Paint, Ramp, Regenerate, Repaint, Rule, Side,
    Slice, Stroke, Style, Symmetry, When,
};
use scene::{Camera, Scene, V};

type Done<T = ()> = Result<T, Box<dyn Error>>;

const PICTURE: [usize; 2] = [1600, 1000];
/// The most bytes a picture may have.
const LIGHT: usize = 490_000;

/// Colours in light, by the names the grounds here give their materials.
const COLOURS: [(&str, V); 6] = [
    ("grass", V([0.17, 0.21, 0.085])),
    ("dirt", V([0.27, 0.19, 0.115])),
    ("sand", V([0.50, 0.39, 0.25])),
    ("snow", V([0.62, 0.66, 0.72])),
    ("rock", V([0.235, 0.215, 0.195])),
    ("red rock", V([0.20, 0.105, 0.068])),
];
const RED_DIRT: V = V([0.34, 0.195, 0.105]);

struct Draw {
    folder: PathBuf,
    word: String,
}

impl Draw {
    fn wants(&self, name: &str) -> bool {
        name.contains(&self.word)
    }

    fn picture(&self, name: &str, scene: &Scene, camera: &Camera) -> Done {
        if !self.wants(name) {
            return Ok(());
        }
        let mut rgb = scene.draw(camera, PICTURE);
        let (subject, size) = (name.replace('-', " "), scene.size[0]);
        let words = format!("{subject}   red: person 0.7   orange: warthog 2   map: {size}");
        caption::write(&mut rgb, PICTURE, &words);
        let path = self.folder.join(format!("{name}.jpg"));
        let mut quality = 86;
        let mut file = jpeg::encode(&rgb, PICTURE, quality);
        while file.len() > LIGHT && quality > 30 {
            quality -= 8;
            file = jpeg::encode(&rgb, PICTURE, quality);
        }
        std::fs::write(&path, &file)?;
        println!("{} ({} KB)", path.display(), file.len().div_ceil(1_000));
        Ok(())
    }
}

/// A square of so many blocks a side, level at 0.
fn level(blocks: usize) -> Done<Ground> {
    Ok(Ground::flat([0, 0], [blocks, blocks], 0.0)?)
}

fn look(ground: &mut Ground, look: Look) -> Done {
    let offers = ["grass", "dirt", "sand", "snow", "rock"].map(Offer::new);
    let dress = look.dress(ground, &offers)?;
    ground.apply(&Op::Paint(dress.paint))?;
    Ok(())
}

/// Dirt, and red rock where it is steep: no starting look is a desert.
fn desert(ground: &mut Ground) -> Done {
    let steep = When { by: By::Slope, from: Some(37.0), to: None, soft: 9.0 };
    let rules = vec![Rule { ragged: 0.4, ..Rule::new(1, vec![steep]) }];
    let paint = Paint { rules, ..Paint::new(["dirt", "red rock"]) };
    ground.apply(&Op::Paint(Repaint { paint, swap: vec![] }))?;
    Ok(())
}

fn scene(ground: &Ground) -> Scene {
    let materials = &ground.paint().materials;
    let red = materials.iter().any(|m| m.name == "red rock");
    let colour = |name: &str| match name {
        "dirt" if red => RED_DIRT,
        _ => COLOURS.iter().find(|c| c.0 == name).map_or(V([0.5, 0.0, 0.5]), |c| c.1),
    };
    Scene::new(ground, &materials.iter().map(|m| colour(&m.name)).collect::<Vec<_>>())
}

/// A person and a Warthog about a place.
fn mark(scene: &mut Scene, [x, y]: [f64; 2]) {
    scene.warthog(x, y, 0.6);
    scene.person(x + 2.0, y - 1.4);
}

fn styles(draw: &Draw) -> Done {
    for style in Style::ALL {
        let name = match style {
            Style::Hills => "hills",
            Style::Canyon => "canyon",
            Style::Coast => "coast",
            Style::Mesa => "mesa",
            Style::SnowRidges => "snow-ridges",
        };
        for seed in [1, 2] {
            let names = ["above", "low"].map(|view| format!("{name}-seed-{seed}-{view}"));
            if !names.iter().any(|n| draw.wants(n)) {
                continue;
            }
            let mut ground = level(5)?;
            ground.apply(&Op::Regenerate(Regenerate::new(Area::All, style, seed)))?;
            match style {
                Style::Hills => look(&mut ground, Look::GrassAndRock)?,
                Style::Coast => look(&mut ground, Look::Sand)?,
                Style::SnowRidges => look(&mut ground, Look::Snow)?,
                Style::Canyon | Style::Mesa => desert(&mut ground)?,
            }
            // A canyon's way through is along its floor.
            let m = measure::measure(&ground, if style == Style::Canyon { 3.5 } else { f64::MAX });
            println!(
                "{name} seed {seed}: {:.0}% flat, {:.0}% drivable, steepest {:.0} degrees, a car reaches {:.0}% of the \
                 flat ground{}, the way across is {:.0} wide",
                m.flat * 100.0,
                m.drivable * 100.0,
                m.steepest,
                m.reached * 100.0,
                if m.middle { " and the middle" } else { ", not the middle" },
                m.way,
            );
            let mut scene = scene(&ground);
            mark(&mut scene, [80.0, 80.0]);
            draw.picture(&names[0], &scene, &scene.above())?;
            draw.picture(&names[1], &scene, &scene.low())?;
        }
    }
    Ok(())
}

fn erosion(draw: &Draw) -> Done {
    let kinds = [("before", None), ("light", Some((0.4, 30))), ("heavy", Some((0.9, 200)))];
    for (kind, weather) in kinds {
        let name = format!("erosion-{kind}");
        if !draw.wants(&name) {
            continue;
        }
        let mut ground = level(5)?;
        // New ground, stopped before its own weather.
        let hills = Regenerate { stop: Some(RISES), rise: Some(20.0), ..Regenerate::new(Area::All, Style::Hills, 2) };
        ground.apply(&Op::Regenerate(hills))?;
        if let Some((rain, time)) = weather {
            ground.apply(&Op::Erode(Erode { rain, time, ..Erode::new(Area::All) }))?;
        }
        look(&mut ground, Look::GrassAndRock)?;
        let mut scene = scene(&ground);
        mark(&mut scene, [80.0, 60.0]);
        let camera = Camera::new(V([80.0, -34.0, 72.0]), V([80.0, 66.0, 0.0]), 58.0);
        draw.picture(&name, &scene, &camera)?;
    }
    Ok(())
}

fn dab(brush: Brush, at: [f32; 2], radius: f32, soft: f32) -> Op {
    Op::Stroke(Stroke { soft, ..Stroke::new(brush, vec![at], radius) })
}

/// Every hand tool, each on a map of its own, level but for what the tool
/// needs to work on.
fn tools(draw: &Draw) -> Done {
    const MIDDLE: [f32; 2] = [48.0, 48.0];
    let rough = |seed: u32| Brush::Noise { by: 6.0, scale: 26.0, octaves: 3, seed, ridged: false };
    let star = (0..10u8).map(|k| {
        let (s, c) = (f32::from(k) * 36.0).to_radians().sin_cos();
        let r = if k % 2 == 0 { 26.0 } else { 15.0 };
        [48.0 + c * r, 48.0 + s * r]
    });
    let subjects: [(&str, Vec<Op>, [f64; 2]); 8] = [
        ("hill", vec![dab(Brush::Raise { by: 9.0 }, MIDDLE, 24.0, 1.0)], [48.0, 48.0]),
        ("dig", vec![dab(Brush::Raise { by: -7.0 }, MIDDLE, 22.0, 0.8)], [48.0, 48.0]),
        (
            "ramp",
            vec![Op::Ramp(Ramp {
                path: vec![[18.0, 48.0, 0.0], [52.0, 48.0, 8.0], [72.0, 48.0, 8.0]],
                width: 9.0,
                soft: 7.0,
                side: Side::Both,
            })],
            [34.0, 48.0],
        ),
        (
            "flatten",
            vec![
                dab(rough(4), MIDDLE, 46.0, 0.4),
                dab(Brush::Flatten { to: Some(2.0), amount: 1.0, side: Side::Both, lean: [0.0; 2] }, MIDDLE, 20.0, 0.3),
            ],
            [48.0, 48.0],
        ),
        (
            "slice",
            vec![Op::Slice(Slice { line: [[8.0, 36.0], [88.0, 62.0]], by: 6.0, wall: 1.0, reach: None })],
            [48.0, 42.0],
        ),
        (
            "extrude",
            vec![Op::Extrude(Extrude { outline: star.collect(), by: 6.0, wall: 1.0, flat: false })],
            [48.0, 48.0],
        ),
        (
            "mirrored-half",
            vec![
                dab(rough(7), [24.0, 48.0], 40.0, 0.5),
                dab(Brush::Raise { by: 8.0 }, [24.0, 60.0], 14.0, 0.7),
                Op::Mirror(Mirror { line: [[48.0, 0.0], [48.0, 96.0]], symmetry: Symmetry::Mirror, seam: 4.0 }),
            ],
            [48.0, 30.0],
        ),
        (
            "water-level",
            vec![
                dab(rough(9), MIDDLE, 46.0, 0.4),
                dab(Brush::Raise { by: -6.0 }, MIDDLE, 34.0, 1.0),
                Op::Water { level: Some(-1.5) },
            ],
            [26.0, 22.0],
        ),
    ];
    for (name, ops, at) in subjects {
        let name = format!("tool-{name}");
        if !draw.wants(&name) {
            continue;
        }
        let mut ground = level(3)?;
        for op in &ops {
            ground.apply(op)?;
        }
        look(&mut ground, Look::GrassAndRock)?;
        let mut scene = scene(&ground);
        mark(&mut scene, at);
        let camera = Camera::new(V([14.0, -30.0, 42.0]), V([49.0, 46.0, 0.0]), 50.0);
        draw.picture(&name, &scene, &camera)?;
    }
    Ok(())
}

fn main() -> Done {
    let mut args = std::env::args().skip(1);
    let folder = match (args.next(), std::env::var_os("RUSH_KEEP")) {
        (Some(folder), _) => PathBuf::from(folder),
        (None, Some(keep)) => Path::new(&keep).join("ground"),
        (None, None) => return Err("name a folder for the pictures: draw FOLDER [WORD]".into()),
    };
    std::fs::create_dir_all(&folder)?;
    let draw = Draw { folder, word: args.next().unwrap_or_default() };
    styles(&draw)?;
    erosion(&draw)?;
    tools(&draw)
}
