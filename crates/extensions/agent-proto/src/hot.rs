//! Hot iteration methods (docs/platform/hot-render/hot-iteration.md): live tag edits
//! (`edit.*`) and the host renderer's overrides, parameters and toggles
//! (`render.*`). Host methods: answered where the game's host registers
//! them (crates/extensions/agent's `hot`), so `session.methods` lists them there.
//!
//! Params and results are JSON objects, documented per method below and
//! in the design page; tag and program ids are hex strings.

/// Native Incursion squad allegiance, shared by placement and Studio receipts.
/// The campaign friendly-fire query (0x1c89b0) protects every player from
/// actors allied with team 1, even in a multiplayer round with a red player.
pub const fn incursion_defender_team(home: u8) -> u8 {
    if home == 0 { 2 } else { 0 }
}

/// Three ramp posts form a passing column when all three are staffed.
/// Use the ordinal in the placement receipt (Marine 0, defenders 1..=count),
/// independent of the physical squad bank or the vehicle a member boards.
pub const fn incursion_in_transit(count: u8, ordinal: usize) -> bool {
    count >= 9 && matches!(ordinal, 4 | 8 | 9)
}

/// Island and Seafront share one sea plane in Incursion world units.
pub const SEA_LEVEL: f32 = 0.0;
/// Local [west, inland, east, offshore] limits of the beach water.
/// The outer edge joins open ocean on either bank.
pub const COAST_BOUNDS: [f32; 4] = [40., 14., 216., 96.];
/// Height of the driveable seabed relative to the common tide line.
pub const SHOAL_Z: f32 = SEA_LEVEL - 0.125;
/// Centre of the island's landing frame relative to its mainland section,
/// with positive V always pointing seaward. Only the sign of world Y changes
/// by bank. The landing frame is the smallest (two-patch) island; a larger
/// one keeps its near edge at `ISLAND_V - ISLAND_HALF` and grows wider and
/// farther out. The game reads the size from the island patches it gets.
pub const ISLAND_U: f32 = 128.;
pub const ISLAND_V: f32 = 384.;
pub const ISLAND_HALF: f32 = 32.;
/// Horizontal run per unit of descent beneath the island terrain.
pub const ISLAND_BED_RUN: f32 = 72.;

/// Height of the supporting sand shelf under the offshore terrain grid.
/// Measure v seaward on either bank.
pub fn island_bed(v: f32) -> f32 {
    SHOAL_Z - (v - (ISLAND_V - ISLAND_HALF)).max(0.) / ISLAND_BED_RUN
}

/// Start at the dismount at the end of sea_drive. Follow the actual pitch
/// breaks, including the inclined section of the return landing.
pub fn lookout_path(x: f32, side: f32) -> [[f32; 3]; 13] {
    let at = |u, v, z| [x + ISLAND_U + u, side * (ISLAND_V + v + 0.19 * u), z];
    [
        at(0., -3., 2.5),
        at(4.25, -2., 2.5),
        at(4.25, 1.5, 2.5),
        at(4.25, 26.5, 7.75),
        at(4.25, 27.65, 7.75),
        at(5.5, 27.65, 7.75),
        at(8.5, 27.65, 8.37),
        at(9.75, 27.65, 8.37),
        at(9.75, 26.5, 8.37),
        at(9.75, 11.9, 11.4),
        at(9.75, 7., 11.4),
        at(6.5, 7., 11.4),
        at(6.5, 10.1, 11.4),
    ]
}

/// Keep the donor material name identical on the two beaches and the seabed.
pub const BEACH_SAND: &str = r"shad:scenarios\shaders\multi\zanzibar\zanzibar_ground_beach";

