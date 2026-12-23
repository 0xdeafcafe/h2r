//! The kind registry: for each tag group, which editor opens it, what
//! draws its preview, where its subject stands in the game, and the
//! classes its edits take (docs/apps/studio/live-editors.md, "The registry"
//! and "The kinds").
//!
//! A group with no row gets [`DEFAULT`]: the field panel, no preview, and
//! Field and Shape routes. `tag.kinds` lists the table and every group
//! with the row it gets, so which kinds lack an editor or a preview is a
//! query. How far each group's edits reach into a running game is the
//! realtime survey's (docs/apps/studio/notes/2026-11-23-realtime-survey.md),
//! not this table's.
use map::FourCC;
use serde_json::{Value, json};

use super::live::Class;

/// What opens a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    /// The field panel, typed by `tags::defs`, with names and units.
    TagDataPanel,
    /// The Scenario tool: blocks, volumes, the gizmo.
    Scenario,
    /// The Modeling tool on the mesh kernel.
    Modeling,
    /// The Textures tool (`bitmap-edit`'s canvas).
    Textures,
    /// Sound audition: waveform, play, scrub.
    Audition,
    /// The HUD tool.
    Hud,
    /// The UI Screens tool.
    UiScreens,
    /// The Scripts tool, read only.
    Scripts,
    /// The animation editor: the Animation window's pick, pose and
    /// timeline (docs/apps/studio/studio-redesign.md, "The animation editor").
    Animation,
}

impl Editor {
    pub fn id(self) -> &'static str {
        match self {
            Self::TagDataPanel => "tag_data_panel",
            Self::Scenario => "scenario",
            Self::Modeling => "modeling",
            Self::Textures => "textures",
            Self::Audition => "audition",
            Self::Hud => "hud",
            Self::UiScreens => "ui_screens",
            Self::Scripts => "scripts",
            Self::Animation => "animation",
        }
    }
}

/// What draws a kind's Preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    /// None: the Game panel is the only picture.
    None,
    /// The level viewport.
    Viewport,
    /// `model.render`.
    ModelRender,
    /// Bitmap thumbnails.
    Thumbnails,
    /// The sound's waveform.
    Waveform,
    /// The tool's own preview (HUD, screens).
    Tool,
    /// The check reports (game types, playlists).
    Reports,
}

impl Preview {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Viewport => "viewport",
            Self::ModelRender => "model_render",
            Self::Thumbnails => "thumbnails",
            Self::Waveform => "waveform",
            Self::Tool => "tool",
            Self::Reports => "reports",
        }
    }
}

/// Where the subject stands in Studio's own game
/// (docs/apps/studio/live-editors.md, "The subject").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// Not a subject of its own: the level is open, or the tag is read
    /// through another.
    None,
    /// The level itself.
    Level,
    /// A preview placement at the viewport's focus, or the stage's pad.
    Placement,
    /// A swatch object of the stage.
    Swatch,
    /// Looping at the pad.
    Loop,
    /// Played at the pad.
    Play,
}

impl Subject {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Level => "level",
            Self::Placement => "placement",
            Self::Swatch => "swatch",
            Self::Loop => "loop",
            Self::Play => "play",
        }
    }
}

/// One kind: a row of the page's table.
#[derive(Clone, Copy, Debug)]
pub struct KindRow {
    /// The kind in words.
    pub label: &'static str,
    /// Its groups, as four-character codes (padded with spaces).
    pub groups: &'static [&'static [u8; 4]],
    pub editor: Editor,
    pub preview: Preview,
    pub subject: Subject,
    /// The classes its edits take.
    pub classes: &'static [Class],
    /// What it lacks, in the page's words.
    pub missing: &'static str,
}

const FIELD_SHAPE: &[Class] = &[Class::Field, Class::Shape];
const FIELD_RAW_SHAPE: &[Class] = &[Class::Field, Class::Raw, Class::Shape];
const FIELD_SHAPE_HOST: &[Class] = &[Class::Field, Class::Shape, Class::Host];
const ALL_CLASSES: &[Class] = &[Class::Field, Class::Raw, Class::Shape, Class::Host];

/// Any group with no row.
pub const DEFAULT: KindRow = KindRow {
    label: "Any tag",
    groups: &[],
    editor: Editor::TagDataPanel,
    preview: Preview::None,
    subject: Subject::None,
    classes: FIELD_SHAPE,
    missing: "the designed panel",
};

