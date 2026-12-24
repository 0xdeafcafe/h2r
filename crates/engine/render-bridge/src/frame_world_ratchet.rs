//! The frame step reads the sim's Rust tables only through its own copy
//! (`sim_bridge::frame_world`; docs/engine/sim-bridge/sim-render-split.md,
//! "The frame reads its own tables").
//!
//! A frame that names the sim's process tables (`sim_bridge::world::objects`,
//! `WORLD`, `with_players`, the locks) shares them with the tick, so it cannot
//! run on a thread of its own. This test finds the names in the frame's
//! crates and the game crate; [`ALLOWED`] is the whole of what may stay, and
//! it only shrinks.
//!
//! What the render thread plans from the sealed scene ([`PLANNERS`]) reads
//! no guest memory and no sim table at all: everything it needs is in the
//! scene by value (docs/engine/frame-scene/frame-scene.md, "6.1 Object
//! planning on the render thread"). The object extraction that still runs
//! on the game thread ([`EXTRACTION`]) names guest memory on no more lines
//! than it does, file by file.

use std::path::{Path, PathBuf};

/// What a frame reader may not take from `sim_bridge::world`.
const FORBIDDEN: &[&str] = &[
    "objects",
    "lights",
    "effects",
    "WORLD",
    "with_players",
    "lock",
    "lock_objects",
    "lock_lights",
    "import_objects",
    "import_stores",
    "OBJECT_TABLE",
    "EFFECT_TABLE",
];

/// Files that name them and are not the frame (paths from `crates/`, and
/// how many lines each). A line gone lowers its count here; a new line is
/// a failure.
const ALLOWED: &[(&str, usize)] = &[
    // The agent's `sim.lights` answer, between ticks, on the connection's thread.
    ("extensions/game-render/src/lights_agent.rs", 2),
    // The film recorder, on the game thread after the tick.
    ("extensions/game-theater/src/theater/record.rs", 2),
    // VR hand aim reads the active seat on the simulation tick.
    ("extensions/game-vr/src/hand_aim_glue.rs", 1),
];

/// The crates a frame step runs in.
const ROOTS: &[&str] = &[
    "engine/render-bridge/src",
    "engine/scene-extract/src",
    "engine/native-render/src",
    "extensions/game/src",
    "extensions/game-core/src",
    "extensions/game-vr/src",
    "games/h1-runtime/src",
    "extensions/game-superbounce/src",
    "extensions/game-rules/src",
    "extensions/game-forge/src",
    "extensions/game-theater/src",
    "extensions/game-render/src",
];

/// The files that plan on the render thread (paths from `crates/`).
const PLANNERS: &[&str] = &[
    "extensions/game-render/src/native_objects_glue/plan.rs",
    "extensions/game-render/src/native_layers_glue/sorted_plan.rs",
];

/// The object extraction the frame step still runs on the game thread
/// (`native_scene_lists::frame_models`, the item build it calls, and the
/// objects stage that drives it; docs/engine/frame-scene/frame-scene.md,
/// "6.1 Object planning on the render thread"), with how many lines of
/// each name guest memory or the readers over it ([`GUEST_NAMES`]). The
/// extraction leaves the game thread as these reach zero: a line gone
/// lowers its count here, a new line is a failure, and a file at zero
/// leaves the list for [`PLANNERS`]. The records the extraction reads in
/// place of the arena are published on the game thread after the lighting
/// step (`native_scene_lists/setup/view.rs`, `publish`, with the function
/// values and drawn poses of `setup/publish_answers.rs`; the step itself
/// is `setup/light_pass.rs`), which stay there by design and are not
/// listed.
const EXTRACTION: &[(&str, usize)] = &[
    ("engine/render-bridge/src/native_scene_lists.rs", 18),
    ("engine/render-bridge/src/native_scene_lists/setup.rs", 15),
    ("engine/render-bridge/src/native_scene_lists/setup/adjust.rs", 6),
    ("engine/render-bridge/src/native_scene_lists/setup/explain.rs", 5),
    ("engine/render-bridge/src/native_scene_lists/setup/functions.rs", 7),
    ("engine/render-bridge/src/native_scene_lists/setup/cache_store.rs", 0),
    ("engine/render-bridge/src/native_scene_lists/setup/lighting.rs", 2),
    ("engine/render-bridge/src/native_scene_lists/setup/lod_carry.rs", 2),
    ("engine/render-bridge/src/native_scene_lists/setup/overlay.rs", 7),
    ("engine/render-bridge/src/native_scene_lists/setup/palette.rs", 7),
    ("engine/render-bridge/src/native_scene_lists/setup/residency.rs", 3),
    ("engine/render-bridge/src/native_scene_lists/setup/sections.rs", 9),
    ("engine/render-bridge/src/native_scene_lists/setup/staged.rs", 4),
    ("engine/render-bridge/src/native_scene_lists/records.rs", 7),
    ("engine/render-bridge/src/native_scene_lists/objects.rs", 17),
    ("engine/render-bridge/src/native_scene_lists/object_lod.rs", 1),
    ("engine/engine/src/render/light_gather/items.rs", 15),
    ("engine/engine/src/render/light_gather/first_person_items.rs", 23),
    ("extensions/game-render/src/native_objects_glue/frame.rs", 5),
];