/// Method names.
pub mod method {
    pub const EDIT_MAP: &str = "edit.map";
    /// The current bytes inside one loaded tag: `{at, len, epoch}` →
    /// `{at, holds_bytes}` (numeric address, bytes in hex).
    pub const EDIT_READ: &str = "edit.read";
    /// Field writes, raw writes, evictions and block moves at one boundary
    /// under one journal id: `{writes, raw?: [{owner, offset, bytes, was?}],
    /// evict?: [owner], moves?: [{root, stride, count, capacity?, bytes,
    /// was}], label?, epoch, confirm_peers?}` (docs/extensions/agent/agent-api.md,
    /// "Raw edits" and "Block moves").
    pub const EDIT_BATCH: &str = "edit.batch";
    /// An extent past the end of a map file, for a grown raw block:
    /// `{file?, bytes, align?, epoch}` → `{id, pointer, len}`.
    pub const EDIT_RAW_APPEND: &str = "edit.raw.append";
    /// Bytes held on the host for a later `{stage, at, len}`: `{stage?,
    /// bytes}` → `{stage, len}`.
    pub const EDIT_STAGE_PUT: &str = "edit.stage.put";
    /// What the raw overlay holds: `{entries, bytes, appended,
    /// appended_bytes, owners}`.
    pub const EDIT_OVERLAY: &str = "edit.overlay";
    /// How the native copies took live edits since the game started, by
    /// path: `{in_place, refresh, reload, skipped}`
    /// (docs/apps/studio/realtime-edits.md, "Applied paths").
    pub const EDIT_PATHS: &str = "edit.paths";
    /// The edit arena: `{base, len, mapped, used, largest_free,
    /// physical_free, physical_floor, moves}` (docs/extensions/agent/agent-api.md,
    /// "Block moves").
    pub const EDIT_ARENA: &str = "edit.arena";
    /// A collision BSP's new blocks written into the edit arena, nothing
    /// pointing at them yet: `{target, blocks: {name: {count, bytes}},
    /// leaves?, mopp?, epoch, confirm_peers?}` → `{stage, bytes, blocks,
    /// arena: {used, largest_free}, activation}` (docs/extensions/agent/agent-api.md,
    /// "Collision edits").
    pub const EDIT_COLLISION_STAGE: &str = "edit.collision.stage";
    /// Repoints a staged BSP's pairs at one tick boundary: `{stage, mode:
    /// "append" | "rebuild", activate?, keep_pathfinding?, was: {name:
    /// {count, address}}, epoch, confirm_peers?}` → `{at, mode, activated,
    /// pairs, freed, pathfinding?}`. `activate` is refused for a structure
    /// that is not the active one.
    pub const EDIT_COLLISION_COMMIT: &str = "edit.collision.commit";
    /// The `(count, address)` pairs a collision target holds now, the
    /// `was` of a commit: `{target}` → `{pairs: {name: {count, address}}}`
    /// (docs/extensions/agent/agent-api-edit.md, "Collision edits").
    pub const EDIT_COLLISION_PAIRS: &str = "edit.collision.pairs";
    /// Convex solids drawn and collided with without a map build: `{instances:
    /// [{id, light?, hulls: [{faces: [{ring, material}], planes?}]}]}` ->
    /// `{set, live, drawn, collides}` (docs/extensions/agent/agent-api-edit.md,
    /// "Live instances").
    pub const WORLD_INSTANCE_SET: &str = "world.instance.set";
    /// Takes instances away: `{ids}` -> `{removed, live, drawn, collides}`.
    pub const WORLD_INSTANCE_REMOVE: &str = "world.instance.remove";
    /// Takes every instance away: `{}` -> `{cleared, live, drawn, collides}`.
    pub const WORLD_INSTANCE_CLEAR: &str = "world.instance.clear";
    /// The live instances: `{rev, instances: [{id, light, hulls, faces,
    /// planes}], drawn, collides}`.
    pub const WORLD_INSTANCES: &str = "world.instances";
    /// Terrain patches set or replaced without a map build: `{patches: [{id, at,
    /// z0?, heights | flat, holes?, materials?, weights?, solid?, reveal?}],
    /// epoch?, confirm_peers?}` -> `{set, live, drawn, collides, bodies, seams}`
    /// (docs/extensions/agent/agent-api-edit.md, "Live terrain patches").
    pub const WORLD_PATCH_SET: &str = "world.patch.set";
    /// Replace local Incursion terrain and instances atomically. Supply
    /// `{epoch, patches?, instances?, remove_patches?, remove_instances?}`
    /// or `{epoch, stage}` with the four arrays staged as a JSON object.
    pub const WORLD_REGION_SET: &str = "world.region.set";
    /// Committed section bounds, generations, native joins and renderer residency.
    pub const WORLD_REGION_STATUS: &str = "world.region.status";
    /// A brush over the patches: `{tool: "raise", "flatten" or "hole", at: [x, y],
    /// radius, amount?, z?, open?, epoch?}` -> `{patches, samples, min, max, drawn,
    /// collides, bodies}`.
    pub const WORLD_PATCH_STROKE: &str = "world.patch.stroke";
    /// `{ids, solid?, reveal?, epoch?}` -> `{changed, live, drawn, collides, bodies}`.
    pub const WORLD_PATCH_STATE: &str = "world.patch.state";
    /// Takes patches away: `{ids, epoch?}` -> `{removed, live, drawn, collides, bodies}`.
    pub const WORLD_PATCH_REMOVE: &str = "world.patch.remove";
    /// Takes every patch away: `{epoch?}` -> `{cleared, live, drawn, collides, bodies}`.
    pub const WORLD_PATCH_CLEAR: &str = "world.patch.clear";
    /// The live patches: `{id?, data?}` -> `{rev, patches, drawn, collides, bodies, body}`.
    pub const WORLD_PATCHES: &str = "world.patches";
    /// The ground at a point: `{at: [x, y]}` -> `{id, cell, z, normal, hole, solid}`
    /// or `{id: null}`.
    pub const WORLD_PATCH_AT: &str = "world.patch.at";
    /// The level's ground on a grid: `{at: [x, y], step, size: [nx, ny], top?, depth?,
    /// live?}` -> `{at, step, size, z, material, hits, live}` (row-major `z` and
    /// `material`, `null` on a miss; docs/extensions/agent/agent-api-edit.md, "Live
    /// terrain patches"). A game method, registered with `collision.trace`.
    pub const WORLD_GROUND: &str = "world.ground";
    /// The loaded map's tags: `{"group"?: "shad", "name"?: "<substring>",
    /// "limit"?: 200}` → `{"scenario", "names", "total", "tags": [{"tag",
    /// "group", "name", "address", "size", "defined"}]}`.
    pub const EDIT_TAGS: &str = "edit.tags";
    /// A field by path, or an element's fields: `{"tag": "0xe1230045" |
    /// "<name>", "group"?, "path"?: "postprocess[0].colors[1].color", "epoch"?}`.
    pub const EDIT_GET: &str = "edit.get";
    /// Writes a field, journalled: `{"tag", "group"?, "path", "value"}` →
    /// the change (`{"id", "old", "new", ...}`).
    pub const EDIT_SET: &str = "edit.set";
    /// The journal: every change, `live` (still holds) and `stale` (made on
    /// another map).
    pub const EDIT_CHANGES: &str = "edit.changes";
    /// Puts back one change (`{"id": 3}`) or all (no params).
    pub const EDIT_REVERT: &str = "edit.revert";