/// One row per kind; a group is in at most one.
pub const KINDS: &[KindRow] = &[
    KindRow {
        label: "Level placements",
        groups: &[b"scnr"],
        editor: Editor::Scenario,
        preview: Preview::Viewport,
        subject: Subject::Level,
        classes: FIELD_SHAPE,
        missing: "AI, scripts and recordings as editors",
    },
    KindRow {
        label: "Level geometry, collision, portals, lightmaps",
        groups: &[b"sbsp", b"ltmp"],
        editor: Editor::Modeling,
        preview: Preview::Viewport,
        subject: Subject::Level,
        classes: FIELD_RAW_SHAPE,
        missing: "writes per target",
    },
    KindRow {
        label: "Render models, collision and physics models",
        groups: &[b"mode", b"coll", b"phmo"],
        editor: Editor::Modeling,
        preview: Preview::Viewport,
        subject: Subject::Placement,
        classes: FIELD_RAW_SHAPE,
        missing: "variants and regions, markers, posed preview, the write",
    },
    KindRow {
        label: "Objects",
        groups: &[b"hlmt", b"weap", b"vehi", b"bipd", b"scen", b"eqip", b"proj"],
        editor: Editor::TagDataPanel,
        preview: Preview::ModelRender,
        subject: Subject::Placement,
        classes: FIELD_SHAPE,
        missing: "one object editor: model, variants, markers, attachments, the tuning sheet with units",
    },
    KindRow {
        label: "Bitmaps",
        groups: &[b"bitm"],
        editor: Editor::Textures,
        preview: Preview::Thumbnails,
        subject: Subject::Swatch,
        classes: FIELD_RAW_SHAPE,
        missing: "none",
    },
    KindRow {
        label: "Shaders",
        groups: &[b"shad", b"stem", b"spas"],
        editor: Editor::TagDataPanel,
        preview: Preview::None,
        subject: Subject::Swatch,
        classes: FIELD_SHAPE_HOST,
        missing: "the Shader tab and its preview, animation, code",
    },
    KindRow {
        label: "Effects, particles, contrails, lights, lens flares, decals",
        groups: &[b"effe", b"prt3", b"cont", b"ligh", b"lens", b"deca"],
        editor: Editor::TagDataPanel,
        preview: Preview::None,
        subject: Subject::Loop,
        classes: FIELD_SHAPE,
        missing: "grouped editors on the curves and colours; the game view as preview",
    },
    KindRow {
        label: "Sky, fog, clouds and world",
        groups: &[b"sky ", b"fog ", b"clds", b"wrld"],
        editor: Editor::TagDataPanel,
        preview: Preview::Viewport,
        subject: Subject::Level,
        classes: FIELD_SHAPE,
        missing: "a tag view with the dome and the fog curve",
    },
    KindRow {
        label: "Animations",
        groups: &[b"jmad"],
        editor: Editor::Animation,
        preview: Preview::None,
        subject: Subject::None,
        classes: FIELD_SHAPE,
        missing: "keys and curves, the write back (AN3 to AN6 of studio-redesign.md); events and root movement are counted, not decoded",
    },
    KindRow {
        label: "Sounds",
        groups: &[b"snd!", b"lsnd", b"ugh!"],
        editor: Editor::Audition,
        preview: Preview::Waveform,
        subject: Subject::Play,
        classes: ALL_CLASSES,
        missing: "import, distances, waveform edits, drawing the mouth curve",
    },
    KindRow {
        label: "HUD",
        groups: &[b"nhdt"],
        editor: Editor::Hud,
        preview: Preview::Tool,
        subject: Subject::None,
        classes: FIELD_SHAPE_HOST,
        missing: "what the HUD tool's \"Not modelled\" lists",
    },
    KindRow {
        label: "Screens",
        groups: &[b"wgit", b"wgtz"],
        editor: Editor::UiScreens,
        preview: Preview::Tool,
        subject: Subject::None,
        classes: FIELD_SHAPE_HOST,
        missing: "the levels' screens and dialogs",
    },
    KindRow {
        label: "Strings",
        groups: &[b"unic"],
        editor: Editor::TagDataPanel,
        preview: Preview::None,
        subject: Subject::None,
        classes: FIELD_SHAPE,
        missing: "the viewer, then the writer",
    },
];

