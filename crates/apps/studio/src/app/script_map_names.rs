//! The shared name snapshot for the open level's two script editors.
//! Keep it at the document revisions so typing never rereads a level.

mod level;
pub(crate) mod rename;
#[cfg(feature = "native")]
mod running;

use std::cell::RefCell;

use script_names::{Builder, Index, Name, Target};
use tags::localization::{Language, Localization, Unic};

use super::encounters::EncounterAction;
use super::scripts::{Loaded, ScriptAction};
use super::tag_doc::{TagDoc, TagEntry};
use super::{Action, App, Doc, NavAction};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    level: u64,
    placement: u64,
    art: u64,
    tags: u64,
    scripts: u64,
    packages: u64,
    strings: u64,
    #[cfg(feature = "native")]
    forge_labels: u64,
}

#[derive(Default)]
pub(super) struct Cache {
    names: RefCell<Option<(Stamp, Index)>>,
    locales: RefCell<Option<(u64, Option<Localization>)>>,
    pub(crate) renames: rename::History,
    #[cfg(feature = "native")]
    running: running::Running,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn level_name_stamp(&self) -> Stamp {
        Stamp {
            level: self.session.world_rev(),
            placement: self.session.placement_rev(),
            art: self.session.art_rev(),
            tags: self.tags.rev(),
            scripts: self.scripts.compiles,
            packages: self.package_sets.rev(),
            strings: self.string_drafts.edit_revision(),
            #[cfg(feature = "native")]
            forge_labels: self
                .forge_variants
                .open
                .as_ref()
                .filter(|_| self.forge_mode.on)
                .and_then(|open| serde_json::to_vec(&open.doc.ops).ok())
                .map_or(0, |bytes| {
                    use std::hash::{Hash, Hasher};
                    let mut hash = std::collections::hash_map::DefaultHasher::new();
                    bytes.hash(&mut hash);
                    hash.finish()
                }),
        }
    }

    /// The current name snapshot. Both languages borrow the same search data.
    pub(crate) fn level_name_index(&self) -> Index {
        let stamp = self.level_name_stamp();
        let cache = &self.scripts.level_names;
        if let Some((_, names)) = cache.names.borrow().as_ref().filter(|(at, _)| *at == stamp) {
            return names.clone();
        }
        let mut builder = Builder::default();
        if let Some(level) = self.session.scenario() {
            #[cfg(feature = "native")]
            level::add_forge_labels(&mut builder, self.script_forge_labels());
            level::add_level(&mut builder, level, &self.tags);
            add_tags(&mut builder, &self.tags);
            if self.tags.is_open() {
                builder.declare("string_id");
            }
            for (name, id) in self.tags.string_names() {
                builder.add(
                    "string_id",
                    Name {
                        name: name.to_owned(),
                        kind: "string ID".into(),
                        detail: format!("String ID · {id:#010x}"),
                        target: Some(Target::StringId { id }),
                        value: Some(id),
                    },
                );
            }
            let mut cached = cache.locales.borrow_mut();
            if cached.as_ref().is_none_or(|(rev, _)| *rev != stamp.level) {
                let read = self.session.source().and_then(|source| {
                    let mut map = source.open().ok()?;
                    Localization::read(&mut map).ok()
                });
                *cached = Some((stamp.level, read));
            }
            if let Some((_, Some(locales))) = cached.as_ref() {
                let filter = super::string_drafts::DraftFilter {
                    map: self.session.map_name().map(str::to_owned),
                    language: Some(Language::English.code().into()),
                    ..Default::default()
                };
                let drafts = self
                    .string_drafts
                    .matching(&filter)
                    .into_iter()
                    .filter_map(|(key, text)| {
                        Some((::workspace::strings::parse_id(&key.id).ok()?.0, text))
                    })
                    .collect();
                add_text_keys(
                    &mut builder,
                    &self.tags,
                    locales,
                    level::objective_list(level, &self.tags),
                    &drafts,
                );
            }
            if let Ok(loaded) = self.scripts_loaded() {
                for entry in &loaded.entries {
                    if let hs::Item::Script(index) = entry.source.item {
                        builder.add(
                            "rules:cinematic",
                            Name {
                                name: entry.source.name.clone(),
                                kind: "script".into(),
                                detail: format!("{} level script", entry.kind),
                                target: Some(Target::Level {
                                    block: "scripts".into(),
                                    indices: vec![index],
                                }),
                                value: None,
                            },
                        );
                    }
                }
            }
        }
        add_enums(&mut builder);
        self.add_script_tag_sources(&mut builder);
        let names = builder.finish().of_level(&self.session.map_name().map(|map| self.name_of_map(map)).unwrap_or_default());
        *cache.names.borrow_mut() = Some((stamp, names.clone()));
        names
    }