    /// The override directory, what is loaded and how each fared.
    pub const RENDER_OVERRIDES: &str = "render.overrides";
    /// Reads the override directory again (`{"dir"?: "<path>"}` moves it).
    pub const RENDER_RELOAD: &str = "render.reload";
    /// The translated programs, by id: `{"vertex"?: "microcode",
    /// "limit"?: 500}`.
    pub const RENDER_PROGRAMS: &str = "render.programs";
    /// Writes translated WGSL, the start of an override: `{"program"?:
    /// "<id>", "to"?: "<dir>"}` (all programs to `<override dir>/translated`
    /// by default). Served at the next frame; `render.overrides` reports it.
    pub const RENDER_DUMP: &str = "render.dump";
    /// Parameters: none → the list; `{"name"}` → one; `{"name", "value":
    /// 0.5}` sets it; `{"name", "value": null}` resets it.
    pub const RENDER_PARAM: &str = "render.param";
    /// Toggles: none → the list; `{"name", "on": false}` sets it;
    /// `{"name", "on": null}` resets it.
    pub const RENDER_TOGGLE: &str = "render.toggle";
    /// The executed frame graph as a tree: views, slots and ops with
    /// stable ids, order, eye, attachments read and written, requested and
    /// effective state, bypass reason and whether the op is mandatory; the
    /// pass groups, the passes the last frame did not schedule and the
    /// overrides. The first call asks the renderer to record (`tree` is
    /// `null`); call again.
    pub const RENDER_PASSES: &str = "render.passes";
    /// `{"id", "mode": "off" | "solo" | "on"}`: a private override on one op
    /// or pass group (`pass.*`); `on` releases it. A mandatory op refuses by
    /// name. Never edits a package or the sim.
    pub const RENDER_PASS_SET: &str = "render.pass.set";
    /// Releases every `render.pass.set` override.
    pub const RENDER_PASS_RESET: &str = "render.pass.reset";
    /// The view's debug mode (docs/apps/studio/inspect.md, "Views"): no
    /// params lists the modes; `{"name"}` draws the frame in one
    /// (`wireframe`, `normals`, `depth`, `overdraw`, `lightmap`,
    /// `lightmap_density`, `lightmap_seams`, `lights`); `{"name": null}` or
    /// `"lit"` resets. A private view override: the sim never sees it.
    pub const RENDER_MODE: &str = "render.mode";
    /// The live sun (docs/extensions/agent/agent-api-render-passes.md,
    /// "render.sun"): optional `{yaw, pitch}` (degrees; null: the tag's),
    /// `scale`, `sweep: {from, to, seconds}` and `reset`; answers `{tag:
    /// {yaw, pitch} | null, live: {yaw, pitch, scale, sweeping}}`. A private
    /// render override: the sim never sees it.
    pub const RENDER_SUN: &str = "render.sun";
    /// The map's environment as Studio's Light/Sky panel holds it
    /// (docs/extensions/agent/agent-api-render-passes.md, the method table):
    /// optional `{sky: "original" | "3d", bodies: [..], clouds: {field: value}
    /// | null}`; answers what is in force. A private render override: the sim
    /// never sees it.
    pub const RENDER_ENVIRONMENT: &str = "render.environment";

