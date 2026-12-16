//! Source visual selection through cooked wrapper and UObject identities.
//!
//! This module builds a plan, not tags. The caller converts every selected
//! component and its dependencies before publishing the plan to the shared
//! repository. Missing source bindings are errors or explicit pending work;
//! no donor mesh, actor filename or cosmetic table position is substituted.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use campaign_evolved_map::{
    bindings::{self, ComponentBinding, ObjectTarget, Schemas, TagWrapper, Value},
    blueprint_schema, reflection,
    script_objects::ScriptObjects,
};
use campaign_evolved_tags::{Struct, Tag, TagRef};

use crate::assets::{Assets, Package};

/// Matching metadata for one installed source cook, shared by every object.
pub struct Metadata {
    /// Loader-global script identities, including native component classes.
    pub scripts: ScriptObjects,
    /// Verified numbered property schemas from the installed executable.
    pub schemas: Schemas,
}

impl Metadata {
    /// Read source metadata without executing the installed game. The archive
    /// profile is UE5 LWC: native scalar vectors are doubles, while Transform
    /// remains an ordinary schema-defined struct with its own field header.
    pub fn open(global: &Path, executable: &Path) -> Result<Self, String> {
        let scripts = ScriptObjects::open(global)?;
        let reflection = reflection::recover(executable)?;
        let recovered = bindings::from_reflection(&reflection, &bindings::ue5_native_types())?;
        Ok(Self {
            scripts,
            schemas: recovered.schemas,
        })
    }
}

/// An exact selected export. The target retains its public hash or soft-path
/// identity; the package string is the cache's normalized file identity.
#[derive(Clone, Debug)]
pub struct ResolvedObject {
    pub package: String,
    pub export: usize,
    pub target: ObjectTarget,
}

/// A serialized CDO property and the exact object that owns its local refs.
#[derive(Clone, Debug)]
pub struct ActorProperty {
    pub owner: ResolvedObject,
    pub value: Value,
}

/// Source-local component transform. Units/axes have not been converted.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    pub rotation: [f64; 4],
    pub translation: [f64; 3],
    pub scale: [f64; 3],
}

/// One component selected by a declared model region/permutation pair.
#[derive(Clone, Debug)]
pub struct Component {
    pub owner: ResolvedObject,
    pub region: String,
    pub permutation: String,
    /// Exact mesh, class, material slot overrides and original source fields.
    pub binding: ComponentBinding,
    /// Present only when the source explicitly serializes a static attachment.
    pub parent_bone: Option<String>,
    /// Skeletal mesh entries do not declare a component Transform. A missing
    /// static Transform remains an error rather than an invented identity.
    pub transform: Option<Transform>,
}

/// A source graph and its separately referenced imported event list.
#[derive(Clone, Debug)]
pub struct Animation {
    pub graph: TagRef,
    pub imported_events: Option<TagRef>,
}

/// First-person dependencies retain their source representation index. Actor
/// selection is separate from finding a skeleton/animation tag reference.
#[derive(Clone, Debug)]
pub struct FirstPerson {
    pub index: usize,
    pub skeleton: Option<TagRef>,
    pub animation: Option<Animation>,
    /// Actor class selected by the owning source CDO's typed property.
    pub actor: Option<ResolvedObject>,
    /// Components selected from that exact first-person class and variant.
    pub components: Vec<Component>,
    /// Full declared region/permutation selections, including NAME_None.
    pub selections: Vec<(String, String)>,
    pub gaps: Vec<String>,
}

/// Complete selected world visuals, plus explicit first-person prerequisites.
#[derive(Clone, Debug)]
pub struct VisualSourcePlan {
    pub object: TagRef,
    /// Source weapon node attached to the unit's hand; never a guessed marker.
    pub weapon_handle_node: Option<String>,
    pub model: TagRef,
    pub skeleton: TagRef,
    pub animation: Option<Animation>,
    pub variant: String,
    pub actor: ResolvedObject,
    pub components: Vec<Component>,
    /// Full declared region/permutation selections, including disabled regions.
    pub selections: Vec<(String, String)>,
    pub first_person: Vec<FirstPerson>,
    /// Source collision/physics references are retained for their converters.
    pub collision: Option<TagRef>,
    pub physics: Option<TagRef>,
    pub gaps: Vec<String>,
}

/// Exact pawn declaration for attaching a first-person weapon. The caller
/// validates this FName against the selected source skeleton's marker table.
pub fn first_person_weapon_socket(
    assets: &mut Assets,
    metadata: &Metadata,
    pawn: &ResolvedObject,
) -> Result<String, String> {
    let property = actor_property(assets, metadata, pawn, "FirstPersonWeaponSocketAttachmentName")?
        .ok_or("source pawn does not serialize FirstPersonWeaponSocketAttachmentName")?;
    match property.value {
        bindings::Value::Text(name) if !name.is_empty() && name != "None" => Ok(name),
        _ => Err("source pawn FirstPersonWeaponSocketAttachmentName is not a nonempty FName".into()),
    }
}

