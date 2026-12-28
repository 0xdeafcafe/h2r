//! What a material of the disc is on (docs/apps/studio/design/material.md,
//! "Used by"): the objects of the shown map whose model draws the shader,
//! read through the same reference chain as the Pixels bench's users
//! (`app::bitmap_preview`): the render models (`mode`) with a material of
//! the shader (`tags::model::material_shaders`), then the objects whose
//! model draws one of them (`object_collision::resolve`). Vehicles,
//! characters and weapons come first, then the open level's own
//! objects; a render model no object draws (a first-person model) is not
//! offered, since the preview draws an object.

use std::collections::{HashMap, HashSet};

use map::{FourCC, TagId};
use tags::object::Context;

use super::App;
use super::art_reads::ArtReads;
use super::edited_map::AnyMap;

/// The most users listed.
pub const MAX_USERS: usize = 64;

/// An object whose model draws the shader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub object: TagId,
    pub group: FourCC,
    /// Its path.
    pub name: String,
    /// The render model's materials that are the shader.
    pub materials: Vec<u16>,
    /// The object is in a palette of the open scenario.
    pub in_scenario: bool,
}

impl User {
    /// The last part of the path.
    pub fn label(&self) -> &str {
        self.name.rsplit('\\').next().unwrap_or(&self.name)
    }
}

/// The reference chain of one map, as far as **In use** needs it.
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub names: HashMap<TagId, String>,
    /// Each object's group.
    pub groups: HashMap<TagId, FourCC>,
    /// Render model to its materials' shaders (index = material).
    pub modes: Vec<(TagId, Vec<TagId>)>,
    /// Shader to the bitmaps it names.
    pub pictures: Vec<(TagId, Vec<TagId>)>,
    /// Structure of the level to its surfaces' shaders.
    pub levels: Vec<(TagId, Vec<TagId>)>,
    /// Object to the render model its model draws.
    pub objects: Vec<(TagId, TagId)>,
    pub in_scenario: HashSet<TagId>,
}

/// Where an object of `group` comes among those that wear one thing: what a
/// person knows it by (the Warthog) is before what breaks off it (its bumper)
/// and what is thrown or fired.
pub(crate) fn comes(group: FourCC) -> u8 {
    match &group.0 {
        b"vehi" | b"bipd" | b"weap" | b"eqip" => 0,
        b"proj" => 2,
        _ => 1,
    }
}

