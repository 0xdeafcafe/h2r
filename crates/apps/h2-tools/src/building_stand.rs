//! `h2 building stand FILE... --out DIR`: buildings as the game shows them
//! (docs/tools/building-chunks/building-chunks.md, "In the game's own
//! picture"). Each is stood on the ground of a new map, in its own
//! materials, and `level-view` draws it from where a player would see it,
//! with a Spartan by the door. The maps hold the disc's own geometry, so
//! the folder must be outside the Git checkout.
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use agent_proto::{Client, Endpoint};
use anyhow::{Context, Result, anyhow, bail};
use building_chunks::{Form, Held, WayIn, footing};
use building_kit::geom::{Vec2, Vec3};
use content_kit::stage::Player;
use ground_edit::{Ground, Recipe, Step};
use level_read::chunks::{Ready, styles};
use level_read::cutter::{OffDisc, building_key};
use map::{FourCC, Map};
use serde_json::{Value, json};
use starter_map::placed::{self, BUILDINGS, Building, Placements, Stand};
use starter_map::{FIRST, Kind, Request, Template};

use super::building_cmd::{self, HELP};

/// The program that draws a level, beside this one.
const VIEWER: &str = "level-view";
const PICTURE: [u32; 2] = [1600, 900];
/// The game's lens: degrees across a picture four wide and three high. A
/// wider picture sees more to the sides.
const FOV: f32 = 70.0;
/// The share of the picture a whole building may fill.
const FILLS: f32 = 0.88;
/// A player's eye over the ground, in world units.
const EYE: f32 = 0.62;
/// How far before the door a player stands to look at it.
const BEFORE: f32 = 2.75;
/// The nearest and the furthest a whole building is seen from.
const AWAY: [f32; 2] = [4.0, 60.0];
/// The steps between the places of [`WayIn::path`].
const PACE: f32 = 0.25;

const STARTS: Duration = Duration::from_secs(20);
const READS: Duration = Duration::from_secs(300);
const ASKS: Duration = Duration::from_millis(100);

#[derive(Debug)]
struct Opts {
    files: Vec<PathBuf>,
    out: PathBuf,
    disc: Option<PathBuf>,
    viewer: Option<PathBuf>,
    /// Build maps that are there already.
    again: bool,
    pictures: bool,
}

fn parse(args: Vec<String>) -> Result<Opts> {
    let (mut files, mut out, mut disc, mut viewer) = (Vec::new(), None, None, None);
    let (mut again, mut pictures) = (false, true);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut next = |what: &str| {
            let next = args.next().map(PathBuf::from);
            next.with_context(|| format!("{a} needs {what}"))
        };
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--out" => out = Some(next("DIR")?),
            "--disc" => disc = Some(next("ISO")?),
            "--viewer" => viewer = Some(next("PROGRAM")?),
            "--again" => again = true,
            "--no-pictures" => pictures = false,
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => files.push(PathBuf::from(a)),
        }
    }
    if files.is_empty() {
        return Err(HELP.error("stand needs a building's FILE, or a folder of them"));
    }
    Ok(Opts {
        files,
        out: out.ok_or_else(|| HELP.error("stand needs --out DIR"))?,
        disc,
        viewer,
        again,
        pictures,
    })
}

/// The buildings' files named, and those in the folders named.
fn files(named: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for at in named {
        if !at.is_dir() {
            out.push(at.clone());
            continue;
        }
        let read = std::fs::read_dir(at).with_context(|| at.display().to_string())?;
        let mut inside: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
        inside.retain(|p| p.extension().is_some_and(|e| e == "yaml"));
        inside.sort();
        if inside.is_empty() {
            bail!("{} holds no building's file", at.display());
        }
        out.extend(inside);
    }
    Ok(out)
}

/// The names of the buildings' files, which their maps have too.
fn title(file: &Path) -> Result<String> {
    let name = file.file_stem().and_then(|s| s.to_str());
    Ok(name.context("a building's file has a name")?.to_owned())
}