/// The row `group` gets: its own, else [`DEFAULT`].
pub fn kind(group: FourCC) -> &'static KindRow {
    KINDS
        .iter()
        .find(|k| k.groups.iter().any(|g| **g == group.0))
        .unwrap_or(&DEFAULT)
}

/// Every tag group's word, by its lower-case four-character code (a
/// trailing space kept). Names every group the definitions and schema
/// know, every [`extension_known`] group and our own groups; a group
/// outside it is named by its lower-case code ([`group_label`]).
const GROUP_WORDS: &[([u8; 4], &str)] = &[
    (*b"<fx>", "Effect collection"),
    (*b"adlg", "AI dialogue globals"),
    (*b"ant!", "Antenna"),
    (*b"bipd", "Biped"),
    (*b"bitm", "Bitmap"),
    (*b"bloc", "Crate"),
    (*b"bsdt", "Breakable surface"),
    (*b"char", "Character"),
    (*b"clds", "Clouds"),
    (*b"clwd", "Cloth"),
    (*b"coll", "Collision model"),
    (*b"colo", "Colour table"),
    (*b"cont", "Contrail"),
    (*b"crea", "Creature"),
    (*b"ctrl", "Device control"),
    (*b"deca", "Decal"),
    (*b"decr", "Decorator set"),
    (*b"devi", "Device"),
    (*b"effe", "Effect"),
    (*b"egor", "Screen effect"),
    (*b"eqip", "Equipment"),
    (*b"fog ", "Planar fog"),
    (*b"foot", "Material effects"),
    (*b"fpch", "Patchy fog"),
    (*b"garb", "Garbage"),
    (*b"gldf", "Lighting globals"),
    (*b"goof", "Variant settings"),
    (*b"hlmt", "Model"),
    (*b"hmt ", "HUD messages"),
    (*b"hudg", "HUD globals"),
    (*b"item", "Item"),
    (*b"itmc", "Item collection"),
    (*b"jmad", "Animation graph"),
    (*b"jpt!", "Damage effect"),
    (*b"lens", "Lens flare"),
    (*b"ligh", "Light"),
    (*b"lsnd", "Looping sound"),
    (*b"ltmp", "Lightmap"),
    (*b"mach", "Device machine"),
    (*b"matg", "Globals"),
    (*b"mdlg", "AI mission dialogue"),
    (*b"mgs2", "Light volume"),
    (*b"mode", "Render model"),
    (*b"mulg", "Multiplayer globals"),
    (*b"nhdt", "HUD"),
    (*b"pgcm", "Pogo chase camera"),
    (*b"phmo", "Physics model"),
    (*b"phys", "Physics"),
    (*b"pixl", "Pixel shader"),
    (*b"pmov", "Particle movement"),
    (*b"pphy", "Point physics"),
    (*b"proj", "Projectile"),
    (*b"prt3", "Particle"),
    (*b"prtm", "Particle model"),
    (*b"sbsp", "Structure BSP"),
    (*b"scen", "Scenery"),
    (*b"scnr", "Scenario"),
    (*b"sefc", "Area screen effect"),
    (*b"sfx+", "Sound effect collection"),
    (*b"shad", "Shader"),
    (*b"sily", "Variant option"),
    (*b"skin", "List skin"),
    (*b"sky ", "Sky"),
    (*b"sncl", "Sound classes"),
    (*b"snd!", "Sound"),
    (*b"snde", "Sound environment"),
    (*b"snmx", "Sound mix"),
    (*b"spas", "Shader pass"),
    (*b"spk!", "Dialogue constants"),
    (*b"ssce", "Sound scenery"),
    (*b"stem", "Shader template"),
    (*b"styl", "Style"),
    (*b"tdtl", "Tag database"),
    (*b"trak", "Camera track"),
    (*b"udlg", "Dialogue"),
    (*b"ugh!", "Sound cache"),
    (*b"unic", "Unicode strings"),
    (*b"vehc", "Vehicle collection"),
    (*b"vehi", "Vehicle"),
    (*b"vrtx", "Vertex shader"),
    (*b"weap", "Weapon"),
    (*b"weat", "Weather system"),
    (*b"wgeo", "Wide geometry"),
    (*b"wgit", "UI screen"),
    (*b"wgtz", "UI globals"),
    (*b"wigl", "Shared UI globals"),
    (*b"wrld", "World"),
];

