//! A written level as the game has it in memory, for tests: the map's tags at
//! the address its header asks for, and one structure read to the address its
//! scenario names, as the original's own loader does (`lifted::map_load`,
//! which `tests/original_xbox.rs` runs on the disc's levels). Every question
//! is then asked by the simulation's code of those bytes and nothing else: no
//! document of the editor is in sight.

use map::{FourCC, Map};
use sim_collision::bsp::NONE;
use sim_collision::mem::Fault;
use sim_collision::{Bsp, Consts, GuestRead, Hit, Segment, Topology, TopologyKey};
use std::io::Cursor;

/// The scenario's list of structures, and a row of it.
const STRUCTURES: u32 = 0x210;
const ROW: u32 = 0x44;
/// The structure's collision, a block of one, in its tag.
const COLLISION: u32 = tags::pathfinding::SBSP_COLLISION_FIELD as u32;

/// Memory with a level in it.
pub struct Loaded {
    regions: Vec<(u32, Vec<u8>)>,
    pub scenario: u32,
    pub structure: u32,
    pub solid: Bsp,
}

impl GuestRead for Loaded {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        read(&self.regions, addr, dst)
    }
}

struct Regions<'a>(&'a [(u32, Vec<u8>)]);

impl GuestRead for Regions<'_> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
        read(self.0, addr, dst)
    }
}

/// The last region read lies over what was there before it. A block with
/// nothing in it points nowhere, and reading none of it is no fault.
fn read(regions: &[(u32, Vec<u8>)], addr: u32, dst: &mut [u8]) -> Result<(), Fault> {
    if dst.is_empty() {
        return Ok(());
    }
    for (base, bytes) in regions.iter().rev() {
        let Some(at) = addr.checked_sub(*base).map(|a| a as usize) else { continue };
        if let Some(from) = bytes.get(at..at + dst.len()) {
            dst.copy_from_slice(from);
            return Ok(());
        }
    }
    Err(Fault { addr })
}

/// What the original projects a surface by, from its image (`0x00440b94`).
fn consts() -> Consts {
    let row = |i: usize| {
        let [u, v] = collision_build::query::PROJECTION[i / 2][i % 2];
        [u as i16, v as i16, 0]
    };
    Consts { zero: 0, projection: std::array::from_fn(row) }
}

impl Loaded {
    /// Structure `n` of the level in `file`, loaded.
    pub fn of(file: &[u8], n: u32) -> Result<Loaded, String> {
        let mut map = Map::from_reader(Cursor::new(file)).map_err(|e| e.to_string())?;
        let space = map.metadata_space().ok_or("the level has no tags")?;
        let scenario = map.scenario().and_then(|t| t.location).ok_or("the level has no scenario")?.address;
        let tags = map.read_file_range(space.file_offset, u64::from(space.size)).map_err(|e| e.to_string())?;
        let mut regions = vec![(space.virtual_base, tags)];
        let word = |regions: &[(u32, Vec<u8>)], at: u32| {
            Regions(regions).u32(at).map_err(|f| format!("{:#010x} is outside the level", f.addr))
        };
        let count = word(&regions, scenario + STRUCTURES)?;
        if n >= count {
            return Err(format!("the level has {count} structures"));
        }
        // The row says where the structure is in the file, how much of it
        // there is and where it goes.
        let row = word(&regions, scenario + STRUCTURES + 4)? + n * ROW;
        let [at, size, to] = [0, 4, 8].map(|k| word(&regions, row + k));
        let (at, size, to) = (at? as usize, size? as usize, to?);
        let bytes = file.get(at..at + size).ok_or("the structure is outside the file")?;
        regions.push((to, bytes.to_vec()));
        Loaded::held(regions, scenario, to)
    }

    /// The level whose tags and structure are in `regions`: its scenario at
    /// `scenario`, its structure's head at `to`.
    pub fn held(regions: Vec<(u32, Vec<u8>)>, scenario: u32, to: u32) -> Result<Loaded, String> {
        let word = |regions: &[(u32, Vec<u8>)], at: u32| {
            Regions(regions).u32(at).map_err(|f| format!("{:#010x} is outside the level", f.addr))
        };
        // Its head: how much of it is used, then the structure and its
        // lightmap, then its group.
        let (structure, group) = (word(&regions, to + 4)?, word(&regions, to + 12)?);
        if FourCC(group.to_be_bytes()) != FourCC(*b"sbsp") {
            return Err(format!("{group:#010x} is not a structure's head"));
        }
        let one = word(&regions, structure + COLLISION)?;
        if one != 1 {
            return Err(format!("the structure has {one} collision BSPs"));
        }
        let head = word(&regions, structure + COLLISION + 4)?;
        let read = Regions(&regions);
        let header = Bsp::read_header(&read, head).map_err(|e| format!("its collision's head: {e:?}"))?;
        let solid = Bsp::decode(&read, head, header, &consts()).map_err(|e| format!("its collision: {e:?}"))?;
        Ok(Loaded { regions, scenario, structure, solid })
    }

    /// The simulation's vector test, from `a` to `b`: how far along it hits.
    pub fn hit(&self, a: [f32; 3], b: [f32; 3]) -> Option<(f32, Hit)> {
        let q = Segment {
            flags: 1,
            breakable_count: 0,
            mask: 0,
            start: a.map(f32::to_bits),
            delta: std::array::from_fn(|i| (b[i] - a[i]).to_bits()),
            fraction: 1f32.to_bits(),
            listed: 0,
            prev_leaf: NONE,
            prev_kind: 0,
            plane: NONE,
        };
        let one = 1f32.to_bits();
        // The guest's own float state, so that no operand is refused.
        let out = self.solid.vector_test_under(0x1f80, 0x027f, self, &q, 0, 0, one).expect("the vector test runs");
        out.hit.map(|h| (f32::from_bits(h.fraction), h))
    }

    /// Where someone who falls at `(x, y)` lands.
    pub fn floor(&self, [x, y]: [f32; 2]) -> Option<f32> {
        let (top, under) = (60.0, -60.0);
        self.hit([x, y, top], [x, y, under]).map(|(t, _)| top + t * (under - top))
    }

    /// Whether `p` is in the open, by the walk that finds an object's leaf.
    pub fn open(&self, p: [f32; 3]) -> bool {
        self.solid.point_to_leaf(0, p.map(f32::to_bits)).expect("the walk runs") != NONE
    }

    /// How many rooms the structure has, by the graph the flood walks.
    pub fn rooms(&self) -> usize {
        let key = TopologyKey { structure: self.structure, bsp: self.solid.addr() };
        Topology::decode(self, key, &consts().projection).expect("the rooms and portals read").clusters()
    }
}