/// A unit's authored gun marker preference. The source schema explicitly says
/// to use this gun marker when found; callers must validate marker existence.
pub fn player_gun_marker(assets: &mut Assets, player: &TagRef) -> Result<Option<String>, String> {
    if player.group != "bipd" {
        return Err("source gun marker preference requires a biped tag".into());
    }
    let tag = assets.tag(player)?;
    let names = tag.root.structure("unit")
        .and_then(|unit| unit.structure("additional nodes"))
        .ok_or("source player lacks unit.additional nodes")?;
    Ok(names.string_id_text("preferred_gun_node")
        .filter(|name| !name.is_empty() && *name != "None")
        .map(str::to_owned))
}

/// Arms chosen by a globals representation and the declared player pawn CDO.
#[derive(Clone, Debug)]
pub struct PlayerHands {
    pub representation: usize,
    pub flags: u64,
    pub model: TagRef,
    pub skeleton: TagRef,
    pub animation: Option<Animation>,
    pub variant: String,
    /// Model whose declared appearance variants drive this pawn component.
    /// This can be the player's world model while the rig remains the globals'
    /// explicitly referenced first-person model.
    pub appearance_model: TagRef,
    pub appearance_variant: String,
    pub appearance_selections: Vec<(String, String)>,
    pub component: ResolvedObject,
    pub components: Vec<Component>,
    pub selections: Vec<(String, String)>,
    pub gaps: Vec<String>,
}

fn short_class(path: &str) -> Result<&str, String> {
    path.rsplit_once('.')
        .map(|(_, name)| name)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| format!("source class is not a qualified native identity: {path}"))
}

fn object_fields(tag: &Tag) -> Result<&Struct, String> {
    match tag.group.as_str() {
        "weap" => tag
            .root
            .structure("item")
            .and_then(|item| item.structure("object")),
        "bipd" => tag
            .root
            .structure("unit")
            .and_then(|unit| unit.structure("object")),
        _ => {
            return Err(format!(
                "visual selection expects source weap or bipd, got {}",
                tag.group
            ));
        }
    }
    .ok_or_else(|| format!("source {} lacks its declared object struct", tag.group))
}

fn reference(row: &Struct, field: &str, group: &str) -> Result<TagRef, String> {
    optional_reference(row, field, group)?.ok_or_else(|| format!("source {field} is null"))
}

fn optional_reference(row: &Struct, field: &str, group: &str) -> Result<Option<TagRef>, String> {
    let value = row
        .reference(field)
        .ok_or_else(|| format!("source lacks typed tag reference {field}"))?;
    if value.path.is_empty() {
        return Ok(None);
    }
    if value.group != group {
        return Err(format!(
            "source {field} is {}, expected {group}",
            value.group
        ));
    }
    Ok(Some(value.clone()))
}

fn variant_name(row: &Struct, explicit: Option<&str>) -> Result<String, String> {
    let name = match explicit {
        Some(name) => name,
        None => row.string_id_text("default model variant")
            .ok_or("source default model variant has no serialized text; selection requires an explicit source identity")?,
    };
    if name.is_empty() || name.contains('\0') {
        return Err("source default model variant is empty; selecting the first variant or a literal cosmetic name is not proven".into());
    }
    Ok(name.into())
}

fn wrapper(
    assets: &mut Assets,
    metadata: &Metadata,
    reference: &TagRef,
) -> Result<(Package, TagWrapper), String> {
    let path = assets.tag_package_name(reference)?;
    let package = assets.package(&path)?;
    let mut found = None;
    for (index, export) in package.zen.exports.iter().enumerate() {
        let Ok(path) = metadata.scripts.class_path(export.class) else {
            continue;
        };
        let class = short_class(&path)?;
        let Some(schema) = metadata.schemas.get(class) else {
            continue;
        };
        let has = |name| schema.fields.values().any(|property| property.name == name);
        if !has("CookedAssetsReferencedByTag") || !has("BinaryBlobSize") {
            continue;
        }
        if found.is_some() {
            return Err(format!(
                "source wrapper {} has multiple declared tag exports",
                reference.path
            ));
        }
        found = Some(bindings::tag_wrapper(
            &package.zen,
            &package.bytes,
            index,
            class,
            &metadata.schemas,
        )?);
    }
    let found = found.ok_or_else(|| {
        format!(
            "source wrapper {} has no native tag-asset contract",
            reference.path
        )
    })?;
    Ok((package, found))
}

