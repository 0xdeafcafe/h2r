# A shared Halo 1 cache: raw resources in an appendix to `shared.map`

Status: Design. The sandbox-as-a-layer half is built as the asset store; the appendix half, which removes the repeated raw bytes from each built image, is not. Measurements: [notes/shared-map.md](notes/shared-map.md), taken on the per-map conversions the store replaced.
Code: none for the appendix. It would change `crates/runtime/vfs`, `crates/extensions/game-core`, `crates/formats/map` and `crates/formats/content`.
Switch: none. The sandbox choice is the setting `game.sandbox` ([asset-store.md](../../tools/h1/asset-store.md), "Settings").

Halo 2's shared caches share **raw resource bytes only**, never tags. The asset store ([asset-store.md](../../tools/h1/asset-store.md)) builds one image per (level, sandbox) on load from tags converted once, so no Halo 1 conversion repeats per map. Each image still carries its own copy of the Halo 1 raw (bitmap pixels, model geometry, sound samples).

The appendix puts that raw in the shared cache's offset space once. The rule that must hold: a map's Halo 2 view is the file it is today, byte for byte.

```text
 today:     image(level A, h1)  = tags + raw(h1)          image(level B, h1) = tags + raw(h1)
 appendix:  image(level A, h1)  = tags ──┐                image(level B, h1) = tags ──┐
            shared.map (disc) + zeros + appendix: raw(h1) ◄──────────────────────────┘
```

## How Halo 2's shared caches work

