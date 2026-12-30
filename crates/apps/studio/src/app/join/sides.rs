//! The two sides of a join: which thing each is of, read with its materials
//! off the window's thread, and what `join_pieces` finds there.

use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc;
use std::sync::mpsc::{Receiver, TryRecvError};

use building_kit::{Corner, Face, MaterialKind};
use join_pieces::{Area, Join, Problem, Skin};
use starter_map::placed::{Placed, Wear};

use crate::app::App;
#[cfg(feature = "native")]
use crate::asset_maker::references::Origin;

/// A rough part of something in the open map.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Side {
    /// What stands there, by its number. None for the level's own structure.
    pub id: Option<u32>,
    pub area: Area,
}

/// What a side's faces are read from: another one is read again.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    placed: Option<Placed>,
    /// The level's revision, for its own structure.
    rev: u64,
}

/// One thing of the map, in the map.
#[derive(Debug)]
pub(crate) struct Thing {
    pub name: String,
    pub skin: Skin,
    /// What each material of the skin is worn as.
    pub wears: Vec<Wear>,
    /// Whether it may go along.
    #[cfg(feature = "native")]
    pub origin: Origin,
}

/// Two sides, and what is between them.
#[derive(Debug)]
pub(crate) struct Looked {
    pub things: [Arc<Thing>; 2],
    pub join: Join,
}

impl Looked {
    /// What a face with the shader `path` wears.
    pub fn wear(&self, path: &str) -> Wear {
        let all = self.things.iter().flat_map(|t| &t.wears).filter(|w| w.shader.eq_ignore_ascii_case(path));
        // The level's own structure says nothing of pictures.
        let best = all.max_by_key(|w| w.picture.is_some());
        best.cloned().unwrap_or_else(|| Wear {
            shader: path.to_owned(),
            kind: MaterialKind::of_name(path, false),
            picture: None,
            cut_out: false,
            own: false,
        })
    }
}

/// Why the level itself is no side in the browser (`web::gated`).
#[cfg(not(feature = "native"))]
const NO_GROUND: &str = "The browser joins what stands in the map. Open the map in ick on a computer to join the level itself";

type Reader = Box<dyn FnOnce() -> Result<Thing, String> + Send>;

/// A thing, or what reads it.
enum Reach {
    There(Arc<Thing>),
    Read(Reader),
}

struct Read {
    things: Vec<(Of, Arc<Thing>)>,
    looked: Result<Arc<Looked>, Problem>,
}

/// The two that were asked for last.
#[derive(Default)]
pub(super) struct Sides {
    of: Option<[(Side, Of); 2]>,
    reading: Option<Receiver<Read>>,
    looked: Option<Result<Arc<Looked>, Problem>>,
    /// Those that are read, for the next area on them.
    things: Vec<(Of, Arc<Thing>)>,
}

impl Sides {
    /// Reads `reach` for the two sides `of`, on a thread of its own.
    #[cfg(feature = "native")]
    fn begin(&mut self, of: [(Side, Of); 2], reach: [Reach; 2]) {
        let (tx, rx) = mpsc::channel();
        let wanted = of.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(wanted, reach));
            crate::app::new_map::wake();
        });
        (self.of, self.reading, self.looked) = (Some(of), Some(rx), None);
    }

    /// A page has no threads: they are read at once.
    #[cfg(not(feature = "native"))]
    fn begin(&mut self, of: [(Side, Of); 2], reach: [Reach; 2]) {
        let read = read(of.clone(), reach);
        (self.of, self.things, self.looked) = (Some(of), read.things, Some(read.looked));
    }

    /// Takes them once they are read. A call that `waits` lets them be.
    pub(super) fn take(&mut self, waits: bool) {
        let Some(rx) = &self.reading else { return };
        let came = if waits { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() };
        let read = match came {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Read { things: Vec::new(), looked: Err(Problem::Words("What reads them stopped".into())) }
            }
        };
        self.reading = None;
        self.things = read.things;
        self.looked = Some(read.looked);
    }
}

/// Reads what is not there yet, and joins the two.
fn read(of: [(Side, Of); 2], reach: [Reach; 2]) -> Read {
    let mut things: Vec<(Of, Arc<Thing>)> = Vec::new();
    for ((_, of), reach) in of.iter().zip(reach) {
        let thing = match reach {
            // Two parts of one thing are read once.
            _ if things.iter().any(|(had, _)| had == of) => continue,
            Reach::There(thing) => thing,
            Reach::Read(read) => match read() {
                Ok(thing) => Arc::new(thing),
                Err(why) => return Read { things, looked: Err(Problem::Words(why)) },
            },
        };
        things.push((of.clone(), thing));
    }
    let of_side = |side: usize| things.iter().find(|(had, _)| *had == of[side].1).map(|(_, t)| t.clone());
    let (Some(first), Some(second)) = (of_side(0), of_side(1)) else {
        return Read { things, looked: Err(Problem::Words("They did not read".into())) };
    };
    let names = [first.name.clone(), second.name.clone()];
    let join = Join::new([&first.skin, &second.skin], [&of[0].0.area, &of[1].0.area], names);
    Read { looked: join.map(|join| Arc::new(Looked { things: [first, second], join })), things }
}