    /// The HaloScript language context used by Studio and its working copy.
    pub(crate) fn script_context(&self, loaded: &Loaded) -> hs::ide::Context {
        let mut context = super::external::context(loaded, self.session.scenario());
        context.name_index = Some(self.level_name_index());
        context
    }

    /// Keep a rules draft's diagnostics and suggestions current, including
    /// when the editor is driven through the agent API. With no level open
    /// they are of the level the running game plays.
    pub(crate) fn sync_rules_names(&mut self) {
        self.sync_tags();
        let names = if self.session.is_open() {
            Some(self.level_name_index())
        } else {
            #[cfg(feature = "native")]
            let names = self.running_names();
            #[cfg(not(feature = "native"))]
            let names = None;
            names
        };
        self.rules.set_level_names(names);
    }

    /// Open the definition named by a result from either language.
    pub(crate) fn open_script_target(&mut self, target: Target) -> Result<(), String> {
        match target {
            Target::Level { block, indices } => self.open_script_level_row(&block, &indices),
            Target::Tag {
                class,
                path,
                source,
            } => self.open_script_tag(&class, &path, source.as_deref()),
            Target::StringId { id } => {
                let name = self
                    .tags
                    .string(id)
                    .ok_or("That string ID is no longer on the level")?
                    .to_owned();
                #[cfg(feature = "native")]
                self.set_browse(None);
                self.dispatch(Action::StringIds(super::string_ids::Ask::Inspect(name)));
                Ok(())
            }
            Target::TextKey { list, key } => {
                self.open_script_tag("unic", &list, None)?;
                #[cfg(feature = "native")]
                self.menus_show_string(Some(&key), None, None, None)?;
                #[cfg(not(feature = "native"))]
                let _ = key;
                Ok(())
            }
        }
    }

    fn open_script_tag(
        &mut self,
        class: &str,
        path: &str,
        source: Option<&str>,
    ) -> Result<(), String> {
        self.sync_tags();
        let path = path.replace('\\', "/");
        let name = format!("{class}:{path}");
        let group =
            tags::defs::parse_fourcc(class).ok_or_else(|| format!("Unknown tag class {class}"))?;
        let tag = self
            .tags
            .tags()
            .iter()
            .find(|tag| {
                tag.group == group && tag.name.replace('\\', "/").eq_ignore_ascii_case(&path)
            })
            .map(|tag| tag.id);
        if let Some(id) = tag {
            self.open_doc(Doc::Tag(id));
            return Ok(());
        }
        let source = source.ok_or_else(|| format!("The level has no {name}"))?;
        #[cfg(feature = "native")]
        {
            use super::disc::DiscAction;
            let tag = self
                .disc_index
                .borrow_mut()
                .index(self)
                .rows
                .iter()
                .find(|row| {
                    row.map == source
                        && row.group == class
                        && row.path.replace('\\', "/").eq_ignore_ascii_case(&path)
                })
                .map(|row| map::TagId(row.tag));
            if let Some(tag) = tag {
                return self.disc_action(DiscAction::Open {
                    map: source.to_owned(),
                    tag,
                    field: None,
                });
            }
        }
        let packages = self.package_set();
        let item = packages
            .on
            .iter()
            .find(|entry| entry.loaded.package.name() == source)
            .and_then(|entry| {
                entry.loaded.package.manifest.items.iter().position(|item| {
                    ::workspace::added_tag(item).is_some_and(|key| {
                        super::kinds::group_id(key.group) == class
                            && key.path.replace('\\', "/").eq_ignore_ascii_case(&path)
                    })
                })
            })
            .ok_or_else(|| format!("{source} has no {name}"))?;
        self.dispatch(Action::OpenAsset {
            asset: format!("item:{source}:{item}"),
            map: None,
        });
        Ok(())
    }

