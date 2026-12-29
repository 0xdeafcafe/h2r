//! The height sheet under a level, which the game has as live patches: here
//! the client sends its blocks (`level.ground`) and they are drawn with the
//! meshes and pictures the game draws them with
//! (`level_objects::ground`, docs/apps/studio/level-view.md, "The ground").
//!
//! ```text
//!  level.ground ─> Sheet ──────────────┐
//!  a material's name ─> a thread:      ├─> HostGround ─> a stage of the opaque slot
//!   the open level's map, a disc's ─> Pictures
//! ```

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use agent_proto::hot::decode_base64;
use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_objects::ground::{
    Block, CELLS, Grid, HostGround, HostStood, Stands, PREFIX, Rock, Sheet, TILE, picture, units_per_repeat,
};
use native_render::gpu::Image;
use native_render::model_gpu::Lighting;
use native_render::{Stage, sun_live};
use scenario_edit::{MapSource, scene};

use crate::read;
use crate::state::Shared;
use crate::wire::{GroundBlock, OpenParams};

/// The most materials a block is painted with.
pub const MAX_MATERIALS: usize = 4;

/// `one` as the renderer holds it, or what is wrong with it.
pub fn block(materials: &[String], one: &GroundBlock) -> Result<Block, String> {
    if !(1..=MAX_MATERIALS).contains(&materials.len()) {
        return Err(format!(
            "{} materials: a ground has 1 to {MAX_MATERIALS}",
            materials.len()
        ));
    }
    let at = one.at;
    let wrong = |why: String| format!("block {at:?}: {why}");
    let bytes = |what: &str, text: &str, len: usize| {
        let bytes = decode_base64(text).map_err(|e| wrong(format!("{what}: {e}")))?;
        if bytes.len() == len {
            Ok(bytes)
        } else {
            Err(wrong(format!("{what}: {} bytes, not {len}", bytes.len())))
        }
    };
    let side = CELLS + 1;
    let heights = bytes("heights", &one.heights, side * side * 2)?;
    let heights = heights
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let mut holes = [0u64; CELLS];
    if let Some(text) = &one.holes {
        let rows = bytes("holes", text, CELLS * 8)?;
        for (row, b) in holes.iter_mut().zip(rows.chunks_exact(8)) {
            *row = b.iter().rev().fold(0, |v, &b| v << 8 | u64::from(b));
        }
    }
    let weights = match &one.weights {
        Some(text) => Some(bytes("weights", text, CELLS * CELLS * MAX_MATERIALS)?),
        None => None,
    };
    Ok(Block {
        grid: Arc::new(Grid::new(at, one.z0, heights, holes).map_err(wrong)?),
        materials: materials.to_vec(),
        weights,
    })
}

/// A material's name, and whether its picture fills a level's ground tile.
type Key = (String, bool);

enum Held {
    Reading,
    Read(Image),
    Missing(String),
}

type Answer = (Key, Result<Image, String>);

/// The materials' pictures, each read once on a thread of its own.
struct Pictures {
    held: HashMap<Key, Held>,
    /// Another level takes the place of these, and what the threads of the
    /// one before still send goes nowhere.
    send: mpsc::Sender<Answer>,
    come: mpsc::Receiver<Answer>,
}

impl Default for Pictures {
    fn default() -> Self {
        let (send, come) = mpsc::channel();
        Self {
            held: HashMap::new(),
            send,
            come,
        }
    }
}

impl Pictures {
    /// Another level's `shad:` and `starter/` names may come to other
    /// shaders. A level's own ground is that level's whichever is open.
    fn another_level(&mut self) {
        let held = std::mem::take(self).held;
        self.held = held
            .into_iter()
            .filter(|((name, _), slot)| name.starts_with(PREFIX) && matches!(slot, Held::Read(_)))
            .collect();
    }

    /// Starts the picture of `key` unless it was asked for. `dev` has none.
    fn ask(&mut self, key: Key, shared: &Arc<Shared>, open: &OpenParams) {
        if key.0 == "dev" || self.held.contains_key(&key) {
            return;
        }
        let (send, asked) = (self.send.clone(), key.clone());
        let (shared, open) = (Arc::clone(shared), open.clone());
        let thread = std::thread::Builder::new().name("level-view ground".into());
        let started = thread.spawn(move || {
            background::load_current();
            let began = Instant::now();
            let picture = read_picture(&asked, &open);
            read::log(&shared, &open.name, &asked.0, began);
            let _ = send.send((asked, picture));
            shared.poke();
        });
        self.held.insert(
            key,
            match started {
                Ok(_) => Held::Reading,
                Err(e) => Held::Missing(e.to_string()),
            },
        );
    }