/// A building stood in its map.
struct Stood {
    /// The map's.
    name: String,
    /// In the map: the box round it, its corners.
    corners: [Vec3; 8],
    /// Level and one long: the side it is looked at from.
    out: Vec2,
    way: Option<WayIn>,
    ground: Ground,
    /// Its map was built just now, so it has no bake or an old one.
    is_new: bool,
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let o = parse(args)?;
    hud_kit::preview::guard(&o.out)?;
    let files = files(&o.files)?;
    // Before the long work.
    let viewer = o.pictures.then(|| program(o.viewer.as_deref()));
    let viewer = viewer.transpose()?;
    let data = std::path::absolute(&o.out)?.join("data");
    std::fs::create_dir_all(&data).with_context(|| format!("create {}", data.display()))?;
    let (source, _) = building_cmd::open(o.disc.clone())?;
    let off = OffDisc {
        source,
        cache: agent_proto::cache_dir(),
        elsewhere: None,
    };
    let template = Template::named(FIRST)?;
    let sun = sun(&template, &off)?;

    let mut read: BTreeMap<String, Ready> = BTreeMap::new();
    let mut stood = Vec::new();
    let mut unlit = Vec::new();
    for file in &files {
        let start = Instant::now();
        let text = std::fs::read_to_string(file).with_context(|| file.display().to_string())?;
        let form = Form::parse(&text).with_context(|| file.display().to_string())?;
        if !read.contains_key(&form.style) {
            let style = styles(&off.source)?
                .into_iter()
                .find(|s| s.key == form.style);
            let style = style.with_context(|| format!("no style {} on this disc", form.style))?;
            let ready = Ready::open(&off.cache, &off.source, &style, false)?;
            read.insert(form.style.clone(), ready);
        }
        let ready = &read[&form.style];
        let held = ready.styled.hold_form(&form)?;
        let (one, says) = stand(&o, &data, &off, &template, sun, ready, &held, &form, file)?;
        let took = start.elapsed().as_secs_f32();
        println!("{}: {} in {took:.1} s", one.name, says.join("; "));
        let bakes = data.join("lightmaps").join(format!("{}-bsp0", one.name));
        if one.is_new || !bakes.is_dir() {
            unlit.push(one.name.clone());
        }
        stood.push(one);
    }
    if let Some(program) = viewer {
        let mut viewer = Viewer::start(&program, &o.out)?;
        for one in &stood {
            draw(&mut viewer, &o.out, &data, off.source.path(), one)
                .with_context(|| one.name.clone())?;
        }
    }
    if !unlit.is_empty() {
        println!(
            "\nBuilt since their last bake, or never baked, so the shade in them is flat: {}\nBake them, then run this again:\n  h2 lighting lightmaps {} --data {}",
            unlit.len(),
            unlit.join(" "),
            data.display()
        );
    }
    println!("Written to {}", o.out.display());
    Ok(())
}

/// The way to the sun of the template's sky: degrees from +x towards +y.
fn sun(template: &Template, off: &OffDisc) -> Result<f32> {
    let disc = |stem: &str| off.map(stem);
    let bare = template.clone().with_land(None);
    let (dressed, _) = bare.prepared(Kind::Multiplayer, &disc)?;
    // Where the sun is does not depend on the player.
    let any = Player {
        height: 0.7,
        radius: 0.2,
    };
    Ok(dressed.lit_layout(any)?.lights.sun.azimuth)
}

/// The quarter turn that has `out`, a side of the building's, face the sun.
fn turned(out: Vec2, sun: f32) -> f32 {
    let own = out[1].atan2(out[0]).to_degrees();
    (((sun - own) / 90.0).round() * 90.0).rem_euclid(360.0)
}