    fn open_script_level_row(&mut self, block: &str, indices: &[usize]) -> Result<(), String> {
        use scenario_edit::encounters::Target as Encounter;
        if block == "scripts"
            && let [index] = *indices
        {
            self.run_script(ScriptAction::Select(hs::Item::Script(index)));
            return Ok(());
        }
        if block == "trigger_volumes"
            && let [index] = *indices
        {
            self.dispatch(Action::SelectVolume(Some(index)));
            return Ok(());
        }
        let encounter = match (block, indices) {
            ("squads", &[index]) => Some(Encounter::Squad(index)),
            ("squads.starting_locations", &[squad, index]) => Some(Encounter::Start(squad, index)),
            ("squad_groups", &[index]) => Some(Encounter::Group(index)),
            ("zones", &[index]) => Some(Encounter::Zone(index)),
            ("zones.areas", &[zone, index]) => Some(Encounter::Area(zone, index)),
            ("zones.firing_positions", &[zone, index]) => Some(Encounter::Position(zone, index)),
            ("orders", &[index]) => Some(Encounter::Order(index)),
            _ => None,
        };
        if let Some(target) = encounter {
            self.encounter_apply(EncounterAction::Select(Some(target)))
                .map_err(|why| why.message().to_owned())?;
            return Ok(());
        }
        if let (Some(kind), &[index]) = (scenario_edit::BlockKind::from_name(block), indices)
            && self
                .session
                .markers()
                .iter()
                .any(|marker| marker.block == kind && marker.index == index)
        {
            self.dispatch(Action::Select(Some((kind, index))));
            return Ok(());
        }
        let tag = self
            .session
            .scenario()
            .ok_or("Open the level that defines this name")?
            .tag;
        let element = block
            .split('.')
            .zip(indices)
            .map(|(field, index)| format!("{field}[{index}]"))
            .collect::<Vec<_>>()
            .join(".");
        let action = NavAction::Go {
            tag,
            path: None,
            element: Some(element),
        };
        #[cfg(feature = "native")]
        return self.navigate(action);
        #[cfg(not(feature = "native"))]
        self.go_to_tag(action)
    }

    fn add_script_tag_sources(&self, builder: &mut Builder) {
        #[cfg(feature = "native")]
        if self.source().is_some() && self.session.is_open() {
            let mut cache = self.disc_index.borrow_mut();
            let index = cache.index(self);
            let mut seen = std::collections::BTreeSet::new();
            for row in &index.rows {
                if self
                    .session
                    .map_name()
                    .is_some_and(|map| row.map.eq_ignore_ascii_case(map))
                    || row.path.is_empty()
                    || row.path.starts_with('#')
                    || !seen.insert((row.group.as_str(), row.path.as_str()))
                {
                    continue;
                }
                add_tag(
                    builder,
                    &row.group,
                    &row.path,
                    &format!("{} · {}", row.group, row.map),
                    Some(&row.map),
                    None,
                );
            }
        }
        let packages = self.package_set();
        for entry in &packages.on {
            for item in &entry.loaded.package.manifest.items {
                if let Some(key) = ::workspace::added_tag(item) {
                    let group = super::kinds::group_id(key.group);
                    let package = entry.loaded.package.name();
                    add_tag(
                        builder,
                        &group,
                        &key.path,
                        &format!("{group} · {package}"),
                        Some(package),
                        None,
                    );
                }
            }
        }
    }
}

fn add_tags(builder: &mut Builder, doc: &TagDoc) {
    if doc.is_open() {
        for class in [
            "snd!", "lsnd", "effe", "jpt!", "jmad", "weap", "vehi", "bitm", "shad", "mode", "sbsp",
            "ltmp", "styl",
        ] {
            builder.declare(&format!("tag:{class}"));
        }
        builder.declare("rules:tag");
    }
    for tag in doc.tags() {
        if tag.name.is_empty() || tag.name.starts_with('#') {
            continue;
        }
        let class = super::kinds::group_id(tag.group);
        let detail = super::kinds::group_word(tag.group).unwrap_or(&class);
        let detail = if class == "snd!" {
            sound_duration(doc, tag).map_or_else(
                || detail.to_owned(),
                |seconds| format!("{detail} · {seconds:.2} s"),
            )
        } else {
            detail.to_owned()
        };
        add_tag(builder, &class, &tag.name, &detail, None, Some(tag.id.0));
        if class == "jmad" {
            add_animations(builder, doc, tag);
        }
    }
}

fn add_tag(
    builder: &mut Builder,
    class: &str,
    path: &str,
    detail: &str,
    source: Option<&str>,
    value: Option<u32>,
) {
    let path = path.replace('\\', "/");
    let name = Name {
        name: path.clone(),
        kind: class.to_owned(),
        detail: detail.to_owned(),
        target: Some(Target::Tag {
            class: class.into(),
            path,
            source: source.map(str::to_owned),
        }),
        value,
    };
    if matches!(
        class,
        "weap"
            | "vehi"
            | "eqip"
            | "scen"
            | "bloc"
            | "mach"
            | "ctrl"
            | "bipd"
            | "crea"
            | "proj"
            | "ssce"
            | "garb"
    ) {
        builder.add("rules:tag", name.clone());
    }
    builder.add(&format!("tag:{class}"), name);
}

fn sound_duration(doc: &TagDoc, tag: &TagEntry) -> Option<f64> {
    use tags::sound::SoundHeader;
    let bytes = doc.read_view(tag.id, tag.address, SoundHeader::SIZE as u32)?;
    let ms = SoundHeader::decode(&bytes).ok()?.max_play_time;
    (ms != 0).then(|| f64::from(ms) / 1000.0)
}

