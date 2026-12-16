//! Typed source socket and component frame evidence for first-person assembly.
//! No camera-facing angles or missing component defaults are invented here.

use crate::{
    assets::Assets,
    visual_source::{self, ActorProperty, Component, Metadata, ResolvedObject},
};
use campaign_evolved_map::bindings::{self, ObjectTarget, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The exact native socket declaration belonging to a selected skeleton.
#[derive(Clone, Debug)]
pub struct Socket {
    /// Exact socket export and package which owns its local references.
    pub owner: ResolvedObject,
    /// Serialized SocketName, without filename-derived aliases.
    pub name: String,
    /// Serialized BoneName in the selected source skeleton.
    pub bone: String,
    /// Serialized source-centimetre offset, absent when omitted by the cook.
    pub location: Option<[f64; 3]>,
    /// Source UE FRotator fields [Pitch,Yaw,Roll], in degrees.
    pub rotation: Option<[f64; 3]>,
    /// Serialized relative scale; explicit zero stays zero, omission stays None.
    pub scale: Option<[f64; 3]>,
    /// Complete decoded source fields for default/behavior handling by caller.
    pub fields: BTreeMap<String, Value>,
}

/// A serialized SceneComponent transform and its explicit parent references.
#[derive(Clone, Debug)]
pub struct ComponentFrame {
    /// Exact native component instance selected by the source pawn property.
    pub owner: ResolvedObject,
    /// Qualified script identity used to decode this instance.
    pub class: String,
    /// Serialized source-centimetre offset, without inferred native defaults.
    pub location: Option<[f64; 3]>,
    /// Source UE FRotator fields [Pitch,Yaw,Roll], in degrees.
    pub rotation: Option<[f64; 3]>,
    /// Serialized RelativeScale3D; explicit zero is not replaced by identity.
    pub scale: Option<[f64; 3]>,
    /// Parent selected by AttachParent or the typed owner component reference.
    pub attach_parent: Option<ObjectTarget>,
    /// Source package owning any local export index in attach_parent.
    pub attach_parent_owner: Option<String>,
    /// Exact source field establishing the parent relationship.
    pub parent_property: Option<String>,
    /// Serialized AttachSocketName, if the source declares one.
    pub attach_socket: Option<String>,
    /// Full original source fields, retaining absolute-transform flags.
    pub fields: BTreeMap<String, Value>,
}

/// Class-default evidence for a declared runtime mesh component class.
/// A failed property lookup remains a diagnostic, not an inferred identity.
#[derive(Clone, Debug)]
pub struct ComponentClassProperties {
    /// Exact Class target supplied by the selected runtime component.
    pub class: ResolvedObject,
    /// Per-property source owner/value or the explicit unresolved CDO reason.
    pub properties: BTreeMap<String, Result<Option<ActorProperty>, String>>,
}

/// Read frame and animation class properties through the same verified CDO
/// inheritance used for owner-view exclusion. No component class filename or
/// native default is chosen when the runtime entry omits Class.
pub fn component_class_properties(
    assets: &mut Assets,
    metadata: &Metadata,
    component: &Component,
) -> Result<ComponentClassProperties, String> {
    let Some(Value::Object(Some(target))) = component.binding.fields.get("Class") else {
        return Err("source runtime component has no nonnull declared Class".into());
    };
    let owner = assets.package(&component.owner.package)?;
    let (_, class) = visual_source::resolve_object(assets, &owner, target)?;
    let mut properties = BTreeMap::new();
    for property in [
        "RelativeRotation",
        "RelativeLocation",
        "RelativeScale3D",
        "AttachParent",
        "AttachSocketName",
        "AnimClass",
        "AnimationMode",
    ] {
        properties.insert(
            property.into(),
            visual_source::actor_property(assets, metadata, &class, property),
        );
    }
    Ok(ComponentClassProperties { class, properties })
}

fn short(path: &str) -> Result<&str, String> {
    path.rsplit_once('.')
        .map(|(_, s)| s)
        .ok_or_else(|| format!("unqualified source native class {path}"))
}
// Metadata::open explicitly selects the verified UE5 LWC archive profile:
// native Vector and Rotator each serialize three little-endian f64 scalars
// (24 bytes), independently of reflected C++ offsets. bindings decodes Vector
// into Array and preserves Rotator as its verified native bytes. No f32 or
// arbitrary-length fallback is accepted. A zero-masked value means zero,
// including scale; an omitted value never becomes identity here.
fn vector(value: Option<&Value>) -> Result<Option<[f64; 3]>, String> {
    let Some(value) = value else { return Ok(None) };
    let out = match value {
        Value::Zero => [0.; 3],
        Value::Array(v) if v.len() == 3 => {
            let mut out = [0.; 3];
            for (i, v) in v.iter().enumerate() {
                let Value::Number(v) = v else {
                    return Err("source component vector is not numeric".into());
                };
                out[i] = *v;
            }
            out
        }
        Value::Bytes(bytes) if bytes.len() == 24 => {
            std::array::from_fn(|i| f64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
        }
        _ => {
            return Err(
                "source component vector/rotator has no supported verified scalar framing".into(),
            );
        }
    };
    if out.iter().any(|v| !v.is_finite()) {
        return Err("source component transform is non-finite".into());
    }
    Ok(Some(out))
}
fn text(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(Value::Text(s)) => Ok(Some(s.clone())),
        _ => Err("source socket property is not an FName".into()),
    }
}
fn object(value: Option<&Value>) -> Result<Option<ObjectTarget>, String> {
    match value {
        None => Ok(None),
        Some(Value::Object(target)) => Ok(target.clone()),
        _ => Err("source component parent is not an object reference".into()),
    }
}

fn required_name(value: Option<&Value>, field: &str) -> Result<String, String> {
    text(value)?
        .filter(|name| !name.is_empty() && name != "None")
        .ok_or_else(|| format!("source socket has no nonempty serialized {field}"))
}

/// Read only native SkeletalMeshSocket exports whose exact outer is the
/// supplied skeleton export. The asset name does not select a socket.
pub fn skeleton_sockets(
    assets: &mut Assets,
    metadata: &Metadata,
    skeleton: &ResolvedObject,
) -> Result<Vec<Socket>, String> {
    let package = assets.package(&skeleton.package)?;
    let class = metadata
        .scripts
        .index_of("/Script/Engine.SkeletalMeshSocket")?;
    let indices = bindings::owned_components(&package.zen, skeleton.export, class.raw)?;
    let mut out = Vec::new();
    let mut names = BTreeSet::new();
    for index in indices {
        let fields = bindings::decode(
            &package.zen,
            &package.bytes,
            index,
            "SkeletalMeshSocket",
            &metadata.schemas,
        )?
        .fields;
        let name = required_name(fields.get("SocketName"), "SocketName")?;
        let bone = required_name(fields.get("BoneName"), "BoneName")?;
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(format!("ambiguous source skeleton socket {name}"));
        }
        out.push(Socket {
            owner: ResolvedObject {
                package: package.name.clone(),
                export: index,
                target: ObjectTarget::Export {
                    index,
                    name: package.zen.exports[index].name.clone(),
                },
            },
            name,
            bone,
            location: vector(fields.get("RelativeLocation"))?,
            rotation: vector(fields.get("RelativeRotation"))?,
            scale: vector(fields.get("RelativeScale"))?,
            fields,
        });
    }
    Ok(out)
}

