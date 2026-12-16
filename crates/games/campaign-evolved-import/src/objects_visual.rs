//! Actual source visual staging and canonical object relocation.
//! The coordinating importer publishes these dependencies with its numeric
//! object fills in one central store commit. No donor visual is substituted.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use campaign_evolved_convert::{markers, player, rig, visual, weapon};
use campaign_evolved_map::{
    Pak,
    bindings::{ParameterIdentity, UvSpace},
    project_config::ProjectConfig,
};
use campaign_evolved_tags::{Tag, TagRef};
use h1_convert::shad::{Extras, Role, StoreTemplates, TEX_BUMP};
use h1_store::{Built, Refs};
use map::{
    FourCC,
    build::{Block, FixupKind},
};
use serde_json::{Value as Json, json};
use tags::repo::{Body, LooseTag, TagKey, TagRepo, TagSource};

use crate::{
    assets::Assets,
    objects::{ObjectReport, materialize},
    visual_assemble::{self, AssembleResult, MaterialProfile, Options, ParameterRule, SkeletalLod},
    visual_build::{Builder, ModelHealth},
    visual_source::{self, Metadata},
};

/// A role alias points at the one staged source hands payload.
pub(crate) const ARMS: &str = "campaign-evolved\\objects\\characters\\spartans\\fp\\fp";

pub(crate) struct Visuals {
    metadata: Metadata,
    builder: Builder,
    options: Options,
    cache: BTreeMap<String, (visual_source::VisualSourcePlan, AssembleResult)>,
    alias: Option<Built>,
    hands: TagKey,
    pub reports: Vec<Json>,
}

fn profile() -> Options {
    // This profile deliberately reconstructs only the source's declared layer
    // zero diffuse input. Detail tiling, decal blends and UE expression graphs
    // are not asserted equivalent to this canonical host recipe.
    let rule = |name: &str, association, index, role, required| ParameterRule {
        parameter: ParameterIdentity {
            name: name.into(),
            association,
            index,
        },
        role,
        uv_channel: 0,
        uv_space: UvSpace::Udim,
        scale: [1., 1.],
        offset: [0., 0.],
        first_mip: 0,
        layer: 0,
        required,
    };
    let mut options = Options::strict(MaterialProfile {
        max_texture_edge: Some(8192),
        recipe: &TEX_BUMP,
        parameters: vec![
            rule("Diffuse Map", 0, 0, Role::Base, false),
            rule("Diffuse", 2, -1, Role::Base, false),
            rule("Normal Map", 0, 0, Role::Bump, false),
            rule("Normal", 2, -1, Role::Bump, false),
        ],
        extras: Extras::default(),
        templates: StoreTemplates::default(),
    });
    options.visual = visual::Options {
        influences: visual::InfluencePolicy::PruneToFour,
        tangents: visual::TangentPolicy::DeriveFromUv,
        ..Default::default()
    };
    options.skeletal_lod = SkeletalLod::FirstSerialized;
    options.omit_unsupported_translucency = true;
    options.uniform_emissive = true;
    options.marker_direction = markers::UnsupportedPolicy::ReportOnly;
    options.marker_scale = markers::UnsupportedPolicy::ReportOnly;
    options
}

fn reference(group: &str, path: &str) -> TagRef {
    TagRef {
        group: group.into(),
        path: path.into(),
    }
}
fn key_json(key: &TagKey) -> Json {
    json!({"group":key.group.to_string(),"path":key.path})
}