    /// Takes in the pictures that came. True when there were any.
    fn take(&mut self) -> bool {
        let mut came = false;
        while let Ok((key, picture)) = self.come.try_recv() {
            let slot = picture.map_or_else(Held::Missing, Held::Read);
            self.held.insert(key, slot);
            came = true;
        }
        came
    }
}

fn read_picture((material, tiled): &Key, open: &OpenParams) -> Result<Image, String> {
    let image = picture::read(material, Some(&open.name), &mut |name| map(open, name))?;
    let repeat = if *tiled { TILE } else { 0.0 };
    Ok(picture::sized(material, image, repeat))
}

/// Map `name` and the files its pictures are in: the open level, or the first
/// of the places the client named that has it.
fn map(open: &OpenParams, name: &str) -> Result<picture::OpenMap, String> {
    let opened = |source: &MapSource| {
        let map = crate::scene::open(source)?;
        Ok((map, scene::resource_files(source)))
    };
    if name.eq_ignore_ascii_case(&open.name) {
        return opened(&read::source(open)?);
    }
    let beside = match open.region {
        Some(_) => Some(open.map.as_path()),
        None => open.map.parent(),
    };
    let places = open
        .shared
        .iter()
        .chain(&open.discs)
        .map(|p| p.as_path())
        .chain(beside);
    let mut whys = BTreeSet::new();
    for place in places {
        match located(place, name) {
            Ok(source) => return opened(&source),
            Err(why) => whys.insert(why),
        };
    }
    Err(if whys.is_empty() {
        "no disc was given".into()
    } else {
        Vec::from_iter(whys).join("; ")
    })
}

fn located(place: &Path, name: &str) -> Result<MapSource, String> {
    let (path, region) = editor_core::MapSource::open(place)
        .and_then(|s| s.location(name))
        .map_err(|e| format!("{e:#}"))?;
    Ok(MapSource::region(path, region))
}

/// The sheet of the open level.
pub struct Ground {
    shared: Arc<Shared>,
    drawn: HostGround,
    pictures: Pictures,
    sheet: Arc<Sheet>,
    rock: Option<Arc<Rock>>,
    /// The materials of `sheet` and `rock`, and whether they fill a tile.
    names: Vec<Key>,
    /// `drawn` is of an older sheet, or of fewer pictures.
    stale: bool,
    /// The structures that stand on it and are not in the map, and as they are
    /// drawn, with the light from there.
    stood: Arc<Vec<(String, Stands)>>,
    standing: HostStood,
    stood_light: Option<[f32; 3]>,
}

impl Ground {
    pub fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            drawn: HostGround::default(),
            pictures: Pictures::default(),
            sheet: Arc::default(),
            rock: None,
            names: Vec::new(),
            stale: false,
            stood: Arc::default(),
            standing: HostStood::default(),
            stood_light: None,
        }
    }

    /// Another level opened, with a ground of its own or none.
    pub fn another_level(&mut self) {
        self.pictures.another_level();
        (self.sheet, self.rock, self.names) = Default::default();
        (self.stood, self.stood_light) = Default::default();
        self.stale = true;
    }

    /// Takes in the pictures that came. True when the ground looks different.
    pub fn take_pictures(&mut self) -> bool {
        let came = self.pictures.take();
        self.stale |= came;
        came
    }

    /// The sheet to draw and the rock beside it, for the open level `open`.
    pub fn follow(&mut self, sheet: Option<&Arc<Sheet>>, rock: Option<&Arc<Rock>>, open: Option<&OpenParams>) {
        let sheet = sheet.cloned().unwrap_or_default();
        let same_rock = match (rock, &self.rock) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        let same = Arc::ptr_eq(&sheet, &self.sheet) && same_rock;
        if same || (sheet.is_empty() && self.sheet.is_empty()) {
            return;
        }
        (self.sheet, self.rock) = (sheet, rock.cloned());
        self.stale = true;
        let tiled = units_per_repeat(self.sheet.values().flat_map(|b| &b.materials)) == TILE;
        let rock = self.rock.iter().map(|r| &r.material);
        let names: BTreeSet<&String> = self.sheet.values().flat_map(|b| &b.materials).chain(rock).collect();
        self.names = names.into_iter().map(|n| (n.clone(), tiled)).collect();
        if let Some(open) = open {
            for name in &self.names {
                self.pictures.ask(name.clone(), &self.shared, open);
            }
        }
    }

    /// The structures that stand on it from the next frame on.
    pub fn stand(&mut self, stood: &Arc<Vec<(String, Stands)>>) {
        if !Arc::ptr_eq(stood, &self.stood) {
            (self.stood, self.stood_light) = (Arc::clone(stood), None);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sheet.is_empty() && self.stood.is_empty()
    }

    /// Whether a picture of it is on its way.
    pub fn is_reading(&self) -> bool {
        let slot = |name| self.pictures.held.get(name);
        self.names
            .iter()
            .any(|n| matches!(slot(n), Some(Held::Reading)))
    }

    /// The materials that draw white, each with its cause.
    pub fn gaps(&self) -> Vec<String> {
        let why = |name: &Key| match self.pictures.held.get(name)? {
            Held::Missing(why) => Some(format!("ground: {} has no picture: {why}", name.0)),
            _ => None,
        };
        self.names.iter().filter_map(why).collect()
    }
}

