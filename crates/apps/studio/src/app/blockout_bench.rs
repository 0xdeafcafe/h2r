//! The brush's bench (docs/apps/studio/blockout.md, "The block-out tools"):
//! `brush:<map>/<id>`, the node a picked brush opens in the Bench. What it
//! shows and sets is here as plain functions of the document, so the
//! drawing (`ui/screens/world/blockout.rs`) holds none of it: the form (solid or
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
    /// The material of each face role (`floor`, `wall`, `ceiling`, `trim`):
    /// a brush's own, else the level's, else `dev`.
    pub faces: Vec<(String, String)>,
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

/// The material of face role `role` of brush `id`: the brush's own, else the
/// level's, the ceiling then following the wall (the build's rule), else `dev`.
pub fn role_material(doc: &Document, id: &str, role: &str) -> Option<String> {
    let b = doc.brush(id)?;
    let by = |r: &str| b.faces.get(r).or_else(|| doc.materials.get(r)).cloned();
    Some(
        by(role)
            .or_else(|| (role == "ceiling").then(|| by("wall")).flatten())
            .unwrap_or_else(|| "dev".to_owned()),
    )
}

/// One row of the picker: what a brush names, what the picker shows, and a
/// line of what the shader is for.
pub type MaterialRow = (String, String, String);

/// The picker's rows: `dev`, then the three sets, each under the name the
/// picker shows.
pub fn material_sets() -> Vec<(String, Vec<MaterialRow>)> {
    let mut out = vec![(
        "Measured".to_owned(),
        vec![("dev".to_owned(), "Dev grid".to_owned(), "the stage's measured grid".to_owned())],
    )];
    if let Ok(s) = Starter::builtin() {
        for (set, members) in &s.sets {
            out.push((
                Starter::set_label(set),
                members
                    .iter()
                    .map(|m| (format!("starter/{m}"), s.label(m), s.roles.get(m).cloned().unwrap_or_default()))
                    .collect(),
            ));
        }
    }
    out
}

/// A material's name for a menu or a row: `starter/human_floor` is `Human floor`.
pub fn material_name(value: &str) -> String {
    match value.strip_prefix("starter/") {
        Some(name) => Starter::builtin().map_or_else(|_| value.to_owned(), |s| s.label(name)),
        None if value == "dev" => "Dev grid".to_owned(),
        None => value.to_owned(),
    }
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
            faces: ROLES
                .iter()
                .map(|r| Some(((*r).to_owned(), role_material(doc, id, r)?)))
                .collect::<Option<_>>()?,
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

#[cfg_attr(test, heard_macro::heard)]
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
        if let Err(e) = self.blockout.edit(&self.tool_store(), |d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }

    /// Gives face role `role` of brush `id` its own material, the others
    /// keeping theirs: one undo step.
    pub fn blockout_set_face_material(&mut self, id: &str, role: &str, material: &str) {
        let Some(mut faces) = self.blockout.doc().and_then(|d| d.brush(id)).map(|b| b.faces.clone()) else {
            return;
        };
        faces.insert(role.to_owned(), material.to_owned());
        let (name, change) = (id.to_owned(), Change { faces: Some(faces), ..Change::default() });
        let what = format!("{role} material of {id}");
        if let Err(e) = self.blockout.edit(&self.tool_store(), |d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }

    /// Brush `id` joins `group`, or leaves its group with `None`: one undo step.
    pub fn blockout_set_group(&mut self, id: &str, group: Option<&str>) {
        if let Err(e) = self.blockout.group(&self.tool_store(), &[id.to_owned()], group) {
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
        if let Err(e) = self.blockout.edit(&self.tool_store(), |d| set(d, &name, change).map(|(n, b)| (n, what, b))) {
            self.error(e);
        }
    }
}

/// Why Play here is off, or `None` when a game is paired to drop the
/// player into.
#[cfg(feature = "native")]
pub fn play_here_off(app: &App) -> Option<&'static str> {
    let paired = app.pairing.published.as_ref().is_some_and(|s| s["state"] == "connected");
    (!paired).then_some("No game is paired: start one from the game bar to play here")
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Block-out's Play here: the player stands at the World camera's
    /// ground point in the paired game (`Play::teleport_to_camera`, the
    /// move `mirror.player` makes). Refused, with the reason, when no game
    /// is paired.
    pub fn blockout_play_here(&mut self) -> Result<(), String> {
        if let Some(why) = play_here_off(self) {
            return Err(why.to_owned());
        }
        self.pairing.requests.push(crate::play::pair::Request::PlayHere);
        self.preview.focus_game = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::frame::NodeType;

    fn doc() -> Document {
        Document::parse(
            "map: yard\nbase: coagulation\ngrid: 16\nmaterials: {wall: dev}\nbrushes:\n  - {id: ramp, kind: ramp, shape: ramp, size: [512, 256, 128], at: [0, 0, 0]}\n  - {id: hole, shape: block, size: [128, 128, 128], at: [4, 4, 0], form: cut, faces: {wall: starter/human_concrete}}\n",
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
        assert_eq!((hole.kind.as_str(), hole.form, hole.material.as_str()), ("block", Form::Cut, "starter/human_concrete"));
        assert!(app.blockout.settings("nope").is_none());
        assert!(app.blockout.has("yard", "ramp") && !app.blockout.has("yard", "nope") && !app.blockout.has("other", "ramp"));
    }

    #[test]
    fn the_picker_lists_dev_and_the_three_sets_by_name_and_a_face_can_have_its_own() {
        let sets = material_sets();
        let names: Vec<&str> = sets.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Measured", "Covenant", "Forerunner", "Human"]);
        assert!(sets.iter().skip(1).all(|(_, rows)| rows.len() == 8));
        assert_eq!(material_name("starter/human_floor"), "Human floor");
        assert_eq!(material_name("dev"), "Dev grid");
        let mut app = App::new();
        open(&mut app);
        app.blockout_set_material("ramp", "starter/human_concrete");
        app.blockout_set_face_material("ramp", "floor", "starter/forerunner_floor");
        let s = app.blockout.settings("ramp").unwrap();
        let of = |role: &str| s.faces.iter().find(|(r, _)| r == role).map(|(_, m)| m.as_str());
        assert_eq!(of("floor"), Some("starter/forerunner_floor"));
        assert_eq!(of("wall"), Some("starter/human_concrete"), "the other faces keep theirs");
        assert_eq!(of("ceiling"), Some("starter/human_concrete"));
        assert!(app.blockout.step(&app.tool_store(), true).unwrap().is_some());
        assert_eq!(app.blockout.settings("ramp").unwrap().faces[0].1, "starter/human_concrete", "one undo step");
    }

    #[test]
    fn size_and_material_are_one_undo_step_each() {
        let mut app = App::new();
        open(&mut app);
        app.blockout_set_size("ramp", 2, 160);
        assert_eq!(app.blockout.settings("ramp").unwrap().size, [512, 256, 160]);
        app.blockout_set_material("ramp", "starter/human_concrete");
        assert_eq!(app.blockout.settings("ramp").unwrap().material, "starter/human_concrete");
        assert!(app.blockout.step(&app.tool_store(), true).unwrap().is_some());
        assert_eq!(app.blockout.settings("ramp").unwrap().material, "dev");
        assert!(app.blockout.step(&app.tool_store(), true).unwrap().is_some());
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
    }
}