/// A group's code in lower case, keeping a trailing space (`BIPD` and
/// `bipd` both give `bipd`, `sky ` keeps its space). An eight-digit hex
/// code (`736b7920`) decodes to its four bytes first; a shorter ASCII
/// code is padded with spaces to four, and a space past four is trimmed.
pub fn normalise_group(group: &str) -> String {
    let trimmed = group.trim_end();
    if let Some(code) = tags::defs::parse_fourcc(trimmed) {
        let mut bytes = code.0;
        bytes.make_ascii_lowercase();
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    if trimmed.len() < 4 && trimmed.is_ascii() {
        let mut bytes = [b' '; 4];
        bytes[..trimmed.len()].copy_from_slice(trimmed.as_bytes());
        bytes.make_ascii_lowercase();
        return String::from_utf8_lossy(&bytes).into_owned();
    }
    trimmed.to_ascii_lowercase()
}

/// A group's lower-case four-character code without trailing spaces, for
/// the caption beside its word (`bipd` for `bipd` and `BIPD` alike).
pub fn group_code_text(group: FourCC) -> String {
    normalise_group(&tags::defs::fourcc_text(group)).trim_end().to_owned()
}

/// The extension Guerilla shows for a group (`weapon` for `weap`), when
/// the table names it. Case-insensitive, so `BIPD` gives `biped` too.
pub fn extension_known(group: FourCC) -> Option<&'static str> {
    let mut code = group.0;
    code.make_ascii_lowercase();
    Some(match &code {
        b"adlg" => "ai_dialogue_globals",
        b"ant!" => "antenna",
        b"bipd" => "biped",
        b"bitm" => "bitmap",
        b"bloc" => "crate",
        b"bsdt" => "breakable_surface",
        b"char" => "character",
        // Our own groups (docs/engine/native-render/post/clouds.md, "The cloud tag").
        b"clds" => "clouds",
        b"clwd" => "cloth",
        b"coll" => "collision_model",
        b"colo" => "color_table",
        b"cont" => "contrail",
        b"crea" => "creature",
        b"ctrl" => "device_control",
        b"deca" => "decal",
        b"decr" => "decorator_set",
        b"devi" => "device",
        b"effe" => "effect",
        b"egor" => "screen_effect",
        b"eqip" => "equipment",
        b"fog " => "planar_fog",
        b"foot" => "material_effects",
        b"fpch" => "patchy_fog",
        b"garb" => "garbage",
        b"gldf" => "chocolate_mountain",
        b"goof" => "multiplayer_variant_settings_interface_definition",
        b"hlmt" => "model",
        b"hmt " => "hud_message_text",
        b"hudg" => "hud_globals",
        b"item" => "item",
        b"itmc" => "item_collection",
        b"jmad" => "model_animation_graph",
        b"jpt!" => "damage_effect",
        b"lens" => "lens_flare",
        b"ligh" => "light",
        b"lsnd" => "sound_looping",
        b"ltmp" => "scenario_lightmap",
        b"mach" => "device_machine",
        b"matg" => "globals",
        b"mdlg" => "ai_mission_dialogue",
        b"mgs2" => "light_volume",
        b"mode" => "render_model",
        b"mulg" => "multiplayer_globals",
        b"nhdt" => "new_hud_definition",
        b"pgcm" => "pogo_camera",
        b"phmo" => "physics_model",
        b"phys" => "physics",
        b"pixl" => "pixel_shader",
        b"pmov" => "particle_physics",
        b"pphy" => "point_physics",
        b"proj" => "projectile",
        b"prt3" => "particle",
        b"prtm" => "particle_model",
        b"sbsp" => "scenario_structure_bsp",
        b"scen" => "scenery",
        b"scnr" => "scenario",
        // Halo 3's area screen effect, kept by the H3 import.
        b"sefc" => "area_screen_effect",
        b"sfx+" => "sound_effect_collection",
        b"shad" => "shader",
        b"sily" => "text_value_pair_definition",
        b"skin" => "skin",
        b"sky " => "sky",
        b"sncl" => "sound_classes",
        b"snd!" => "sound",
        b"snde" => "sound_environment",
        b"snmx" => "sound_mix",
        b"spas" => "shader_pass",
        b"spk!" => "sound_dialogue_constants",
        b"ssce" => "sound_scenery",
        b"stem" => "shader_template",
        b"styl" => "style",
        b"tdtl" => "tag_database",
        b"trak" => "camera_track",
        b"udlg" => "dialogue",
        b"ugh!" => "sound_cache_file_gestalt",
        b"unic" => "multilingual_unicode_string_list",
        b"vehc" => "vehicle_collection",
        b"vehi" => "vehicle",
        b"vrtx" => "vertex_shader",
        b"weap" => "weapon",
        b"weat" => "weather_system",
        b"wgit" => "user_interface_shared_globals_definition",
        b"wgtz" => "user_interface_globals_definition",
        b"wigl" => "user_interface_list_skin_definition",
        b"wgeo" => "wide_geometry",
        b"wrld" => "world",
        b"<fx>" => "effect_collection",
        _ => return None,
    })
}