/// Trace the source pawn's declared arms component and every explicitly
/// serialized AttachParent or typed ParentComponentReference.ComponentProperty.
/// The latter names another property of that exact source pawn, not an export
/// searched by label. Absent properties stay absent; native constructor
/// defaults and attachment setup in code are not evaluated by this reader.
pub fn player_component_frames(
    assets: &mut Assets,
    metadata: &Metadata,
    pawn: &ResolvedObject,
) -> Result<Vec<ComponentFrame>, String> {
    let property =
        visual_source::actor_property(assets, metadata, pawn, "ArmsMeshSynchronizationComponent")?
            .ok_or("source pawn has no serialized arms component")?;
    let Value::Object(Some(target)) = property.value else {
        return Err("source arms component property is not a nonnull object".into());
    };
    let owner = assets.package(&property.owner.package)?;
    let (_, mut current) = visual_source::resolve_object(assets, &owner, &target)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        if out.len() >= 32 {
            return Err("source component attachment depth exceeds limit".into());
        }
        if !seen.insert((current.package.clone(), current.export)) {
            return Err("source component attachment cycle".into());
        }
        let package = assets.package(&current.package)?;
        let class = metadata
            .scripts
            .class_path(package.zen.exports[current.export].class)?;
        let fields = bindings::decode(
            &package.zen,
            &package.bytes,
            current.export,
            short(&class)?,
            &metadata.schemas,
        )?
        .fields;
        let mut attach_parent = object(fields.get("AttachParent"))?;
        let mut parent_owner = attach_parent.as_ref().map(|_| package.name.clone());
        let mut parent_property = attach_parent.as_ref().map(|_| "AttachParent".to_owned());
        if attach_parent.is_none()
            && let Some(Value::Fields(reference)) = fields.get("ParentComponentReference")
        {
            if object(reference.get("OtherActor"))?.is_some() {
                return Err("source component reference targets a different actor; explicit actor resolution is required".into());
            }
            if let Some(Value::Text(path)) = reference.get("PathToComponent")
                && !path.is_empty()
            {
                return Err(
                    "source component reference uses an unresolved explicit component path".into(),
                );
            }
            if let Some(Value::Text(name)) = reference.get("ComponentProperty")
                && !name.is_empty()
                && name != "None"
            {
                let property = visual_source::actor_property(assets, metadata, pawn, name)?
                    .ok_or_else(|| {
                        format!(
                            "source parent component property {name} has no serialized owner value"
                        )
                    })?;
                attach_parent = object(Some(&property.value))?;
                if attach_parent.is_none() {
                    return Err(format!("source parent component property {name} is null"));
                }
                parent_owner = Some(property.owner.package);
                parent_property =
                    Some(format!("ParentComponentReference.ComponentProperty={name}"));
            }
        }
        let frame = ComponentFrame {
            owner: current.clone(),
            class,
            location: vector(fields.get("RelativeLocation"))?,
            rotation: vector(fields.get("RelativeRotation"))?,
            scale: vector(fields.get("RelativeScale3D"))?,
            attach_parent: attach_parent.clone(),
            attach_parent_owner: parent_owner.clone(),
            parent_property,
            attach_socket: text(fields.get("AttachSocketName"))?,
            fields,
        };
        out.push(frame);
        let Some(parent) = attach_parent else { break };
        let parent_owner = assets.package(
            parent_owner
                .as_deref()
                .ok_or("source parent reference lost its owner")?,
        )?;
        let (_, parent) = visual_source::resolve_object(assets, &parent_owner, &parent)?;
        current = parent;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "source_sockets_tests.rs"]
mod tests;
