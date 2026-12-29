//! Project the registered method definitions into command-bar actions and argument fields.

use serde_json::{Value, json};
use studio_proto::method as m;

use super::MethodDef;

/// Methods that only return catalogue or inspector data have no action for the
/// bar to take. Match their full names: e.g. `hud.read` also opens a HUD,
/// `tag.uses` can highlight placements, and a provider can add its own verbs.
pub(crate) fn is_action(method: &MethodDef) -> bool {
    // A copy is an assistant's, and `h2studio mcp` works it; so are the
    // notes written this way.
    if method.planned.is_some() || ["command.", "copy.", "notes."].iter().any(|area| method.name.starts_with(area)) {
        return false;
    }
    !matches!(
        method.name,
        m::UI_PALETTE // The bar's own compatibility entry point.
            | m::STATUS | m::METHODS | m::LOG
            // Guilty Spark is asked from Help, and pointed by a program.
            | "spark.look" | "spark.show" | "spark.say" | "spark.state" | "spark.stop" | "spark.set" | "spark.find" | "spark.introduce"
            // An assistant's way in, held to what an assistant may do.
            | m::TOOLS_LIST | m::TOOLS_CALL
            | m::SHELL_MENUS | m::SHELL_DIALOGS | m::SHELL_THEME
            // The bar's own Enter: a row of it would send the bar's text to itself.
            | m::SHELL_COMMAND
            | agent_proto::memory_forensics::HISTORY | agent_proto::memory_forensics::HEAP
            | agent_proto::memory_forensics::GPU | agent_proto::memory_forensics::DIFF
            | agent_proto::memory_forensics::POSTMORTEM
            | m::GET_STARTED_READ | m::GUIDE_READ | m::GAMES_LIST | m::SOURCE_MAPS | m::CONTENT_SOURCES | m::CONTENT_LIST | m::DOC_LIST | m::DOC_DIFF | m::SHELL_TABS
            | m::ASSET_LIST | "asset.documents" | m::ASSET_LINKS | m::PROJECT_LIST | m::PROJECT_READ
            | m::PACKAGE_LIST | m::PACKAGE_READ | m::PACKAGE_SHARE_CHECK | m::PACKAGE_SHARED | m::PACKAGE_DIFF | m::PACKAGE_STACK | m::EDITS_LIST
            | m::CHANGE_LIST | m::CHANGE_READ | m::CHANGE_ROWS | m::CHANGE_DISC | m::CHANGE_DURING_PLAY
            | m::PROBLEMS_LIST | m::WORKSPACE_STATUS | m::NODE_RESOLVE | m::NODE_LINKS | m::NODE_REACH | m::NODE_PEEK | m::NODE_COLUMN | m::LIBRARY_LIST | m::LIBRARY_OBJECT | m::BENCH_LIVE | m::BENCH_TIMELINE | m::CHAIN_GET | m::PATCHES_LIST | m::PATCHES_PICKER | m::PATCHES_RECEIPT | m::STAGE_STATUS
            | m::FORGE_VARIANT_LIST | m::FORGE_VARIANT_READ | m::FORGE_ITEMS | m::FORGE_PALETTE
            | m::TAG_LIST | m::TAG_DATA | m::TAG_FIND | m::TAG_SEARCH | m::TAG_CHOICES | m::TAG_NAMES
            | m::TAG_BYTES | m::TAG_ELEMENTS | m::TAG_READ | m::TAG_TREE | m::TAG_REFS
            | m::TAG_KINDS | m::TAG_UNITS | m::TAG_SUBJECT | m::TAG_CHAIN | m::TAG_RESOURCES | m::TAG_COLOURS | m::FX_READ | m::FONT_LIST | m::FONT_READ
            | m::CONTROLS_LIST | m::CONTROLS_READ
            | m::TAG_CHANGES | m::TAG_OWNERS | m::TAG_CHECKPOINT_LIST | m::TAG_LEVEL_READ | m::TAG_LEVEL_LIST | m::TAG_LEVEL_REACH | m::GLOBALS_AREAS | m::GLOBALS_READ | m::LIMITS_LIST | m::TAG_OWN_READ | m::TAG_OWN_LIST
            | m::DISC_SAVED | m::DISC_REFERENCES | m::DISC_UNREFERENCED | m::STRINGS_LIST | m::STRING_ID_LIST | m::STRING_ID_USES
            | m::FUNCTION_READ | m::FUNCTION_SAMPLE | m::FUNCTION_COLOURS
            | m::SHADER_READ | m::SHADER_CODE | m::SOUND_READ | m::MIX_READ | m::MIX_MEASURE
            | m::EFFECT_TIMELINE | m::EFFECT_ITEM | m::EFFECT_FIT | m::EFFECT_KINDS
            | m::SHADER_VIEW | m::SHADER_GRAPH_LIST | m::SHADER_GRAPH_READ | m::SHADER_GRAPH_KINDS | m::SHADER_GRAPH_COPY | m::SHADER_GRAPH_COMPILE
            | m::VOICE_LIST | m::VOICE_CHARACTERS | m::VOICE_DATASET_STATUS | m::VOICE_INVENTORY | m::VOICE_BATCH_STATUS | m::VOICE_NEWLINE_VOICES | m::VOICE_NEWLINE_STATUS | m::VOICE_STATE | m::VOICE_LINES
            | m::SCENARIO_BLOCKS | m::SCENARIO_LIST | m::SCENARIO_GET | m::VOLUME_LIST
            | m::COLLISION_SURFACES | m::COLLISION_OBJECTS | m::NAV_STATUS | m::NAV_PATHFINDING
            | m::GROUND_STATUS | m::PLAYTEST_STATUS | m::PLAYTEST_RESULT | m::PLAYTEST_MATCHES | m::PLAYTEST_KINDS
            | m::PLAYLIST_LIST | m::PLAYLIST_GET | m::PLAYLIST_LIVE_CHANGES
            | m::UI_SCREENS | m::UI_WIDGETS | m::UI_COMPONENTS | m::UI_EDITS | m::MENU_READ
            | m::GAME_LIST | m::PLAY_STATE | m::GAME_STATUS | m::GAME_COST | m::GAME_WAIT_FRAME | m::GAME_RESULT | m::TUNE_PLAN
            | m::MIRROR_STATUS | m::MIRROR_PENDING | m::MIRROR_PICK | m::MIRROR_OBJECTS
            | m::VIEW_STATS | m::VIEW_COMPARE_RENDERERS_STATUS | m::VIEW_AIM | m::MARKERS_LIST | m::BLOCKOUT_DESCRIBE
            | m::BLOCKOUT_GAUGES | m::BLOCKOUT_MEASURE | m::BLOCKOUT_GET | m::MAP_CHECK
            | m::GEOMETRY_LIST | m::GEOMETRY_READ | m::MESH_UV_GET | m::MESH_OPS
            | m::BITMAP_LIST | m::IMAGE_RESULT | m::RECORDING_LIST | m::RECORDING_READ
            | m::CINEMATIC_LIST | m::CINEMATIC_READ | m::ENCOUNTERS_LIST | m::ENCOUNTERS_CHECK | m::EVENTS_LIST | m::CINE_READ | m::CINE_TIMELINE | m::SCRIPT_LIST | m::SCRIPT_USES
            | m::CREATURE_LIST | m::CREATURE_KINDS
            | m::SCRIPT_BUILTINS | m::SCRIPT_TEXT | m::SCRIPT_AT | m::RULES_AT | m::RULES_STEPS | m::RULES_GET | m::RULES_VIEW | m::ANIM_LIST
            | m::ANIM_GRAPH | m::ANIM_GRAPH_FIND | m::ANIM_GRAPH_CLIP | m::ANIM_MOUTH_AUTO | m::RIG_READ
            | m::MODEL_LIST | m::MODEL_READ | m::MODEL_ATTACHMENTS | m::MODEL_DAMAGE_READ | m::MODEL_LOOK_USERS | m::MODEL_BUMPS_READ | m::MODEL_WRAP_READ | m::MODEL_NEEDS | m::MODEL_FILE_READ | m::MODEL_BUILD_PARTS | m::MODEL_PHYSICS_SHAPES
            | m::REFERENCE_LIST | m::REFERENCE_READ | m::REFERENCE_CHECK
            | m::REFERENCE_SAMPLE | m::REFERENCE_BRIEF | m::REFERENCE_SOURCES | m::GEOMETRY_SURVEY
            | m::REFERENCE_ARTICLES | m::REFERENCE_ARTICLE | m::REFERENCE_ARTICLES_CHECK
    )
}