    /// Every hot method.
    pub const ALL: &[&str] = &[
        EDIT_MAP,
        EDIT_READ,
        EDIT_BATCH,
        EDIT_RAW_APPEND,
        EDIT_STAGE_PUT,
        EDIT_OVERLAY,
        EDIT_PATHS,
        EDIT_ARENA,
        EDIT_COLLISION_STAGE,
        EDIT_COLLISION_COMMIT,
        EDIT_COLLISION_PAIRS,
        WORLD_INSTANCE_SET,
        WORLD_INSTANCE_REMOVE,
        WORLD_INSTANCE_CLEAR,
        WORLD_INSTANCES,
        WORLD_PATCH_SET,
        WORLD_REGION_SET,
        WORLD_REGION_STATUS,
        WORLD_PATCH_STROKE,
        WORLD_PATCH_STATE,
        WORLD_PATCH_REMOVE,
        WORLD_PATCH_CLEAR,
        WORLD_PATCHES,
        WORLD_PATCH_AT,
        WORLD_GROUND,
        EDIT_TAGS,
        EDIT_GET,
        EDIT_SET,
        EDIT_CHANGES,
        EDIT_REVERT,
        RENDER_OVERRIDES,
        RENDER_RELOAD,
        RENDER_PROGRAMS,
        RENDER_DUMP,
        RENDER_PARAM,
        RENDER_TOGGLE,
        RENDER_PASSES,
        RENDER_PASS_SET,
        RENDER_PASS_RESET,
        RENDER_MODE,
        RENDER_SUN,
        RENDER_ENVIRONMENT,
    ];
}

/// The names of a collision BSP's eight blocks in `edit.collision.stage`'s
/// `blocks` and `edit.collision.commit`'s `was`, in block order: the
/// fields of `tags::collision::Bsp`.
pub const COLLISION_BLOCKS: [&str; 8] = [
    "nodes", "planes", "leaves", "refs", "nodes_2d", "surfaces", "edges", "vertices",
];
/// `was`'s name for a structure's per-leaf block (`sbsp+0x2c`, `leaves`
/// in the stage), apart from the BSP's own `leaves`.
pub const COLLISION_LEAF_CLUSTERS: &str = "leaf_clusters";
/// `was`'s name for a structure's MOPP block (`sbsp+0x1e0`).
pub const COLLISION_MOPP: &str = "mopp";

/// Where overrides are read from when nothing says: `$H2_RENDER_OVERRIDES`,
/// else `render-overrides` in the cache directory ([`crate::cache_dir`]).
pub fn default_override_dir() -> std::path::PathBuf {
    match std::env::var_os("H2_RENDER_OVERRIDES").filter(|v| !v.is_empty()) {
        Some(d) => d.into(),
        None => crate::cache_dir().join("render-overrides"),
    }
}

/// Decodes standard base64 (`A-Z a-z 0-9 + /`, padding optional), the
/// encoding of raw bytes in `edit.batch`, `edit.raw.append` and
/// `edit.stage.put`.
pub fn decode_base64(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim_end_matches('=');
    if s.len() % 4 == 1 {
        return Err("base64: a stray final character".into());
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for (i, c) in s.bytes().enumerate() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("base64: {:?} at {i} is not in the alphabet", c as char)),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// Encodes `bytes` as standard base64 with padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_every_tail_length() {
        for len in 0..10u8 {
            let bytes: Vec<u8> = (0..len).map(|i| i.wrapping_mul(97)).collect();
            let text = encode_base64(&bytes);
            assert_eq!(decode_base64(&text).unwrap(), bytes);
            assert_eq!(decode_base64(text.trim_end_matches('=')).unwrap(), bytes);
        }
        assert_eq!(encode_base64(b"Man"), "TWFu");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert!(decode_base64("TW!u").is_err());
        assert!(decode_base64("TWFuT").is_err());
    }
}
