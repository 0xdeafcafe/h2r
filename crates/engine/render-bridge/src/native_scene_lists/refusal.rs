//! Why the scene-list arms and the object setup stop where the guest body
//! would run: the check and its values, as a refused call's counter cause
//! and as the one_frame panic names it (docs/engine/native-render/objects/native-objects.md,
//! "Object setup").

/// A check the arm does not reproduce: a float state, a view or list the
/// arm does not build, or a value the guest would turn into a trap.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UnsupportedRefusal {
    /// `fp_supported`: MXCSR is not `0x1f80` with exceptions masked.
    FloatState { mxcsr: u32 },
    /// The x87 control word is not `0x027f` (double precision, round to
    /// nearest, exceptions masked).
    X87Control { control: u32 },
    /// The object setup's x87 control word is not `0x027f`, or its tag
    /// word is not `0xffff` (an empty stack).
    X87State { control: u32, tag: u32 },
    /// A gather's visibility struct `vis` is not the main view with kind 0
    /// or the light view with kind 1 or 2.
    View { vis: u32, kind: u32 },
    /// A scene-list arm's visibility struct is neither view.
    ViewAddress { vis: u32 },
    /// `scene_extract::visibility` declines the view's mode.
    VisibilityMode,
    /// The light gather (`scene_extract::lights::gather`) declines.
    LightGather,
    /// An arm that follows the visibility reset finds rows in `list`.
    PriorRows { list: &'static str, count: u32 },
    /// A cluster's mask `mask` or ordinal `ordinal` is past the words the
    /// retail routine reads (512 and 128).
    ClusterMask { mask: u32, ordinal: u32 },
    /// The lighting port stopped: a float exception or an operation its
    /// x87 and SSE models stop on.
    LightPort(engine::light_constants::Error),
    /// The model chooser's inputs are not finite: the range end, near,
    /// near start, span, minimum, one and scale (`f32` bits).
    LodInputs { values: [u32; 7] },
    /// A fade product `bits` (an `f32`) is outside `0..=255`.
    LodByte { bits: u32 },
    /// The projected centre, radius, depth, pixel size or distance of
    /// `body` is not finite (`f32` bits).
    Projection { values: [u32; 7] },
    /// The render record at `record` has the auxiliary-state or stencil
    /// bits of `word` set: the part draws outside the object pass.
    RecordWord { record: u32, word: u32 },
    /// `object` draws camouflage (`camo`), a function overlay
    /// (`function`) or `variants` variant overlays, which the private
    /// overlay does not walk.
    Overlay {
        object: u32,
        camo: bool,
        function: bool,
        variants: u32,
    },
    /// The record writer got model `model` (or no model) with the section
    /// flags `flags` that bit 12 of the record's word marks.
    RecordModel { model: u32, flags: u32 },
    /// A record's quantized value `bits` (an `f32`) does not fit an
    /// integer.
    Quantize { bits: u32 },
    /// A group's sphere rectangle: the radius, depth or near plane is not
    /// finite (`f32` bits), or a limit is not.
    Rect { values: [u32; 3] },
    /// The sphere rectangle's limits are not finite.
    RectLimits,
    /// An object entry's depth `bits` (an `f32`) is not finite.
    EntryDepth { bits: u32 },
    /// The frame path's record writer got flag `0x40` in `flags`: a
    /// subpart mask from the view's pool, which the frame path's walk
    /// never asks for (`records::FramePath`).
    SubpartMask { flags: u32 },
}