/// What a planner may not name: guest memory, the readers over it, and
/// the sim's tables.
const GUEST_NAMES: &[&str] = &[
    "GuestMemory",
    "GuestRead",
    "guest_layout",
    "ReadMemory",
    "sim_view",
    "with_sim_owned",
    "with_tables",
    "with_objects",
    "with_players",
    "sim_bridge::world",
    "sim_bridge::frame_world",
    "frame_world::",
    "FrameWorld",
];

/// The lines of `text` naming one of `names`, outside comments.
fn naming(text: &str, names: &[&str]) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter_map(|(n, line)| names.iter().find(|name| line.contains(*name)).map(|name| (n + 1, (*name).to_owned())))
        .collect()
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The lines of `text` that name a forbidden item, outside comments.
fn offending(text: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("sim_bridge::world") {
            rest = &rest[at + "sim_bridge::world".len()..];
            let Some(after) = rest.strip_prefix("::") else {
                // `use sim_bridge::world;` brings every name in.
                if rest.starts_with(';') {
                    lines.push(n + 1);
                    break;
                }
                continue;
            };
            let ident: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if after.starts_with('{') || FORBIDDEN.contains(&ident.as_str()) {
                lines.push(n + 1);
                break;
            }
        }
    }
    lines
}

#[test]
fn the_frame_names_no_table_the_tick_writes() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for root in ROOTS {
        sources(&crates.join(root), &mut files);
    }
    let mut found = Vec::new();
    for file in files {
        // This file's own scan test names them.
        if file.ends_with("frame_world_ratchet.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let lines = offending(&text);
        if lines.is_empty() {
            continue;
        }
        let rel = file
            .strip_prefix(&crates)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        found.push((rel, lines));
    }
    let mut problems = Vec::new();
    for (file, lines) in &found {
        let allowed = ALLOWED
            .iter()
            .find(|(f, _)| f == file)
            .map_or(0, |(_, n)| *n);
        if lines.len() > allowed {
            problems.push(format!(
                "{file}: {} lines name the sim's tables (allowed {allowed}), at {lines:?}",
                lines.len()
            ));
        }
    }
    for (file, allowed) in ALLOWED {
        let have = found
            .iter()
            .find(|(f, _)| f == file)
            .map_or(0, |(_, l)| l.len());
        if have < *allowed {
            problems.push(format!(
                "{file}: down to {have} lines, lower its allowance from {allowed}"
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "the frame's reads go through sim_bridge::frame_world:\n{}",
        problems.join("\n")
    );
}

#[test]
fn the_scan_finds_a_name_and_skips_a_comment() {
    let text = "let t = sim_bridge::world::objects();\n// sim_bridge::world::WORLD\nsim_bridge::world::SimWorld::process()\nuse sim_bridge::world::{a, b};";
    assert_eq!(offending(text), vec![1, 4]);
}

#[test]
fn the_render_threads_planner_names_no_guest_memory() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut problems = Vec::new();
    for file in PLANNERS {
        let text = std::fs::read_to_string(crates.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        for (line, name) in naming(&text, GUEST_NAMES) {
            problems.push(format!("{file}:{line} names {name}"));
        }
    }
    assert!(
        problems.is_empty(),
        "the render thread's planner reads only the sealed scene:\n{}",
        problems.join("\n")
    );
}

#[test]
fn the_object_extractions_guest_reads_only_fall() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut problems = Vec::new();
    for (file, allowed) in EXTRACTION {
        let text = std::fs::read_to_string(crates.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        let lines = naming(&text, GUEST_NAMES);
        if lines.len() > *allowed {
            let at: Vec<usize> = lines.iter().map(|(n, _)| *n).collect();
            problems.push(format!("{file}: {} lines name guest memory (allowed {allowed}), at {at:?}", lines.len()));
        } else if lines.len() < *allowed {
            problems.push(format!("{file}: down to {} lines, lower its allowance from {allowed}", lines.len()));
        }
    }
    assert!(
        problems.is_empty(),
        "the object extraction leaves guest memory, never takes more of it:\n{}",
        problems.join("\n")
    );
}

#[test]
fn the_planner_scan_finds_a_guest_read_and_skips_a_comment() {
    let text = "// GuestMemory is not read here\nfn f(m: &dyn GuestMemory) {}\nlet r = ReadMemory(m);";
    assert_eq!(naming(text, GUEST_NAMES), vec![(2, "GuestMemory".to_owned()), (3, "ReadMemory".to_owned())]);
    let world = "use sim_bridge::frame_world;\nlet world = frame_world::installed();\nworld: Arc<FrameWorld>,";
    assert_eq!(naming(world, GUEST_NAMES).len(), 3);
}
