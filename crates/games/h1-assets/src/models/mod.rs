//! Halo 1 models and animations as Halo 2 tags.
//!
//! - [`h1`] reads Halo 1 Xbox `mode` (render model) and `antr` (animation
//!   graph) tags out of a cache file, through [`h1_map::H1Map`].
//! - [`mode::convert_model`] turns a model into a Halo 2 `mode` tag.
//! - [`jmad::convert_graph`] turns an animation graph into a Halo 2 `jmad`.
//!
//! Both return a [`Converted`]: a `map::build` block tree plus its raw
//! resources, which [`Converted::install`] adds to a [`map::build::TagSet`].
//! [`model_from_map`] and [`graph_from_map`] are the one-call forms.
//!
//! Layouts, evidence and the name table: `docs/games/h1/objects/models.md`. No
//! game data is in this crate or its tests; real maps are read only by the
//! `#[ignore]` tests, from `$H1_MAPS`.
#![forbid(unsafe_code)]
// Strides here are format constants; indexed loops mirror the layouts.
#![allow(
    clippy::chunks_exact_to_as_chunks,
    clippy::needless_range_loop,
    clippy::type_complexity
)]

pub mod cast;
pub mod compressed;
pub mod emblem;
pub mod h1;
pub mod jmad;
pub mod kit;
pub mod kit_fit;
pub mod mode;
pub mod names;
mod out;
pub mod sounds;
pub mod store;

pub use out::{Converted, SELF_ID};