/// Resolve an explicit object reference against the current or referenced
/// package. Script classes cannot be substituted for a cooked mesh export.
pub fn resolve_object(
    assets: &mut Assets,
    current: &Package,
    target: &ObjectTarget,
) -> Result<(Package, ResolvedObject), String> {
    let package = match target {
        ObjectTarget::Package { package, .. } | ObjectTarget::Soft { package, .. } => {
            assets.package(package)?
        }
        ObjectTarget::Export { .. } => assets.package(&current.name)?,
        ObjectTarget::Script { .. } => {
            return Err("source visual reference names a script class, not a cooked object".into());
        }
    };
    let export = bindings::package_export(&package.zen, &package.bytes, target)?;
    let resolved = ResolvedObject {
        package: package.name.clone(),
        export,
        target: target.clone(),
    };
    Ok((package, resolved))
}

fn animation(assets: &mut Assets, graph: Option<TagRef>) -> Result<Option<Animation>, String> {
    let Some(graph) = graph else { return Ok(None) };
    let source = assets.tag(&graph)?;
    let definitions = source
        .root
        .structure("definitions")
        .ok_or("source animation graph has no definitions struct")?;
    let imported_events = optional_reference(definitions, "imported events", "frms")?;
    Ok(Some(Animation {
        graph,
        imported_events,
    }))
}

fn number_array<const N: usize>(value: &Value, zero_allowed: bool) -> Result<[f64; N], String> {
    if zero_allowed && matches!(value, Value::Zero) {
        return Ok([0.; N]);
    }
    let Value::Array(values) = value else {
        return Err("source transform scalar is not a typed native vector".into());
    };
    if values.len() != N {
        return Err("source transform vector has the wrong dimension".into());
    }
    let mut out = [0.; N];
    for (slot, value) in out.iter_mut().zip(values) {
        let Value::Number(number) = value else {
            return Err("source transform vector contains a non-number".into());
        };
        if !number.is_finite() {
            return Err("source transform vector contains a non-finite value".into());
        }
        *slot = *number;
    }
    Ok(out)
}

fn component_details(
    binding: &ComponentBinding,
) -> Result<(Option<String>, Option<Transform>), String> {
    if binding.kind == bindings::ComponentKind::Skeletal {
        return Ok((None, None));
    }
    let parent = match binding.fields.get("ParentBoneName") {
        Some(Value::Text(name)) => Some(name.clone()),
        None => None,
        _ => return Err("source ParentBoneName is not a typed FName".into()),
    };
    let Some(Value::Fields(fields)) = binding.fields.get("Transform") else {
        return Err("source static component has no explicitly decoded Transform".into());
    };
    let field = |name| {
        fields
            .get(name)
            .ok_or_else(|| format!("source component Transform lacks {name}"))
    };
    let transform = Transform {
        rotation: number_array(field("Rotation")?, false)?,
        translation: number_array(field("Translation")?, true)?,
        scale: number_array(field("Scale3D")?, true)?,
    };
    let norm = transform
        .rotation
        .iter()
        .map(|value| value * value)
        .sum::<f64>();
    if (norm - 1.).abs() > 0.02 {
        return Err("source static component quaternion is not normalized".into());
    }
    Ok((parent, Some(transform)))
}

#[derive(Clone)]
enum SourceClass {
    Native(String),
    Cooked(Box<CookedClass>),
}

#[derive(Clone)]
struct CookedClass {
    package: String,
    schema: String,
    default_object: Option<ObjectTarget>,
    parent: Option<SourceClass>,
}

struct ClassSchemas {
    schemas: Schemas,
    classes: BTreeMap<(String, usize), SourceClass>,
    active: BTreeSet<(String, usize)>,
}

impl ClassSchemas {
    fn new(metadata: &Metadata) -> Self {
        Self {
            schemas: metadata.schemas.clone(),
            classes: BTreeMap::new(),
            active: BTreeSet::new(),
        }
    }

