//! A mission's films, as data: each film's scenes (`cine`), and each
//! scene's actors and shots (`cisc`). A shot has a camera for every tick,
//! and what is heard and seen in it. What happens when is in the mission's
//! own scripts, which name all of it by its place here.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use crate::tag::Struct;
use crate::{Error, FourCc, H3Map, Result, TagId};

/// The camera at one tick, in the frame of the scene's anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// In degrees, across a 4:3 picture. A wider picture shows more at its
    /// sides and as much from top to bottom.
    pub field_of_view: f32,
}

impl Camera {
    /// The field of view, when it is one a picture can have.
    pub fn degrees(&self) -> Option<f32> {
        let fov = self.field_of_view;
        (fov > 0.0 && fov < 180.0).then_some(fov)
    }
}

/// Somebody or something in a scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Actor {
    /// What the scripts call it.
    pub name: String,
    /// Its object, of any group: `None` for one the game itself brings.
    pub object: Option<TagId>,
    pub variant: String,
    /// The graph its clips are in.
    pub graph: Option<TagId>,
    /// It is the player's own body, in the colours the player chose.
    pub is_player: bool,
    /// What it holds or wears.
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attachment {
    /// Where on the actor.
    pub marker: String,
    /// The name of what is attached, when it is an actor of its own.
    pub name: String,
    /// The marker of it that goes there.
    pub own_marker: String,
    pub object: Option<TagId>,
}

/// A line of a shot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speech {
    pub sound: Option<TagId>,
    pub scale: f32,
    /// The tick of the shot it starts at.
    pub frame: usize,
    /// Who says it: an actor of the scene, by [`Actor::name`].
    pub speaker: String,
    /// The name of its words, in the mission's subtitles.
    pub subtitle: String,
}

/// Music, or the sounds of a shot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Music {
    pub sound: Option<TagId>,
    /// It ends here instead of starting.
    pub is_stop: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    pub effect: Option<TagId>,
    pub marker: String,
    /// The actor whose marker it is.
    pub actor: Option<usize>,
}

/// How an actor is lit in a shot, in place of some of the level's light.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// The share of the level's light he keeps.
    pub level_light: f32,
    pub lamps: Vec<Lamp>,
    /// How many lights that move with him he has besides.
    pub carried: usize,
}

/// A light on one actor, placed by two angles from the shot's first camera,
/// in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lamp {
    /// Round the line of sight, from above: 90 is from the right.
    pub direction: f32,
    /// From behind the camera at 0 to behind the actor at 180.
    pub front_back: f32,
    pub intensity: f32,
    pub color: [f32; 3],
}

impl Lamp {
    /// What a white surface facing it shows (default.xex `0x822b9110`).
    pub fn light(&self) -> [f32; 3] {
        let strength = (self.intensity.exp2() - 1.0).clamp(0.0, 1024.0);
        self.color.map(|c| c * strength)
    }

    /// Towards it from the actor, where `camera` is (`0x82300d90`).
    pub fn toward(&self, camera: &Camera) -> [f32; 3] {
        let (f, u) = (camera.forward, camera.up);
        let left = [u[1] * f[2] - u[2] * f[1], u[2] * f[0] - u[0] * f[2], u[0] * f[1] - u[1] * f[0]];
        let (sin, cos) = self.direction.to_radians().sin_cos();
        let (off, along) = self.front_back.to_radians().sin_cos();
        std::array::from_fn(|i| -(along * f[i] + sin * off * left[i] - cos * off * u[i]))
    }
}

/// An actor's look in a shot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub look: Option<TagId>,
    /// Who, by his place among the scene's actors.
    pub actor: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    pub cameras: Vec<Camera>,
    /// The camera whose picture the screens in the shot show, for every tick,
    /// empty when it is off.
    pub screen: Vec<Camera>,
    pub speech: Vec<Speech>,
    pub music: Vec<Music>,
    pub effects: Vec<Effect>,
    pub lights: Vec<Light>,
    /// How much darker all but the lamps is: 1 is eight stops.
    pub darker: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub name: String,
    /// The cutscene flag everything in it is placed from.
    pub anchor: String,
    pub actors: Vec<Actor>,
    pub shots: Vec<Shot>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Film {
    /// Its tag's path.
    pub path: String,
    pub name: String,
    /// The zone set it is played in.
    pub zone_set: Option<usize>,
    pub scenes: Vec<Scene>,
    /// The looks its shots give their actors, by [`TagId`].
    pub looks: BTreeMap<u32, Look>,
}