/// Conversion failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("halo 1 map: {0}")]
    H1(#[from] h1_map::Error),
    #[error("map builder: {0}")]
    Build(#[from] map::Error),
    #[error("truncated {0}")]
    Truncated(&'static str),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("tag is a {0}, want {1}")]
    WrongGroup(String, &'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn tag_address(map: &h1_map::H1Map, tag: &h1_map::Tag, group: &'static [u8; 4]) -> Result<u32> {
    // A Custom Edition model is a `mod2`, read as a `mode`.
    let pc_model = group == b"mode" && tag.group == h1_map::Group::new(b"mod2");
    if tag.group != h1_map::Group::new(group) && !pc_model {
        return Err(Error::WrongGroup(
            tag.group.to_string(),
            std::str::from_utf8(group).unwrap_or("?"),
        ));
    }
    map.tag_data(tag)?;
    Ok(tag.data_address)
}

/// The animation names of the Halo 1 graph `tag` (`antr`), without their
/// data.
pub fn graph_names(map: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<Vec<String>> {
    h1::animation_names(map, tag_address(map, tag, b"antr")?)
}

/// The last path component of a tag name: `characters\cyborg\cyborg` ->
/// `cyborg`.
pub fn short_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Reads and converts the Halo 1 `mode` tag `tag` of `map`.
pub fn model_from_map(
    map: &h1_map::H1Map,
    tag: &h1_map::Tag,
    opts: &mode::ModelOptions,
) -> Result<(h1::Model, Converted)> {
    let model = h1::Model::read(map, tag_address(map, tag, b"mode")?)?;
    let out = mode::convert_model(&model, short_name(&tag.name), opts)?;
    Ok((model, out))
}

/// Reads and converts the Halo 1 `antr` tag `tag` of `map`. `model` is the
/// `mode` tag of the object it animates; graphs without a node block of
/// their own (vehicles, scenery) need it for their skeleton.
pub fn graph_from_map(
    map: &h1_map::H1Map,
    tag: &h1_map::Tag,
    model: Option<&h1_map::Tag>,
) -> Result<(h1::Graph, jmad::GraphReport, Converted)> {
    graph_from_map_with(map, tag, model, &jmad::GraphOptions::default())
}

/// Whether the `antr` `tag` has no node block of its own: it takes its
/// skeleton from the model of the object that animates it, so only that
/// object's conversion can convert it ([`graph_from_map_with`]).
pub fn graph_needs_skeleton(map: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<bool> {
    let graph = h1::Graph::read(map, tag_address(map, tag, b"antr")?).map_err(|e| {
        Error::Invalid(format!("{}: {}: {e}", map.header().name, tag.name))
    })?;
    Ok(graph.nodes.is_empty())
}

/// The weapon types Halo 1's slot tables list in the graph `tag`, as
/// `(type, class)`: a weapon is held by its label as a type of a class
/// even where no animation is named for it (V: the warthog's `fixed`
/// class lists `cg`, its gun's label, and no animation names `cg`).
pub fn graph_weapon_types(map: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<Vec<(String, String)>> {
    h1::weapon_types(map, tag_address(map, tag, b"antr")?)
}

/// Standing weapon types and classes from the cyborg's slot tables.
pub fn player_weapon_types(map: &h1_map::H1Map) -> Result<Vec<(String, String)>> {
    let Some(tag) = map.find(h1_map::Group::new(b"antr"), r"characters\cyborg\cyborg") else {
        return Ok(Vec::new());
    };
    h1::player_types(map, tag_address(map, tag, b"antr")?)
        .map_err(|e| Error::Invalid(format!("{}: {}: {e}", map.header().name, tag.name)))
}

/// The player's graph (`characters\cyborg\cyborg`), decoded; `None` when
/// the map has none.
pub fn player_graph(map: &h1_map::H1Map) -> Result<Option<h1::Graph>> {
    let Some(tag) = map.find(h1_map::Group::new(b"antr"), r"characters\cyborg\cyborg") else {
        return Ok(None);
    };
    h1::Graph::read(map, tag_address(map, tag, b"antr")?)
        .map(Some)
        .map_err(|e| Error::Invalid(format!("{}: {}: {e}", map.header().name, tag.name)))
}

/// The graph the `antr` `tag` inherits: a cinematic graph
/// (`cinematics\animations\<character>\...`) animates the character whose
/// own graph is `characters\<character>\<character>`, which holds the idle,
/// talk and movement actions the cinematic graph lacks. V: a retail
/// cinematic graph inherits its character's graph (01b, 03a, 07a). `None`
/// for a graph that is not a cinematic one, whose character graph has no
/// node block of its own, or whose animations are of another skeleton.
pub fn graph_parent(map: &h1_map::H1Map, tag: &h1_map::Tag) -> Result<Option<h1_map::Tag>> {
    let name = tag.name.replace('/', "\\").to_ascii_lowercase();
    let Some(rest) = name.strip_prefix("cinematics\\animations\\") else {
        return Ok(None);
    };
    let Some((character, _)) = rest.split_once('\\') else {
        return Ok(None);
    };
    let parent_name = format!("characters\\{character}\\{character}");
    let Some(parent) = map.find(h1_map::Group::new(b"antr"), &parent_name) else {
        return Ok(None);
    };
    let read = |t: &h1_map::Tag| -> Result<h1::Graph> {
        h1::Graph::read(map, tag_address(map, t, b"antr")?)
            .map_err(|e| Error::Invalid(format!("{}: {}: {e}", map.header().name, t.name)))
    };
    let (child, parent_graph) = (read(tag)?, read(parent)?);
    let same = |g: &h1::Graph| {
        g.animations
            .first()
            .map(|a| (a.node_list_checksum, a.node_count))
    };
    if parent_graph.nodes.is_empty() || same(&child).is_none() || same(&child) != same(&parent_graph)
    {
        return Ok(None);
    }
    Ok(Some(parent.clone()))
}

/// [`graph_from_map`] with what the animated object adds
/// ([`jmad::GraphOptions`]: a vehicle's mass point markers).
pub fn graph_from_map_with(
    map: &h1_map::H1Map,
    tag: &h1_map::Tag,
    model: Option<&h1_map::Tag>,
    opts: &jmad::GraphOptions,
) -> Result<(h1::Graph, jmad::GraphReport, Converted)> {
    let context = |e: Error| Error::Invalid(format!("{}: {}: {e}", map.header().name, tag.name));
    let graph = h1::Graph::read(map, tag_address(map, tag, b"antr")?).map_err(context)?;
    let skeleton = match model {
        Some(t) if graph.nodes.is_empty() => Some(h1::AnimNode::from_model(&h1::Model::read(
            map,
            tag_address(map, t, b"mode")?,
        )?)),
        _ => None,
    };
    let weapon_classes;
    let role = if tag.name.eq_ignore_ascii_case(r"characters\cyborg\cyborg") {
        if map.header().cache_type == h1_map::CacheType::Campaign {
            jmad::GraphRole::CampaignPlayer
        } else {
            jmad::GraphRole::Player
        }
    } else if tag.name.eq_ignore_ascii_case(r"characters\sentinel\sentinel") {
        jmad::GraphRole::Sentinel
    } else if map.header().cache_type == h1_map::CacheType::Campaign
        && biped_uses_graph(map, tag.id).map_err(context)?
    {
        weapon_classes = player_weapon_types(map)?;
        jmad::GraphRole::Biped(&weapon_classes)
    } else {
        jmad::GraphRole::Other
    };
    let (out, report) = jmad::convert_graph_for(&graph, skeleton.as_deref(), opts, role)
        .map_err(context)?;
    Ok((graph, report, out))
}

// Crew and armored/unarmed marines all name the same graph. The pilot
// names a cinematic graph outside the character directory.
fn biped_uses_graph(map: &h1_map::H1Map, graph: h1_map::TagId) -> Result<bool> {
    for biped in map.tags().iter().filter(|t| t.group == h1_map::Group::new(b"bipd")) {
        let header = map.read(biped.data_address, 0x48)?;
        let reference = h1_map::TagRef::read(header, 0x38).expect("object animation reference");
        if reference.id == graph {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod skin_tests;
#[cfg(test)]
mod pc_tests;