    fn read(
        &mut self,
        assets: &mut Assets,
        metadata: &Metadata,
        current: &Package,
        target: &ObjectTarget,
    ) -> Result<SourceClass, String> {
        if let ObjectTarget::Script { raw } = target {
            let path = metadata
                .scripts
                .class_path(campaign_evolved_map::ObjectIndex { raw: *raw })?;
            let name = short_class(&path)?.to_owned();
            if !self.schemas.contains_key(&name) {
                return Err(format!("missing verified native actor schema {path}"));
            }
            return Ok(SourceClass::Native(name));
        }
        let (package, resolved) = resolve_object(assets, current, target)?;
        let key = (package.name.clone(), resolved.export);
        if let Some(class) = self.classes.get(&key) {
            return Ok(class.clone());
        }
        if self.active.len() >= 32 || !self.active.insert(key.clone()) {
            return Err("source Blueprint inheritance cycle or depth limit".into());
        }
        let result: Result<SourceClass, String> = (|| {
            let class = blueprint_schema::read(
                &package.zen,
                &package.bytes,
                resolved.export,
                &metadata.scripts,
                &self.schemas,
            )?;
            let parent = class
                .parent
                .as_ref()
                .map(|target| self.read(assets, metadata, &package, target))
                .transpose()?;
            let parent_schema = match &parent {
                Some(SourceClass::Native(name)) => self
                    .schemas
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("missing native parent schema {name}"))?,
                Some(SourceClass::Cooked(parent)) => self
                    .schemas
                    .get(&parent.schema)
                    .cloned()
                    .ok_or("source Blueprint parent schema was not retained")?,
                None => bindings::Schema::default(),
            };
            let native_types = bindings::ue5_native_types();
            let mut schema = blueprint_schema::schema_with_native(
                &class,
                &parent_schema,
                &|target| {
                    let ObjectTarget::Script { raw } = target else {
                        return Err(
                            "source Blueprint struct requires its declared cooked struct schema"
                                .into(),
                        );
                    };
                    let path = metadata
                        .scripts
                        .path(campaign_evolved_map::ObjectIndex { raw: *raw })?;
                    let name = short_class(&path)?.to_owned();
                    if matches!(
                        bindings::struct_type(&name, &native_types),
                        bindings::PropertyType::Struct(_)
                    ) && !self.schemas.contains_key(&name)
                    {
                        return Err(format!("missing source struct schema {path}"));
                    }
                    Ok(name)
                },
                &native_types,
            )?;
            let schema_name = format!("{}:{}", package.zen.name, class.name);
            schema.name = schema_name.clone();
            self.schemas.insert(schema_name.clone(), schema);
            Ok(SourceClass::Cooked(Box::new(CookedClass {
                package: package.name.clone(),
                schema: schema_name,
                default_object: class.default_object,
                parent,
            })))
        })();
        self.active.remove(&key);
        if let Ok(class) = &result {
            self.classes.insert(key, class.clone());
        }
        result
    }

    fn property(
        &self,
        assets: &mut Assets,
        class: &SourceClass,
        name: &str,
        depth: usize,
    ) -> Result<Option<ActorProperty>, String> {
        if depth >= 32 {
            return Err("source CDO inheritance exceeds depth limit".into());
        }
        let SourceClass::Cooked(class) = class else {
            let SourceClass::Native(native) = class else {
                unreachable!()
            };
            return Err(format!(
                "source actor property {name} has no serialized value before native CDO {native}; constructor evaluation is not inferred"
            ));
        };
        let package = assets.package(&class.package)?;
        if let Some(target) = &class.default_object {
            let (cdo, resolved) = resolve_object(assets, &package, target)?;
            let decoded = bindings::decode(
                &cdo.zen,
                &cdo.bytes,
                resolved.export,
                &class.schema,
                &self.schemas,
            )?;
            if let Some(value) = decoded.fields.get(name) {
                return Ok(Some(ActorProperty {
                    owner: resolved,
                    value: value.clone(),
                }));
            }
        }
        if let Some(parent) = &class.parent {
            return self.property(assets, parent, name, depth + 1);
        }
        Ok(None)
    }
}

/// Read a property through exact generated-class schemas and serialized CDO
/// inheritance. This never evaluates Blueprint bytecode or guesses a source
/// object's class from a package or export name.
pub fn actor_property(
    assets: &mut Assets,
    metadata: &Metadata,
    actor: &ResolvedObject,
    name: &str,
) -> Result<Option<ActorProperty>, String> {
    let package = assets.package(&actor.package)?;
    let mut schemas = ClassSchemas::new(metadata);
    let target = ObjectTarget::Export {
        index: actor.export,
        name: package
            .zen
            .exports
            .get(actor.export)
            .ok_or("source actor class export disappeared")?
            .name
            .clone(),
    };
    let class = schemas.read(assets, metadata, &package, &target)?;
    schemas.property(assets, &class, name, 0)
}

fn declared_class_target(path: &str) -> Result<ObjectTarget, String> {
    let (package, asset) = path
        .rsplit_once('.')
        .ok_or("declared project class lacks its explicit export identity")?;
    if !package.starts_with("/Game/") || asset.is_empty() || asset.contains(['/', ':', '\0']) {
        return Err("declared project class is not a supported cooked class identity".into());
    }
    Ok(ObjectTarget::Soft {
        package: package.into(),
        asset: asset.into(),
        sub_path: String::new(),
    })
}

