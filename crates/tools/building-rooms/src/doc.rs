//! A building's own file: rooms and pieces by name, with where each stands.
//! It holds no geometry; the pieces are read from the player's disc each
//! time.

use building_kit::geom::{Transform, Vec3};
use building_kit::{Grade, ModuleId};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

const VERSION: u32 = 1;
pub const MOST_FLOORS: usize = 8;
/// A floor's height, in units.
pub const HEIGHT: [f32; 2] = [1.0, 12.0];
/// A room's side, in units.
pub const SIDE: [f32; 2] = [1.0, 60.0];

/// Marks the file: one made of whole structures has no such word.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Made {
    Pieces,
}

/// Whether what is put on one side comes on the other too.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    #[default]
    Apart,
    Mirrored,
}

/// How a room is lit. No lamp is made up for one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    /// By its doorways and windows.
    #[default]
    Openings,
    /// By a gap left in the middle of its roof.
    RoofGap,
    /// It is open to the sky.
    Sky,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    pub version: u32,
    pub made: Made,
    /// A `building_kit::Style::key`.
    pub style: String,
    /// What filling its open edges draws lots by.
    pub seed: u64,
    /// From one floor to the next, in units.
    pub floor_height: f32,
    #[serde(default)]
    pub sides: Sides,
    /// The share of edges that are closed with a broken piece, from 0 to 1.
    #[serde(default)]
    pub broken: f32,
    /// The lowest first.
    pub floors: Vec<Floor>,
    pub rooms: Vec<Room>,
    #[serde(default)]
    pub pieces: Vec<Placed>,
    /// The number the next room or piece gets. None comes twice.
    pub next: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub name: String,
}

/// A room: a box the pieces in it are named by, and that filling keeps to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub id: u32,
    pub name: String,
    /// Into [`Building::floors`].
    pub floor: usize,
    pub middle: [f32; 2],
    /// Along x, along y and up.
    pub size: Vec3,
    /// The material its floors are built in, instead of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<String>,
    /// The doorways filling gives it.
    #[serde(default = "one")]
    pub ways_in: u32,
    #[serde(default)]
    pub light: Light,
}

/// A piece where it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub id: u32,
    pub module: ModuleId,
    pub at: Transform,
    /// The room it is of; `None` is outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<u32>,
    /// How well it met what it was put against. `None` began the building.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "grade")]
    pub grade: Option<Grade>,
    /// Filling put it there, and may put another there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filled: bool,
    /// The piece it is the mirror image of, or that is one of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twin: Option<u32>,
}

fn one() -> u32 {
    1
}

mod grade {
    use building_kit::Grade;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    const NAMES: [(Grade, &str); 3] = [
        (Grade::Exact, "exact"),
        (Grade::Close, "close"),
        (Grade::NeedsTrim, "needs_trim"),
    ];