/// The panic text: the check, then its values.
impl std::fmt::Debug for UnsupportedRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let float = |bits: u32| f32::from_bits(bits);
        let floats = |bits: &[u32]| bits.iter().map(|&b| float(b)).collect::<Vec<_>>();
        match *self {
            Self::FloatState { mxcsr } => {
                write!(
                    f,
                    "float state: MXCSR {mxcsr:#x} (wanted 0x1f80 under 0x3f)"
                )
            }
            Self::X87Control { control } => {
                write!(f, "x87 control {control:#06x} (wanted 0x027f)")
            }
            Self::X87State { control, tag } => {
                write!(
                    f,
                    "x87 control {control:#06x}, tag {tag:#06x} (wanted 0x027f and 0xffff)"
                )
            }
            Self::View { vis, kind } => {
                write!(
                    f,
                    "view {vis:#010x} of kind {kind} (the main view 0, the light view 1 or 2)"
                )
            }
            Self::ViewAddress { vis } => {
                write!(f, "view {vis:#010x} is neither the main nor the light view")
            }
            Self::VisibilityMode => write!(f, "visibility mode declined"),
            Self::LightGather => write!(f, "light gather declined"),
            Self::PriorRows { list, count } => write!(f, "{list} list already has {count} rows"),
            Self::ClusterMask { mask, ordinal } => {
                write!(
                    f,
                    "cluster mask {mask} ordinal {ordinal} (under 512 and 128)"
                )
            }
            Self::LightPort(e) => write!(f, "light port stopped: {e:?}"),
            Self::LodInputs { values } => {
                write!(f, "model fade inputs not finite: {:?}", floats(&values))
            }
            Self::LodByte { bits } => {
                write!(
                    f,
                    "model fade byte {} ({bits:#x}) outside 0 to 255",
                    float(bits)
                )
            }
            Self::Projection { values } => {
                write!(f, "projection not finite: {:?}", floats(&values))
            }
            Self::RecordWord { record, word } => {
                write!(
                    f,
                    "record {record:#x} word {word:#x} has the auxiliary-state or stencil bit"
                )
            }
            Self::Overlay {
                object,
                camo,
                function,
                variants,
            } => {
                write!(
                    f,
                    "{object:#010x} overlays: camouflage {camo}, function {function}, {variants} variant"
                )
            }
            Self::RecordModel { model, flags } => {
                write!(
                    f,
                    "record writer: model {model:#x}, flags {flags:#x} (bit 12 set or no model)"
                )
            }
            Self::Quantize { bits } => {
                write!(
                    f,
                    "quantize: {} ({bits:#x}) does not fit an integer",
                    float(bits)
                )
            }
            Self::Rect { values } => {
                write!(
                    f,
                    "rectangle: radius, depth, near not finite: {:?}",
                    floats(&values)
                )
            }
            Self::RectLimits => write!(f, "rectangle limits not finite"),
            Self::EntryDepth { bits } => {
                write!(f, "entry depth {} ({bits:#x}) not finite", float(bits))
            }
            Self::SubpartMask { flags } => {
                write!(f, "frame path record flags {flags:#x} ask for a subpart mask (flag 0x40)")
            }
        }
    }
}