fn add_animations(builder: &mut Builder, doc: &TagDoc, tag: &TagEntry) {
    // jmad.txt's animation rows have the identifier at +0 and frame count
    // at +0x14. Read the edited block, including added or renamed rows.
    const STRIDE: u32 = 0x6c;
    let Some((count, address)) = doc.pair(tag.id, tag.address + 0x2c) else {
        return;
    };
    let key = hs::ide::animation_key(&tag.name);
    if count == 0 {
        builder.declare(&key);
        return;
    }
    let Some(bytes) = count
        .checked_mul(STRIDE)
        .and_then(|len| doc.read_view(tag.id, address, len))
    else {
        return;
    };
    let mut resolved = true;
    for row in bytes.chunks_exact(STRIDE as usize) {
        let id = u32::from_le_bytes(row[..4].try_into().expect("animation row"));
        let Some(name) = doc.string(id) else {
            resolved = false;
            continue;
        };
        let frames = i16::from_le_bytes([row[0x14], row[0x15]]);
        builder.add(
            &key,
            Name {
                name: name.into(),
                kind: "animation".into(),
                detail: format!("{frames} frames · {}", tag.name),
                target: Some(Target::Tag {
                    class: "jmad".into(),
                    path: tag.name.clone(),
                    source: None,
                }),
                value: Some(id),
            },
        );
    }
    if resolved {
        builder.declare(&key);
    }
}

fn add_text_keys(
    builder: &mut Builder,
    doc: &TagDoc,
    locales: &Localization,
    objectives: Option<map::TagId>,
    drafts: &std::collections::BTreeMap<u32, String>,
) {
    let language = Language::English;
    for tag in doc.tags().iter().filter(|t| t.group.0 == *b"unic") {
        let Some(list) = doc
            .read_view(tag.id, tag.address, Unic::SIZE as u32)
            .and_then(|bytes| Unic::decode(&bytes).ok())
        else {
            continue;
        };
        let Ok(entries) = locales.entries_for(&list, language) else {
            continue;
        };
        let first = list.ranges[language as usize].start as usize;
        for (i, entry) in entries.iter().enumerate() {
            let Some(name) = doc.string(entry.id.0) else {
                continue;
            };
            let text = drafts
                .get(&entry.id.0)
                .cloned()
                .or_else(|| locales.table(language).text_at(first + i))
                .unwrap_or_default();
            let detail = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let row = Name {
                name: name.into(),
                kind: "text key".into(),
                detail: if detail.is_empty() {
                    tag.name.clone()
                } else {
                    detail
                },
                target: Some(Target::TextKey {
                    list: tag.name.clone(),
                    key: name.into(),
                }),
                value: Some(entry.id.0),
            };
            if objectives == Some(tag.id) {
                let mut objective = row.clone();
                objective.kind = "objective".into();
                objective.value = u32::try_from(i).ok();
                builder.add("objective", objective);
            }
            builder.add("rules:text_key", row);
        }
    }
}

fn add_enums(builder: &mut Builder) {
    // Xbox HaloScript enumerators (the names in the executable pointer
    // tables). The datum holds a short with the upper bits set.
    let enums: &[(&str, &[&str])] = &[
        (
            "game_difficulty",
            &["easy", "normal", "heroic", "legendary"],
        ),
        (
            "team",
            &[
                "default", "player", "human", "covenant", "flood", "sentinel", "heretic",
                "prophet", "unused8", "unused9", "unused10", "unused11", "unused12", "unused13",
                "unused14", "unused15",
            ],
        ),
        (
            "network_event",
            &[
                "verbose", "status", "message", "warning", "error", "critical",
            ],
        ),
        (
            "model_state",
            &[
                "standard",
                "minor damage",
                "medium damage",
                "major damage",
                "destroyed",
            ],
        ),
        (
            "hud_corner",
            &[
                "top_left",
                "top_right",
                "bottom_left",
                "bottom_right",
                "center",
            ],
        ),
        (
            "actor_type",
            &[
                "elite",
                "jackal",
                "grunt",
                "hunter",
                "engineer",
                "assassin",
                "player",
                "marine",
                "crew",
                "combat_form",
                "infection_form",
                "carrier_form",
                "monitor",
                "sentinel",
                "none",
                "mounted_weapon",
                "brute",
                "prophet",
                "bugger",
                "juggernaut",
            ],
        ),
    ];
    for &(ty, names) in enums {
        builder.declare(ty);
        for (i, &name) in names.iter().enumerate() {
            builder.add(
                ty,
                Name {
                    name: name.into(),
                    kind: "enum value".into(),
                    detail: ty.replace('_', " "),
                    target: None,
                    value: Some(0xffff_0000 | i as u32),
                },
            );
        }
    }
}