impl Visuals {
    pub(crate) fn open(container: &Path, assets: &mut Assets) -> Result<Self, String> {
        let paks = container
            .parent()
            .ok_or("source container has no Paks folder")?;
        let game = paks
            .parent()
            .and_then(Path::parent)
            .ok_or("source Paks path has no game root")?;
        let metadata = Metadata::open(
            &paks.join("global.utoc"),
            &game.join("Binaries/Win64/HaloCampaignEvolved.exe"),
        )?;
        let mut archive = Pak::open(&container.with_extension("pak"))
            .map_err(|error| format!("source project configuration: {error}"))?;
        let config = ProjectConfig::from_pak(&mut archive, "Meteorite", "Windows")?;
        let pawn = visual_source::project_default_pawn(assets, &metadata, &config)?;
        let hand_plans = visual_source::player_hands(
            assets,
            &metadata,
            &pawn,
            &reference("matg", r"globals\globals"),
            &reference("bipd", r"objects\characters\spartans\spartans"),
            "default",
        )?;
        let mut builder = Builder::new();
        let mut options = profile();
        options.fp_weapon_rest_attachment = true;
        let source_player = reference("bipd", r"objects\characters\spartans\spartans");
        options.fp_player_gun_marker = visual_source::player_gun_marker(assets, &source_player)?;
        options.fp_weapon_socket = Some(visual_source::first_person_weapon_socket(
            assets, &metadata, &pawn,
        )?);
        let mut owner = None;
        let mut reports = Vec::new();
        for plan in hand_plans {
            let (model, components, gaps) = visual_assemble::assemble_hands_native(
                &mut builder,
                assets,
                &metadata,
                &plan,
                &options,
                b"campaign-evolved-source-visual-profile-v1",
            )?;
            if owner.as_ref().is_some_and(|key| key != &model.render) {
                return Err("source player representations select distinct hands; one common arms role requires an explicit representation adapter".into());
            }
            owner = Some(model.render.clone());
            for name in &model.node_names {
                if !options.fp_required_nodes.contains(name) {
                    options.fp_required_nodes.push(name.clone());
                }
            }
            reports.push(json!({"kind":"hands","node_names":model.node_names,"node_count":model.node_names.len(),"native_limit":tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT,"representation":plan.representation,"model":key_json(&model.model),"render":key_json(&model.render),
                "appearance":{"model":plan.appearance_model.path,"variant":plan.appearance_variant,"selections":plan.appearance_selections},
                "components":components.iter().map(|component|json!({"source":component.package,"export":component.export,"triangles":component.triangles,"vertices":component.vertices,"omitted_materials":component.omitted_materials,"omitted_sections":component.omitted_sections,"omitted_triangles":component.omitted_triangles})).collect::<Vec<_>>(),"gaps":gaps}));
        }
        let owner = owner.ok_or("source player has no verified first-person hands")?;
        let hands = TagKey::new(FourCC(*b"mode"), ARMS);
        let alias = Built {
            tag: LooseTag {
                key: hands.clone(),
                body: Body::Alias { owner, offset: 0 },
            },
            raws: Vec::new(),
            templates: Vec::new(),
        };
        Ok(Self {
            metadata,
            builder,
            options,
            cache: BTreeMap::new(),
            alias: Some(alias),
            hands,
            reports,
        })
    }

