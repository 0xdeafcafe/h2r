//! The steps Undo and Redo take, by name (docs/apps/studio/studio-flow.md,
//! "Undo and unsaved changes"): what the Edit menu's rows say, what is held
//! behind the toolbar's Undo and Redo, and the way back to one of them.
//!
//! The names are of the owner's steps ([`App::edit_owner`]), the next one
//! first. A stack that named each step as it was made gives those names. One
//! that keeps the document before each step says what differs between two of
//! them. The map's stacks and a tag's number their steps on one counter, so
//! theirs are one list in the order they were made.

use std::borrow::Cow;

use bitmap_edit::StepKind;
use content::skull_set::SkullSet;
use forge_doc::{Edit, EntryOp, Forge, ForgeDoc, Placement};
use hopper_edit::model::EditHopper;
use jma::camera_track::Point;
use map::TagId;
use shader_edit::graph::Graph;

use super::assets::camera_track;
use super::edit_owner::{EditOwner, capital};
use super::game_setup::game_type::Lens;
use super::map_undo::of_the_sky;
use super::{Action, App, Doc, ToolKind, playlist_edit};

/// How many steps a held list shows.
pub const LISTED: usize = 15;

/// A step's number on the map's counter, and its name.
type Numbered<'a> = (u64, Cow<'a, str>);

/// `steps` in the order Undo (`undo`), or Redo, takes them. A redo of a step
/// made before `floor`, the newest one not undone, is wrong by now; 0 is none.
fn in_order(mut steps: Vec<Numbered<'_>>, undo: bool, floor: u64, most: usize) -> Vec<String> {
    if undo {
        steps.sort_by_key(|(serial, _)| std::cmp::Reverse(*serial));
    } else {
        steps.retain(|(serial, _)| floor == 0 || *serial > floor);
        steps.sort_by_key(|(serial, _)| *serial);
    }
    steps.into_iter().take(most).map(|(_, name)| name.into_owned()).collect()
}

fn own<'a>(names: impl Iterator<Item = &'a str>, most: usize) -> Vec<String> {
    names.take(most).map(str::to_owned).collect()
}

/// What each pair of documents differs in, as `did` says it.
fn differ<T>(changes: impl Iterator<Item = (T, T)>, most: usize, did: impl Fn(T, T) -> String) -> Vec<String> {
    changes.take(most).map(|(before, after)| did(before, after)).collect()
}

