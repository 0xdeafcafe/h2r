//! Keep the Make page's finished pictures as one authored change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ::workspace::importer::{Importer, Options, PngImporter, clean_tag, file_stem};
use ::workspace::patches::{self, Patch};
use ::workspace::picture_names::{Names, all_layer_files};
use ::workspace::picture_output::{format_name, format_named};
use ::workspace::stored_picture::{Stored, copy_of, kept_as, settings_file};
use content::package::{Item, Kind, Manifest, Maps};
use hostfs::PathExt;
use map::FourCC;
use serde_json::{Value, json};
use tags::repo::TagKey;

use crate::App;
use crate::app::{into_package, package_doc, pixels::tag_text, tag_api};
use crate::asset_maker::references::{Output, Target};

const BITMAP: FourCC = FourCC(*b"bitm");

struct Keep {
    dir: PathBuf,
    manifest: Manifest,
    names: Names,
    patches: Vec<Patch>,
    files: BTreeMap<String, Option<Vec<u8>>>,
}

impl Keep {
    fn new(dir: PathBuf, manifest: Manifest) -> Result<Self, String> {
        let names = Names::read(&dir)?;
        let text = match hostfs::read_to_string(dir.join(patches::FILE)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", dir.join(patches::FILE).display())),
        };
        let patches = patches::parse(&text)?;
        Ok(Self {
            dir,
            manifest,
            names,
            patches,
            files: BTreeMap::new(),
        })
    }

    fn file(&mut self, rel: String, bytes: Vec<u8>, replace: bool) -> Result<(), String> {
        if self.files.contains_key(&rel) || (!replace && self.dir.join(&rel).fs_exists()) {
            return Err(format!("{rel} already exists in the package"));
        }
        self.files.insert(rel, Some(bytes));
        Ok(())
    }

    fn find(&self, key: &TagKey, image: Option<u32>, maps: &Maps) -> Option<usize> {
        self.manifest.items.iter().position(|item| {
            item.kind == Kind::Bitmap
                && item
                    .tag
                    .as_deref()
                    .is_some_and(|tag| tag.eq_ignore_ascii_case(&key.path))
                && item.like == image
                && (image.is_none() || item.maps == *maps)
                && !patches::is_lowered(&self.patches, item)
        })
    }

    fn append(
        &mut self,
        kind: Kind,
        source: String,
        tag: Option<String>,
        maps: Maps,
        image: Option<u32>,
    ) -> usize {
        let index = self.manifest.items.len();
        self.manifest.items.push(Item {
            kind,
            source: Some(source),
            tag,
            maps,
            inputs: Vec::new(),
            replaces: None,
            was: None,
            like: image,
            preset: None,
        });
        index
    }

