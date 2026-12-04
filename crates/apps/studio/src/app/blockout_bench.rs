//! The brush's bench (docs/apps/studio/blockout.md, "The block-out tools"):
//! `brush:<map>/<id>`, the node a picked brush opens in the Bench. What it
//! shows and sets is here as plain functions of the document, so the
//! drawing (`ui/frame/brush_lens.rs`) holds none of it: the form (solid or
//! cut), the material, the size on the grid and the gauges' verdicts.
//!
//! A pick in the World or the Outline (`Blockout::selected`) is a hop to the
//! brush's node and a hop to it selects the brush (`app::frame::sync`), so
//! the three stay in step.

use blockout_build::gauges::Verdict;
use blockout_build::{Document, Form, Starter};
use forge_shapes::units::{MAX, MIN};

use super::App;
use super::blockout::{Blockout, Change, set};
use super::blockout_tools::{self, Snaps};
use super::graph::Address;

/// The address kind of a brush.
pub const KIND: &str = "brush";

/// The roles a brush's material is given for, all at once.
const ROLES: [&str; 4] = ["floor", "wall", "ceiling", "trim"];

/// The node of brush `id` of the package `map`.
pub fn address(map: &str, id: &str) -> Address {
    Address::Other { kind: KIND.into(), rest: format!("{map}/{id}") }
}

/// The package and the brush a `brush:` address names.
pub fn parse(rest: &str) -> Option<(&str, &str)> {
    rest.split_once('/').filter(|(m, id)| !m.is_empty() && !id.is_empty())
}

/// What the bench shows of one brush.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub id: String,
    /// The tool that made it, else the shape's name.
    pub kind: String,
    /// Solid (structure) or cut; a piece or a clip brush is neither.
    pub form: Form,
    pub material: String,
    pub size: [u16; 3],
    pub grid: u16,
    pub verdicts: Vec<Verdict>,
    /// The group the brush is in, and every group the document has.
    pub group: Option<String>,
    pub groups: Vec<String>,
    pub snaps: Snaps,
}

/// The material a brush's walls take: its own, else the level's, else `dev`.
pub fn material_of(doc: &Document, id: &str) -> Option<String> {
    let b = doc.brush(id)?;
    Some(
        b.faces
            .get("wall")
            .or_else(|| doc.materials.get("wall"))
            .cloned()
            .unwrap_or_else(|| "dev".to_owned()),
    )
}

/// Every material a brush can be given: `dev`, then the starter set.
pub fn materials() -> Vec<String> {
    let mut all = vec!["dev".to_owned()];
    if let Ok(s) = Starter::builtin() {
        for members in s.sets.values() {
            all.extend(members.iter().map(|m| format!("starter/{m}")));
        }
    }
    all
}