impl App {
    /// The names of the steps Undo (`undo`), or Redo, takes, the next one
    /// first and at most `most`: empty with none to take.
    pub fn edit_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let Some(owner) = self.edit_owner(undo) else { return Vec::new() };
        self.owner_steps(owner, undo, most).iter().map(|name| capital(name)).collect()
    }

    /// The name of the next step of `owner`, if it has one.
    pub(super) fn edit_step_title(&self, owner: EditOwner, undo: bool) -> Option<String> {
        self.owner_steps(owner, undo, 1).first().map(|name| capital(name))
    }

    /// [`Action::Steps`]: take the next `count` steps, those a person saw in
    /// the list. It stops at one that is refused, or that is no longer the
    /// one the list had there.
    pub(super) fn edit_run_many(&mut self, undo: bool, count: usize) {
        let seen = self.edit_steps(undo, count);
        let mut taken = 0;
        for name in &seen {
            let owner = self.edit_owner(undo);
            let left = self.edit_steps(undo, usize::MAX);
            if left.first() != Some(name) {
                break;
            }
            self.run(if undo { Action::Undo } else { Action::Redo });
            // It is refused, and still there.
            if self.edit_owner(undo) == owner && self.edit_steps(undo, usize::MAX).len() >= left.len() {
                break;
            }
            taken += 1;
        }
        if seen.len() > 1 && taken > 0 {
            let verb = if undo { "Undid" } else { "Redid" };
            let of = if taken < seen.len() { format!(" of {}", seen.len()) } else { String::new() };
            self.info(format!("{verb} {taken}{of} steps"));
        }
    }

    fn owner_steps(&self, owner: EditOwner, undo: bool, most: usize) -> Vec<String> {
        match owner {
            EditOwner::Doc(doc) => self.doc_steps(doc, undo, most),
            EditOwner::Water => self.map_steps(undo, false, most),
            EditOwner::Rocks => self
                .place_tools
                .rocks
                .steps(undo, self.session.step_serial())
                .take(most)
                .map(|n| if n == 1 { "lay a rock".to_owned() } else { format!("lay {n} rocks") })
                .collect(),
            EditOwner::Terrain => self.terrain.sheet().map_or_else(Vec::new, |sheet| own(sheet.names(undo), most)),
            EditOwner::Building => own(self.building.steps(undo), most),
            EditOwner::Environment => self.sky_steps(undo, most),
            EditOwner::Font => self.font_edit.open.as_ref().map_or_else(Vec::new, |font| own(font.steps(undo), most)),
            EditOwner::Controls => own(self.controls.steps(!undo), most),
            EditOwner::Cinematic => own(self.cinematic_steps(undo), most),
            EditOwner::Model => self.map_steps(undo, true, most),
            EditOwner::Vr => own(self.vr_desk.steps(undo), most),
            EditOwner::Strings if self.map_text.front => own(self.map_text.steps(undo), most),
            EditOwner::Strings => own(self.string_drafts.steps(undo), most),
            EditOwner::PackageHud => match self.package_hud_front() {
                Some(name) => self.package_huds.steps(&name, undo, most, text_change),
                None => Vec::new(),
            },
            EditOwner::Captures => own(self.films.steps(undo), most),
            EditOwner::Tool(tool) => self.tool_steps(tool, undo, most),
        }
    }

    fn tool_steps(&self, tool: ToolKind, undo: bool, most: usize) -> Vec<String> {
        match tool {
            ToolKind::Scenario => {
                if self.plan_takes_undo() {
                    let draft = self.blockout.map().and_then(|m| self.plan.draft_of(m));
                    let count = draft.map_or(0, |d| if undo { d.undo.len() } else { d.redo.len() });
                    return vec!["change the plan's marks".to_owned(); count.min(most)];
                }
                if self.blockout.takes_undo() {
                    return own(self.blockout.steps(undo), most);
                }
                if self.geometry_takes_undo() {
                    return self.mesh_steps(undo, most);
                }
                self.map_steps(undo, false, most)
            }
            ToolKind::Playlists => differ(self.hoppers.changes(undo), most, playlists_change),
            ToolKind::UiScreens => self.ui_steps(undo, most),
            ToolKind::Hud => self.hud.session.as_ref().map_or_else(Vec::new, |s| own(s.labels(undo), most)),
            ToolKind::Tags => match &self.tag_browse {
                Some(browse) => own(browse.doc.steps(undo, None).map(|(_, label)| label), most),
                None => self.map_steps(undo, false, most),
            },
            ToolKind::Scripts => self.compiles(undo, most),
            ToolKind::Textures => own(self.textures.steps(undo, None).map(|(_, does)| does), most),
            ToolKind::Package => Vec::new(),
        }
    }

    fn compiles(&self, undo: bool, most: usize) -> Vec<String> {
        let (back, on) = self.scripts.edit.as_ref().map_or((0, 0), |d| d.depth());
        vec!["compile the scripts".to_owned(); if undo { back } else { on }.min(most)]
    }

    fn mesh_steps(&self, undo: bool, most: usize) -> Vec<String> {
        own(self.modeling.session.steps(undo).map(|(_, what)| what), most)
    }

    fn ui_steps(&self, undo: bool, most: usize) -> Vec<String> {
        use super::ui_screens::edit::Sink;
        // What is being typed is a step of its own, taken first.
        let typing = (undo && self.ui_screens.edit.pending_text().is_some()).then_some("edit a text");
        match self.ui_sink() {
            Some(Sink::Ours) => own(typing.into_iter().chain(self.ui_screens.edit.ours.labels(undo)), most),
            Some(Sink::Retail) => own(typing.into_iter().chain(self.tags.steps(undo, None).map(|(_, label)| label)), most),
            None => own(typing.into_iter(), most),
        }
    }

    fn doc_steps(&self, doc: Doc, undo: bool, most: usize) -> Vec<String> {
        match doc {
            Doc::Tag(id) if self.copy_of_bitmap(id) => self.picture_doc_steps(undo, most),
            Doc::Tag(id) => self.tag_steps(id, undo, most),
            Doc::Map if self.scripts_in_front() => self.compiles(undo, most),
            Doc::Map if self.geometry_takes_undo() => self.mesh_steps(undo, most),
            Doc::Map => self.map_steps(undo, false, most),
            Doc::Rules => self.game_type_steps(undo, most),
            Doc::SourceAsset(_) if self.own_picture(doc).is_some() => self.picture_doc_steps(undo, most),
            Doc::SourceAsset(_) => match self.camera_track_tab(doc) {
                Some(asset) => camera_track::with(|e| match &e.open {
                    Some((open, _)) if *open == asset => differ(e.keys.changes(&e.track.points, !undo), most, points_change),
                    _ => Vec::new(),
                }),
                None => vec!["change the hold".to_owned(); self.vr_grip(doc).map_or(0, |grip| grip.steps(undo)).min(most)],
            },
            Doc::Material(id) => {
                let graph = self.shader_graphs.get(id);
                graph.map_or_else(|_| Vec::new(), |g| differ(g.doc.changes(undo), most, graph_change))
            }
            Doc::Sound(id) => self.mixes.get(id).map_or_else(|_| Vec::new(), |mix| own(mix.step_names(undo), most)),
            Doc::Skulls => {
                let skulls = &self.game_setup.skulls;
                let original = skulls.duplicate_before();
                differ(skulls.steps.changes(&skulls.set, undo), most, |before, after| {
                    if original.is_some_and(|origin| std::ptr::eq(before, origin)) {
                        "duplicate the skull set".to_owned()
                    } else {
                        skulls_change(before, after)
                    }
                })
            }
            Doc::Campaigns => self.game_setup.campaign.step_names(undo, most),
            Doc::Forge => {
                let open = self.forge_variants.open.as_ref();
                open.map_or_else(Vec::new, |open| differ(open.changes(undo), most, forge_change))
            }
            Doc::Playlists => self.tool_steps(ToolKind::Playlists, undo, most),
            Doc::Ui => self.ui_steps(undo, most),
            Doc::Hud => self.tool_steps(ToolKind::Hud, undo, most),
            Doc::Voice | Doc::Package | Doc::GameContent => Vec::new(),
        }
    }

    /// The form changes of the open Game type tab, even when its text
    /// widget owns the window's Undo command.
    pub(crate) fn game_type_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let text = &self.rules.text;
        if self.game_setup.game_type.lens == Lens::Presets {
            differ(self.game_setup.presets.changes(text, undo), most, |a, b| text_change(a, b))
        } else {
            differ(self.rules.form.changes(text, undo), most, |a, b| text_change(a, b))
        }
    }

    /// The steps of the picture in front that has layers of its own.
    fn picture_doc_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let steps = self.pixels.doc.iter().flat_map(|d| d.picture().steps(undo));
        own(
            steps.map(|kind| match kind {
                StepKind::Pixels => "paint",
                StepKind::Structure => "change the layers",
                StepKind::Selection => "select",
            }),
            most,
        )
    }

    /// The steps of tag `id`'s document, whichever of its editors made them.
    fn tag_steps(&self, id: TagId, undo: bool, most: usize) -> Vec<String> {
        let mut steps: Vec<Numbered<'_>> = self.tags.steps(undo, Some(id)).map(|(serial, label)| (serial, label.into())).collect();
        match self.shown_tags().tag(id).map(|t| &t.group.0) {
            Some(b"snd!") => steps.extend(self.sound_mouth_steps(id, undo).map(|serial| (serial, "redraw the mouth curve".into()))),
            Some(b"bitm") => steps.extend(self.textures.steps(undo, Some(id)).map(|(serial, does)| (serial, does.into()))),
            Some(b"jmad") => {
                steps.extend(self.anim_steps(id, undo).map(|(serial, name)| (serial, name.unwrap_or("change the animation").into())));
            }
            _ => {}
        }
        let floor = self.doc_next_serial(id, true).unwrap_or(0);
        self.together.fold(&mut steps, undo);
        in_order(steps, undo, floor, most)
    }

    /// The Sky tool's: its own list, with the steps of the tags it changes in
    /// their place in it.
    fn sky_steps(&self, undo: bool, most: usize) -> Vec<String> {
        let made = self.sky_made();
        let mut steps: Vec<Numbered<'_>> = self.environment_list(undo, made).map(|(serial, does)| (serial, does.into())).collect();
        steps.extend(self.tags.group_steps(undo, made, of_the_sky).map(|(serial, label)| (serial, label.into())));
        in_order(steps, undo, self.sky_newest(), most)
    }

    /// The steps of the map's timeline (`app::map_undo`), with the open
    /// meshes' in their place in it, and what was painted on a picture since
    /// one of those repainted it (`meshes`), on a model's page.
    fn map_steps(&self, undo: bool, meshes: bool, most: usize) -> Vec<String> {
        let made = self.map_made();
        let mut steps: Vec<Numbered<'_>> = self.session.steps(undo, made).map(|(serial, label)| (serial, spoken(label))).collect();
        if undo {
            steps.extend(self.tags.steps_in_turn(true, made).map(|(serial, label)| (serial, label.into())));
        } else {
            steps.extend(self.tags_undone(made).map(|(serial, label)| (serial, label.into())));
        }
        steps.extend(self.path_steps(undo).map(|(serial, label)| (serial, label.into())));
        steps.extend(self.events_steps(undo).map(|(serial, label)| (serial, label.into())));
        steps.extend(self.structures_steps(undo).map(|(serial, label)| (serial, label.into())));
        steps.extend(self.picture_steps(undo).map(|(serial, label)| (serial, label.into())));
        // Colours and pictures that were changed together are one step.
        let mut with = Vec::new();
        for (serial, count, colours) in self.pictures_steps(undo) {
            with.extend(colours);
            let name = if count == 1 { "recolour a picture".to_owned() } else { format!("recolour {count} pictures") };
            steps.push((serial, name.into()));
        }
        let environment = self.environment_steps(undo).filter(|(serial, _)| !with.contains(serial));
        steps.extend(environment.map(|(serial, does)| (serial, does.into())));
        steps.extend(self.sheets_steps(undo).map(|(serial, does)| (serial, does.into())));
        steps.extend(self.ground_steps(undo).map(|(serial, does)| (serial, does.into())));
        let mut floor = self.map_newest();
        if meshes {
            steps.extend(self.modeling.session.steps(undo).map(|(serial, what)| (serial, what.into())));
            // What was painted on a mesh's picture since goes before it.
            steps.extend(self.textures.painted_steps(undo).map(|(serial, does)| (serial, does.into())));
            let painted = self.textures.painted_since(true).map(|(_, serial)| serial);
            floor = floor.max(self.modeling.session.step_serial()).max(painted);
        }
        self.together.fold(&mut steps, undo);
        in_order(steps, undo, floor.unwrap_or(0), most)
    }
}