/// Stands a building in a map of its own, unless it stands there already.
/// What was done, too.
#[allow(clippy::too_many_arguments)]
fn stand(
    o: &Opts,
    data: &Path,
    off: &OffDisc,
    template: &Template,
    sun: f32,
    ready: &Ready,
    held: &Held,
    form: &Form,
    file: &Path,
) -> Result<(Stood, Vec<String>)> {
    let title = title(file)?;
    let mut says = Vec::new();
    let way = ready.styled.way_in(held);
    if way.is_none() {
        says.push("it has no way in".into());
    }
    let out = way.as_ref().map_or([1.0, 0.0], |w| w.to.map(|x| -x));
    let land = template
        .land
        .as_ref()
        .context("the template has no ground")?;
    let level = land.sheet.make().map_err(|e| anyhow!("{e}"))?;
    let z = level.at_place([0.0; 2]).context("no ground there")?.z;
    let stand = Stand {
        at: [0.0, 0.0, z],
        turn: turned(out, sun),
    };

    let frame = ready.styled.frame(held);
    let feet = footing(&held.mass);
    let ring = |r: &Vec<Vec3>| r.iter().map(|p| frame.point(*p)).collect();
    let rims: Vec<Vec<Vec3>> = feet.rims.iter().map(ring).collect();
    let pads: Vec<Vec<Vec3>> = feet.pads.iter().map(ring).collect();
    let mut sheet = land.sheet.clone();
    let ops = placed::meet(1, &stand, &rims, &pads);
    sheet.steps.push(Step::new(format!("Stand {title}"), ops));
    let ground = match sheet.make() {
        Ok(ground) => ground,
        Err(why) => {
            says.push(format!("the ground does not meet it: {why}"));
            sheet = land.sheet.clone();
            level
        }
    };

    let mut request = Request::new(&title, Kind::Multiplayer)?;
    request.shared = Some(off.source.path().to_path_buf());
    let name = request.name.clone();
    let building = Building {
        key: building_key(&name, form)?,
        name: title.clone(),
        file: file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    };
    let mut placements = Placements::default();
    let add = placements.add_building(&building, stand, None);
    add.map_err(|why| anyhow!(why))?;
    let dir = content::store::maps_dir(data).join(&name);
    let had = starter_map::load_placed(&dir, &name)?;
    let is_there = !o.again && had.stands_as(&placements) && is_of_this_build(&dir);
    if is_there {
        says.push("its map is there".into());
    } else {
        build(
            data,
            off,
            template,
            sheet,
            &request,
            ready,
            held,
            &building,
            &placements,
        )?;
        says.push("its map is built".into());
    }

    let ([low, high], _) = held.mass.standing().context("nothing of it stands")?;
    let corner = |i: usize| {
        let of = |k: usize| if i >> k & 1 == 0 { low[k] } else { high[k] };
        stand.point(frame.point([of(0), of(1), of(2).max(0.0)]))
    };
    let vector = |[x, y]: Vec2| {
        let [x, y, _] = stand.vector([x, y, 0.0]);
        [x, y]
    };
    let way = way.map(|w| WayIn {
        door: stand.point(w.door),
        to: vector(w.to),
        path: w.path.iter().map(|p| stand.point(*p)).collect(),
        beside: stand.point(w.beside),
    });
    let stood = Stood {
        name,
        corners: std::array::from_fn(corner),
        out: vector(out),
        way,
        ground,
        is_new: !is_there,
    };
    Ok((stood, says))
}

/// Whether the map in `dir` was built as this build does it. What an older
/// one built may be cut or drawn another way.
fn is_of_this_build(dir: &Path) -> bool {
    let read = std::fs::read(dir.join("report.json")).ok();
    let report: Option<Value> = read.and_then(|b| serde_json::from_slice(&b).ok());
    report.is_some_and(|r| r["version"].as_u64() == Some(starter_map::VERSION.into()))
}