    fn bitmap(
        &mut self,
        output: &Output,
        key: &TagKey,
        update: bool,
        image: Option<u32>,
        maps: Maps,
        stored: Option<Stored>,
    ) -> Result<Value, String> {
        let read =
            hostfs::read(&output.path).map_err(|e| format!("{}: {e}", output.path.display()))?;
        let options = Options {
            tag: key.path.clone(),
            class: None,
        };
        let imported = PngImporter
            .import(&output.path, &read, &options)
            .map_err(|e| e.to_string())?;
        let picture = ::workspace::decode_png(&read).map_err(|e| e.to_string())?;
        let size = [u32::from(picture.width), u32::from(picture.height)];
        let existing = self.find(key, image, &maps);
        if existing.is_some() && !update {
            return Err(format!("The package already adds {}", key.path));
        }
        if update && image.is_none() && existing.is_none() {
            return Err(format!("{} is no longer in the package", key.path));
        }
        let name = tag_text(&key.path);
        let source = if let Some(index) = existing {
            self.manifest.items[index]
                .source
                .clone()
                .ok_or("The picture has no source")?
        } else if let Some(image) = image {
            let name = self.names.for_patch(&name, image, &maps);
            let source = ::workspace::pixels::source_path(&name);
            if self.dir.join(&source).fs_exists() {
                let free = self.names.unused(&format!("{}-made", key.path));
                ::workspace::pixels::source_path(&free)
            } else {
                source
            }
        } else {
            imported.source
        };
        let old_settings = existing
            .and_then(|_| hostfs::read_to_string(self.dir.join(settings_file(&source))).ok())
            .map(|s| Stored::parse(&s))
            .transpose()?;
        let usual = Stored::usual(&key.path, size);
        let stored = if update && image.is_none() {
            old_settings.unwrap_or(usual)
        } else {
            stored.unwrap_or(usual)
        };
        let kept = kept_as(
            size,
            stored,
            &picture.rgba,
            ::workspace::bumps::lent().as_deref(),
        )?;
        self.file(source.clone(), imported.bytes, existing.is_some())?;
        let at = existing.unwrap_or_else(|| {
            self.append(
                Kind::Bitmap,
                source.clone(),
                Some(key.path.clone()),
                maps,
                image,
            )
        });
        let file = settings_file(&source);
        if stored != usual {
            self.file(
                file.clone(),
                stored.to_toml().into_bytes(),
                existing.is_some(),
            )?;
        }
        let item = &mut self.manifest.items[at];
        if existing.is_some() {
            let layer_name = match image {
                Some(image) => self.names.for_patch(&name, image, &item.maps),
                None => self.names.for_item(&name),
            };
            for layer in all_layer_files(&self.dir, &layer_name) {
                self.files.insert(layer, None);
            }
            // Generated full-size art has its own new mip chain. Old painted
            // copies are kept in the same journal change for Undo.
            item.inputs.retain(|file| {
                let gone =
                    copy_of(file).is_some() || (file == &settings_file(&source) && stored == usual);
                if gone {
                    self.files.insert(file.clone(), None);
                }
                !gone
            });
        }
        if stored != usual && !item.inputs.contains(&file) {
            item.inputs.push(file);
        }
        Ok(json!({
            "role": output.role, "tag": name, "item": at, "source": source, "image": image.unwrap_or(0),
            "size": size, "format": format_name(kept.format), "mips": kept.copies,
            "usage": stored.usage.unwrap_or(1),
        }))
    }

    fn provenance(&mut self, asset: &str, maps: Maps, bytes: Vec<u8>) -> Result<String, String> {
        let stem = asset.rsplit_once('.').map_or(asset, |(stem, _)| stem);
        let file = format!("{stem}.provenance.json");
        let prior = self
            .manifest
            .items
            .iter()
            .position(|i| i.kind == Kind::Data && i.source.as_deref() == Some(&file));
        self.file(file.clone(), bytes, prior.is_some())?;
        if let Some(at) = prior {
            self.manifest.items[at].maps = maps;
        } else {
            self.append(Kind::Data, file.clone(), None, maps, None);
        }
        Ok(file)
    }
}

/// A bitmap address without the class that the page shows.
fn bitmap_path(bitmap: &str) -> &str {
    bitmap.strip_prefix("bitm:").unwrap_or(bitmap)
}

fn valid_path(path: &str) -> Result<String, String> {
    let path = clean_tag(path).map_err(|e| e.to_string())?;
    if path
        .split('\\')
        .any(|p| p.trim().is_empty() || p.contains(['.', ':']))
    {
        return Err("Give a tag path such as pictures\\my_picture".into());
    }
    Ok(path)
}