impl SceneLayer for Ground {
    fn name(&self) -> &'static str {
        "ground"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        camera: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        // The frame's look is in force by now, with its hour or angles.
        let to_light =
            sun_live::noted_tag().map_or(Lighting::DEFAULT.direction, sun_live::direction);
        if std::mem::take(&mut self.stale) {
            let tiled = self.names.first().is_some_and(|(_, tiled)| *tiled);
            let held = &self.pictures.held;
            let image_of = |name: &str| match held.get(&(name.to_owned(), tiled))? {
                Held::Read(image) => Some(image.clone()),
                _ => None,
            };
            self.drawn.line(self.rock.clone());
            self.drawn.refresh(&self.sheet, &image_of, to_light);
        } else {
            self.drawn.light(to_light);
        }
        if self.stood_light != Some(to_light) {
            let all: Vec<Stands> = self.stood.iter().map(|(_, s)| s.clone()).collect();
            self.standing.stand(&all, to_light);
            self.stood_light = Some(to_light);
        }
        let stages = [self.drawn.stage(*camera), self.standing.stage(*camera)];
        stages
            .into_iter()
            .flatten()
            .map(|stage| (Slot::Opaque, Box::new(stage) as Box<dyn Stage>))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::hot::encode_base64;

    fn sent(at: [i32; 2]) -> GroundBlock {
        let heights: Vec<u8> = (0..65u16 * 65).flat_map(u16::to_le_bytes).collect();
        let mut holes = vec![0u8; 512];
        // Row 1, cell 9.
        holes[8 + 1] = 2;
        GroundBlock {
            at,
            z0: -512,
            heights: encode_base64(&heights),
            holes: Some(encode_base64(&holes)),
            weights: None,
        }
    }

    #[test]
    fn a_block_comes_whole_or_says_what_is_wrong() {
        let names = ["ground/coagulation_grass".to_owned()];
        let good = block(&names, &sent([2, -1])).unwrap();
        assert_eq!(good.grid.at, [2, -1]);
        assert_eq!(good.grid.z(1, 1), (66.0 - 512.0) / 512.0);
        assert!(good.grid.hole(9, 1) && !good.grid.hole(1, 1) && !good.grid.hole(9, 0));
        assert_eq!(good.painted().weight(3, 3, 0), 255);

        assert!(block(&[], &sent([0, 0])).is_err());
        let short = GroundBlock {
            heights: "AAAA".into(),
            ..sent([4, 5])
        };
        let why = block(&names, &short).unwrap_err();
        assert!(why.contains("[4, 5]") && why.contains("heights"), "{why}");
        let short = GroundBlock {
            weights: Some("AAAA".into()),
            ..sent([0, 0])
        };
        assert!(block(&names, &short).unwrap_err().contains("weights"));
    }

    #[test]
    fn a_material_whose_map_no_place_has_is_a_gap_and_draws_white() {
        let shared = Arc::new(Shared::default());
        let open = OpenParams {
            name: "new_map".into(),
            map: "/nowhere/new_map.map".into(),
            region: None,
            store: None,
            shared: None,
            discs: Vec::new(),
            bakes: None,
            data: None,
            custom: true,
            objects: Vec::new(),
            keep: false,
        };
        let names = ["ground/coagulation_grass".to_owned(), "dev".to_owned()];
        let one = Arc::new(block(&names, &sent([0, 0])).unwrap());
        let sheet = Arc::new(Sheet::from([([0, 0], one)]));
        let mut ground = Ground::new(shared);
        ground.follow(Some(&sheet), None, Some(&open));
        assert!(ground.is_reading() && !ground.is_empty());
        let (key, answer) = ground.pictures.come.recv().unwrap();
        assert!(answer.is_err());
        ground.pictures.send.send((key, answer)).unwrap();
        assert!(ground.take_pictures() && !ground.is_reading());
        let gaps = ground.gaps();
        assert!(
            gaps.len() == 1 && gaps[0].contains("ground/coagulation_grass"),
            "{gaps:?}"
        );

        ground.another_level();
        assert!(ground.is_empty() && ground.gaps().is_empty());
        assert!(
            ground.pictures.held.is_empty(),
            "it is tried again for the next"
        );
    }
}