/// A placement edit's label as it is said: the second word is a field's or
/// a block's own name (`set starting_profile`, `add NetgameFlags`).
fn spoken(label: &str) -> Cow<'_, str> {
    let mut words = label.splitn(3, ' ');
    let (Some(verb), Some(name)) = (words.next(), words.next()) else { return label.into() };
    if !name.contains(|c: char| c == '_' || c.is_uppercase()) {
        return label.into();
    }
    let mut out = verb.to_owned();
    let mut last = ' ';
    out.push(' ');
    for c in name.chars() {
        if c.is_uppercase() && last.is_lowercase() {
            out.push(' ');
        }
        out.push(if c == '_' { ' ' } else { c.to_ascii_lowercase() });
        last = c;
    }
    if let Some(rest) = words.next() {
        out.push(' ');
        out.push_str(rest);
    }
    out.into()
}

/// `n` of `one`, in words: "a node", "3 nodes".
fn some(n: usize, one: &str) -> String {
    if n == 1 { format!("a {one}") } else { format!("{n} {one}s") }
}

/// The first line that differs, which is where an edit of a script or of a
/// file starts.
fn text_change(before: &str, after: &str) -> String {
    const LONGEST: usize = 40;
    let (was, now) = (before.lines().count(), after.lines().count());
    let at = before.lines().zip(after.lines()).position(|(a, b)| a != b).unwrap_or(was.min(now));
    let (verb, line) = match now.cmp(&was) {
        std::cmp::Ordering::Less => ("remove", before.lines().nth(at)),
        std::cmp::Ordering::Equal => ("change to", after.lines().nth(at)),
        std::cmp::Ordering::Greater => ("add", after.lines().nth(at)),
    };
    let line = line.unwrap_or_default().trim();
    if line.is_empty() {
        return "change the text".to_owned();
    }
    let short: String = line.chars().take(LONGEST).collect();
    let more = if short.len() < line.len() { "\u{2026}" } else { "" };
    format!("{verb} {}{more}", short.trim_end())
}