    pub fn serialize<S: Serializer>(grade: &Option<Grade>, s: S) -> Result<S::Ok, S::Error> {
        let name = NAMES.iter().find(|(g, _)| Some(*g) == *grade);
        match name {
            Some((_, name)) => s.serialize_str(name),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Grade>, D::Error> {
        let Some(own) = Option::<String>::deserialize(d)? else {
            return Ok(None);
        };
        let found = NAMES.iter().find(|(_, name)| *name == own);
        let found = found.ok_or_else(|| D::Error::custom(format!("no fit is called {own}")))?;
        Ok(Some(found.0))
    }
}

impl Room {
    /// Its box, on floors `height` apart.
    pub fn bounds(&self, height: f32) -> [Vec3; 2] {
        let base = self.floor as f32 * height;
        let half = [0.5 * self.size[0], 0.5 * self.size[1]];
        [
            [self.middle[0] - half[0], self.middle[1] - half[1], base],
            [self.middle[0] + half[0], self.middle[1] + half[1], base + self.size[2]],
        ]
    }
}

/// How far outside a box a point is; 0 in it.
pub(crate) fn outside(bounds: &[Vec3; 2], p: Vec3) -> f32 {
    let off = |k: usize| (bounds[0][k] - p[k]).max(p[k] - bounds[1][k]).max(0.0);
    let [x, y, z] = [off(0), off(1), off(2)];
    (x * x + y * y + z * z).sqrt()
}

impl Building {
    /// One floor with one empty room.
    pub fn new(style: &str) -> Building {
        let mut out = Building {
            version: VERSION,
            made: Made::Pieces,
            style: style.into(),
            seed: 1,
            floor_height: 3.0,
            sides: Sides::Apart,
            broken: 0.0,
            floors: vec![Floor {
                name: floor_name(0),
            }],
            rooms: Vec::new(),
            pieces: Vec::new(),
            next: 1,
        };
        out.add_room(0, [0.0, 0.0], [8.0, 8.0, 3.0]);
        out
    }

    /// Whether a building's file is one of these, and not one made of whole
    /// structures.
    pub fn is_one(yaml: &str) -> bool {
        #[derive(Deserialize)]
        struct Marked {
            made: Option<Made>,
        }
        serde_yaml_ng::from_str::<Marked>(yaml).is_ok_and(|m| m.made.is_some())
    }

    pub fn parse(yaml: &str) -> Result<Building> {
        let read: Building =
            serde_yaml_ng::from_str(yaml).map_err(|e| Error::Unread(e.to_string()))?;
        if read.version != VERSION {
            let says = format!("version {}, and this reads {VERSION}", read.version);
            return Err(Error::Unread(says));
        }
        read.is_whole().map_err(|why| Error::Unread(why.into()))?;
        Ok(read)
    }

    pub fn to_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(self).map_err(|e| Error::Unread(e.to_string()))
    }

    /// Nothing named that is not there, and no number that is none.
    fn is_whole(&self) -> std::result::Result<(), &'static str> {
        let is_fine = |x: f32| x.is_finite() && x.abs() < 1e5;
        if self.floors.is_empty() || self.floors.len() > MOST_FLOORS || self.rooms.is_empty() {
            return Err("it has no floor or no room, or too many floors");
        }
        if !(HEIGHT[0]..=HEIGHT[1]).contains(&self.floor_height) || !(0.0..=1.0).contains(&self.broken) {
            return Err("its floor height or how broken it is cannot be");
        }
        let room = |r: &Room| {
            r.floor < self.floors.len()
                && r.middle.iter().all(|x| is_fine(*x))
                && r.size.iter().all(|x| (SIDE[0]..=SIDE[1]).contains(x))
        };
        if !self.rooms.iter().all(room) {
            return Err("a room is on no floor, or its size cannot be");
        }
        let piece = |p: &Placed| {
            let [c, s] = p.at.turn;
            let is_turn = (c * c + s * s - 1.0).abs() < 1e-3;
            is_turn
                && p.at.offset.iter().all(|x| is_fine(*x))
                && p.room.is_none_or(|r| self.rooms.iter().any(|o| o.id == r))
        };
        if !self.pieces.iter().all(piece) {
            return Err("a piece is in no room, or stands nowhere");
        }
        let mut ids: Vec<u32> = self.rooms.iter().map(|r| r.id).collect();
        ids.extend(self.pieces.iter().map(|p| p.id));
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != count || ids.last().is_some_and(|last| *last >= self.next) {
            return Err("two of its rooms or pieces have one number");
        }
        Ok(())
    }

