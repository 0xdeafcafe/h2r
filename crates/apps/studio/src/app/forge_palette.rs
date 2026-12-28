//! The same placeable objects as the Forge items browser, plus the local prefab library.
use forge::{
    BlockKind,
    palette::{self, Group},
    piece,
};
use serde_json::{Value, json};

use super::App;
#[cfg(feature = "native")]
use super::assets::{self, Query, Root};
#[cfg(feature = "native")]
use super::forge_variants::ITEMS_KIND;

/// Studio uses the monitor's groups in the same order, with the API key
/// "blockout" for the starter structures and the local prefab library last.
pub fn categories() -> impl Iterator<Item = (&'static str, &'static str)> {
    palette::GROUPS
        .iter()
        .filter_map(|g| match g.group {
            Group::Teleporters | Group::Volumes => None,
            Group::Structure => Some(("blockout", g.name)),
            _ => Some((g.key, g.name)),
        })
        .chain([("prefabs", "Prefabs")])
}

pub fn tag_block(group: &str) -> Option<BlockKind> {
    Some(match group {
        "weap" => BlockKind::Weapons,
        "vehi" => BlockKind::Vehicles,
        "eqip" => BlockKind::Equipment,
        "scen" => BlockKind::Scenery,
        "bloc" => BlockKind::Crates,
        "mach" => BlockKind::Machines,
        "itmc" | "vehc" => BlockKind::NetgameEquipment,
        _ => return None,
    })
}

/// The UI filters indices into this list. Typing, changing category and
/// scrolling don't scan the tag repository or clone all the JSON rows.
pub(crate) struct Library {
    pub rows: Vec<Value>,
    pub problems: Value,
    search: Vec<String>,
}

impl Library {
    fn new(mut rows: Vec<Value>, problems: Value) -> Self {
        let order: Vec<_> = categories().map(|(k, _)| k).collect();
        rows.sort_by_cached_key(|row| {
            let cat = row["category"].as_str().unwrap_or_default();
            let index = order.iter().position(|&key| key == cat);
            // The starter pieces and seeds have an authored order.
            let name = if matches!(cat, "blockout" | "natural") {
                String::new()
            } else {
                row["label"].as_str().unwrap_or_default().to_lowercase()
            };
            (index, name)
        });
        let search = rows
            .iter()
            .map(|row| {
                ["label", "name", "path", "category", "source", "group"]
                    .map(|key| row[key].as_str().unwrap_or(""))
                    .join(" ")
                    .to_lowercase()
            })
            .collect();
        Self {
            rows,
            problems,
            search,
        }
    }

    pub fn matching(&self, category: Option<&str>, query: &str) -> Vec<usize> {
        let query = query.to_lowercase().replace('/', "\\");
        let words: Vec<_> = query.split_whitespace().collect();
        self.rows
            .iter()
            .zip(&self.search)
            .enumerate()
            .filter_map(|(i, (row, hay))| {
                (category.is_none_or(|cat| row["category"] == cat)
                    && words.iter().all(|word| hay.contains(*word)))
                .then_some(i)
            })
            .collect()
    }
}

/// The category the palette opens on: weapons are what a map variant
/// places most, and the category is short enough to read at a glance.
pub const DEFAULT_CATEGORY: &str = "weapons";

/// A debris or gib tag: the pieces a model breaks into, never placed by
/// hand, so the palette leaves them out.
pub fn is_debris(path: &str) -> bool {
    path.to_ascii_lowercase().split('\\').any(|part| {
        matches!(part, "debris" | "gib" | "gibs")
            || part.starts_with("debris_")
            || part.contains("_gib")
    })
}

pub fn piece_def(name: &str) -> Result<forge_shapes::PieceDef, String> {
    let parsed = forge_shapes::ParsedName::parse(name).map_err(|e| e.to_string())?;
    let def = forge_shapes::PieceDef::dev(parsed.shape, parsed.size, parsed.param);
    def.validate().map_err(|e| e.to_string())?;
    if !parsed.matches(&def) {
        return Err(format!("the tag {name:?} uses a custom blockout material"));
    }
    Ok(def)
}

impl App {
    pub fn forge_palette(
        &self,
        category: Option<&str>,
        query: Option<&str>,
    ) -> Result<Value, String> {
        let category = category.map(str::to_ascii_lowercase);
        if let Some(category) = &category
            && !categories().any(|(key, _)| key == category)
        {
            return Err(format!("unknown Forge palette category {category:?}"));
        }
        let library = self.forge_library()?;
        let rows: Vec<_> = library
            .matching(category.as_deref(), query.unwrap_or_default())
            .into_iter()
            .map(|i| &library.rows[i])
            .collect();
        Ok(json!({"total": rows.len(), "rows": rows, "problems": library.problems}))
    }

    /// Where the palette's tags are read from: another place has others.
    #[cfg(feature = "native")]
    pub(crate) fn forge_items_of(&self) -> std::path::PathBuf {
        self.tags_root()
    }