#[allow(clippy::too_many_arguments)]
fn build(
    data: &Path,
    off: &OffDisc,
    template: &Template,
    sheet: Recipe,
    request: &Request,
    ready: &Ready,
    held: &Held,
    building: &Building,
    placements: &Placements,
) -> Result<()> {
    let disc = |stem: &str| off.map(stem);
    let mut template = template.clone();
    if let Some(land) = &mut template.land {
        land.sheet = sheet;
    }
    let styled = &ready.styled;
    let pictures = data.join(BUILDINGS);
    let pictures = ready.textures(&off.source, &pictures, &styled.materials_of(held))?;
    let picture = |m| pictures.get(&m).cloned();
    let standing = styled.standing(held, &building.key, &building.name, &picture);
    placed::keep_building(data, &standing.packed)?;
    let built = starter_map::build(&template, request, &disc)?;
    // The one before was made here too: it is not kept.
    let before = content::store::maps_dir(data).join(&request.name);
    if before.exists() {
        std::fs::remove_dir_all(&before).with_context(|| format!("remove {}", before.display()))?;
    }
    starter_map::write(&built, data, false)?;
    starter_map::place_structures(data, &request.name, placements, &disc)?;
    Ok(())
}

/// Where a picture is taken from: angles in radians.
#[derive(Copy, Clone, Debug, PartialEq)]
struct View {
    eye: Vec3,
    yaw: f32,
    pitch: f32,
}

impl View {
    fn towards(eye: Vec3, at: Vec3) -> View {
        let [x, y, z] = [0, 1, 2].map(|k| at[k] - eye[k]);
        View {
            eye,
            yaw: y.atan2(x),
            pitch: z.atan2(x.hypot(y)).clamp(-1.5, 1.5),
        }
    }

    /// Whether all of `points` are well inside the picture.
    fn holds(&self, points: &[Vec3]) -> bool {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        let up = (FOV.to_radians() * 0.5).tan() * 0.75;
        let across = up * PICTURE[0] as f32 / PICTURE[1] as f32;
        points.iter().all(|p| {
            let [x, y, z] = [0, 1, 2].map(|k| p[k] - self.eye[k]);
            let level = x * cy + y * sy;
            let ahead = level * cp + z * sp;
            let side = y * cy - x * sy;
            let high = z * cp - level * sp;
            ahead > 0.0 && side.abs() <= FILLS * across * ahead && high.abs() <= FILLS * up * ahead
        })
    }
}

/// The nearest place `way` from the middle of `corners` that sees all of
/// them, the eye `over` the ground there.
fn whole(corners: &[Vec3; 8], way: Vec2, over: f32, ground: &dyn Fn(Vec2) -> f32) -> View {
    let middle: Vec3 = [0, 1, 2].map(|k| corners.iter().map(|p| p[k]).sum::<f32>() / 8.0);
    let mut far = AWAY[0];
    loop {
        let at = [0, 1].map(|k| middle[k] + far * way[k]);
        let view = View::towards([at[0], at[1], ground(at) + over], middle);
        if far >= AWAY[1] || view.holds(corners) {
            return view;
        }
        far *= 1.04;
    }
}

/// `way` turned by some degrees.
fn aside(way: Vec2, degrees: f32) -> Vec2 {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * way[0] - s * way[1], s * way[0] + c * way[1]]
}

/// Where a player stands `far` before the door, on the way to it.
fn before(way: &WayIn, far: f32) -> Vec3 {
    let steps = (far / PACE).round() as usize;
    let last = way.path.len().saturating_sub(1);
    if let Some(at) = last.checked_sub(steps) {
        return way.path[at];
    }
    let more = far - last as f32 * PACE;
    let [x, y, z] = way.path.first().copied().unwrap_or(way.door);
    [x - more * way.to[0], y - more * way.to[1], z]
}

/// The pictures of a building, each by the end of its file's name.
fn views(one: &Stood) -> Vec<(&'static str, View)> {
    let ground = |at: Vec2| {
        let high = one.ground.at_place(at).map(|p| p.z);
        high.unwrap_or(one.corners[0][2])
    };
    let high = one.corners[7][2] - one.corners[0][2];
    let mut out = vec![
        // From the air, half a side on.
        (
            "whole",
            whole(&one.corners, aside(one.out, 35.0), high + 3.0, &ground),
        ),
        (
            "near",
            whole(&one.corners, aside(one.out, 12.0), EYE, &ground),
        ),
    ];
    if let Some(way) = &one.way {
        let raised = |[x, y, z]: Vec3, by: f32| [x, y, z + by];
        let on = |by: f32| [0, 1, 2].map(|k| way.door[k] + by * [way.to[0], way.to[1], 0.0][k]);
        let from = raised(before(way, BEFORE), EYE);
        out.push(("door", View::towards(from, raised(on(1.0), 0.75))));
        let from = raised(way.door, EYE);
        out.push(("inside", View::towards(from, raised(on(4.0), 0.5))));
    }
    out
}