/// A group's extension: the table's name, else its four-character code
/// with trailing spaces dropped.
pub fn extension(group: FourCC) -> String {
    extension_known(group).map_or_else(|| group_id(group), str::to_owned)
}

/// A tag's name as the Content tree writes it: `battle_rifle.weapon`.
pub fn file_name(stem: &str, group: FourCC) -> String {
    format!("{stem}.{}", extension(group))
}

/// A group's four-character code as the API writes it (trailing spaces
/// dropped).
pub fn group_id(group: FourCC) -> String {
    group.to_string().trim_end().to_owned()
}

/// A tag group's word in [`GROUP_WORDS`], case-insensitively (`bipd` and
/// `BIPD` both give `Biped`, `mgs2` and `MGS2` both give `Light volume`).
/// `None` only for a group the table does not name.
pub fn group_word(group: FourCC) -> Option<&'static str> {
    let mut code = group.0;
    code.make_ascii_lowercase();
    GROUP_WORDS.binary_search_by_key(&code, |(k, _)| *k).ok().map(|i| GROUP_WORDS[i].1)
}

/// The one name the tag lists draw for a type: its [`group_word`], else
/// its lower-case code without trailing spaces (`zz  ` gives `zz`).
pub fn group_label(group: FourCC) -> String {
    group_word(group).map_or_else(|| group_code_text(group), str::to_owned)
}

/// The plural of a [`group_word`] (`Bitmaps`, `Shader templates`,
/// `Material effects`).
pub fn plural_word(word: &str) -> String {
    if word.ends_with('s') {
        word.to_owned()
    } else if let Some(stem) = word.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        format!("{stem}ies")
    } else {
        format!("{word}s")
    }
}

impl KindRow {
    /// Whether this is the default row.
    pub fn is_default(&self) -> bool {
        self.groups.is_empty()
    }

    /// The row as `tag.kinds` lists it.
    pub fn json(&self) -> Value {
        json!({
            "label": self.label,
            "groups": self.groups.iter().map(|g| group_id(FourCC(**g))).collect::<Vec<_>>(),
            "editor": self.editor.id(),
            "preview": self.preview.id(),
            "subject": self.subject.id(),
            "classes": self.classes.iter().map(|c| c.id()).collect::<Vec<_>>(),
            "missing": self.missing,
        })
    }
}