fn picture_use(
    app: &mut App,
    output: &Output,
    target: Option<&Target>,
    path: &str,
) -> Result<Option<Stored>, String> {
    let Some(traits) = &output.traits else {
        return Ok(None);
    };
    let usual = Stored::usual(path, [traits.width, traits.height]);
    let from_traits = Stored {
        format: format_named(&traits.format.to_ascii_lowercase()).or(usual.format),
        copies: traits.mips > 0,
        mip_count: (traits.mips > 0).then_some(traits.mips),
        usage: None,
    };
    let Some(Target::Bitmap {
        bitmap,
        image,
        package,
    }) = output.slot.as_ref().or(target)
    else {
        return Ok(Some(from_traits));
    };
    if let Some(package) = package {
        let (loaded, dir) =
            package_doc::loaded_local(&app.data_root(), package).map_err(|e| e.to_string())?;
        let key = TagKey::new(BITMAP, bitmap_path(bitmap).to_owned());
        let Some(source) = loaded
            .package
            .manifest
            .items
            .iter()
            .find(|i| ::workspace::added_tag(i).as_ref() == Some(&key))
            .and_then(|i| i.source.as_deref())
        else {
            return Err(format!("{package} does not add {bitmap}"));
        };
        match hostfs::read_to_string(dir.join(settings_file(source))) {
            Ok(text) => return Stored::parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{source}: {e}")),
        }
    }
    if package.is_none() {
        let usage = if let Ok(id) = app.resolve_bitmap(bitmap_path(bitmap)) {
            app.ensure_bitmap(id)?;
            app.textures.open[&id].usage
        } else {
            let key = TagKey::new(BITMAP, bitmap_path(bitmap).replace('/', "\\"));
            let (mut map, _, id) = app.tag_preview_source(&key)?;
            let bytes = map.read_tag_bytes(id).map_err(|why| why.to_string())?;
            bytes
                .get(4..6)
                .map(|field| u16::from_le_bytes([field[0], field[1]]))
        };
        Ok(Some(Stored {
            usage,
            ..from_traits
        }))
    } else {
        Ok(Some(from_traits))
    }
}

impl App {
    /// Count the things that would see a change to this picture or material.
    pub(crate) fn make_picture_used_by(&mut self, target: &Target) -> Result<usize, String> {
        self.sync_tags();
        let id = match target {
            Target::Bitmap {
                bitmap, package, ..
            } => {
                let key = TagKey::new(BITMAP, bitmap_path(bitmap).to_owned());
                let id = tag_api::find_key(&self.tags, &key);
                if id.is_none() && package.is_none() {
                    Some(self.resolve_bitmap(bitmap_path(bitmap))?)
                } else {
                    id
                }
            }
            Target::Material { material } if material.starts_with("graph:") => {
                let id = material["graph:".len()..]
                    .parse()
                    .map_err(|_| "The material name has no graph number")?;
                let _ = self.shader_graphs.get(id)?;
                let rows = self.make_material_rows(material)?;
                return rows
                    .iter()
                    .map(|row| self.make_picture_used_by(&row.target))
                    .collect::<Result<Vec<_>, _>>()
                    .map(|counts| counts.into_iter().max().unwrap_or(0));
            }
            Target::Material { material } => Some(
                tag_api::find_tag(self.shown_tags(), material)
                    .or_else(|| tag_api::find_tag(self.shown_tags(), &format!("shad:{material}")))
                    .ok_or_else(|| format!("No material is named {material}"))?,
            ),
        };
        let in_map = match id {
            Some(id) if self.tags.tag(id).is_some() && self.own_refusal().is_none() => {
                self.own_look(id, None)?.uses.len()
            }
            Some(id) => {
                let doc = self.shown_tags();
                doc.tags()
                    .iter()
                    .filter(|t| {
                        t.id != id
                            && doc
                                .tag_refs(t.id, None)
                                .links
                                .iter()
                                .any(|link| link.tag == id)
                    })
                    .count()
            }
            None => 0,
        };
        let in_packages = match target {
            Target::Bitmap { bitmap, .. } => {
                let path = bitmap_path(bitmap);
                let set = self.package_set();
                set.on
                    .iter()
                    .flat_map(|p| p.loaded.files.iter())
                    .filter(|(file, bytes)| {
                        if file.ends_with(".provenance.json") {
                            return false;
                        }
                        if file.ends_with(".h2shader") {
                            return serde_json::from_slice::<shader_edit::graph::Graph>(bytes)
                                .is_ok_and(|graph| {
                                    graph.nodes.iter().any(|node| match &node.kind {
                                        shader_edit::graph::Kind::Texture { picture, .. }
                                        | shader_edit::graph::Kind::Normal { picture, .. }
                                        | shader_edit::graph::Kind::Detail { picture } => {
                                            bitmap_path(picture).eq_ignore_ascii_case(path)
                                        }
                                        _ => false,
                                    })
                                });
                        }
                        std::str::from_utf8(bytes)
                            .is_ok_and(|text| ::workspace::rename::names(text, path))
                    })
                    .count()
            }
            Target::Material { .. } => 0,
        };
        let direct = in_map + in_packages;
        if let Target::Material { material } = target {
            let rows = self.make_material_rows(material)?;
            return rows.iter().try_fold(direct, |most, row| {
                self.make_picture_used_by(&row.target)
                    .map(|count| most.max(count))
            });
        }
        Ok(direct)
    }