| Fact | Evidence |
|---|---|
| Tags are never shared. Every tag a retail map uses has its metadata in that map; the loader reads one tag index and one metadata region. `shared.map` and `single_player_shared.map` have tag tables a level does not load. | **V** `crates/formats/map/src/tests.rs`; [map-builder.md](../../formats/map/map-builder.md), [map-format.md](../../formats/map/map-format.md) |
| Raw resources are shared. A raw pointer's top two bits pick a file (the current map, `mainmenu.map`, `shared.map`, `single_player_shared.map`), the low 30 bits an offset (`map::RawPointer`, `map::ResourceFile`). All four values are in use: no selector for a fifth file. | **V** map-format.md, "Raw/shared resources" |
| Each shared cache is copied whole from the disc to its own slot on the utility partition (shared slot 0, campaign shared 1, menu 2) and read by offset; the route function picks the slot from the selector. | **V** `crates/runtime/kernel/tests/cache_slots.rs`; [cache-slots.md](../../runtime/cache-slots.md) |
| Each file has two limits: a per-type file limit (`engine::points::CACHE_TYPE_LIMIT`) under an absolute 520 MiB, and a slot capacity. Converted campaign levels raise both for slots 4 and 5; multiplayer has 200 MiB in slot 3 ([cache-slots.md](../../runtime/cache-slots.md#native-multiplayer-slot)). | **Code** `crates/extensions/game-core/src/campaign_cache.rs`; [sounds.md](../../tools/h1/assets/sounds.md), "Campaign loops and cache slots" |
| A map's header carries the identities of the caches it was built against, compared when it is copied; a shared cache's header fields must not change under the maps that name it. | map-format.md, "Lossless writing and bounded edits" |
| Tag memory is per map: the loader takes the whole metadata (header `+0x1c`) from one arena. Our bound is the largest retail map of each type (`map::writer::max_metadata_size`). | **Code** `crates/formats/map/src/writer.rs` |

A shared file cannot carry a weapon. It carries the weapon's pixels, geometry and samples; the `weap`, `mode`, `bitm`, `shad` and `snd!` tags and the sound gestalt entries stay in every map that uses it. That part is 0.4 to 0.6 MiB against 15 to 20 MiB of raw for the Halo 1 multiplayer sandbox ([note](notes/shared-map.md)).

## The options

| | Option | Shares | Cost and risk |
|---|---|---|---|
| A | A fifth resource file with its own selector | raw | Not possible as data; every raw reader in the engine would need hooking. |
| B | **The shared cache's offset space, extended**: the VFS serves `shared.map` as the disc's bytes then a Halo 1 appendix; Halo 1 raw pointers use the shared selector with offsets in it | raw | Slot 0's capacity and the shared type's file limit grow (the campaign slots' precedent). Every peer, host and tool must hold the appendix. The engine's copy, checksum and paging run unchanged. |
| C | Our own rebuilt `shared.map` on disk | raw | Same bytes as B, but it replaces a disc file: its hash and the identity dependents check differ from the disc's. |
| D | Per-image copies (the store build today) | nothing | No engine work; 187 MiB of repeats over the 13 converted multiplayer maps ([note](notes/shared-map.md)), about 16 MiB more per map. |
| E | Tags loaded at run time from a second cache | tags and raw | The loader has no such path; it needs datums, addresses, string ids and the sound gestalt relocated per map, identically on every peer. |
| F | One file holding both sandboxes, swapped by a hook ([hud.md](hud.md), "The switch: one map, both HUDs") | none | Both tag sets in tag memory always, and the retail file changes. |
| G | **The sandbox as a layer**: tags built once, added to a map on load | tags (once) | Built: the asset store. |

Chosen: G (done), then B. Not A, C, E or F.

## How it works (B)

**The pack.** The store holds the Halo 1 sandbox's raw once, keyed by tag. An import step writes it to `<data>/halo1/halo1_shared.raw`; tags built for an image point at it with the shared selector and an offset from a fixed appendix base, `0x0b400000` (the retail limit for the shared type, which no retail `shared.map` reaches).

**The VFS view.** `maps\shared.map` is served as the disc's file, zeros up to the base, then the appendix. The declared length and copy checksum are repaired in the header; every other header byte is the disc's. At boot the shared type's file limit and slot 0's capacity are raised to the served size (at most 520 MiB), and the utility partition grows by the same amount. Slot 0 is dropped when the appendix it was copied with is not the installed one. With no pack installed the VFS serves the disc's file and nothing is raised.

| Concern | Effect |
|---|---|
| Tag memory | Only a Halo 1 view pays (0.4 to 0.6 MiB plus the gestalt). Eight of twelve disc multiplayer maps have `0xdb000` or more under the bound; `headlong` has `0x55000`, `zanzibar` `0x21000`, `waterworks` none. The bound is empirical (a Map Pack map `0x5f000` over it loads), so the real room is unknown until measured. |
| Resource paging | Appendix raw pages as Halo 2's shared raw does, on demand from slot 0. Nothing new is resident. |
| Load time | Slot 0 is copied once, when invalid: about 209 MiB in place of 175. A level image copies less than today's. |
| Peers | `MapId`s must match ([maps.md](../../formats/content/maps.md), "Identity: `MapId`"). The pack, appendix and layers build to the same bytes from the same disc and converter version on every machine. |
| Tools | Everything that resolves a shared raw pointer learns one rule (an offset at or past the appendix base is in the appendix): `crates/tools/editor-core/src/source.rs`, `crates/apps/studio/src/app/shared_refs.rs`, `crates/apps/cmd/src/bitmap.rs`, `crates/apps/h2-tools/src/sound.rs`, `crates/extensions/game-core/src/pad_speaker.rs`, `crates/formats/tags/src/repo/extract.rs`, the viewers, `h2 live assets extract`. |

Campaign levels repeat 94 to 98% of their raw between the two asset variants (1.57 GiB over ten levels) and 634 MiB among the ten Halo 1 levels ([note](notes/shared-map.md)). Campaign raw goes to the appendix only for what fits in the 345 MiB the absolute limit leaves above `shared.map`.

## Slices

| # | Slice | Acceptance |
|---|---|---|
| 0 | **Evidence.** Every reader of a shared slot (`h2 disasm`); the header fields the copy and validator read for the shared type and the shared row of the slot table; tag memory room in a 16-player game on the largest disc and Map Pack maps (needs an agent API method reporting the tag arena cursors and pool low mark). | A dated entry in [notes/shared-map.md](notes/shared-map.md) for each; the third either raises `max_metadata_size` for multiplayer with evidence or names the maps with no Halo 1 view. |
| 1 | **The appendix.** The pack's raw in `halo1_shared.raw`; the VFS view; the limit and capacity growth; slot 0 dropped on change; the tools' rule. | `vfs` synthetic: disc bytes below the disc's length, zeros in the gap, appendix above the base, a header that passes `Map::validate_checksum`, the disc's file when no pack is installed. `cache_slots.rs` (`#[ignore]`): slot 0 fills with the grown file, an appendix read returns its bytes, menu and multiplayer maps still validate. Disc: every raw pointer of an appendix image is in range and every sound and bitmap reads back equal to the current build's. |
| 2 | **The session.** The view in the advertised `MapId`; a guest builds or is refused by name; the host bundle lists the appendix ([dedicated-host-build.md](../../live/live-server/dedicated-host/dedicated-host-build.md)). | `live-hle` and `content` synthetic; `host-data` tests. |
| 3 | **Editor.** Open and save an appendix image; shared references counted into the appendix. | `editor-core` and `studio` tests on synthetic maps with appendix pointers. |
| 4 | **Campaign.** Campaign raw repeated across levels moved to the appendix where it fits. | Disc: a note entry with the installed size before and after. |

Interfaces: `content::Manifest` (a variant is a file or a base with patches), `vfs` (the shared view), `engine::points::CACHE_TYPE_LIMIT` and the slot table, and one `map::RawPointer` function saying whether a shared offset is in the appendix.

## Rules and limits

- A map's Halo 2 view is never rewritten; a retail map with no layer is the disc's bytes.
- The disc's `shared.map` is never written; the appendix is a file of ours beside it in the data root.
- Appendix offsets are part of every image that uses them; a converter change that moves them rebuilds every image, under the import stamp.
- The served size of `shared.map` is at most 520 MiB: 340 MiB of appendix above the base.
- A map whose Halo 1 view does not fit in tag memory has no Halo 1 view, and the options row says so; nothing is trimmed quietly.
- No game data in the repo: the pack and appendix are built from the user's discs into the data root.

## Not verified

- A grown `shared.map` copied to slot 0 and read from the appendix in a running game.
- That the route function is the only reader of shared raw, that the copy takes the declared length, and that the shared row grows as the campaign row does (slice 0).
- A multiplayer map's tag memory past the retail bound with 16 players.
- Two peers building the same appendix bytes from the same discs on different machines.

## Related

[asset-store.md](../../tools/h1/asset-store.md) (the layer), [multiplayer.md](../../tools/h1/multiplayer/multiplayer.md), [campaign.md](../../tools/h1/campaign/campaign.md), [hud.md](hud.md), [health.md](health.md), [map-format.md](../../formats/map/map-format.md), [map-builder.md](../../formats/map/map-builder.md), [maps.md](../../formats/content/maps.md), [cache-slots.md](../../runtime/cache-slots.md), [notes/shared-map.md](notes/shared-map.md).

## What's left

| Item | State | Where |
|---|---|---|
| Slice 0 evidence (shared-slot readers, header fields, 16-player tag memory) | not started | "Slices" |
| Appendix, VFS view, limit and slot growth | not built | `crates/runtime/vfs`, `crates/extensions/game-core/src/campaign_cache.rs` |
| Session, host bundle and editor support for appendix images | not built | slices 2 and 3 |
| Campaign raw moved to the appendix | not built | slice 4 |