/// One group's line in `tag.kinds`.
pub fn group_json(group: FourCC) -> Value {
    let k = kind(group);
    json!({
        "group": group_id(group),
        "kind": k.label,
        "default": k.is_default(),
        "editor": k.editor.id(),
        "preview": k.preview.id(),
        "subject": k.subject.id(),
        "classes": k.classes.iter().map(|c| c.id()).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tags::registry::Registry;

    /// Every group the registry knows has a row or the default, no group
    /// is in two rows, and every row's group is one the registry knows.
    #[test]
    fn every_group_has_a_row_or_the_default() {
        let registry = Registry::builtin();
        let known: BTreeSet<[u8; 4]> = registry.groups.keys().map(|g| g.0).collect();
        let mut seen = BTreeSet::new();
        for row in KINDS {
            assert!(!row.groups.is_empty(), "{}: a row names its groups", row.label);
            assert!(!row.classes.is_empty(), "{}: a row has classes", row.label);
            for g in row.groups {
                assert!(known.contains(*g), "{}: {:?} is not a registry group", row.label, g);
                assert!(seen.insert(**g), "{:?} is in two rows", g);
            }
        }
        let mut defaulted = 0;
        for g in &known {
            let k = kind(FourCC(*g));
            if k.is_default() {
                defaulted += 1;
                assert_eq!(k.classes, &[Class::Field, Class::Shape]);
                assert_eq!((k.editor, k.preview), (Editor::TagDataPanel, Preview::None));
            } else {
                assert!(k.groups.iter().any(|x| **x == *g));
            }
        }
        assert_eq!(defaulted + seen.len(), known.len());
        // A group outside the registry gets the default too.
        assert!(kind(FourCC(*b"zzzz")).is_default());
    }

    #[test]
    fn a_groups_line_names_its_editor_preview_and_classes() {
        let weap = group_json(FourCC(*b"weap"));
        assert_eq!(weap["kind"], "Objects");
        assert_eq!((weap["editor"].clone(), weap["preview"].clone()), (json!("tag_data_panel"), json!("model_render")));
        assert_eq!(weap["classes"], json!(["field", "shape"]));
        let sky = group_json(FourCC(*b"sky "));
        assert_eq!(sky["group"], "sky");
        assert_eq!(sky["default"], false);
        let matg = group_json(FourCC(*b"matg"));
        assert_eq!((matg["kind"].clone(), matg["default"].clone()), (json!("Any tag"), json!(true)));
    }

    #[test]
    fn every_schema_group_has_an_extension_name() {
        for g in Registry::builtin().groups.keys() {
            let name = extension_known(*g).unwrap_or_else(|| panic!("{g}: no extension name"));
            assert!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{g}: {name:?}"
            );
        }
        let mut names = BTreeSet::new();
        for g in Registry::builtin().groups.keys() {
            assert!(names.insert(extension(*g)), "{g}: extension name is shared");
        }
        assert_eq!(file_name("battle_rifle", FourCC(*b"weap")), "battle_rifle.weapon");
        assert_eq!(extension(FourCC(*b"zzzz")), "zzzz");
    }

    /// Every group of the definitions, every group in `extension_known`
    /// and our own groups has a word; no two groups share a word unless
    /// they share a code, and an unnamed group shows its lower-case code.
    #[test]
    fn every_known_group_has_one_unique_word() {
        for pair in GROUP_WORDS.windows(2) {
            assert!(pair[0].0 < pair[1].0, "the table is sorted by code: {:?}", pair[0]);
        }
        let mut words = BTreeSet::new();
        for (code, word) in GROUP_WORDS {
            assert!(!word.is_empty() && !word.contains('_'), "{code:?}: {word:?}");
            assert!(words.insert(word.to_ascii_lowercase()), "{word} is shared");
            assert_eq!(group_word(FourCC(*code)), Some(*word));
            assert_eq!(group_label(FourCC(*code)), *word);
            assert_eq!(group_word(FourCC(code.map(|b| b.to_ascii_uppercase()))), Some(*word));
        }
        // The definitions and schema plus the extension table's
        // four abstract or Halo 3 groups.
        let registry = Registry::builtin();
        assert_eq!(registry.groups.len() + 4, GROUP_WORDS.len());
        for g in registry.groups.keys() {
            assert!(group_word(*g).is_some(), "{g}: no word");
        }
        for extra in [*b"item", *b"devi", *b"pixl", *b"sefc"] {
            assert!(extension_known(FourCC(extra)).is_some(), "{extra:?}: no extension");
            assert!(group_word(FourCC(extra)).is_some(), "{extra:?}: no word");
        }
        assert_eq!(group_word(FourCC(*b"zz  ")), None);
        assert_eq!(group_label(FourCC(*b"zz  ")), "zz");
        // A four-byte code keeps its trailing space; a space past four is trimmed.
        assert_eq!(normalise_group("BIPD"), "bipd");
        assert_eq!(normalise_group("bipd "), "bipd");
        assert_eq!(normalise_group("sky "), "sky ");
        assert_eq!(normalise_group("fog "), "fog ");
        assert_eq!(normalise_group("736b7920"), "sky ");
        assert_eq!(group_code_text(FourCC(*b"BIPD")), "bipd");
        assert_eq!(group_code_text(FourCC(*b"sky ")), "sky");
    }
}