/// The name of a string ID.
type Named<'n> = &'n dyn Fn(u32) -> String;

fn rows<'a>(s: &'a Struct, field: &str) -> &'a [Struct] {
    s.block(field).unwrap_or_default()
}

fn tag(s: &Struct, field: &str) -> Option<TagId> {
    s.tag_ref(field).map(|r| r.datum).filter(|id| !id.is_none())
}

fn string(s: &Struct, field: &str, named: Named<'_>) -> String {
    s.int(field).map(|id| named(id as u32)).unwrap_or_default()
}

fn bit(s: &Struct, field: &str, bit: u32) -> bool {
    s.int(field).unwrap_or(0) & (1 << bit) != 0
}

fn three(s: &Struct, field: &str) -> [f32; 3] {
    let all = s.floats(field).unwrap_or_default();
    std::array::from_fn(|i| all.get(i).copied().unwrap_or(f32::NAN))
}

/// `player_appearance` and `arbiter_appearance`, of an actor's flags.
const PLAYERS: [u32; 2] = [5, 6];

impl Camera {
    /// A tick of a camera, whose lens is filmed on `film` millimetres. A
    /// frame stores an angle beside its focal length, worked out for film half
    /// as wide. Halo 3 never reads that one (`0x82292304`, `0x82291a38`).
    fn of(row: &Struct, film: f32) -> Self {
        let focal = row.float("focal_length").unwrap_or(f32::NAN);
        Self {
            position: three(row, "position"),
            forward: three(row, "forward"),
            up: three(row, "up"),
            field_of_view: 2.0 * (film / (2.0 * focal)).atan().to_degrees(),
        }
    }
}

impl Actor {
    fn of(row: &Struct, named: Named<'_>) -> Self {
        let attachments = rows(row, "attachments").iter().map(|a| Attachment {
            marker: string(a, "marker_name", named),
            name: a.text("object_name").unwrap_or_default(),
            own_marker: string(a, "object_marker_name", named),
            object: tag(a, "object"),
        });
        Self {
            name: row.text("name").unwrap_or_default(),
            object: tag(row, "object"),
            variant: string(row, "variant_name", named),
            graph: tag(row, "animation_graph"),
            is_player: PLAYERS.iter().any(|&b| bit(row, "flags", b)),
            attachments: attachments.collect(),
        }
    }
}

impl Shot {
    fn of(row: &Struct, film: f32, named: Named<'_>) -> Self {
        let speech = rows(row, "dialogue").iter().map(|s| Speech {
            sound: tag(s, "sound"),
            scale: s.float("scale").filter(|v| v.is_finite()).unwrap_or(1.0),
            frame: s.int("frame").and_then(|f| usize::try_from(f).ok()).unwrap_or(0),
            speaker: string(s, "speaker", named),
            subtitle: string(s, "subtitle", named),
        });
        let music = rows(row, "music").iter().map(|m| Music {
            sound: tag(m, "sound"),
            is_stop: bit(m, "flags", 0),
        });
        let effects = rows(row, "effects").iter().map(|e| Effect {
            effect: tag(e, "effect"),
            marker: string(e, "marker_name", named),
            actor: e.int("object_index").and_then(|i| usize::try_from(i).ok()),
        });
        let lights = rows(row, "lights").iter().map(|l| Light {
            look: tag(l, "light"),
            actor: l.int("object_index").and_then(|i| usize::try_from(i).ok()),
        });
        Self {
            cameras: rows(row, "frames").iter().map(|f| Camera::of(f, film)).collect(),
            screen: Vec::new(),
            speech: speech.collect(),
            music: music.collect(),
            effects: effects.collect(),
            lights: lights.collect(),
            darker: row.float("environment_darken").filter(|v| v.is_finite()).unwrap_or(0.0),
        }
    }
}