    /// A number no room or piece has had.
    pub(crate) fn number(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub fn room(&self, id: u32) -> Result<&Room> {
        self.rooms.iter().find(|r| r.id == id).ok_or(Error::NoRoom(id))
    }

    pub fn room_mut(&mut self, id: u32) -> Result<&mut Room> {
        self.rooms.iter_mut().find(|r| r.id == id).ok_or(Error::NoRoom(id))
    }

    pub fn piece(&self, id: u32) -> Result<&Placed> {
        self.pieces.iter().find(|p| p.id == id).ok_or(Error::NoPiece(id))
    }

    /// How many pieces a room has, or how many stand outside.
    pub fn count(&self, room: Option<u32>) -> usize {
        self.pieces.iter().filter(|p| p.room == room).count()
    }

    /// The room as people name one; `Outside` for none.
    pub fn called(&self, room: Option<u32>) -> &str {
        let found = room.and_then(|id| self.rooms.iter().find(|r| r.id == id));
        found.map_or("Outside", |r| &r.name)
    }

    /// Where the two sides mirror each other: across x, in the middle of the
    /// first room.
    pub fn mirror(&self) -> Option<f32> {
        let first = self.rooms.first()?;
        (self.sides == Sides::Mirrored).then_some(first.middle[0])
    }

    /// A new empty room. It has a name that is free.
    pub fn add_room(&mut self, floor: usize, middle: [f32; 2], size: Vec3) -> u32 {
        let id = self.number();
        let is_free = |name: &String| self.rooms.iter().all(|r| r.name != *name);
        let mut names = (self.rooms.len() + 1..).map(|n| format!("room_{n}"));
        let name = names.find(is_free).unwrap_or_default();
        self.rooms.push(Room {
            id,
            name,
            floor: floor.min(self.floors.len().saturating_sub(1)),
            middle,
            size: size.map(|x| x.clamp(SIDE[0], SIDE[1])),
            ground: None,
            ways_in: 1,
            light: Light::Openings,
        });
        id
    }

    /// Takes a room away with its pieces.
    pub fn remove_room(&mut self, id: u32) -> Result<()> {
        self.room(id)?;
        if self.rooms.len() == 1 {
            return Err(Error::LastRoom);
        }
        self.rooms.retain(|r| r.id != id);
        self.pieces.retain(|p| p.room != Some(id));
        self.forget_twins();
        Ok(())
    }

    pub fn rename_room(&mut self, id: u32, name: &str) -> Result<()> {
        let fine = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if name.is_empty() || name.len() > 32 || !name.chars().all(fine) {
            return Err(Error::Name);
        }
        if self.rooms.iter().any(|r| r.id != id && r.name == name) {
            return Err(Error::NameTaken(name.into()));
        }
        self.room_mut(id)?.name = name.into();
        Ok(())
    }

    /// As many floors as `count`. A new one has an empty room over the
    /// largest below; one that goes takes its rooms and their pieces.
    pub fn set_floors(&mut self, count: usize) -> Result<()> {
        if count == 0 || count > MOST_FLOORS {
            return Err(Error::Floors);
        }
        while self.floors.len() < count {
            let below = self.floors.len() - 1;
            self.floors.push(Floor {
                name: floor_name(below + 1),
            });
            let own = self.rooms.iter().filter(|r| r.floor == below);
            let largest = own.max_by(|a, b| {
                let area = |r: &Room| r.size[0] * r.size[1];
                area(a).total_cmp(&area(b))
            });
            let (middle, size) = largest.map_or(([0.0; 2], [8.0, 8.0, 3.0]), |r| (r.middle, r.size));
            self.add_room(below + 1, middle, size);
        }
        if self.rooms.iter().all(|r| r.floor >= count) {
            return Err(Error::LastRoom);
        }
        self.floors.truncate(count);
        let gone: Vec<u32> = self.rooms.iter().filter(|r| r.floor >= count).map(|r| r.id).collect();
        self.rooms.retain(|r| r.floor < count);
        self.pieces.retain(|p| p.room.is_none_or(|r| !gone.contains(&r)));
        self.forget_twins();
        Ok(())
    }

    /// Moves every floor over the first up or down, with its pieces.
    pub fn set_floor_height(&mut self, height: f32) {
        let height = height.clamp(HEIGHT[0], HEIGHT[1]);
        let by = height - self.floor_height;
        self.floor_height = height;
        let floors: Vec<(u32, usize)> = self.rooms.iter().map(|r| (r.id, r.floor)).collect();
        for p in &mut self.pieces {
            let floor = floors.iter().find(|(id, _)| Some(*id) == p.room);
            p.at.offset[2] += by * floor.map_or(0.0, |(_, floor)| *floor as f32);
        }
    }

    /// Lets go of the mirror images that are gone.
    pub(crate) fn forget_twins(&mut self) {
        let ids: Vec<u32> = self.pieces.iter().map(|p| p.id).collect();
        for p in &mut self.pieces {
            p.twin = p.twin.filter(|t| ids.contains(t));
        }
    }

    /// The room a piece with its middle at `p` is of, put there from `from`:
    /// the one it is in, `from` before any other, or `from` when it is just
    /// outside of it. `None` is outside.
    pub fn room_at(&self, p: Vec3, from: Option<u32>) -> Option<u32> {
        /// A wall stands on the side of its room.
        const BESIDE: f32 = 0.5;
        let far = |r: &Room| outside(&r.bounds(self.floor_height), p);
        let mut near: Vec<(f32, bool, u32)> = self
            .rooms
            .iter()
            .map(|r| (far(r), Some(r.id) != from, r.id))
            .filter(|(far, ..)| *far <= BESIDE)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        near.first().map(|n| n.2)
    }
}

/// What a floor is called, from the ground up.
pub fn floor_name(floor: usize) -> String {
    const NAMES: [&str; 8] = [
        "Ground", "First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh",
    ];
    match NAMES.get(floor) {
        Some(name) => format!("{name} floor"),
        None => format!("Floor {floor}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(b: &mut Building, room: Option<u32>, z: f32) -> u32 {
        let id = b.number();
        b.pieces.push(Placed {
            id,
            module: ModuleId("invented".into()),
            at: Transform {
                offset: [0.0, 0.0, z],
                ..Transform::default()
            },
            room,
            grade: Some(Grade::NeedsTrim),
            filled: false,
            twin: None,
        });
        id
    }

    #[test]
    fn a_building_reads_as_it_was_written() {
        let mut b = Building::new("delta-stone");
        let room = b.rooms[0].id;
        piece(&mut b, Some(room), 1.234_567_8);
        piece(&mut b, None, 0.1);
        b.sides = Sides::Mirrored;
        b.rooms[0].light = Light::RoofGap;
        let yaml = b.to_yaml().unwrap();
        assert!(Building::is_one(&yaml), "{yaml}");
        assert_eq!(Building::parse(&yaml), Ok(b));
        assert!(!Building::is_one("version: 1\nstyle: x\nseed: 1\nbase: a\nsteps: []\nsources: []\n"));
        assert!(!Building::is_one("[1, 2"));
    }

    #[test]
    fn a_file_that_names_what_is_not_there_is_refused() {
        let mut b = Building::new("x");
        piece(&mut b, Some(99), 0.0);
        assert!(matches!(Building::parse(&b.to_yaml().unwrap()), Err(Error::Unread(_))));
        let mut b = Building::new("x");
        b.next = 1;
        assert!(Building::parse(&b.to_yaml().unwrap()).is_err());
        let mut b = Building::new("x");
        b.rooms[0].size[0] = 0.0;
        assert!(Building::parse(&b.to_yaml().unwrap()).is_err());
    }

    #[test]
    fn floors_come_with_a_room_and_go_with_theirs() {
        let mut b = Building::new("x");
        b.rooms[0].size = [12.0, 18.0, 3.0];
        b.set_floors(2).unwrap();
        assert_eq!(b.floors[1].name, "First floor");
        let up = b.rooms[1].clone();
        assert_eq!((up.floor, up.size), (1, [12.0, 18.0, 3.0]));
        let on = piece(&mut b, Some(up.id), 3.0);
        b.set_floor_height(4.0);
        assert_eq!(b.piece(on).unwrap().at.offset[2], 4.0);
        assert_eq!(b.rooms[1].bounds(b.floor_height)[0][2], 4.0);
        b.set_floors(1).unwrap();
        assert_eq!((b.rooms.len(), b.pieces.len()), (1, 0));
        assert_eq!(b.set_floors(0), Err(Error::Floors));
        assert_eq!(b.set_floors(9), Err(Error::Floors));
    }

    #[test]
    fn rooms_have_names_of_their_own() {
        let mut b = Building::new("x");
        let first = b.rooms[0].id;
        assert_eq!(b.remove_room(first), Err(Error::LastRoom));
        let second = b.add_room(0, [8.0, 0.0], [4.0, 4.0, 3.0]);
        b.rename_room(first, "great_hall").unwrap();
        assert_eq!(b.rename_room(second, "great_hall"), Err(Error::NameTaken("great_hall".into())));
        assert_eq!(b.rename_room(second, "Great Hall"), Err(Error::Name));
        piece(&mut b, Some(second), 0.0);
        b.remove_room(second).unwrap();
        assert_eq!(b.pieces.len(), 0);
        assert_eq!(b.called(Some(first)), "great_hall");
        assert_eq!(b.called(None), "Outside");
    }

    #[test]
    fn a_piece_is_of_the_room_it_is_in() {
        let mut b = Building::new("x");
        let first = b.rooms[0].id;
        let second = b.add_room(0, [8.0, 0.0], [8.0, 8.0, 3.0]);
        assert_eq!(b.room_at([0.0, 0.0, 1.0], None), Some(first));
        // On the wall between the two it is of the one it came from.
        assert_eq!(b.room_at([4.0, 0.0, 1.0], Some(second)), Some(second));
        assert_eq!(b.room_at([4.0, 0.0, 1.0], Some(first)), Some(first));
        assert_eq!(b.room_at([0.0, -9.0, 1.0], Some(first)), None);
    }
}