    pub(crate) fn apply(
        &mut self,
        assets: &mut Assets,
        repo: &mut TagRepo,
        source_ref: &TagRef,
        source: &Tag,
        block: &mut Block,
        refs: &mut Refs,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let identity = format!(
            "{}:{}",
            source_ref.group,
            source_ref.path.replace('/', "\\").to_ascii_lowercase()
        );
        if !self.cache.contains_key(&identity) {
            let plan =
                visual_source::plan(assets, &self.metadata, source_ref, explicit_variant(source))?;
            let mut options = self.options.clone();
            if source_ref.group == "weap" {
                options.required_first_person.insert(0);
            }
            if source_ref.group == "bipd" {
                options.player_health = Some(host_health(repo, block, refs)?);
            }
            let result = visual_assemble::assemble_native(
                &mut self.builder,
                assets,
                &self.metadata,
                &plan,
                &options,
                b"campaign-evolved-source-visual-profile-v1",
            )?;
            self.reports.push(json!({"kind":"object","source":{"group":source_ref.group,"path":source_ref.path},"model":key_json(&result.model),"render":key_json(&result.render),
                "graph":result.source_graph.as_ref().map(key_json),"bounds":{"min":result.bounds.min,"max":result.bounds.max,"centre":result.bounds.center,"radius":result.bounds.radius},
                "first_person":result.first_person.iter().map(|fp|json!({"index":fp.source_index,"node_names":fp.model.node_names,"node_count":fp.model.node_names.len(),"native_limit":tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT,"model":key_json(&fp.model.model),"render":key_json(&fp.model.render),"graph":fp.graph.as_ref().map(key_json),"gaps":fp.gaps})).collect::<Vec<_>>(),
                "first_person_adapter":(source_ref.group=="weap").then(||json!({"source_index":0,"canonical_entries":[0,1],"player":"source Spartan and common source hands","shared_payload":true})),
                "components":result.reports.iter().map(|component|json!({"source":component.package,"export":component.export,"triangles":component.triangles,"vertices":component.vertices,"omitted_materials":component.omitted_materials,"omitted_sections":component.omitted_sections,"omitted_triangles":component.omitted_triangles,"slots":component.source_slots})).collect::<Vec<_>>(),
                "gaps":result.gaps}));
            self.cache.insert(identity.clone(), (plan, result));
        }
        let (plan, result) = &self.cache[&identity];
        let mut applied = Vec::new();
        let mut gaps = result.gaps.clone();
        if source_ref.group == "weap" {
            let converted = weapon::source_identity(source, block)?;
            *block = converted.block;
            applied.extend(converted.copied);
            gaps.extend(converted.gaps);
            install_first_person(block, refs, result)?;
            applied.push("source Spartan first-person entry 0 model/graph shared by host entries 0/1 for the imported player representations".into());
            // The declared source variant is baked into the assembled model.
            // Its hlmt has source sections, not a second cosmetic picker.
            block.fixups.retain(|fixup| fixup.offset != 0x30);
            block.put_u32(0x30, 0);
        } else {
            let skel = assets.tag(&plan.skeleton)?;
            let bones = rig::source_bones(&skel, self.options.visual.transform)?;
            let names = bones
                .iter()
                .map(|bone| bone.name.clone())
                .collect::<Vec<_>>();
            let graph_ref = plan
                .animation
                .as_ref()
                .ok_or("source player model has no declared animation graph")?;
            let graph = assets.tag(&graph_ref.graph)?;
            let converted =
                player::source_rig_identity_with_graph(source, block, &skel, &names, &graph)?;
            *block = converted.block;
            applied.extend(converted.applied);
            gaps.extend(converted.gaps);
        }
        set_reference(block, 0x34, &result.model, refs);
        block.put_f32(4, result.bounds.radius);
        for (index, value) in result.bounds.center.iter().enumerate() {
            block.put_f32(8 + index * 4, *value);
        }
        let mut predictions = vec![result.render.clone(), self.hands.clone()];
        predictions.extend(result.first_person.iter().map(|fp| fp.model.render.clone()));
        predicted(block, 0xb4, refs, &predictions);
        if source_ref.group == "weap" {
            predicted(block, 0x2b8, refs, &predictions);
        }
        // Effect attachment indices were authored against the donor's model.
        // Retaining them would claim a rig/marker mapping which was not made.
        clear_block(block, 0x94);
        applied.extend([
            "source world model, rig, materials and animation dependencies".into(),
            "source canonical geometry culling bounds".into(),
            "predicted resources reference source render models".into(),
        ]);
        gaps.push("host/owed diffuse reconstruction uses exact source layer0 Diffuse Map, UV0 UDIM scale1 offset0; source UE shader expressions, detail/decal blends, animated display digits and emissive behavior remain unconverted".into());
        gaps.push("donor attachment instances cleared: source effect bindings require their own conversion; source geometry and marker groups are installed".into());
        gaps.sort();
        gaps.dedup();
        Ok((applied, gaps))
    }

    pub(crate) fn finish(self) -> (Vec<(Built, ObjectReport)>, Vec<Json>) {
        let mut built = self.builder.finish();
        if let Some(alias) = self.alias {
            built.push(alias);
        }
        let records=built.into_iter().map(|built| {
            let key=&built.tag.key;
            let alias=matches!(built.tag.body,Body::Alias {..});
            let report=ObjectReport {group:key.group.to_string(),path:key.path.clone(),source:key.path.clone(),donor:String::new(),
                applied:vec![if alias {"role alias to one stored source hands payload".into()} else {format!("canonical source {} visual dependency",key.group)}],
                gaps:if key.group==FourCC(*b"shad") {vec!["host/owed canonical material recipe; source bitmap or declared uniform colour, UE expression/layer fidelity owed".into()]} else {Vec::new()},
                behavior_home:"halo2",capabilities:BTreeMap::new(),variant:None};
            (built,report)
        }).collect();
        (records, self.reports)
    }
}