/// A model the setup cannot read or draw as retail does: the model, region,
/// permutation or attachment check that failed, and its values.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ObjectModelRefusal {
    /// The object's `slots` models are past the `limit` of the setup's
    /// table.
    ModelSlots { slots: u32, limit: u32 },
    /// No mounted model for `datum`: the native renderer has not made its
    /// node maps.
    NodeMaps { datum: u32 },
    /// The PRT entry of `object` (model `model`) does not build as
    /// `0x00023690` builds it (`engine::render::prt::build` refused: an SH
    /// order or region count it does not port, a node map shorter than
    /// the node it names, or a first probe sample not resident).
    Prt { object: u32, model: u32 },
    /// The sim published `object` without an answer for its model's extra
    /// geometry resource (`ObjectRecord::extra_resident`): the lookup did
    /// not read.
    ExtraResource { object: u32 },
    /// The saved LOD byte `old` of the lighting record is past 5.
    SavedLod { old: u8 },
    /// An attachment `attachment` whose object function `function` is an
    /// export name, or whose body flags `flags` (`+0xc0`) have bit 9 set (a
    /// scripted override that can invoke callbacks).
    FunctionOverlay {
        attachment: u32,
        function: u32,
        flags: u16,
    },
    /// The chooser's LOD limit `limit` is outside 0 to 5, or its fraction
    /// cap `cap`, distance or cutoffs are negative or not finite (`f32`
    /// bits).
    LodInputs { limit: i32, cap: u32, distance: u32 },
    /// The LOD fraction `bits` is not finite.
    LodFraction { bits: u32 },
    /// No LOD tier of model `model` has every active region's section.
    NoTier { model: u32, regions: u32 },
    /// The model has `count` regions (at most `limit`).
    RegionCount { count: u32, limit: u32 },
    /// The body's permutation bytes (`+0x118`, `+0x11a`: `size` and
    /// `start`) cannot hold `count` regions.
    PermutationBytes { size: i16, start: i16, count: u32 },
    /// Permutation `permutation` of a region with `count` permutations.
    Permutation { permutation: u8, count: i32 },
    /// Region `region`'s permutation `permutation` has section `section`
    /// at LOD `lod`, which a record cannot name (`0xff` or more).
    Section {
        permutation: u8,
        lod: u8,
        section: u16,
    },
    /// The variant `index` of the model's `count` variants, or `regions`
    /// regions past the `limit` the model lists.
    VariantIndex {
        index: u8,
        count: u32,
        regions: u32,
        limit: u32,
    },
    /// Variant region `region` of the variant's `count`.
    VariantRegion { region: u8, count: u32 },
    /// Section `index` of the model's `count` sections.
    SectionIndex { index: u32, count: u32 },
    /// Blend group of LOD `lod` (past 5).
    BlendLod { lod: u8 },
    /// Blend group `index` of the model's `count`.
    BlendGroup { index: u8, count: u32 },
    /// The object `object` is not opaque (`opacity`), its first-person
    /// parent `parent` is set, the main view's flags `view_flags` hold
    /// `0x201`. Body `+4` bit 31 (body byte `+7` bit 7) is not a hide: it marks
    /// an object with a collision and a physics model, a biped's among them,
    /// and no retail render check reads it.
    Presentation {
        opacity: u8,
        parent: u32,
        view_flags: u32,
    },
    /// The root draws `first_person`, camouflage (`camo`), a function
    /// overlay or a variant overlay the private walk does not make.
    RootOverlay {
        first_person: bool,
        camo: bool,
        function: bool,
        variants: bool,
    },
    /// The render record's owner `object` does not read as a frame object.
    OwnerRead { object: u32 },
    /// An object's overlay depth `bits` (an `f32`) is not finite.
    Depth { bits: u32 },
    /// The first-person part items do not read.
    FirstPersonItems,
    /// A first-person part's layer-3 draw (`layer_part`) does not read.
    FirstPersonLayer { record: u32 },
}