/// The sizes an axis offers: steps of the grid, and the one it has.
pub fn size_options(grid: u16, current: u16) -> Vec<u16> {
    let mut all: Vec<u16> = [1u32, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64]
        .iter()
        .map(|k| (k * u32::from(grid)).clamp(u32::from(MIN), u32::from(MAX)) as u16)
        .chain(std::iter::once(current))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

impl Blockout {
    /// What the bench shows of brush `id`, when the document has it.
    pub fn settings(&self, id: &str) -> Option<Settings> {
        let doc = self.doc()?;
        let b = doc.brush(id)?;
        Some(Settings {
            id: b.id.clone(),
            kind: b.kind.clone().unwrap_or_else(|| b.shape.name().to_owned()),
            form: b.form,
            material: material_of(doc, id)?,
            size: b.size,
            grid: doc.grid,
            verdicts: self.verdicts(b.shape, b.size),
            group: b.group.clone(),
            groups: blockout_tools::groups(doc).into_iter().map(|g| g.0).collect(),
            snaps: self.snaps,
        })
    }

    /// Whether the package `map` has brush `id`: the node exists.
    pub fn has(&self, map: &str, id: &str) -> bool {
        self.map() == Some(map) && self.doc().is_some_and(|d| d.brush(id).is_some())
    }
}

impl App {
    /// Picks brush `id` (the World's pick and the Outline's are this).
    pub fn blockout_pick(&mut self, id: &str) {
        if self.blockout.doc().is_some_and(|d| d.brush(id).is_some()) {
            self.blockout.selected = Some(id.to_owned());
        }
    }

    /// Gives brush `id` one material on every face role.
    pub fn blockout_set_material(&mut self, id: &str, material: &str) {
        let faces = ROLES.iter().map(|r| ((*r).to_owned(), material.to_owned())).collect();
        let (name, change) = (id.to_owned(), Change { faces: Some(faces), ..Change::default() });
        let what = format!("material of {id}");
        if let Err(e) = self.blockout_edit(|d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }

    /// Brush `id` joins `group`, or leaves its group with `None`: one undo step.
    pub fn blockout_set_group(&mut self, id: &str, group: Option<&str>) {
        if let Err(e) = self.blockout_group(&[id.to_owned()], group) {
            self.error(e);
        }
    }

    /// Brush `id` starts a group of its own.
    pub fn blockout_new_group(&mut self, id: &str) {
        let Some(name) = self.blockout.doc().map(|d| blockout_tools::new_group(d, "group")) else { return };
        self.blockout_set_group(id, Some(&name));
    }

    /// Sets axis `axis` (0 x, 1 y, 2 z) of brush `id`'s size, in units.
    pub fn blockout_set_size(&mut self, id: &str, axis: usize, units: u16) {
        let Some(mut size) = self.blockout.doc().and_then(|d| d.brush(id)).map(|b| b.size) else {
            return;
        };
        size[axis] = units;
        let (name, change) = (id.to_owned(), Change { size: Some(size), ..Change::default() });
        let what = format!("size of {id}");
        if let Err(e) = self.blockout_edit(|d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::NodeType;

    fn doc() -> Document {
        Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nmaterials: {wall: dev}\nbrushes:\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n  - {id: hole, shape: block, size: [128, 128, 128], at: [4, 4, 0], form: cut, faces: {wall: starter/concrete}}\n",
        )
        .unwrap()
    }

    fn open(app: &mut App) {
        app.blockout.open_in_memory("yard", doc(), None);
    }

    #[test]
    fn a_brush_is_a_node_of_its_own_kind() {
        let a = address("yard", "ramp");
        assert_eq!(a.to_string(), "brush:yard/ramp");
        assert_eq!(Address::parse("brush:yard/ramp"), Ok(a.clone()));
        assert_eq!(NodeType::of(&a), NodeType::BRUSH);
        assert_eq!(crate::app::frame::short_name(&a), "ramp");
        assert_eq!(parse("yard/ramp"), Some(("yard", "ramp")));
        assert_eq!(parse("yard"), None);
        assert_eq!(parse("/ramp"), None);
        // One primary lens: the brush's own settings.
        assert!(crate::app::frame::lens_ok(&a, "primary"));
    }

    #[test]
    fn the_bench_reads_the_brushs_settings() {
        let mut app = App::new();
        open(&mut app);
        let ramp = app.blockout.settings("ramp").unwrap();
        assert_eq!(
            (ramp.kind.as_str(), ramp.form, ramp.material.as_str(), ramp.size, ramp.grid),
            ("ramp", Form::Structure, "dev", [512, 256, 128], 16)
        );
        let hole = app.blockout.settings("hole").unwrap();
        assert_eq!((hole.kind.as_str(), hole.form, hole.material.as_str()), ("block", Form::Cut, "starter/concrete"));
        assert!(app.blockout.settings("nope").is_none());
        assert!(app.blockout.has("yard", "ramp") && !app.blockout.has("yard", "nope") && !app.blockout.has("other", "ramp"));
    }

    #[test]
    fn size_and_material_are_one_undo_step_each() {
        let mut app = App::new();
        open(&mut app);
        app.blockout_set_size("ramp", 2, 160);
        assert_eq!(app.blockout.settings("ramp").unwrap().size, [512, 256, 160]);
        app.blockout_set_material("ramp", "starter/concrete");
        assert_eq!(app.blockout.settings("ramp").unwrap().material, "starter/concrete");
        assert!(app.blockout.step(true).unwrap().is_some());
        assert_eq!(app.blockout.settings("ramp").unwrap().material, "dev");
        assert!(app.blockout.step(true).unwrap().is_some());
        assert_eq!(app.blockout.settings("ramp").unwrap().size, [512, 256, 128]);
    }

    #[test]
    fn a_pick_names_a_brush_the_document_has() {
        let mut app = App::new();
        open(&mut app);
        app.blockout_pick("nope");
        assert_eq!(app.blockout.selected, None);
        app.blockout_pick("hole");
        assert_eq!(app.blockout.selected.as_deref(), Some("hole"));
    }

    #[test]
    fn the_sizes_offered_are_grid_steps_and_the_current_one() {
        let o = size_options(16, 100);
        assert!(o.contains(&100) && o.contains(&16) && o.contains(&512));
        assert!(o.windows(2).all(|w| w[0] < w[1]), "{o:?}");
        assert!(o.iter().all(|&v| (MIN..=MAX).contains(&v)));
        assert!(materials().len() > 1 && materials()[0] == "dev");
    }
}