/// The objects of `graph` that draw `shader`: as [`comes`] has them, then the
/// open level's first, then by path, at most [`MAX_USERS`].
pub fn users_of(shader: TagId, graph: &Graph) -> Vec<User> {
    let materials: HashMap<TagId, Vec<u16>> = graph
        .modes
        .iter()
        .filter_map(|(mode, shaders)| {
            let m: Vec<u16> = shaders
                .iter()
                .enumerate()
                .filter(|(_, s)| **s == shader)
                .map(|(i, _)| i as u16)
                .collect();
            (!m.is_empty()).then_some((*mode, m))
        })
        .collect();
    let mut out: Vec<User> = graph
        .objects
        .iter()
        .filter_map(|(object, mode)| {
            Some(User {
                object: *object,
                group: graph.groups.get(object).copied().unwrap_or(FourCC(*b"obje")),
                name: graph
                    .names
                    .get(object)
                    .cloned()
                    .unwrap_or_else(|| format!("{:#010x}", object.0)),
                materials: materials.get(mode)?.clone(),
                in_scenario: graph.in_scenario.contains(object),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        comes(a.group)
            .cmp(&comes(b.group))
            .then_with(|| b.in_scenario.cmp(&a.in_scenario))
            .then_with(|| a.name.cmp(&b.name))
    });
    out.dedup_by(|a, b| a.object == b.object);
    out.truncate(MAX_USERS);
    out
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The shown map's reference chain once it is read, for [`users_of`].
    pub(crate) fn art_users(&mut self) -> Option<Result<Graph, String>> {
        // A browsed map is not the scenario's: its ids do not compare.
        let placed = self
            .session
            .scenario()
            .filter(|_| self.browsing().is_none());
        let placed: HashSet<TagId> = placed
            .map(|s| {
                s.blocks
                    .iter()
                    .flat_map(|b| b.palette.iter().map(|r| r.id))
                    .collect()
            })
            .unwrap_or_default();
        self.art_read(
            &(),
            |art: &mut ArtReads| &mut art.users,
            |app| {
                let map = app.shown_map()?;
                Ok(move || graph(&mut map.open()?.0, placed))
            },
        )
    }
}

/// The reference chain of `map`: every render model's materials and every
/// object's render model.
pub(crate) fn graph(map: &mut AnyMap, in_scenario: HashSet<TagId>) -> Result<Graph, String> {
    let ctx = Context::read(map).map_err(|e| format!("the map's tags: {e}"))?;
    let mut graph = Graph {
        in_scenario,
        ..Graph::default()
    };
    let all: Vec<(TagId, FourCC, Option<String>)> = ctx
        .catalog
        .tags
        .values()
        .map(|t| (t.id, t.group, t.name.clone()))
        .collect();
    for (id, group, name) in &all {
        graph.names.insert(
            *id,
            name.clone().unwrap_or_else(|| format!("{:#010x}", id.0)),
        );
        if group.0 == *b"mode"
            && let Ok(shaders) = tags::model::material_shaders(map, *id, Some(&ctx.meta))
        {
            graph.modes.push((*id, shaders));
        }
        if group.0 == *b"shad"
            && let Ok((_, bitmaps)) = native_render::load::shader_bitmaps(map, *id)
        {
            graph.pictures.push((*id, bitmaps));
        }
    }
    graph.levels = scenario_edit::native_view::surface::shaders(map);
    let obje = FourCC(*b"obje");
    for (id, group, _) in &all {
        if !ctx.catalog.is_a(*group, obje) {
            continue;
        }
        let Ok((_, Some(model))) = scenario_edit::object_collision::resolve(&ctx, *id) else {
            continue;
        };
        if let Some(mode) = model.render_model.as_ref() {
            graph.objects.push((*id, mode.id));
            graph.groups.insert(*id, *group);
        }
    }
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADER: TagId = TagId(0xe000_0001);
    const OTHER: TagId = TagId(0xe000_0002);

    #[test]
    fn the_users_are_the_objects_drawing_a_model_with_the_shader() {
        let (rock, tree, gun) = (TagId(0xe100_0001), TagId(0xe100_0002), TagId(0xe100_0003));
        let (rock_m, tree_m, gun_m) = (TagId(0xe200_0001), TagId(0xe200_0002), TagId(0xe200_0003));
        let mut g = Graph::default();
        for (id, name) in [
            (rock, "scenery\\rocks\\rock"),
            (tree, "scenery\\trees\\tree"),
            (gun, "objects\\weapons\\gun"),
        ] {
            g.names.insert(id, name.to_owned());
        }
        g.modes = vec![
            (rock_m, vec![OTHER, SHADER, SHADER]),
            (tree_m, vec![SHADER]),
            (gun_m, vec![OTHER]),
        ];
        g.objects = vec![(rock, rock_m), (tree, tree_m), (gun, gun_m)];
        g.in_scenario.insert(tree);
        let users = users_of(SHADER, &g);
        let names: Vec<&str> = users.iter().map(User::label).collect();
        assert_eq!(
            names,
            ["tree", "rock"],
            "the scenario's first, then by path; the gun draws another"
        );
        assert_eq!(users[1].materials, [1, 2]);
        assert!(users[0].in_scenario);
        assert!(users_of(TagId(0xe000_0009), &g).is_empty());
    }

    #[test]
    fn the_warthog_comes_before_its_bumper() {
        let (bumper, hog, body) = (TagId(0xe100_0001), TagId(0xe100_0002), TagId(0xe200_0001));
        let mut g = Graph::default();
        for (id, name, group) in [(bumper, r"objects\hog\garbage\bumper", *b"bloc"), (hog, r"objects\hog\hog", *b"vehi")] {
            g.names.insert(id, name.to_owned());
            g.groups.insert(id, FourCC(group));
        }
        g.modes = vec![(body, vec![SHADER])];
        g.objects = vec![(bumper, body), (hog, body)];
        let first = users_of(SHADER, &g).remove(0);
        assert_eq!((first.object, first.group), (hog, FourCC(*b"vehi")));
    }
}