/// Follow shipped GlobalDefaultGameMode and its exact generated-class CDO's
/// DefaultPawnClass. An explicit config override for that class has priority.
/// No pawn name, Blueprint basename or asset-directory search supplies a
/// missing default. References inherited from a parent CDO keep their owner.
pub fn project_default_pawn(
    assets: &mut Assets,
    metadata: &Metadata,
    config: &campaign_evolved_map::project_config::ProjectConfig,
) -> Result<ResolvedObject, String> {
    let mode = config
        .game_mode()?
        .ok_or("source project declares no default game-mode class")?;
    let target = declared_class_target(&mode.path)?;
    let ObjectTarget::Soft { package, .. } = &target else {
        unreachable!()
    };
    let package = assets.package(package)?;
    let (_, mode_actor) = resolve_object(assets, &package, &target)?;
    if let Some(pawn) = config.pawn_for_class(&mode)? {
        let target = declared_class_target(&pawn.path)?;
        return resolve_object(assets, &package, &target).map(|(_, resolved)| resolved);
    }
    let property =
        actor_property(assets, metadata, &mode_actor, "DefaultPawnClass")?.ok_or_else(|| {
            format!(
                "{}:{}: declared game mode has no serialized DefaultPawnClass",
                mode.declared.file, mode.declared.line
            )
        })?;
    let Value::Object(Some(target)) = property.value else {
        return Err(
            "source game-mode CDO DefaultPawnClass is not a nonnull typed class reference".into(),
        );
    };
    let owner = assets.package(&property.owner.package)?;
    resolve_object(assets, &owner, &target).map(|(_, resolved)| resolved)
}

fn first_person(
    assets: &mut Assets,
    metadata: &Metadata,
    source: &Tag,
    _actor_package: &Package,
    actor: &ResolvedObject,
    variant: &bindings::ModelVariant,
) -> Result<Vec<FirstPerson>, String> {
    if source.group != "weap" {
        return Ok(Vec::new());
    }
    let interface = source
        .root
        .structure("player interface")
        .ok_or("source weapon has no player interface")?;
    let rows = interface
        .block("first person")
        .ok_or("source weapon has no first person entries")?;
    let selected_actor: Result<(ResolvedObject, Vec<Component>, Vec<String>), String> = (|| {
        let property = actor_property(assets, metadata, actor, "FirstPersonActorClass")?;
        let Some(property) = property else {
            return Err("source CDO has no serialized FirstPersonActorClass".into());
        };
        let Value::Object(Some(target)) = property.value else {
            return Err("source CDO has no nonnull typed FirstPersonActorClass".into());
        };
        let owner = assets.package(&property.owner.package)?;
        let (package, actor) = resolve_object(assets, &owner, &target)?;
        let (components, mut gaps) = actor_components(metadata, &package, &actor, variant)?;
        let mut visible = Vec::new();
        for component in components {
            match component_owner_hidden(assets, metadata, &component) {
                Ok(Some(property)) if explicitly_owner_hidden(&property.value) => {
                    gaps.push(format!("first-person component {:?} excluded: declared Class {:?} CDO {:?} (package {}, export {}) explicitly serializes bOwnerNoSee=true; source owner view hides this geometry",
                        component.binding.asset, component.binding.fields.get("Class"), property.owner.target, property.owner.package, property.owner.export));
                }
                Ok(Some(property)) if matches!(property.value, Value::Bool(false)) => visible.push(component),
                result => {
                    gaps.push(format!("first-person component {:?}: owner visibility semantics unresolved ({:?}); geometry retained", component.binding.asset, result));
                    visible.push(component);
                }
            }
        }
        Ok((actor, visible, gaps))
    })();
    rows.iter().enumerate().map(|(index,row)| {
        let skeleton = optional_reference(row,"first person skeleton model","skel")?;
        let animation = animation(assets,optional_reference(row,"first person animations","jmad")?)?;
        let (actor,components,mut gaps) = match &selected_actor {
            Ok((actor,components,gaps)) => (Some(actor.clone()),components.clone(),gaps.clone()),
            Err(why) => (None,Vec::new(),vec![format!("first-person component selection: {why}")]),
        };
        if skeleton.is_none() { gaps.push("source first-person representation has no skeleton model; no source mesh is claimed".into()); }
        Ok(FirstPerson {index,skeleton,animation,actor,components,selections:variant.permutations.iter().map(|(r,p)|(r.clone(),p.clone())).collect(),gaps})
    }).collect()
}

fn explicitly_owner_hidden(value: &Value) -> bool {
    matches!(value, Value::Bool(true))
}