fn points_change(before: &[Point], after: &[Point]) -> String {
    if after.len() > before.len() {
        return format!("add {}", some(after.len() - before.len(), "point"));
    }
    if after.len() < before.len() {
        return format!("remove {}", some(before.len() - after.len(), "point"));
    }
    let moved: Vec<usize> = (0..after.len()).filter(|&i| before[i] != after[i]).collect();
    match moved[..] {
        [i] if before[i].orientation == after[i].orientation => format!("move point {i}"),
        [i] => format!("turn point {i}"),
        _ if moved.iter().all(|&i| before[i].position == after[i].position) => "turn the points".to_owned(),
        _ => format!("change {} points", moved.len()),
    }
}

fn playlists_change(before: &[EditHopper], after: &[EditHopper]) -> String {
    playlist_edit::playlist_change(before, after).map_or_else(|| "a step past the save".to_owned(), |(_, what)| what)
}

fn graph_change(before: &Graph, after: &Graph) -> String {
    let missing = |of: &Graph, from: &Graph| -> Vec<String> {
        let gone = of.nodes.iter().filter(|n| !from.nodes.iter().any(|m| m.id == n.id));
        gone.map(|n| n.title().to_owned()).collect()
    };
    match (&missing(after, before)[..], &missing(before, after)[..]) {
        ([one], _) => return format!("add {one}"),
        ([], [one]) => return format!("remove {one}"),
        ([], []) => {}
        ([], many) => return format!("remove {}", some(many.len(), "node")),
        (many, _) => return format!("add {}", some(many.len(), "node")),
    }
    let changed: Vec<_> = after.nodes.iter().filter_map(|n| before.nodes.iter().find(|m| m.id == n.id && *m != n).map(|m| (m, n))).collect();
    let moved = changed.iter().all(|(m, n)| m.at != n.at && m.kind == n.kind && m.values == n.values && m.name == n.name && m.off == n.off);
    match (&changed[..], after.wires.len().cmp(&before.wires.len())) {
        ([(_, one)], _) => format!("{} {}", if moved { "move" } else { "change" }, one.title()),
        ([], std::cmp::Ordering::Greater) => "connect two nodes".to_owned(),
        ([], std::cmp::Ordering::Less) => "take a wire away".to_owned(),
        ([], _) => "change the material".to_owned(),
        (many, _) => format!("{} {}", if moved { "move" } else { "change" }, some(many.len(), "node")),
    }
}