    /// Keep a ready picture or all the maps of a ready material together.
    /// The package journal records the full set and can take it back at once.
    pub(crate) fn keep_made_pictures(
        &mut self,
        outputs: &[Output],
        target: Option<&Target>,
        update: bool,
        package: Option<&str>,
        tag: &str,
        mut provenance: Value,
    ) -> Result<Value, String> {
        if outputs.is_empty() || (update && target.is_none()) {
            return Err("Make a picture first".into());
        }
        let mut owned_packages = BTreeSet::new();
        let mut map_update = false;
        if update {
            for out in outputs {
                match out.slot.as_ref().or(target) {
                    Some(Target::Bitmap {
                        package: Some(package),
                        ..
                    }) => {
                        owned_packages.insert(package.as_str());
                    }
                    Some(Target::Bitmap { package: None, .. }) => map_update = true,
                    _ => return Err("A material map has no picture to update".into()),
                }
            }
        }
        if owned_packages.len() > 1 || (map_update && !owned_packages.is_empty()) {
            return Err("The material's pictures are kept in different places".into());
        }
        let owner = owned_packages.first().copied();
        if let Some(owner) = owner
            && package.is_some_and(|pkg| owner != pkg)
        {
            return Err(format!("Update keeps the picture in {owner}"));
        }
        let on_map = owner.is_none() && (package.is_none() || map_update);
        let open_map = if on_map {
            Some(
                self.session
                    .map_name()
                    .filter(|_| self.session.is_open())
                    .ok_or("Open a map to keep there")?
                    .to_owned(),
            )
        } else {
            None
        };
        let maps = open_map
            .as_ref()
            .map_or_else(Maps::default, |map| Maps::Names(vec![map.clone()]));
        let package = owner
            .or(package)
            .map(str::to_owned)
            .or_else(|| self.level_file.package.clone())
            .unwrap_or_else(|| self.patch_package(None));
        let data = self.data_root();
        let _dir = into_package::package_dir_in(&data, &package)?;
        let (loaded, dir) =
            package_doc::loaded_local(&data, &package).map_err(|e| e.to_string())?;
        let before = loaded.package.manifest;
        let mut keep = Keep::new(dir.clone(), before.clone())?;
        let material = match target {
            Some(Target::Material { material }) => Some(material.as_str()),
            _ => None,
        };
        let base = if update {
            String::new()
        } else {
            package_doc::own_path_of(&before, &valid_path(tag)?).map_err(|e| e.to_string())?
        };
        let mut rows = Vec::new();
        let mut destinations = BTreeSet::new();
        let mut refresh = Vec::new();
        self.sync_tags();
        for output in outputs {
            let (path, image) = if update {
                let Some(Target::Bitmap {
                    bitmap,
                    image,
                    package,
                    ..
                }) = output.slot.as_ref().or(target)
                else {
                    return Err("A material map has no picture to update".into());
                };
                if package.is_some() {
                    if *image != 0 {
                        return Err("A package picture has one image".into());
                    }
                    let path = valid_path(bitmap_path(bitmap))?;
                    let key = tag_text(&path);
                    if self.pixels.is_edited(&key) {
                        return Err(format!("Save the changes to {path} before updating it"));
                    }
                    refresh.push(key);
                    (path, None)
                } else {
                    let slot = self.image_slot(bitmap_path(bitmap), *image)?;
                    if self.picture_dirty(slot.tag) {
                        return Err(format!(
                            "Save the changes to {} before updating it",
                            slot.bitmap
                        ));
                    }
                    refresh.push(tag_text(&slot.bitmap));
                    (
                        slot.bitmap,
                        Some(u32::try_from(*image).map_err(|_| "The image number is too large")?),
                    )
                }
            } else if material.is_some() && output.role != "colour" {
                (valid_path(&format!("{base}_{}", output.role))?, None)
            } else {
                (base.clone(), None)
            };
            if !destinations.insert((path.to_ascii_lowercase(), image)) {
                return Err(format!("Two pictures would replace {path}"));
            }
            let key = TagKey::new(BITMAP, path.clone());
            if !update && tag_api::find_key(&self.tags, &key).is_some() {
                return Err(format!("The open map already has {path}"));
            }
            let stored = picture_use(self, output, target, &path)?;
            rows.push(keep.bitmap(output, &key, update, image, maps.clone(), stored)?);
        }
        let mut material_file = None;
        if let Some(source) = material
            && !update
        {
            let paths = rows
                .iter()
                .filter_map(|row| row["tag"].as_str().map(str::to_owned))
                .collect::<Vec<_>>();
            let name = base.rsplit('\\').next().unwrap_or(&base);
            let graph = self.make_material_graph(source, &paths, name)?;
            let file = format!("materials/{}.h2shader", file_stem(&base, "material"));
            let bytes = serde_json::to_vec_pretty(&graph).map_err(|e| e.to_string())?;
            keep.file(file.clone(), bytes, false)?;
            keep.append(Kind::Material, file.clone(), None, maps.clone(), None);
            material_file = Some(file);
        }
        let made_from_halo = provenance["masked_disc"] == true
            || provenance["disc_sent"].as_array().is_some_and(|sent| !sent.is_empty());
        provenance["package"] = json!(package);
        provenance["maps"] = json!(maps);
        provenance["update"] = json!(update);
        provenance["pictures"] = json!(rows);
        provenance["material"] = json!(material_file);
        provenance["made_from_halo_picture"] = json!(made_from_halo);
        let bytes = serde_json::to_vec_pretty(&provenance).map_err(|e| e.to_string())?;
        let assets = material_file
            .iter()
            .map(String::as_str)
            .chain(rows.iter().filter_map(|row| row["source"].as_str()));
        let receipts = assets
            .map(|asset| keep.provenance(asset, maps.clone(), bytes.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        let changed = package_doc::put_asset_set(
            &data,
            &package,
            &before,
            &keep.manifest,
            &keep.files,
            if update {
                "Update pictures".into()
            } else {
                "Keep made pictures".into()
            },
        )
        .map_err(|e| e.to_string())?;
        for tag in refresh {
            self.pixels.forget(&tag);
        }
        self.packages_changed();
        self.refresh_package_document();
        self.play_package_saved(&package);
        self.info(format!(
            "Kept {} in {package}",
            if material.is_some() {
                "the material pictures"
            } else {
                "the picture"
            }
        ));
        Ok(json!({
            "package": package, "map": open_map, "pictures": rows, "material": material_file,
            "provenance": receipts.first(), "provenance_files": receipts,
            "change": changed, "reload": on_map,
        }))
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::level_file::tests::Temp;

    fn output(data: &std::path::Path, colour: [u8; 4]) -> Output {
        let path = data.join("made.png");
        let rgba = colour.repeat(64);
        hostfs::write(&path, bitmap_edit::encode_png(8, 8, &rgba).unwrap()).unwrap();
        Output {
            role: "colour".into(),
            path,
            slot: None,
            traits: Some(crate::asset_maker::traits::measure(
                &rgba, 8, 8, "Argb8888", 1,
            )),
        }
    }

    #[test]
    fn keeping_and_reverting_an_icon_keeps_files_and_manifest_together() {
        let temp = Temp::with("keep-ai-icon", &scenario_edit::fixture::fixture_at_end());
        let dir = temp.package("mine");
        let mut app = App::new();
        app.set_data_root(temp.data());
        let output = output(&temp.data(), [120, 45, 80, 128]);
        let reply = app
            .keep_made_pictures(
                &[output],
                None,
                false,
                Some("mine"),
                r"ui\icons\matchmaking",
                json!({"disc_sent": [{"bitmap": "original"}]}),
            )
            .unwrap();
        assert_eq!(reply["pictures"][0]["format"], "argb8888");
        assert_eq!(reply["pictures"][0]["mips"], 1);
        assert!(app.picture_made_from_halo(r"halo2\user\mine-00000001\ui\icons\matchmaking", 0, Some("mine")));
        let change = reply["change"].as_str().unwrap();
        let changes = app.change_list("mine").unwrap();
        assert_eq!(changes.last().unwrap().id, change);
        assert_eq!(
            changes
                .iter()
                .filter(|c| c.name == "Keep made pictures")
                .count(),
            1
        );
        assert!(dir.join("bitmaps/matchmaking.stored.toml").is_file());
        assert!(dir.join("bitmaps/matchmaking.provenance.json").is_file());
        app.change_revert("mine", change).unwrap();
        assert!(!dir.join("bitmaps/matchmaking.png").exists());
        assert!(!dir.join("bitmaps/matchmaking.provenance.json").exists());
        assert!(
            package_doc::manifest_of(&temp.data(), "mine")
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[test]
    fn updating_a_package_picture_reuses_its_source_and_one_journal_change() {
        let temp = Temp::with(
            "update-ai-picture",
            &scenario_edit::fixture::fixture_at_end(),
        );
        let dir = temp.package("mine");
        let mut app = App::new();
        app.set_data_root(temp.data());
        let first = output(&temp.data(), [120, 45, 80, 128]);
        app.keep_made_pictures(&[first], None, false, Some("mine"), "picture", json!({}))
            .unwrap();
        let was = hostfs::read(dir.join("bitmaps/picture.png")).unwrap();
        let before = app.change_list("mine").unwrap().len();
        let pixels = output(&temp.data(), [2, 4, 8, 255]);
        let target = Target::Bitmap {
            bitmap: r"halo2\user\mine-00000001\picture".into(),
            image: 0,
            package: Some("mine".into()),
        };
        let reply = app
            .keep_made_pictures(&[pixels], Some(&target), true, None, "", json!({}))
            .unwrap();
        assert_eq!(app.change_list("mine").unwrap().len(), before + 1);
        assert_eq!(reply["pictures"][0]["item"], 0);
        let got = ::workspace::decode_png(&hostfs::read(dir.join("bitmaps/picture.png")).unwrap())
            .unwrap();
        assert_eq!(&got.rgba[..4], &[2, 4, 8, 255]);
        app.change_revert("mine", reply["change"].as_str().unwrap())
            .unwrap();
        assert_eq!(hostfs::read(dir.join("bitmaps/picture.png")).unwrap(), was);
    }

    #[test]
    fn map_only_needs_an_open_map_and_scopes_all_written_items() {
        let temp = Temp::with("keep-ai-map", &scenario_edit::fixture::fixture_at_end());
        let dir = temp.package("mine");
        let mut closed = App::new();
        closed.set_data_root(temp.data());
        let picture = output(&temp.data(), [120, 45, 80, 128]);
        let error = closed
            .keep_made_pictures(&[picture.clone()], None, false, None, "picture", json!({}))
            .unwrap_err();
        assert!(error.contains("Open a map"));
        assert!(!dir.join("bitmaps/picture.png").exists());
        let mut app = temp.open();
        let reply = app
            .keep_made_pictures(&[picture], None, false, None, "picture", json!({}))
            .unwrap();
        assert_eq!(reply["map"], "example");
        let items = package_doc::manifest_of(&temp.data(), "mine")
            .unwrap()
            .items;
        assert_eq!(items.len(), 2);
        assert!(
            items
                .iter()
                .all(|i| i.maps.takes("example") && !i.maps.takes("elsewhere"))
        );
    }
}