/// Form fields follow the same optional-key convention as Api::call. Examples
/// are hints, since using an example as the submitted value could edit another
/// document. Required fields are presented first in keyboard traversal order.
pub(crate) fn fields(method: &MethodDef) -> Vec<Value> {
    let described = super::describe(method);
    let Some(params) = described["params"].as_object() else {
        return Vec::new();
    };
    let mut fields: Vec<_> = params.iter().collect();
    fields.sort_by_key(|(key, _)| key.ends_with('?'));
    fields
        .into_iter()
        .map(|(key, shape)| {
            let name = key.strip_suffix('?').unwrap_or(key);
            let shape = match shape {
                Value::String(text) => text.clone(),
                nested => nested.to_string(),
            };
            json!({
                "name": name,
                "shape": shape,
                "required": !key.ends_with('?'),
                "example": described["example"].get(name),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Api, Provider, Reply, def, planned};

    #[test]
    fn method_mapping_distinguishes_data_from_actions_including_hybrids() {
        let methods = Api::new().methods();
        for (name, action) in [
            (m::DOC_SAVE, true),
            (m::SCENARIO_SET, true),
            (m::ANIM_READ, true),
            (m::HUD_LIST, true),
            (m::HUD_READ, true),
            (m::DISC_SEARCH, true),
            (m::VIEW_CAMERA, true),
            (m::SHELL_FRONT, true),
            (m::TAG_USES, true),
            (m::ASSET_WHERE_USED, true),
            (m::METHODS, false),
            (m::TAG_READ, false),
            (m::DOC_LIST, false),
            (m::UI_PALETTE, false),
        ] {
            let method = methods.iter().find(|m| m.name == name).unwrap();
            assert_eq!(is_action(method), action, "{name}");
        }
        assert!(!is_action(&planned("fixture.edit", "", "{}", "fixture")));
        for name in ["command.run", "command.list"] {
            assert!(!is_action(&def(name, "", "{}", "{}", "null")));
        }
    }

    #[test]
    fn a_provider_can_supply_a_new_command_and_its_form() {
        struct Fixture;
        impl Provider for Fixture {
            fn methods(&self) -> Vec<MethodDef> {
                vec![def(
                    "fixture.stamp",
                    "Stamp a selection",
                    r#"{"count?":"integer","position":{"x":"number","y":"number"}}"#,
                    "{}",
                    r#"{"position":{"x":1,"y":2}}"#,
                )]
            }

            fn call(&mut self, _: &mut crate::App, _: &str, _: &Value) -> Option<Reply> {
                None
            }
        }

        let mut api = Api::new();
        api.register(Box::new(Fixture));
        let stamp = api
            .methods()
            .into_iter()
            .filter(is_action)
            .find(|method| method.name == "fixture.stamp")
            .unwrap();
        let args = fields(&stamp);
        assert_eq!(args.len(), 2);
        assert_eq!(args[0]["name"], "position");
        assert_eq!(args[0]["required"], true);
        assert_eq!(args[0]["example"], json!({"x": 1, "y": 2}));
        let shape: Value = serde_json::from_str(args[0]["shape"].as_str().unwrap()).unwrap();
        assert_eq!(shape, json!({"x": "number", "y": "number"}));
        assert_eq!(
            args[1],
            json!({"name":"count","shape":"integer","required":false,"example":null})
        );
    }
}