/// Only an explicitly serialized class default proves owner-view exclusion.
/// Native constructor defaults and absent class bindings remain unresolved.
fn component_owner_hidden(
    assets: &mut Assets,
    metadata: &Metadata,
    component: &Component,
) -> Result<Option<ActorProperty>, String> {
    let Some(Value::Object(Some(target))) = component.binding.fields.get("Class") else {
        return Ok(None);
    };
    let owner = assets.package(&component.owner.package)?;
    let (_, class) = resolve_object(assets, &owner, target)?;
    actor_property(assets, metadata, &class, "bOwnerNoSee")
}

fn actor_components(
    metadata: &Metadata,
    actor_package: &Package,
    actor: &ResolvedObject,
    variant: &bindings::ModelVariant,
) -> Result<(Vec<Component>, Vec<String>), String> {
    let component_class = metadata
        .scripts
        .index_of("/Script/BlamSynchronization.BlamMeshSynchronizationComponent")?;
    let owners = bindings::owned_components(&actor_package.zen, actor.export, component_class.raw)?;
    if owners.is_empty() {
        return Err("declared source actor has no owned native mesh synchronization component; inherited component resolution is required".into());
    }
    component_components(metadata, actor_package, owners, variant)
}

fn component_components(
    metadata: &Metadata,
    actor_package: &Package,
    owners: Vec<usize>,
    variant: &bindings::ModelVariant,
) -> Result<(Vec<Component>, Vec<String>), String> {
    let mut components = Vec::new();
    let mut gaps = Vec::new();
    for owner in owners {
        let class_path = metadata
            .scripts
            .class_path(actor_package.zen.exports[owner].class)?;
        let class = short_class(&class_path)?;
        let decoded = bindings::decode(
            &actor_package.zen,
            &actor_package.bytes,
            owner,
            class,
            &metadata.schemas,
        )?;
        for (region, permutation) in &variant.permutations {
            // NAME_None is UE's reserved null FName identity, not a cosmetic
            // permutation to look up. The source variant explicitly excludes
            // this region from its selected visual components.
            if permutation.eq_ignore_ascii_case("None") {
                gaps.push(format!(
                    "region {region}: source variant explicitly selects NAME_None; region excluded"
                ));
                continue;
            }
            let selection = bindings::runtime_components(&decoded.fields, region, permutation)?;
            for omitted in selection.omitted_arrays {
                gaps.push(format!("region {region}/{permutation}: omitted source {omitted} defaults require constructor/template proof"));
            }
            for binding in selection.components {
                let (parent_bone, transform) = component_details(&binding)?;
                components.push(Component {
                    owner: ResolvedObject {
                        package: actor_package.name.clone(),
                        export: owner,
                        target: ObjectTarget::Export {
                            index: owner,
                            name: actor_package.zen.exports[owner].name.clone(),
                        },
                    },
                    region: region.clone(),
                    permutation: permutation.clone(),
                    binding,
                    parent_bone,
                    transform,
                });
            }
        }
    }
    if components.is_empty() {
        return Err("selected source model variant has no proven visual components".into());
    }
    Ok((components, gaps))
}

/// Plan source world components through the owning object wrapper, exact actor
/// class export, and the model's declared named variant. An explicit variant
/// is an importer input, never a fallback to a filename or table position.
pub fn plan(
    assets: &mut Assets,
    metadata: &Metadata,
    object: &TagRef,
    explicit_variant: Option<&str>,
) -> Result<VisualSourcePlan, String> {
    let source = assets.tag(object)?;
    let weapon_handle_node = if object.group == "weap" {
        source
            .root
            .string_id_text("handle node")
            .filter(|name| !name.is_empty() && *name != "None")
            .map(str::to_owned)
    } else {
        None
    };
    let fields = object_fields(&source)?;
    let model = reference(fields, "model", "hlmt")?;
    let variant = variant_name(fields, explicit_variant)?;
    let model_tag = assets.tag(&model)?;
    let skeleton = reference(&model_tag.root, "skeleton model", "skel")?;
    let animation = animation(
        assets,
        optional_reference(&model_tag.root, "animation", "jmad")?,
    )?;
    let collision = optional_reference(&model_tag.root, "collision model", "coll")?;
    let physics = optional_reference(&model_tag.root, "physics_model", "phmo")?;
    let (object_package, object_wrapper) = wrapper(assets, metadata, object)?;
    let (_model_package, model_wrapper) = wrapper(assets, metadata, &model)?;
    let model_variant = bindings::wrapper_model_variant(&model_wrapper, &variant)?;
    let mut gaps = Vec::new();
    let actor_target = if let Some(target) = object_wrapper.asset_reference.as_ref() {
        target
    } else if let Some(target) = object_wrapper.default_asset_reference.as_ref() {
        gaps.push("source AssetReference is absent; the explicitly declared DefaultAssetReference supplies the actor class".into());
        target
    } else {
        return Err("source object wrapper has no declared actor class".into());
    };
    let (actor_package, actor) = resolve_object(assets, &object_package, actor_target)?;
    let (components, component_gaps) =
        actor_components(metadata, &actor_package, &actor, &model_variant)?;
    gaps.extend(component_gaps);
    let first_person = first_person(
        assets,
        metadata,
        &source,
        &actor_package,
        &actor,
        &model_variant,
    )?;
    Ok(VisualSourcePlan {
        object: object.clone(),
        weapon_handle_node,
        model,
        skeleton,
        animation,
        variant,
        actor,
        components,
        selections: model_variant.permutations.into_iter().collect(),
        first_person,
        collision,
        physics,
        gaps,
    })
}