/// The Spartan, as `level.place` takes one: beside the door, his back to it.
fn spartan(one: &Stood, tag: u32) -> Value {
    let at = one.way.as_ref().map(|w| w.beside).unwrap_or_else(|| {
        // Nowhere to go in: a little before the middle of its front.
        let middle: Vec3 = [0, 1, 2].map(|k| one.corners.iter().map(|p| p[k]).sum::<f32>() / 8.0);
        let depth = |p: &Vec3| (p[0] - middle[0]) * one.out[0] + (p[1] - middle[1]) * one.out[1];
        let front = one.corners.iter().map(depth).fold(0.0, f32::max) + 1.0;
        let [x, y] = [0, 1].map(|k| middle[k] + front * one.out[k]);
        let z = one.ground.at_place([x, y]).map(|p| p.z);
        [x, y, z.unwrap_or(one.corners[0][2])]
    });
    let [x, y] = one.out;
    json!({
        "block": "scenery",
        "index": 0,
        "position": at,
        "axes": [[x, y, 0.0], [-y, x, 0.0], [0.0, 0.0, 1.0]],
        "scale": 1.0,
        "object": tag,
    })
}

/// Takes a building's pictures.
fn draw(viewer: &mut Viewer, out: &Path, data: &Path, disc: &Path, one: &Stood) -> Result<()> {
    let biped = Template::named(FIRST)?.multiplayer.biped;
    let bytes = starter_map::package_map(data, &one.name)?;
    let read = Map::from_reader(Cursor::new(&bytes[..]))?;
    let is_he = |t: &&map::Tag| {
        let name = t.name.as_deref();
        t.group == FourCC(*b"bipd") && name.is_some_and(|n| n.eq_ignore_ascii_case(&biped))
    };
    let tag = read.tags().iter().find(is_he).map(|t| t.id.0);
    let tag = tag.with_context(|| format!("the map has no {biped}"))?;
    let file = viewer.dir.join(format!("{}.map", one.name));
    std::fs::write(&file, &bytes).with_context(|| file.display().to_string())?;

    let opened = viewer.call(
        "level.open",
        json!({
            "name": one.name,
            "map": file,
            "shared": disc,
            "discs": [disc],
            "bakes": {"checkout": cli_common::repo_root(), "data": data},
            "custom": true,
            "objects": [format!("bipd:{biped}")],
        }),
    )?;
    let status = viewer.ready()?;
    let gaps = status["gaps"].as_array().into_iter().flatten();
    for gap in gaps.filter_map(Value::as_str) {
        eprintln!("{}: not drawn: {gap}", one.name);
    }
    viewer.call(
        "level.place",
        json!({"serial": opened["serial"], "placements": [spartan(one, tag)]}),
    )?;
    for (what, view) in views(one) {
        let View { eye, yaw, pitch } = view;
        viewer.call(
            "render.view",
            json!({"eye": eye, "yaw": yaw, "pitch": pitch, "fov": FOV}),
        )?;
        let taken = viewer.call("render.capture", Value::Null)?;
        let taken = taken["path"].as_str().context("no picture was taken")?;
        let to = out.join(format!("{}-{what}.png", one.name));
        std::fs::copy(taken, &to).with_context(|| to.display().to_string())?;
        let _ = std::fs::remove_file(taken);
        println!("{}", to.display());
    }
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// The program to draw with: the one named, or the one beside this.
fn program(named: Option<&Path>) -> Result<PathBuf> {
    let beside = || -> Result<PathBuf> {
        let own = std::env::current_exe()?;
        Ok(own.with_file_name(format!("{VIEWER}{}", std::env::consts::EXE_SUFFIX)))
    };
    let program = named.map_or_else(beside, |p| Ok(p.to_path_buf()))?;
    if !program.is_file() {
        bail!(
            "{} is not there: build it with `cargo build -p {VIEWER}`, or name it with --viewer",
            program.display()
        );
    }
    Ok(program)
}

/// `level-view`, told what to draw on its socket
/// (docs/apps/studio/level-view.md, "Interfaces"). Its own types are in a
/// crate with the renderer, which these tools do without.
struct Viewer {
    child: Child,
    client: Client,
    /// For its socket and the map it shows.
    dir: PathBuf,
}

impl Viewer {
    fn start(program: &Path, out: &Path) -> Result<Viewer> {
        // A socket's path is short, and a Mac's own temporary folder is not.
        let tmp: PathBuf = if cfg!(unix) {
            "/tmp".into()
        } else {
            std::env::temp_dir()
        };
        let dir = tmp.join(format!("h2-stand-{}", std::process::id()));
        std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
        let socket = dir.join("s");
        let log = out.join(format!("{VIEWER}.log"));
        let says = std::fs::File::create(&log).with_context(|| log.display().to_string())?;
        let mut child = Command::new(program)
            .arg("--socket")
            .arg(&socket)
            // It ends when this does.
            .env(
                agent_proto::editor::PARENT_ENV,
                std::process::id().to_string(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(says)
            .spawn()
            .with_context(|| format!("start {}", program.display()))?;
        let begun = Instant::now();
        let client = loop {
            match Client::connect_to(&Endpoint::Unix(socket.clone())) {
                Ok(client) => break client,
                Err(why) => {
                    let ended = child.try_wait()?;
                    if ended.is_some() || begun.elapsed() > STARTS {
                        let _ = child.kill();
                        bail!("{VIEWER} does not answer ({why}): see {}", log.display());
                    }
                }
            }
            std::thread::sleep(ASKS);
        };
        client.set_timeout(Some(READS))?;
        let mut viewer = Viewer { child, client, dir };
        let [width, height] = PICTURE;
        viewer.call(
            "host.window.resize",
            json!({"width": width, "height": height}),
        )?;
        Ok(viewer)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let answer = self.client.call(method, params);
        answer.map_err(|why| anyhow!("{method}: {why}"))
    }

    /// Waits until the whole level is on show, and gives what is said of it.
    fn ready(&mut self) -> Result<Value> {
        let begun = Instant::now();
        loop {
            let status = self.call("level.status", Value::Null)?;
            let is_reading = status["reading"].as_bool().unwrap_or(false);
            match status["state"].as_str() {
                Some("ready") if !is_reading => return Ok(status),
                Some("failed") => bail!("the level does not open: {}", status["why"]),
                _ if begun.elapsed() > READS => bail!("the level is still {}", status["stage"]),
                _ => std::thread::sleep(ASKS),
            }
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Opts> {
        parse(line.split(' ').map(str::to_owned).collect())
    }

    /// 10 by 6 on level ground, 4 high, its door in the middle of +x.
    fn hall() -> Stood {
        Stood {
            name: "hall".into(),
            corners: std::array::from_fn(|i| {
                let of = |k: usize, half: f32| if i >> k & 1 == 0 { -half } else { half };
                [of(0, 5.0), of(1, 3.0), of(2, 2.0) + 2.0]
            }),
            out: [1.0, 0.0],
            way: Some(WayIn {
                door: [5.0, 0.0, 0.0],
                to: [-1.0, 0.0],
                path: vec![[5.5, 0.0, 0.0], [5.25, 0.0, 0.0], [5.0, 0.0, 0.0]],
                beside: [5.75, 0.75, 0.0],
            }),
            ground: Ground::flat([-3, -3], [6, 6], 0.0).unwrap(),
            is_new: true,
        }
    }

    #[test]
    fn stand_needs_buildings_and_a_folder() {
        let o = args("a.yaml b.yaml --out /x --again --viewer /v").unwrap();
        assert_eq!((o.files.len(), o.again, o.pictures), (2, true, true));
        assert_eq!(o.viewer.as_deref(), Some(Path::new("/v")));
        for wrong in [
            "--out /x",
            "a.yaml",
            "a.yaml --out",
            "a.yaml --out /x --fast",
        ] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_folder_gives_its_buildings_in_order() {
        let dir = tempfile::tempdir().unwrap();
        assert!(files(&[dir.path().to_path_buf()]).is_err());
        for name in ["b.yaml", "a.yaml", "a.png"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let found = files(&[dir.path().to_path_buf(), "c.yaml".into()]).unwrap();
        let names: Vec<String> = found.iter().map(|f| title(f).unwrap()).collect();
        assert_eq!(names, ["a", "b", "c"]);
    }

    #[test]
    fn a_map_an_older_build_made_is_built_again() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_of_this_build(dir.path()), "no report");
        for (version, is_of) in [
            (starter_map::VERSION, true),
            (starter_map::VERSION - 1, false),
        ] {
            let report = json!({"version": version}).to_string();
            std::fs::write(dir.path().join("report.json"), report).unwrap();
            assert_eq!(is_of_this_build(dir.path()), is_of, "{version}");
        }
    }

    #[test]
    fn the_side_looked_at_is_turned_to_the_sun() {
        for sun in [0.0, 50.0, 215.0, 340.0] {
            for out in [[1.0, 0.0], [0.0, -1.0], [-0.6, 0.8]] {
                let turn = turned(out, sun);
                assert_eq!(turn % 90.0, 0.0);
                let [x, y] = aside(out, turn);
                let off = (y.atan2(x).to_degrees() - sun).rem_euclid(360.0);
                assert!(off.min(360.0 - off) <= 45.01, "{sun} {out:?}: {off}");
            }
        }
    }

    #[test]
    fn a_building_is_seen_whole_and_its_door_at_a_players_height() {
        let one = hall();
        let views = views(&one);
        let names: Vec<&str> = views.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["whole", "near", "door", "inside"]);
        for (name, view) in &views[..2] {
            assert!(view.holds(&one.corners), "{name}: {view:?}");
            assert!(view.eye[0] > 5.0, "{name} is of its front: {view:?}");
        }
        assert!(views[0].1.eye[2] > 4.0 && views[0].1.pitch < 0.0);
        assert!((views[1].1.eye[2] - EYE).abs() < 0.01);
        let door = views[2].1;
        assert_eq!(door.eye, [5.0 + BEFORE, 0.0, EYE]);
        assert!(
            door.holds(&[[5.0, 0.0, 0.7], [5.75, 0.75, 0.5]]),
            "{door:?}"
        );
        let closer = View {
            eye: [5.5, 0.0, 1.0],
            ..door
        };
        assert!(!closer.holds(&one.corners));
    }

    #[test]
    fn a_player_stands_on_the_way_to_the_door() {
        let way = hall().way.unwrap();
        assert_eq!(before(&way, 0.25), [5.25, 0.0, 0.0]);
        assert_eq!(before(&way, 2.0), [7.0, 0.0, 0.0]);
    }

    #[test]
    fn the_spartan_stands_by_the_door_or_before_the_front() {
        let mut one = hall();
        let he = spartan(&one, 7);
        assert_eq!(he["position"], json!([5.75, 0.75, 0.0]));
        assert_eq!(
            (&he["object"], &he["axes"][0]),
            (&json!(7), &json!([1.0, 0.0, 0.0]))
        );
        one.way = None;
        assert_eq!(spartan(&one, 7)["position"], json!([6.0, 0.0, 0.0]));
        assert_eq!(views(&one).len(), 2);
    }

    #[test]
    fn a_viewer_that_is_not_there_is_named() {
        let why = program(Some(Path::new("/nowhere/viewer"))).unwrap_err();
        assert!(why.to_string().contains("--viewer"), "{why}");
    }
}