/// The structure of the level at `source`, as it is drawn.
#[cfg(feature = "native")]
fn ground(source: &scenario_edit::save::MapSource, origin: Origin) -> Result<Thing, String> {
    use building_kit::Part;
    use scenario_edit::geometry;
    let mut map = source.open().map_err(|e| format!("the level did not open: {e}"))?;
    let mut raw = geometry::RawFiles::open(source).map_err(|e| format!("the level's files did not open: {e}"))?;
    let (parts, _) = geometry::world_parts(&mut map, &mut raw).map_err(|e| format!("the level's geometry did not read: {e}"))?;
    let mut out = Thing { name: "the level".into(), skin: Skin::default(), wears: Vec::new(), origin };
    for part in &parts {
        let path = map.tag(part.shader).ok().and_then(|t| t.name.clone()).unwrap_or_default();
        let known = out.skin.materials.iter().position(|m| *m == path);
        let material = known.unwrap_or_else(|| {
            let kind = MaterialKind::of_name(&path, part.transparent);
            out.wears.push(Wear { shader: path.clone(), kind, picture: None, cut_out: false, own: false });
            out.skin.materials.push(path);
            out.skin.materials.len() - 1
        });
        let corner = |i: u32| {
            let i = i as usize;
            let position = *part.positions.get(i)?;
            Some(Corner {
                position,
                normal: part.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]),
                uv: part.uvs.get(i).copied().unwrap_or_default(),
            })
        };
        for [a, b, c] in &part.tris {
            let (Some(a), Some(b), Some(c)) = (corner(*a), corner(*b), corner(*c)) else { continue };
            out.skin.faces.push(Face { corners: [a, b, c], material: material as u16, part: Part::Room(0) });
        }
    }
    Ok(out)
}

impl App {
    fn join_of(&mut self, side: &Side) -> Result<Of, Problem> {
        let Some(id) = side.id else { return Ok(Of { placed: None, rev: self.session.world_rev() }) };
        Ok(Of { placed: Some(self.placed_thing(id).map_err(Problem::Words)?), rev: 0 })
    }

    fn join_reader(&mut self, side: &Side) -> Result<Reader, String> {
        #[cfg(not(feature = "native"))]
        let Some(id) = side.id else { return Err(NO_GROUND.into()) };
        #[cfg(feature = "native")]
        let Some(id) = side.id else {
            let source = self.session.source().ok_or("Open a level first")?.clone();
            let origin = if self.ground_is_the_makers() { Origin::Own } else { Origin::Disc };
            return Ok(Box::new(move || ground(&source, origin)));
        };
        let name = self.structure_name(id)?;
        let stand = self.placed_thing(id)?.stand();
        let read = self.packed_reader(id)?;
        Ok(Box::new(move || {
            let whole = read()?;
            let corner = |c: Corner| Corner { position: stand.point(c.position), normal: stand.vector(c.normal), ..c };
            let faces = whole.packed.faces.iter().map(|f| Face { corners: f.corners.map(corner), ..*f }).collect();
            let materials = whole.wears.iter().map(|w| w.shader.clone()).collect();
            Ok(Thing {
                name,
                skin: Skin { faces, materials },
                wears: whole.wears,
                // Everything that stands in a map is of a disc, or wears what is.
                #[cfg(feature = "native")]
                origin: Origin::Disc,
            })
        }))
    }

    /// What is between `sides`. None while they are read.
    pub(crate) fn join_look(&mut self, sides: &[Side; 2]) -> Result<Option<Arc<Looked>>, Problem> {
        let of = [
            (sides[0].clone(), self.join_of(&sides[0])?),
            (sides[1].clone(), self.join_of(&sides[1])?),
        ];
        if self.join.sides.of.as_ref() != Some(&of) {
            // Those under way are not wanted, but what they are of may be.
            self.join.sides.take(false);
            let mut reach = Vec::with_capacity(2);
            for (side, of) in &of {
                let there = self.join.sides.things.iter().find(|(had, _)| had == of).map(|(_, t)| t.clone());
                reach.push(match there {
                    Some(thing) => Reach::There(thing),
                    None => Reach::Read(self.join_reader(side).map_err(Problem::Words)?),
                });
            }
            let Ok(reach) = <[Reach; 2]>::try_from(reach) else { return Ok(None) };
            self.join.sides.begin(of, reach);
        }
        self.join.sides.take(false);
        self.join.sides.looked.clone().transpose()
    }

    /// The same, once they are read.
    #[cfg(feature = "native")]
    pub(crate) fn join_looked(&mut self, sides: &[Side; 2]) -> Result<Arc<Looked>, Problem> {
        if let Some(looked) = self.join_look(sides)? {
            return Ok(looked);
        }
        self.join.sides.take(true);
        self.join.sides.looked.clone().unwrap_or_else(|| Err(Problem::Words("They did not read".into())))
    }
}