/// What the texture camera is called among a scene's other cameras.
const TEXTURE: &str = "texture";

/// The texture camera's frames in each shot of a scene. In a shot where it is
/// off for most ticks it is off.
fn screens(root: &Struct, film: f32, named: Named<'_>) -> Vec<Vec<Camera>> {
    let others = rows(root, "extra_cameras");
    let Some(camera) = others.iter().find(|c| string(c, "type", named) == TEXTURE) else {
        return Vec::new();
    };
    let shot = |shot: &Struct| {
        let frames = rows(shot, "frames");
        let on = frames.iter().filter(|f| bit(f, "flags", 0)).count();
        let is_on = on * 2 > frames.len();
        frames.iter().filter(|_| is_on).map(|f| Camera::of(f, film)).collect::<Vec<_>>()
    };
    rows(camera, "shots").iter().map(shot).collect()
}

impl Scene {
    /// A scene from the root of its `cisc`, filmed on `film` millimetres.
    pub fn of(root: &Struct, film: f32, named: Named<'_>) -> Self {
        let mut shots: Vec<_> = rows(root, "shots")
            .iter()
            .map(|s| Shot::of(s, film, named))
            .collect();
        for (shot, screen) in shots.iter_mut().zip(screens(root, film, named)) {
            shot.screen = screen;
        }
        Self {
            name: string(root, "name", named),
            anchor: root.text("anchor").unwrap_or_default(),
            actors: rows(root, "objects")
                .iter()
                .map(|o| Actor::of(o, named))
                .collect(),
            shots,
        }
    }
}

/// The films a mission's scenario lists, in its order: a script names one by
/// its row, so one that doesn't read is there as `Err`.
pub fn read<R: Read + Seek>(map: &mut H3Map<R>, scenario: &Struct) -> Vec<Result<Film>> {
    let listed: Vec<_> = rows(scenario, "cinematics")
        .iter()
        .map(|row| tag(row, "cinematic"))
        .collect();
    listed
        .into_iter()
        .map(|id| id.map_or_else(|| Ok(Film::default()), |id| film(map, id)))
        .collect()
}

/// How wide the film of every lens is, in millimetres, from the globals.
fn film_width<R: Read + Seek>(map: &mut H3Map<R>) -> Result<f32> {
    let globals = map.singleton(FourCc::new("matg").unwrap())?;
    let globals = map.read_typed(globals)?.root;
    let width = rows(&globals, "cinematics").first().and_then(|c| c.float("film_width"));
    let width = width.filter(|w| w.is_finite() && *w > 0.0);
    width.ok_or_else(|| Error::Invalid("the globals have no film width".into()))
}

fn film<R: Read + Seek>(map: &mut H3Map<R>, id: TagId) -> Result<Film> {
    let width = film_width(map)?;
    let root = map.read_typed(id)?.root;
    let mut film = Film {
        path: map.tag_name(id).unwrap_or_default().to_owned(),
        name: string(&root, "name", &|id| {
            map.string_id(id).unwrap_or_default().to_owned()
        }),
        zone_set: root
            .int("zone_set_index")
            .and_then(|i| usize::try_from(i).ok()),
        scenes: Vec::new(),
        looks: BTreeMap::new(),
    };
    for id in rows(&root, "scenes").iter().map(|row| tag(row, "scene")) {
        // A scene is named by its row too.
        let Some(id) = id else {
            film.scenes.push(Scene::default());
            continue;
        };
        let scene = map.read_typed(id)?.root;
        film.scenes.push(Scene::of(&scene, width, &|id| {
            map.string_id(id).unwrap_or_default().to_owned()
        }));
    }
    let lights = film.scenes.iter().flat_map(|s| &s.shots).flat_map(|s| &s.lights);
    for id in lights.filter_map(|l| l.look).collect::<Vec<_>>() {
        if !film.looks.contains_key(&id.0) {
            film.looks.insert(id.0, Look::of(&map.read_typed(id)?.root));
        }
    }
    Ok(film)
}