fn host_health(repo: &mut TagRepo, object: &Block, refs: &Refs) -> Result<ModelHealth, String> {
    let key = object
        .fixups
        .iter()
        .find_map(|fixup| match (&fixup.kind, fixup.offset) {
            (FixupKind::TagRef(id), 0x34) | (FixupKind::TagId(id), 0x38) => refs.key(*id).cloned(),
            _ => None,
        })
        .ok_or("host player root has no canonical model reference")?;
    let model = repo
        .read(&key)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("host vitality model {key} missing"))?;
    let tree = model
        .tree()
        .ok_or("host vitality model alias needs explicit resolution")?;
    let block = materialize(tree, 0, &mut Refs::new(), &mut BTreeSet::new())?;
    ModelHealth::from_host_model(key.to_string(), &block)
}

fn set_reference(block: &mut Block, offset: u32, key: &TagKey, refs: &mut Refs) {
    block
        .fixups
        .retain(|fixup| fixup.offset != offset && fixup.offset != offset + 4);
    block.put_u32(offset as usize, key.group.as_u32());
    block.tag_ref(offset, refs.id(key));
}

fn clear_block(block: &mut Block, offset: u32) {
    block.fixups.retain(|fixup| fixup.offset != offset);
    block
        .put_u32(offset as usize, 0)
        .put_u32(offset as usize + 4, 0);
}

fn predicted(block: &mut Block, offset: u32, refs: &mut Refs, models: &[TagKey]) {
    let mut unique = BTreeSet::new();
    let models = models
        .iter()
        .filter(|model| unique.insert((*model).clone()))
        .collect::<Vec<_>>();
    let mut rows = Block::zeroed(models.len() * 8);
    for (index, model) in models.iter().enumerate() {
        rows.put_u32(index * 8, 0xffff0002)
            .tag_id((index * 8 + 4) as u32, refs.id(model));
    }
    block.fixups.retain(|fixup| fixup.offset != offset);
    block.block(offset, models.len() as u32, rows);
}

fn install_first_person(
    block: &mut Block,
    refs: &mut Refs,
    result: &AssembleResult,
) -> Result<(), String> {
    // Both host player profiles are replaced with the source Spartan and its
    // common hands. They therefore select source Spartan entry 0, including
    // the host Elite profile (weapon entry 1), rather than leaving a null row
    // or selecting an unrelated source species. Only references are shared.
    let source = result
        .first_person
        .iter()
        .find(|fp| fp.source_index == 0)
        .ok_or("source weapon has no assembled Spartan first-person entry 0")?;
    let graph = source
        .graph
        .as_ref()
        .ok_or("source Spartan first-person render has no source graph")?;
    let count = 2;
    let mut rows = Block::zeroed(count * 0x10);
    rows.bytes.fill(0xff);
    for entry in 0..count {
        set_reference(&mut rows, (entry * 0x10) as u32, &source.model.render, refs);
        set_reference(&mut rows, (entry * 0x10 + 8) as u32, graph, refs);
    }
    block.fixups.retain(|fixup| fixup.offset != 0x2a8);
    block.block(0x2a8, count as u32, rows);
    Ok(())
}

fn explicit_variant(source: &Tag) -> Option<&'static str> {
    let object = if source.group == "weap" {
        source
            .root
            .structure("item")
            .and_then(|row| row.structure("object"))
    } else {
        source
            .root
            .structure("unit")
            .and_then(|row| row.structure("object"))
    };
    match object.and_then(|row| row.string_id_text("default model variant")) {
        Some(value) if value.is_empty() => Some("default"),
        _ => None,
    }
}
