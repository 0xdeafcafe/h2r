//! The same placeable objects as the Forge items browser, plus the local prefab library.
use serde_json::{Value, json};

use super::App;
use super::assets::{self, Query, Root};
use super::forge_variants::ITEMS_KIND;

pub const CATEGORIES: [&str; 7] =
    ["weapons", "vehicles", "scenery", "blockout", "prefabs", "spawns", "goals"];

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
            && !CATEGORIES.contains(&category.as_str())
        {
            return Err(format!("unknown Forge palette category {category:?}"));
        }
        let data = self.data_root();
        let set = self.package_set();
        let mut items = assets::forge_items(
            &self.tags_root(),
            &set,
            &Query {
                root: Root::Tags,
                package: None,
                kind: Some(ITEMS_KIND.to_owned()),
                map: None,
                text: String::new(),
                limit: usize::MAX,
            },
        )?;
        let mut rows = Vec::new();
        for item in items["rows"].as_array().into_iter().flatten() {
            let source = &item["forge"]["source"];
            let category = match (source.as_str(), item["group"].as_str()) {
                (Some("blockout"), _) => "blockout",
                (_, Some("weap" | "itmc")) => "weapons",
                (_, Some("vehi" | "vehc")) => "vehicles",
                _ => "scenery",
            };
            rows.push(json!({
                "name": item["name"], "path": item["path"], "asset": item["asset"],
                "category": category, "source": source, "group": item["group"],
            }));
        }
        // The spawn and the goals: entries of the variant with no tag.
        for m in super::forge_variants::MARKERS {
            rows.push(json!({
                "name": m.name, "asset": format!("marker:{}", m.key),
                "category": if m.flag_type.is_some() { "goals" } else { "spawns" },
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
                        "name": prefab.name, "asset": format!("prefab:{}", prefab.name),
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
        let query = query.unwrap_or("").to_lowercase().replace('/', "\\");
        rows.retain(|row| {
            if category
                .as_deref()
                .is_some_and(|cat| row["category"] != cat)
            {
                return false;
            }
            let hay = ["name", "path", "category", "source", "group"]
                .map(|key| row[key].as_str().unwrap_or(""))
                .join(" ")
                .to_lowercase();
            query.split_whitespace().all(|word| hay.contains(word))
        });
        Ok(json!({"total": rows.len(), "rows": rows, "problems": problems}))
    }
}