    /// The tags Forge places, as the Browser's **Forge items** lists them.
    #[cfg(feature = "native")]
    fn forge_items(&self) -> Result<Value, String> {
        assets::forge_items(
            &self.tags_root(),
            &self.package_set(),
            &Query {
                root: Root::Tags,
                package: None,
                kind: Some(ITEMS_KIND.to_owned()),
                map: None,
                text: String::new(),
                limit: usize::MAX,
            },
        )
    }

    pub(crate) fn forge_library(&self) -> Result<Library, String> {
        let data = self.data_root();
        let mut items = self.forge_items()?;
        let mut rows = Vec::new();
        let mut tags = Vec::new();
        let mut spawners = Vec::new();
        for item in items["rows"].as_array().into_iter().flatten() {
            let path = item["path"].as_str().unwrap_or_default();
            if is_debris(path) {
                continue;
            }
            if item["forge"]["source"] == "blockout" {
                let def = piece_def(item["name"].as_str().unwrap_or_default())?;
                rows.push(piece_row(&def, "blockout"));
                continue;
            }
            let group = item["group"].as_str().unwrap_or_default();
            match tag_block(group) {
                Some(BlockKind::NetgameEquipment) => {
                    spawners.push((Group::collection(group, path), path, item))
                }
                Some(block) => tags.push((Group::of_block(block), path, item)),
                // Control tags are visible but have no placement block.
                _ => tags.push((Group::Scenery, path, item)),
            }
        }
        for (spawner, items) in [(false, tags), (true, spawners)] {
            let names = palette::labels(items.iter().map(|&(g, path, _)| (g, path)));
            for ((_, path, item), (group, name)) in items.into_iter().zip(names) {
                let label = if spawner {
                    format!("{name} spawner")
                } else {
                    name
                };
                rows.push(json!({
                    "name": item["name"], "label": label, "path": path, "asset": item["asset"],
                    "category": group.def().key, "source": item["forge"]["source"], "group": item["group"],
                }));
            }
        }
        for shape in piece::NATURAL {
            for seed in 0..piece::SEEDS {
                rows.push(piece_row(
                    &piece::start(shape, seed),
                    Group::Natural.def().key,
                ));
            }
        }
        // The spawn and the goals: entries of the variant with no tag.
        for m in super::forge_variants::MARKERS {
            rows.push(json!({
                "name": m.name, "label": m.name, "asset": format!("marker:{}", m.key),
                "category": Group::of_block(m.block).def().key,
                "source": "marker", "marker": m.key, "block": m.block.name(),
            }));
        }
        let mut problems = items["problems"].take();
        match forge::files::load_prefabs(&data) {
            Ok((prefabs, skipped)) => {
                if let Some(problems) = problems.as_array_mut() {
                    problems.extend(skipped.into_iter().map(Value::String));
                }
                for prefab in prefabs {
                    let preview = prefab.pieces.first().map(|piece| &piece.tag);
                    rows.push(json!({
                        "name": prefab.name, "label": prefab.name, "asset": format!("prefab:{}", prefab.name),
                        "category": "prefabs", "source": "prefab", "parts": prefab.pieces.len(),
                        "preview": preview,
                    }));
                }
            }
            Err(e) => {
                if let Some(problems) = problems.as_array_mut() {
                    problems.push(json!(e));
                }
            }
        }
        Ok(Library::new(rows, problems))
    }
}

fn piece_row(def: &forge::PieceDef, category: &str) -> Value {
    let path = def.tag_path();
    json!({
        "name": def.name(), "label": palette::piece_name(def), "path": path,
        "asset": format!("tag:bloc:{path}"), "category": category,
        "source": "blockout", "group": "bloc",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debris_and_gib_tags_are_not_in_the_palette() {
        assert!(is_debris("objects\\weapons\\rifle\\debris\\barrel"));
        assert!(is_debris("scenery\\crate\\gibs\\chunk"));
        assert!(is_debris("objects\\characters\\grunt\\grunt_gib"));
        assert!(!is_debris("objects\\weapons\\rifle\\battle_rifle"));
    }

    #[test]
    fn the_palette_opens_on_a_category_it_has() {
        assert!(categories().any(|(key, _)| key == DEFAULT_CATEGORY));
    }

    #[test]
    fn all_studio_categories_have_a_filter_and_all_seeds_round_trip() {
        let keys: Vec<_> = categories().map(|(key, _)| key).collect();
        assert_eq!(
            keys,
            [
                "weapons",
                "vehicles",
                "equipment",
                "scenery",
                "crates",
                "machines",
                "spawns",
                "goals",
                "blockout",
                "natural",
                "prefabs"
            ]
        );
        let rows = piece::NATURAL
            .into_iter()
            .flat_map(|shape| {
                (0..piece::SEEDS).map(move |seed| {
                    let def = piece::start(shape, seed);
                    let row = piece_row(&def, "natural");
                    assert_eq!(piece_def(row["name"].as_str().unwrap()).unwrap(), def);
                    row
                })
            })
            .collect();
        let library = Library::new(rows, json!([]));
        assert_eq!(library.rows.len(), 40);
        assert!(library.matching(Some("spawns"), "").is_empty());
        let result = library.matching(Some("natural"), "terrain wedge");
        assert_eq!(result.len(), piece::SEEDS as usize);
        assert_eq!(library.rows[result[0]]["label"], "Terrain wedge 1");
    }
}