impl Look {
    fn of(root: &Struct) -> Self {
        let number = |s: &Struct, field| s.float(field).unwrap_or(0.0);
        let lamps = rows(root, "lamps").iter().map(|l| Lamp {
            direction: number(l, "direction"),
            front_back: number(l, "front_back"),
            intensity: number(l, "intensity"),
            color: three(l, "color"),
        });
        Self {
            level_light: number(root, "level_light"),
            lamps: lamps.collect(),
            carried: rows(root, "lights").len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tag::{TagMemory, read_root};
    use crate::{Error, FourCc, def};

    struct Mem(Vec<u8>);

    impl TagMemory for Mem {
        fn read_addr(&mut self, addr: u32, len: usize) -> Result<Vec<u8>> {
            let at = addr as usize;
            let bytes = self.0.get(at..at + len).map(<[u8]>::to_vec);
            bytes.ok_or_else(|| Error::Invalid(format!("{addr:#x} is past the invented tag")))
        }
    }

    impl Mem {
        fn words(&mut self, at: usize, words: &[u32]) {
            for (i, w) in words.iter().enumerate() {
                self.0[at + 4 * i..at + 4 * i + 4].copy_from_slice(&w.to_be_bytes());
            }
        }

        fn floats(&mut self, at: usize, floats: &[f32]) {
            self.words(at, &floats.iter().map(|f| f.to_bits()).collect::<Vec<_>>());
        }

        fn text(&mut self, at: usize, text: &str) {
            self.0[at..at + text.len()].copy_from_slice(text.as_bytes());
        }

        fn tag(&mut self, at: usize, group: &str, id: u32) {
            self.text(at, group);
            self.words(at + 12, &[id]);
        }
    }

    const OBJECTS: usize = 0x100;
    const SHOTS: usize = 0x200;
    const FRAMES: usize = 0x300;
    const SPEECH: usize = 0x400;
    const MUSIC: usize = 0x440;
    const EFFECTS: usize = 0x480;
    const OTHERS: usize = 0x500;
    const FILMED: usize = 0x540;

    /// A scene of one actor and one shot of two ticks, with a line, the end
    /// of a piece of music and an effect at the actor's hand. Another camera
    /// is on for the ticks `filmed` says.
    fn scene(filmed: [u32; 2]) -> Scene {
        let mut m = Mem(vec![0; 0x600]);
        m.words(0, &[7]);
        m.text(4, "flag_by_the_gate");
        m.words(0x3c, &[1, OBJECTS as u32, 0]);
        m.words(0x48, &[1, SHOTS as u32, 0]);
        m.text(OBJECTS, "a_guard");
        m.words(OBJECTS + 0x24, &[8]);
        m.tag(OBJECTS + 0x28, "jmad", 0x10);
        m.tag(OBJECTS + 0x38, "bipd", 0x11);
        m.words(OBJECTS + 0x48, &[1 << 5]);
        m.words(
            SHOTS + 0x38,
            &[
                1,
                SPEECH as u32,
                0,
                1,
                MUSIC as u32,
                0,
                1,
                EFFECTS as u32,
                0,
            ],
        );
        m.words(SHOTS + 0x94, &[2, 2, FRAMES as u32, 0]);
        m.floats(FRAMES, &[1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 54.4322, 36.0, 35.0]);
        m.floats(FRAMES + 0x44 + 0x2c, &[90.0]);
        m.tag(SPEECH, "snd!", 0x12);
        m.words(SPEECH + 0x10, &[4]);
        m.floats(SPEECH + 0x14, &[0.5]);
        m.words(SPEECH + 0x18, &[14]);
        m.words(SPEECH + 0x20, &[9]);
        m.words(MUSIC, &[1]);
        m.tag(MUSIC + 4, "lsnd", 0x13);
        m.tag(EFFECTS, "effe", 0x14);
        m.words(EFFECTS + 0x14, &[10, 0]);
        m.words(0x54, &[1, OTHERS as u32, 0]);
        m.words(OTHERS, &[11, 12, 1, OTHERS as u32 + 0x20, 0]);
        m.words(OTHERS + 0x20, &[2, FILMED as u32, 0]);
        for (i, flags) in filmed.into_iter().enumerate() {
            m.words(FILMED + 0x48 * i, &[flags]);
            m.floats(FILMED + 0x48 * i + 4, &[4.0, 5.0, 6.0]);
            m.floats(FILMED + 0x48 * i + 0x28, &[50.7, 36.0, 38.0]);
        }
        let layout = def::group(FourCc::new("cisc").unwrap()).unwrap();
        let root = read_root(&mut m, TagId(0), 0, layout).unwrap().root;
        Scene::of(&root, 76.0, &|id| match id {
            12 => TEXTURE.to_owned(),
            _ => format!("name {id}"),
        })
    }

    #[test]
    fn a_scene_has_its_actors_and_its_shots() {
        let scene = scene([0, 0]);
        assert_eq!(
            (scene.name.as_str(), scene.anchor.as_str()),
            ("name 7", "flag_by_the_gate")
        );
        let [guard] = &scene.actors[..] else {
            panic!("one actor")
        };
        assert_eq!(
            (guard.name.as_str(), guard.variant.as_str()),
            ("a_guard", "name 8")
        );
        assert_eq!(
            (guard.graph, guard.object),
            (Some(TagId(0x10)), Some(TagId(0x11)))
        );
        assert!(guard.is_player);
        let [shot] = &scene.shots[..] else {
            panic!("one shot")
        };
        assert_eq!(shot.cameras.len(), 2);
        assert_eq!(shot.cameras[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(
            (shot.cameras[0].forward, shot.cameras[0].up),
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0])
        );
        assert_eq!(
            shot.speech,
            [Speech {
                sound: Some(TagId(0x12)),
                scale: 0.5,
                frame: 4,
                speaker: "name 14".into(),
                subtitle: "name 9".into()
            }]
        );
        assert_eq!(
            shot.music,
            [Music {
                sound: Some(TagId(0x13)),
                is_stop: true
            }]
        );
        assert_eq!(
            shot.effects,
            [Effect {
                effect: Some(TagId(0x14)),
                marker: "name 10".into(),
                actor: Some(0)
            }]
        );
    }

    #[test]
    fn a_shot_has_the_camera_its_screens_show_while_that_is_on() {
        let screen = |filmed| scene(filmed).shots.remove(0).screen;
        let on = screen([1, 1]);
        assert_eq!(on.len(), 2);
        assert_eq!(
            (on[1].position, on[1].degrees()),
            ([4.0, 5.0, 6.0], Some(90.0))
        );
        assert!(screen([0, 0]).is_empty());
        assert!(screen([1, 0]).is_empty(), "one tick of it is a leftover");
    }

    #[test]
    fn a_lamp_is_placed_from_the_camera() {
        // Looking along y: its left is -x.
        let camera = Camera { forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], ..Camera::default() };
        let toward = |direction, front_back| {
            let lamp = Lamp { direction, front_back, ..Lamp::default() };
            lamp.toward(&camera).map(|v| v.round() as i32)
        };
        assert_eq!(toward(0.0, 0.0), [0, -1, 0], "from the camera");
        assert_eq!(toward(0.0, 180.0), [0, 1, 0], "from behind him");
        assert_eq!(toward(0.0, 90.0), [0, 0, 1], "from above");
        assert_eq!(toward(90.0, 90.0), [1, 0, 0], "from the right");
        let lamp = Lamp { intensity: 2.0, color: [1.0, 0.5, 0.0], ..Lamp::default() };
        assert_eq!(lamp.light(), [3.0, 1.5, 0.0]);
    }

    #[test]
    fn a_lens_is_its_focal_length_on_the_globals_film() {
        let shot = scene([0, 0]).shots.remove(0);
        let [near, far] = [0, 1].map(|i| shot.cameras[i].degrees().unwrap());
        assert!((near - 94.707).abs() < 0.01, "{near}");
        assert!((far - 45.784).abs() < 0.01, "{far}");
        let lens = |field_of_view| {
            Camera {
                field_of_view,
                ..Camera::default()
            }
            .degrees()
        };
        assert_eq!(lens(60.0), Some(60.0));
        for none in [0.0, -1.0, 200.0, f32::NAN] {
            assert_eq!(lens(none), None);
        }
    }
}