/// Follow the player pawn's exact arms component and the globals' matching
/// third-person unit representation. The pawn must come from the source game
/// mode or an explicit source profile; this function never finds it by name.
pub fn player_hands(
    assets: &mut Assets,
    metadata: &Metadata,
    pawn: &ResolvedObject,
    globals: &TagRef,
    player: &TagRef,
    hands_variant: &str,
) -> Result<Vec<PlayerHands>, String> {
    if globals.group != "matg" {
        return Err("source player hands require a globals tag".into());
    }
    let property = actor_property(assets, metadata, pawn, "ArmsMeshSynchronizationComponent")?
        .ok_or("source pawn CDO has no serialized ArmsMeshSynchronizationComponent")?;
    let Value::Object(Some(target)) = property.value else {
        return Err("source pawn arms component is not a nonnull typed object reference".into());
    };
    let owner = assets.package(&property.owner.package)?;
    let (component_package, component) = resolve_object(assets, &owner, &target)?;
    let component_class = metadata
        .scripts
        .class_path(component_package.zen.exports[component.export].class)?;
    let component_fields = bindings::decode(
        &component_package.zen,
        &component_package.bytes,
        component.export,
        short_class(&component_class)?,
        &metadata.schemas,
    )?;
    let Some(Value::Object(Some(data_asset))) =
        component_fields.fields.get("MeshSynchronizationDataAsset")
    else {
        return Err(
            "source pawn arms component lacks declared MeshSynchronizationDataAsset".into(),
        );
    };
    let (data_package, data) = resolve_object(assets, &component_package, data_asset)?;
    let data_class = metadata
        .scripts
        .class_path(data_package.zen.exports[data.export].class)?;
    let data_fields = bindings::decode(
        &data_package.zen,
        &data_package.bytes,
        data.export,
        short_class(&data_class)?,
        &metadata.schemas,
    )?;
    let Some(Value::Object(Some(model_target))) = data_fields.fields.get("ModelTag") else {
        return Err("source arms synchronization data asset has no declared ModelTag".into());
    };
    let (declared_model, declared_export) = resolve_object(assets, &data_package, model_target)?;
    let declared_class = metadata
        .scripts
        .class_path(declared_model.zen.exports[declared_export.export].class)?;
    let declared_schema = metadata
        .schemas
        .get(short_class(&declared_class)?)
        .ok_or("source arms ModelTag class has no verified schema")?;
    if !declared_schema
        .fields
        .values()
        .any(|field| field.name == "RuntimeVariants")
    {
        return Err("source arms ModelTag does not target a model wrapper export".into());
    }
    let player_tag = assets.tag(player)?;
    let player_object = object_fields(&player_tag)?;
    let player_model = reference(player_object, "model", "hlmt")?;
    let (player_model_package, player_model_wrapper) = wrapper(assets, metadata, &player_model)?;
    let authored_appearance = player_object
        .string_id_text("default model variant")
        .ok_or("source player default appearance has no serialized text")?;
    let appearance_name = variant_name(
        player_object,
        authored_appearance.is_empty().then_some(hands_variant),
    )?;
    let player_appearance =
        bindings::wrapper_model_variant(&player_model_wrapper, &appearance_name)?;
    let globals = assets.tag(globals)?;
    let rows = match (
        globals.root.block("@player representation"),
        globals.root.block("player representation"),
    ) {
        (Some(rows), None) | (None, Some(rows)) => rows,
        _ => {
            return Err(
                "source globals player representation block is missing or ambiguous".into(),
            );
        }
    };
    let key = |path: &str| path.replace('\\', "/").to_ascii_lowercase();
    let mut plans = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let unit = row
            .reference("third person unit")
            .ok_or("source representation lacks typed third person unit")?;
        if key(&unit.path) != key(&player.path) {
            continue;
        }
        if unit.group != player.group && unit.group != "unit" {
            return Err(
                "source representation third person unit group disagrees with player".into(),
            );
        }
        let model = reference(row, "first person hands", "hlmt")?;
        let (package, wrapper) = wrapper(assets, metadata, &model)?;
        if package.name != declared_model.name {
            if let Some(path) = std::env::var_os("CAMPAIGN_EVOLVED_HANDS_BINDING_REPORT") {
                let pawn_package = assets.package(&pawn.package)?;
                let exports = |source: &Package| {
                    source.zen.exports.iter().enumerate().map(|(index,entry)| {
                    serde_json::json!({"index":index,"name":entry.name,"class_raw":format!("{:#018x}",entry.class.raw),
                        "class":metadata.scripts.class_path(entry.class).ok(),"outer_raw":format!("{:#018x}",entry.outer.raw),
                        "template_raw":format!("{:#018x}",entry.template.raw)})
                }).collect::<Vec<_>>()
                };
                let handlers = pawn_package.zen.exports.iter().enumerate().filter_map(|(index,entry)| {
                    let class = metadata.scripts.class_path(entry.class).ok()?;
                    if short_class(&class).ok()? != "InheritableComponentHandler" { return None; }
                    let decoded = match bindings::decode(&pawn_package.zen,&pawn_package.bytes,index,"InheritableComponentHandler",&metadata.schemas) {
                        Ok(decoded) => serde_json::json!({"fields":decoded.fields,"native_offset":decoded.native_offset}),
                        Err(error) => serde_json::json!({"error":error}),
                    };
                    Some(serde_json::json!({"export":index,"name":entry.name,"decoded":decoded}))
                }).collect::<Vec<_>>();
                let report = serde_json::json!({
                    "first_person_weapon_socket":actor_property(assets,metadata,pawn,"FirstPersonWeaponSocketAttachmentName")?.map(|property|serde_json::json!({"owner":property.owner.target,"value":property.value})),
                    "pawn":{"package":pawn.package,"export":pawn.export,"target":pawn.target,"exports":exports(&pawn_package)},
                    "arms_property":{"owner_package":property.owner.package,"owner_export":property.owner.export,"owner_target":property.owner.target},
                    "arms_component":{"package":component.package,"export":component.export,"fields":component_fields.fields,"exports":exports(&component_package)},
                    "synchronization_data_asset":{"package":data.package,"export":data.export,"fields":data_fields.fields},
                    "declared_model":declared_model.zen.name,"representation_index":index,"hands_model":package.zen.name,
                    "hands_wrapper":wrapper,"inheritable_component_handlers":handlers,
                });
                let path = Path::new(&path);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|why| why.to_string())?;
                }
                std::fs::write(
                    path,
                    serde_json::to_vec_pretty(&report).map_err(|why| why.to_string())?,
                )
                .map_err(|why| why.to_string())?;
            }
        }
        let selected = bindings::wrapper_model_variant(&wrapper, hands_variant)?;
        // The pawn's cooked component explicitly binds the appearance model.
        // The globals separately bind the first-person rig. Neither identity
        // is replaced by the other: validate the model owner, then select that
        // owner's declared cosmetics while keeping the globals' FP skeleton.
        let (appearance_model, appearance) = if package.name == declared_model.name {
            (model.clone(), selected.clone())
        } else if player_model_package.name == declared_model.name {
            (player_model.clone(), player_appearance.clone())
        } else {
            return Err(format!(
                "source pawn arms ModelTag {} matches neither selected player appearance {} nor globals hands {}",
                declared_model.zen.name, player_model_package.zen.name, package.zen.name
            ));
        };
        let model_tag = assets.tag(&model)?;
        let skeleton = reference(&model_tag.root, "skeleton model", "skel")?;
        let animation = animation(
            assets,
            optional_reference(&model_tag.root, "animation", "jmad")?,
        )?;
        let (components, gaps) = component_components(
            metadata,
            &component_package,
            vec![component.export],
            &appearance,
        )?;
        plans.push(PlayerHands {
            representation: index,
            flags: row
                .flags("flags")
                .ok_or("source representation has no typed flags")?,
            model,
            skeleton,
            animation,
            variant: selected.name,
            appearance_model,
            appearance_variant: appearance.name,
            appearance_selections: appearance.permutations.into_iter().collect(),
            component: component.clone(),
            components,
            selections: selected.permutations.into_iter().collect(),
            gaps,
        });
    }
    if plans.is_empty() {
        return Err(
            "source globals contain no representation for the selected player's exact identity"
                .into(),
        );
    }
    Ok(plans)
}

#[cfg(test)]
#[path = "visual_source_tests.rs"]
mod tests;