/// The panic text: the check, then its values.
impl std::fmt::Debug for ObjectModelRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let float = |bits: u32| f32::from_bits(bits);
        match *self {
            Self::ModelSlots { slots, limit } => {
                write!(f, "model slots: {slots} (at most {limit})")
            }
            Self::NodeMaps { datum } => {
                write!(f, "node maps: model {datum:#x} is not mounted")
            }
            Self::Prt { object, model } => {
                write!(f, "PRT entry: object {object:#x} model {model:#x} does not build as 0x00023690 builds it")
            }
            Self::ExtraResource { object } => {
                write!(f, "extra resource: the lookup for object {object:#010x} did not read when published")
            }
            Self::SavedLod { old } => write!(f, "saved LOD {old} (at most 5)"),
            Self::FunctionOverlay {
                attachment,
                function,
                flags,
            } => write!(
                f,
                "function overlay: attachment {attachment:#x}, function {function:#x}, body +0xc0 {flags:#x} (needs a built-in name and bit 9 clear)"
            ),
            Self::LodInputs {
                limit,
                cap,
                distance,
            } => write!(
                f,
                "LOD inputs: limit {limit}, fraction cap {}, distance {}",
                float(cap),
                float(distance)
            ),
            Self::LodFraction { bits } => write!(f, "LOD fraction {} not finite", float(bits)),
            Self::NoTier { model, regions } => write!(
                f,
                "no LOD tier of model {model:#x} draws all {regions} active regions"
            ),
            Self::RegionCount { count, limit } => {
                write!(f, "{count} regions (at most {limit})")
            }
            Self::PermutationBytes { size, start, count } => write!(
                f,
                "permutation bytes: +0x118 size {size}, +0x11a start {start} for {count} regions"
            ),
            Self::Permutation { permutation, count } => {
                write!(f, "permutation {permutation} of {count}")
            }
            Self::Section {
                permutation,
                lod,
                section,
            } => write!(
                f,
                "permutation {permutation} has section {section:#x} at LOD {lod}"
            ),
            Self::VariantIndex {
                index,
                count,
                regions,
                limit,
            } => write!(
                f,
                "variant {index} of {count}, {regions} regions (at most {limit})"
            ),
            Self::VariantRegion { region, count } => {
                write!(f, "variant region {region} of {count}")
            }
            Self::SectionIndex { index, count } => write!(f, "section {index} of {count}"),
            Self::BlendLod { lod } => write!(f, "blend group at LOD {lod} (at most 5)"),
            Self::BlendGroup { index, count } => write!(f, "blend group {index} of {count}"),
            Self::Presentation {
                opacity,
                parent,
                view_flags,
            } => write!(
                f,
                "presentation: opacity {opacity}, parent {parent:#x}, view flags {view_flags:#x}"
            ),
            Self::RootOverlay {
                first_person,
                camo,
                function,
                variants,
            } => write!(
                f,
                "root overlays: first person {first_person}, camouflage {camo}, function {function}, variants {variants}"
            ),
            Self::OwnerRead { object } => write!(f, "owner {object:#010x} does not read"),
            Self::Depth { bits } => write!(f, "depth {} not finite", float(bits)),
            Self::FirstPersonItems => write!(f, "first-person part items do not read"),
            Self::FirstPersonLayer { record } => {
                write!(
                    f,
                    "first-person layer part of record {record:#x} does not read"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsupported_refusal_names_its_check_and_values() {
        let view = UnsupportedRefusal::View {
            vis: 0x4b_a000,
            kind: 3,
        };
        assert_eq!(
            format!("{view:?}"),
            "view 0x004ba000 of kind 3 (the main view 0, the light view 1 or 2)"
        );
        let overlay = UnsupportedRefusal::Overlay {
            object: 0xe52a_02b7,
            camo: true,
            function: false,
            variants: 2,
        };
        assert_eq!(
            format!("{overlay:?}"),
            "0xe52a02b7 overlays: camouflage true, function false, 2 variant"
        );
        let byte = UnsupportedRefusal::LodByte {
            bits: 300.0f32.to_bits(),
        };
        assert!(format!("{byte:?}").starts_with("model fade byte 300 "));
    }

    #[test]
    fn an_object_model_refusal_names_its_check_and_values() {
        let permutation = ObjectModelRefusal::Permutation {
            permutation: 4,
            count: 3,
        };
        assert_eq!(format!("{permutation:?}"), "permutation 4 of 3");
        let section = ObjectModelRefusal::Section {
            permutation: 1,
            lod: 2,
            section: 0xffff,
        };
        assert_eq!(
            format!("{section:?}"),
            "permutation 1 has section 0xffff at LOD 2"
        );
        let function = ObjectModelRefusal::FunctionOverlay {
            attachment: 0x1234,
            function: 5,
            flags: 0x200,
        };
        assert!(format!("{function:?}").contains("function 0x5"));
    }

    #[test]
    fn a_refusal_prints_the_variant_around_its_cause() {
        let refusal = super::super::Refusal::ObjectModel(ObjectModelRefusal::SavedLod { old: 9 });
        assert_eq!(
            format!("{refusal:?}"),
            "ObjectModel(saved LOD 9 (at most 5))"
        );
    }
}