/// A skull by its key: `black_eye` is Black eye.
fn skull(key: &str) -> String {
    capital(&key.replace('_', " "))
}

fn skulls_change(before: &SkullSet, after: &SkullSet) -> String {
    if before.name != after.name {
        return "change the name".to_owned();
    }
    let missing = |of: &SkullSet, from: &SkullSet| of.on.iter().find(|key| !from.on.contains(key)).map(|key| skull(key));
    if let Some(on) = missing(after, before) {
        return format!("turn on {on}");
    }
    if let Some(off) = missing(before, after) {
        return format!("turn off {off}");
    }
    let turned = |key: &&String| before.tuning.get(*key) != after.tuning.get(*key);
    match after.tuning.keys().chain(before.tuning.keys()).find(turned) {
        Some(key) => format!("change a dial of {}", skull(key)),
        None => "change the skulls".to_owned(),
    }
}

fn forge_change(before: &ForgeDoc, after: &ForgeDoc) -> String {
    if before.title != after.title || before.author != after.author || before.description != after.description {
        return "change the variant's words".to_owned();
    }
    if before.waves != after.waves {
        return "change the waves".to_owned();
    }
    let more = after.ops.len() > before.ops.len();
    let Some(op) = after.ops.iter().find(|op| !before.ops.contains(op)) else {
        return "delete an object".to_owned();
    };
    match &op.edit {
        Edit::Placement(Placement::Add { .. }) if more => "place an object",
        Edit::Placement(Placement::Remove { .. }) => "delete an object",
        Edit::Entry(EntryOp::Remove { .. }) => "delete an object",
        Edit::Entry(EntryOp::Reset { .. }) => "put an object back",
        Edit::Entry(EntryOp::Show { on: true, .. }) => "show an object",
        Edit::Entry(EntryOp::Show { on: false, .. }) => "hide an object",
        Edit::Forge(Forge::Link(_)) => "link two objects",
        Edit::Forge(Forge::Label { .. }) => "label an object",
        Edit::Forge(Forge::Group(_)) => "group the objects",
        _ => "change an object",
    }
    .to_owned()
}

#[cfg(test)]
#[path = "step_names_tests.rs"]
mod tests;
