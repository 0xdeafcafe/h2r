| `sky-weather` | tools | One picked weather, or plain words such as "raining at dusk", as the changes to a sky document that set its clouds, sun, sky light, fog, wind, rain, snow, lightning, sound and hour together, and the weather a document has | [sky-weather.md](apps/studio/sky-weather.md) |  |
# Architecture

Goal: Halo 2 (original Xbox, title `4D530064`) running natively, ending up as
well-structured, mostly safe Rust. The game disc is supplied by the user at
build time and nothing derived from it is committed.

## Overview

The offline path turns the disc into a game image and a map store. The
runtime loads both, runs the guest code under the Rust runtime and replaces
parts of it with Rust. Tools and Live reach a running game through its
agent API and Live's client HLE.

```mermaid
flowchart LR
  subgraph Offline["Offline: your disc, at build time"]
    XBE["disc XBE"] --> Lifter["lifter<br/>crates/recompiler"]
    Lifter --> Shards["C11 shards"]
    Shards --> Clang["clang"]
    Lifter --> Clif["Cranelift"]
    Clang --> Image["game image<br/>h2 build"]
    Clif --> Image
    DiscMaps["disc maps"] --> Store["map store<br/>crates/content"]
    H1ISO["halo1.iso"] --> H1["Halo 1 conversion<br/>h2 import halo1"]
    H1 --> Store
  end

  subgraph Runtime["Runtime: h2 play, h2 serve"]
    App["shell and window<br/>crates/apps/app"] --> RT["Rust runtime<br/>kernel, XAPI, input"]
    RT <--> Guest["guest code<br/>from the image"]
    RT --> D3D["D3D on wgpu, Metal"]
    RT --> DS["DSound on cpal"]
    Guest <--> Rewrites["Rust rewrites<br/>engine, sim-bridge"]
    Rewrites --> Native["native GPU renderer<br/>native-render"]
    Native --> D3D
    Rules["rules engine"] --> Rewrites
    Forge["Forge"] --> Rules
    Theater["Theater<br/>.h2film"] --> Rewrites
    Agent["agent API<br/>socket"]
  end

  subgraph Tools["Tools"]
    HAgent["h2 agent<br/>and tests"]
    Studio["Studio<br/>h2studio"]
    Lab["h2 lab<br/>driving Mac"]
    LabHost["lab host<br/>second Mac"]
  end

  subgraph Online["Online: Xbox Live replacement"]
    LiveHLE["Live client HLE<br/>live-hle"]
    Local["local server<br/>live-server"]
    CF["Cloudflare Workers<br/>live-worker"]
    Hosts["dedicated hosts<br/>h2host"]
    Site["h2 live web app"]
  end

  Image --> Guest
  Store --> RT
  HAgent <--> Agent
  Studio <--> Agent
  Lab -- "TLS" --> LabHost
  LabHost -- "runs h2 play" --> App
  LabHost -- "relays agent calls" --> Agent
  RT --> LiveHLE
  LiveHLE <--> Local
  LiveHLE <--> CF
  Hosts <--> CF
  Hosts --> Guest
  Site <--> CF
  Site <--> Local
  Studio --> Store
```

Each box has a page: [LIFTER.md](recompiler/README.md),
[BOOT.md](runtime/boot.md), [native-renderer.md](engine/native-render/native-renderer.md),
[rules-engine.md](formats/rules/rules-engine.md), [forge.md](extensions/forge/forge.md),
[theater-design.md](live/theater-state/theater-design.md), [agent-api.md](extensions/agent/agent-api.md),
[lab.md](apps/cli/lab.md), [editor.md](apps/studio/editor.md) and
[live.md](live/live.md).

## Targets

- **macOS on arm64 and x86-64, rendering through Metal.** The first target.
- **Apple TV and iPhone/iPad.** tvOS and iOS share the Mac's arm64 and Metal
  path; the UIKit hosts are in `ship/platform/tvos` and `ship/platform/ios`
  ([tvos.md](apps/h2host/tvos.md), [ios.md](apps/h2host/ios.md)).
- **Windows and Xbox in Developer Mode** (x86-64 and DX12). The runtime and
  the generated module cross-compile for Windows from a Mac
  ([windows.md](apps/app/windows.md)); the Xbox app is in
  [xbox.md](apps/uwp-host/xbox.md). Personal, sideloaded use only.
- **Linux x86-64** for the dedicated host ([linux.md](apps/app/linux.md)).
- **Rendering goes through wgpu,** which covers Metal, Vulkan and DX12 with
  one renderer.

The recompiled code is portable C11, so arm64 and x86-64 builds take the
same path. Nothing relies on running the original x86 directly. Platform
code (window, input, audio, file access) lives in its own layer, so a port
swaps that layer.

## The pipeline

The lifter turns functions in the retail XBE into a backend-independent IR.
In `crates/runtime/recomp/src/tier.rs`, the default desktop launch selects
a current clang module when available. Otherwise it starts on a Cranelift
module while clang builds the optimised module from generated C11. The next
launch selects the matching optimised module. The generator reads the
user's disc, and the Rust runtime loads either module through the same
ABI. See [LIFTER.md](recompiler/README.md), [build caches](recompiler/emit/build-cache.md)
and [the fast tier](recompiler/clif/cranelift-tier.md).

Rust subsystems take over at named boundaries. Every guest
function address goes through a dispatch table, and a Rust function can
register itself as the override for an address, so the game runs at every
step and a replacement can be backed out. Overrides are Rust features with
hooks and switches ([feature-engine.md](hooking/hooks/feature-engine.md)); the
rewritten engine functions and their differential tests against the
original guest code are in [engine/README.md](engine/engine/README.md). Booting and
running is in [BOOT.md](runtime/boot.md).

Statically linked SDK libraries (D3D, DSOUND, XONLINE, XNET, BINK, ...) are
not recompiled. Their functions are found by signature and replaced at the
dispatch table with native Rust implementations: D3D on wgpu
([d3d.md](graphics/d3d.md)), DSound on cpal ([dsound.md](platform/dsound/dsound.md)),
Bink by a high-level player ([bink-hle.md](platform/bink-hle/bink-hle.md)), and Xbox Live
by client HLE over our own service ([live.md](live/live.md)).

What is rewritten first is what editing and modding touch: tag and cache-file
loading as a typed data model ([map-format.md](formats/map/map-format.md)),
then the renderer above the D3D layer ([native-renderer.md](engine/native-render/native-renderer.md)),
then objects, game state and the HaloScript runtime, and physics and AI
last, because their floating-point behaviour needs the most care
([sim-rewrite.md](engine/sim-rewrite.md)). Where each part stands is on its
own page.

## Crates

Every directory in `crates/` is one row. The table is generated:
`cargo xtask crate-table` writes it from each crate's `Cargo.toml`
(`description`, and `status` and `doc` under `[package.metadata.h2]`)
and its domain, so a new crate brings its own row; edit the manifest and
run the script, not the table. The domains, what each may depend on, and
the workspace checks are in
[dev/crate-structure.md](dev/crate-structure.md).

<!-- crate-table:begin (generated by `cargo xtask crate-table` from the Cargo.toml descriptions; do not edit) -->
| crate | domain | purpose | docs | status |
|---|---|---|---|---|
| `asf` | formats | ASF demuxer for the retail sound permutations ([wma.md](platform/wma/wma.md)) † | [wma.md](platform/wma/wma.md) | done |
| `campaign-cards` | formats | Build campaign pictures and multiplayer slots into mainmenu.map |  |  |
| `content` | formats | Map packages: the manifest, MapId, PPF/IPS/BPS patch readers and the resolver that turns a package into the bytes of maps\<name>.map (docs/formats/content/maps.md) | [maps.md](formats/content/maps.md) | foundation built |
| `content-hash` | formats | SHA-256 digests as lowercase hex (Sha256, Hasher), the form every manifest, MapId and tag-repo entry uses | [maps.md](formats/content/maps.md) |  |
| `dev-texture` | formats | Forge block-out dev textures: code-drawn family grid tiles, a 5 by 7 font atlas and the face label layout | [forge-blockout.md](extensions/forge/forge-blockout.md) | in progress |
| `firefight` | formats | Portable Firefight definitions and admission rules |  |  |
| `font` | formats | Halo 2 packed bitmap font parser and CPU text rasteriser | [fonts.md](formats/font/fonts.md) | done |
| `forge-doc` | formats | Forge documents: portable map edits, bounded canonical JSON and the host edit log |  |  |
| `forge-shapes` | formats | Block-out pieces: a piece's definition, its canonical name and the generators that turn it into a closed shell and convex hulls, the same bits on every machine | [forge-blockout.md](extensions/forge/forge-blockout.md) | in progress |
| `game-markers` | formats | Game type markers: the shapes Forge and Studio draw for spawns, goals, areas, teleporters, item spawns, volumes and script labels, and the area a hill or a site covers | [gametype-markers.md](formats/game-markers/gametype-markers.md) | in progress |
| `host-dirs` | formats | The per-user data, cache and config directories under each host's convention (docs/runtime/vfs/storage.md) | [storage.md](runtime/vfs/storage.md) |  |
| `host-log` | formats | Canonical hash-chained command entries for Forge and Firefight |  |  |
| `hostfs` | formats | The file system the data root lives on: std::fs natively, an in-memory one in the browser (docs/formats/hostfs/hostfs.md) | [hostfs.md](formats/hostfs/hostfs.md) |  |
| `hs` | formats | HaloScript scenario tables, builtin catalogue, typed expression API, and a native VM | [haloscript.md](formats/hs/haloscript.md), [hs_vm.md](formats/hs/hs_vm.md) | decoding done, VM checks supported campaign script executions against the guest |
| `jma` | formats | JMA, the Halo animation source text: per-frame node transforms, and a camera's frames as trak control points | [camera-tracks.md](apps/studio/camera-tracks.md) |  |
| `key-curves` | formats | Keys on a value over time and the curve between them: stepped, linear, smooth, eased and free handles, evaluated at any time, with the edits a curve editor makes | [key-curves.md](formats/key-curves/key-curves.md) | in progress |
| `level-packs` | formats | The per-level files our bakes write: the .h2lm lightmap bundle, the texture and water packs and the relight pages | [gpu-lightmaps.md](engine/native-render/lighting/gpu-lightmaps.md), [materials.md](games/h3/materials.md) |  |
| `level-store` | formats | Shared level entries, tag variants, pictures and revisions for imported levels | [asset-store.md](games/h1/asset-store.md) |  |
| `map` | formats | Reader for retail cache v8 `.map` files, with no game data ([map-format.md](formats/map/map-format.md)) † | [map-format.md](formats/map/map-format.md) | done |
| `mappack-layout` | formats | The Multiplayer Map Pack disc's layout: its content packages and the package each map becomes (docs/formats/content/map-pack.md) | [map-pack.md](formats/content/map-pack.md) |  |
| `mopp` | formats | Havok MOPP code for Halo 2 structure BSPs: the engine's interpreter semantics as a query model, and an offline compiler over collision surfaces | [mopp.md](formats/mopp/mopp.md) | done |
| `movies` | formats | Manifest, hashing and naming for optional Bink-to-MP4 conversion with the user's ffmpeg ([movies.md](formats/movies/movies.md)) † | [movies.md](formats/movies/movies.md) | done |
| `pathfind` | formats | Halo 2 AI pathfinding data: decode retail sbsp pathfinding, generate it from a structure BSP's collision geometry, compare, and emit map::build blocks | [pathfinding.md](formats/tags/pathfinding.md) | in progress |
| `pogo` | formats | The Pogo Stick's looks, rig and placed weapon tags, shared by the kit and the game |  |  |
| `rules` | formats | Scripted game types: the rules language, verified IR, capabilities and VM |  |  |
| `settings` | formats | Our host settings as a schema: definitions, one store, atomic handles, one writer for settings.toml | [feature-engine.md](hooking/hooks/feature-engine.md) | done |
| `shader-program` | formats | A compiled shader of our own as plain data: its WGSL, pictures, values and look, and the object block it reads, shared by the editor that writes one and the renderer that draws it | [shader-program.md](formats/shader-program/shader-program.md) | in progress |
| `shaders` | formats | Xbox (NV2A) vertex microcode and register-combiner translation to WGSL | [shaders.md](formats/shaders/shaders.md) | done |
| `surface-materials` | formats | What a surface material's name comes to: the starter picks, the list of the disc's own ground and cliffs, and a repeating square of one read from its level | [ground.md](apps/studio/ground.md), [blockout.md](apps/studio/blockout.md) | in progress |
| `tag-defs-data` | formats | The checked-in tag definition files, which binaries install into `tags` at startup | [tag-definitions.md](formats/tags/tag-definitions.md) | done |
| `tag-names` | formats | Developer comparison of retail plugin layouts against the checked-in tag definitions |  |  |
| `tag-repo-build` | formats | *(no description)* † |  |  |
| `tag-writers` | formats | Shared map writers for sound gestalts, locale tables, stored skies and placed collision |  |  |
| `tags` | formats | Reviewed tag definitions, fixed-record codecs and owned domain types, including sound ([sound.md](formats/tags/sound.md)), localized text ([localization.md](formats/tags/localization.md)) and the effects family ([effects.md](formats/tags/effects.md)) † | [sound.md](formats/tags/sound.md), [localization.md](formats/tags/localization.md), [effects.md](formats/tags/effects.md) | done |
| `tags-material` | formats | Materials resolved from `shad` tags into ordered, ready-to-draw passes | [shader-instances.md](formats/tags/shader-instances.md) | done |
| `ui-raster` | formats | The software canvas the UI preview draws on: fills, blending, bitmap images, text runs and the dialog backdrop's blur | [ui-screens.md](extensions/game/ui-screens.md) | done |
| `variants` | formats | Halo 2 game variants: the 0x130-byte record, the settings schema, saved-variant files and the editor panel (docs/formats/variants/variants.md) | [variants.md](formats/variants/variants.md) | in progress |
| `vista-mcc-map` | formats | Halo 2 Vista and MCC cache containers: Vista (cache v8) and The Master Chief Collection (cache v13), reader, checksum and compression (docs/formats/map/vista-mcc-container.md) | [vista-mcc-container.md](formats/map/vista-mcc-container.md) |  |
| `vista-mcc-tags` | formats | Halo 2 Vista and MCC tag layouts as an edit table over the Xbox layouts, and element conversion either way (docs/formats/tags/vista-mcc-layouts.md) | [vista-mcc-layouts.md](formats/tags/vista-mcc-layouts.md) |  |
| `vr-grip` | formats | The VR grip document (the `vr-grip` content item) and the vr.grip calls' wire types | [vr-head-look.md](extensions/game/vr-head-look.md), [agent-api-input.md](extensions/agent/agent-api-input.md) |  |
| `water-shore` | formats | The shore of a body of water, measured from the ground under it: how deep it is, where its foam lies and where it fades to clear, as the one picture Halo 3's water shader reads | [water.md](engine/native-render/water.md) | in progress |
| `xbe` | formats | Parses the XBE: header, certificate, sections, libraries, kernel thunks † |  | done |
| `xenos-ucode` | formats | *(no description)* † |  |  |
| `xiso` | formats | Reads the XDVDFS game partition (plain XISO or full Redump image) † |  | done |
| `xma` | formats | *(no description)* † |  |  |
| `zstd-any` | formats | The zstd crate's calls our formats use: the C library natively, pure Rust in the browser (docs/formats/zstd-any/zstd-any.md) | [zstd-any.md](formats/zstd-any/zstd-any.md) |  |
| `analyze` | recompiler | Disassembly (iced-x86), function discovery, coverage report, per-function CFG export † |  | done |
| `clif` | recompiler | The Cranelift fast tier: planned IR straight to host objects (docs/recompiler/clif/cranelift-tier.md) | [cranelift-tier.md](recompiler/clif/cranelift-tier.md) |  |
| `emit` | recompiler | IR to C11 against the runtime ABI (`h2abi.h`), sharded; clang build glue (output under `target/`, never committed) † |  | done |
| `hostfault` | recompiler | The process-wide host fault handler: regions with in-handler callbacks, and fixup tables that send a faulting access to its slow path |  |  |
| `ir` | recompiler | Backend-independent semantic IR for lifted code, with a reference interpreter † |  | done for integer, x87, SSE1 and MMX |
| `lift` | recompiler | Lowers decoded x86 to the IR, per instruction and per CFG function ([LIFTER.md](recompiler/README.md)) † | [LIFTER.md](recompiler/README.md) | done for integer, x87, SSE1 and MMX |
| `locate` | recompiler | Where every memory operand of the lifted image can point: a value-set analysis per function over the IR |  |  |
| `lowering` | recompiler | The lowering decisions every code generator shares: guest memory in place and direct calls, as one description each backend translates (docs/recompiler/lowering/lowering.md) | [lowering.md](recompiler/lowering/lowering.md) |  |
| `opt` | recompiler | IR-to-IR optimisation passes between lifting and emission † |  | done |
| `oracle` (bin `oracle-fixtures`) | recompiler | Independent x86-32 instruction oracle for synthetic differential fixtures | [oracle.md](recompiler/oracle/oracle.md) | done |
| `simd` | recompiler | Bit-exact, MXCSR-exact reference semantics for the Pentium III's SSE1 floating point | [simd.md](recompiler/simd/simd.md) | done |
| `sse-oracle` (bin `sse-oracle`) | recompiler | SSE1/MMX results from x86-64 hardware under Rosetta 2 ([sse-oracle.md](recompiler/sse-oracle/sse-oracle.md)) † | [sse-oracle.md](recompiler/sse-oracle/sse-oracle.md) | done |
| `symbols` | recompiler | Identify statically linked Xbox SDK library functions in an XBE using OOVPA signatures | [xdk-libraries.md](recompiler/symbols/xdk-libraries.md) | done |
| `wasmgen` | recompiler | The WebAssembly tier: planned IR to one wasm module per image, built in the visitor's browser (docs/recompiler/wasmgen/wasm-tier.md) | [wasm-tier.md](recompiler/wasmgen/wasm-tier.md) |  |
| `wasmgen-abi` | recompiler | The import, memory and section contract between wasmgen's modules and the browser runtime (docs/recompiler/wasmgen/wasm-tier.md) | [wasm-tier.md](recompiler/wasmgen/wasm-tier.md) |  |
| `x87` | recompiler | Exact software x87 (ext80) helpers that lifted x87 code calls ([FLOAT-ABI.md](recompiler/x87/float-abi.md)) † | [FLOAT-ABI.md](recompiler/x87/float-abi.md) | done |
| `background` | runtime | Background work in the game process: named threads below the game's own priority, and the worker cap for background jobs (docs/runtime/background/background-work.md) | [background-work.md](runtime/background/background-work.md) |  |
| `callback-tests` | runtime | Retail call, return and memory comparisons for native callback packages |  |  |
| `guest-callback` | runtime | Checked guest memory, stack operations and CPU flags for native callbacks |  |  |
| `kernel` | runtime | Xbox kernel HLE: threads, scheduling on a logical clock, sync, memory, files ([kernel-imports.md](runtime/kernel/kernel-imports.md), [kernel README](../crates/runtime/kernel/README.md)) † | [kernel-imports.md](runtime/kernel/kernel-imports.md), [kernel README](../crates/runtime/kernel/README.md) | in progress: covers the boot to the menu and the first level |
| `lifted` | runtime | The lifted original on the IR interpreter: the oracle for port differential tests (docs/runtime/lifted/shadow-exec.md) | [shadow-exec.md](runtime/lifted/shadow-exec.md) |  |
| `logging` | runtime | Structured logging: tracing with H2_LOG levels, a bounded ring for the agent API, an optional JSON lines file (docs/runtime/logging/logging.md) | [logging.md](runtime/logging/logging.md) |  |
| `mem-watch` | runtime | Process footprint history, memory limits, diagnostic reports and the memory flight recorder |  |  |
| `recomp` | runtime | Build and load: the XBE lifted, emitted and compiled into one host module, its build stamp, the module loaded with the boot bridge, and the interpreter for what the module leaves out (docs/runtime/boot.md) | [boot.md](runtime/boot.md) |  |
| `runtime` | runtime | Guest memory, CPU state, dispatch/override table and the runner that drives generated code ([runtime README](../crates/runtime/runtime/README.md)) † | [runtime README](../crates/runtime/runtime/README.md) | done |
| `runtime-test-probe` | runtime | Native C fixtures and declarations for runtime's integration tests |  |  |
| `snapshot` | runtime | Machine snapshots: the versioned container, compressed guest RAM pages and the snapshot store (docs/runtime/snapshot/snapshots.md) | [snapshots.md](runtime/snapshot/snapshots.md) |  |
| `timeline` | runtime | Near-zero-cost timeline events (Chrome/Perfetto trace JSON) and a frame counter | [profiling.md](tools/perf/profiling.md) | done |
| `vfs` | runtime | Xbox object-manager storage, independent of guest memory ([storage.md](runtime/vfs/storage.md)) † | [storage.md](runtime/vfs/storage.md) | done |
| `assets` | platform | Glue from decoded game tags (bitmaps first) to gfx texture decoding | [bitmaps.md](platform/assets/bitmaps.md) | done |
| `audio` | platform | DirectSound-level audio model, Xbox ADPCM decoder and software mixer for h2recomp | [audio.md](platform/audio/audio.md) | done |
| `bink-hle` | platform | High-level replacement for the statically linked Bink player ([bink-hle.md](platform/bink-hle/bink-hle.md)) † | [bink-hle.md](platform/bink-hle/bink-hle.md) | Plays the disc's `.bik` movies, decoded in Rust a frame at a time (`infinitier_bik_decoder`, GPL-3.0-or-later, so binaries built with it are GPL-3.0-or-later), with audio through the game mixer, on the native hosts and in the browser; or skips them at the movie wrapper. Transcodes from `h2 movies` play a movie the disc lacks on the native hosts. |
| `body-camera` | platform | *(no description)* † |  |  |
| `canvas-fit` | platform | The one widescreen rule: the lens and the uniform fit of the guest's 640x480 canvas on a window of any shape (docs/engine/native-render/post/high-resolution.md) | [high-resolution.md](engine/native-render/post/high-resolution.md) | in progress |
| `dsound` | platform | Guest-facing DirectSound replacement for h2recomp: guest memory in, crates/platform/audio out | [dsound.md](platform/dsound/dsound.md) | done |
| `frame-types` | platform | The frame types the Direct3D device and FrameScene share: the carried part by slot, the render camera, the view and instance keys; plain data (docs/engine/frame-scene/frame-scene.md) | [frame-scene.md](engine/frame-scene/frame-scene.md) |  |
| `gfx` | platform | The wgpu layer under the native renderer: retail texture decoding, pass state, pipelines, upload rings, presenter | [graphics.md](platform/gfx/graphics.md) | done, foundation only |
| `host-shell` | platform | What the host desktop or browser offers an app, behind one typed interface: notifications, progress, files, the clipboard, the keyboard's words, the machine (docs/platform/host-shell/host-shell.md) | [host-shell.md](platform/host-shell/host-shell.md) |  |
| `hot-render` | platform | Hot iteration on the host renderer: WGSL overrides of translated programs from a watched directory, tunable parameters and toggles (docs/platform/hot-render/hot-iteration.md) | [hot-iteration.md](platform/hot-render/hot-iteration.md) |  |
| `input` | platform | Xbox gamepad model (XINPUT_GAMEPAD), 4-port device model and host backends for h2recomp | [input.md](platform/input/input.md) | done, foundation only |
| `input-hands` | platform | The headset's hands for h2recomp: the controller poses, hand aim, admission, commands, gestures, the headset pad backend (docs/platform/input/input.md) | [input.md](platform/input/input.md) |  |
| `material-look` | platform | Per-material look dials as data a content package's material-look item sets (docs/engine/native-render/material-look.md) | [material-look.md](engine/native-render/material-look.md) |  |
| `paired-link` | platform | A connection between two machines of one person that were paired: TLS 1.3 with a pinned raw key on one end, a keyed answer to a fresh challenge from the other (docs/platform/paired-link/paired-link.md) | [paired-link.md](platform/paired-link/paired-link.md) |  |
| `sky-clouds` | platform | A map's volumetric cloud layer, as its clds tag holds it (docs/engine/native-render/post/clouds.md) | [clouds.md](engine/native-render/post/clouds.md) |  |
| `sky-light` | platform | A map's atmosphere and sky-light dials as data a content package's sky-light item sets (docs/engine/native-render/lighting/dynamic-live-gi.md) | [dynamic-live-gi.md](engine/native-render/lighting/dynamic-live-gi.md) |  |
| `sound-clips` | platform | The one sound decoder: a snd! permutation to PCM, with a keyed clip cache and chunk streaming |  |  |
| `texture-pack` | platform | Local, disc-marked display textures |  |  |
| `video-file` | platform | Local SDR MP4 encoding and stereo mixing for rendered films | [mp4.md](platform/video-file/mp4.md) |  |
| `voice` | platform | The communicator under the title's own voice engine: microphone and headphone media objects over host capture and playback (docs/platform/voice/live-voice.md) | [live-voice.md](platform/voice/live-voice.md) |  |
| `voice-as` (bin `voice-as`) | platform | One person's recorded line in another person's voice, kNN-VC on Burn |  |  |
| `voice-f5` (bin `voice-f5`) | platform | Local F5-TTS v1 Base speech synthesis and voice adaptation |  |  |
| `vr-tuning` | platform | The VR session's tuning: the numbers that shape how VR feels and where its HUD stands, as data the content/vr package sets (docs/extensions/game/vr-head-look.md, "Tuning is content") | [vr-head-look.md](extensions/game/vr-head-look.md) |  |
| `weather-plates` | platform | How the sheets of a Halo 2 weather tag move in front of an eye (docs/apps/studio/weather.md) | [weather.md](apps/studio/weather.md) |  |
| `wma` | platform | Native WMAv2 decoder ([wma.md](platform/wma/wma.md)) † | [wma.md](platform/wma/wma.md) | done |
| `xapi` | platform | Guest XAPI service replacements for Halo 2 | [xapi.md](platform/xapi/xapi.md) | done |
| `xr-projection` | platform | Stereo projection policy and the development module ABI | [vr-head-look.md](extensions/game/vr-head-look.md) |  |
| `guest-layout` | hooking | Typed guest layouts: every Halo 2 structure offset and global address, written once; the guest-memory boundary, typed views and the named points (docs/hooking/guest-layout/guest-layout.md) | [guest-layout.md](hooking/guest-layout/guest-layout.md) |  |
| `hooks` | hooking | The feature registry: named points, ordered hook chains, conflicts at plan time, switches, a guest arena, and the frame and game bridges (docs/hooking/hooks/feature-engine.md) | [feature-engine.md](hooking/hooks/feature-engine.md) | in progress |
| `engine` | engine | Hand-written Rust replacements for Halo 2 engine functions, over guest memory | [engine/README.md](engine/engine/README.md) | in progress; the game installs the leaves through the `engine-leaves` feature (locale group on by default) |
| `frame-scene` | engine | FrameScene: the owned, typed snapshot of one rendered frame that the native renderer reads; no guest addresses, no GPU (docs/engine/frame-scene/frame-scene.md) | [frame-scene.md](engine/frame-scene/frame-scene.md) |  |
| `game-registry` | engine | The games the engine hosts and each one's answer to every capability (docs/dev/game-capabilities.md) | [game-capabilities.md](dev/game-capabilities.md) | in progress |
| `hud-kit-core` | engine | The HUD kit's shared core: the element model, the templates and their resolution from a map, the compiler to nhdt widget records and the HUDs of ours, for the offline preview and the game's runtime alike (docs/tools/hud-kit/hud-kit.md) | [hud-kit.md](tools/hud-kit/hud-kit.md) | in progress |
| `level-frame` | engine | The level frame builder with no guest: fills a FrameScene and its FrameOps from a map document's typed data and draws them through native_render::Renderer, in the game's pass order (docs/engine/native-render/notes/2026-12-07-level-frame-spike.md) | [2026-12-07-level-frame-spike.md](engine/native-render/notes/2026-12-07-level-frame-spike.md) |  |
| `level-geo` | engine | Level geometry with no guest and no GPU: typed 32-bit ids, the retail limits and the widened render sections a structure holds (docs/engine/wide-geometry.md); the renderer and the sim crates both read it | [wide-geometry.md](engine/wide-geometry.md) |  |
| `level-light` | engine | Level lighting with no guest: the lightmap bundle pick and state hash, the sky and material look packages, Studio's bake progress and the map's sky tags put in force (docs/dev/crate-structure.md); the game and Studio both read it | [crate-structure.md](dev/crate-structure.md) |  |
| `native-render` (bin `air-view`) | engine | Native GPU renderer: the static world (structure BSP) loaded once from the map's tags, culled and drawn with indirect draws (docs/engine/native-render/native-renderer.md) | [native-renderer.md](engine/native-render/native-renderer.md) |  |
| `physics-bridge` | engine | Native physics callbacks and their guest entry points |  |  |
| `pool-sizes` | engine | What a running game can hold: one table of every pool's original and present size, and the memory the larger pools live in | [pool-sizes.md](engine/pool-sizes/pool-sizes.md) |  |
| `render-bridge` | engine | The guest side of the native renderer: the frame step, its stage hooks, the guest D3D entries and the frame wait (docs/engine/frame-scene/frame-scene.md) | [native-renderer.md](engine/native-render/native-renderer.md), [frame-scene.md](engine/frame-scene/frame-scene.md) | in progress |
| `scene-extract` | engine | Guest record readers and simulation frame extraction for FrameScene (docs/engine/frame-scene/frame-scene.md) | [frame-scene.md](engine/frame-scene/frame-scene.md) |  |
| `screen-bridge` | engine | Native screen and list callbacks and their guest entry points |  |  |
| `sim-ai` | engine | The AI of the native simulation: store kind 8, the Ai record store and the ports of the AI's functions (docs/engine/sim-ai/ai-port-plan.md) | [ai-port-plan.md](engine/sim-ai/ai-port-plan.md), [sim-rewrite.md](engine/sim-rewrite.md) | in progress |
| `sim-anim` | engine | Native animation sampling: decoded clips and the node-record sampler (docs/engine/sim-anim/anim-sampling.md) | [anim-sampling.md](engine/sim-anim/anim-sampling.md) |  |
| `sim-bridge` | engine | The guest side of the native simulation: adapters from hook entries to the sim crates, the installs under impl.sim.native and the tick driver (docs/engine/sim-rewrite.md) | [sim-rewrite.md](engine/sim-rewrite.md) | in progress |
| `sim-collision` | engine | The native collision world: BSPs decoded once, queries as single Rust calls (docs/engine/sim-collision/sim-rewrite-collision.md) | [sim-rewrite-collision.md](engine/sim-collision/sim-rewrite-collision.md) |  |
| `sim-collision-bridge` | engine | Guest ABI adapters, memory watches and write-back for the collision kernels | [collision-queries.md](engine/sim-collision/collision-queries.md) |  |
| `sim-core` | engine | Shared math, exact SSE-order lanes and float rules for the native simulation subsystems |  |  |
| `sim-effects` | engine | The effects phase of the native simulation: the effect walk, the damage, object and sound part arms and the renderer's part events | [effects-parts.md](engine/sim-effects/effects-parts.md), [sim-rewrite.md](engine/sim-rewrite.md), [wide-geometry.md](engine/wide-geometry.md), [decal-builder-port.md](engine/sim-effects/decal-builder-port.md) | in progress |
| `sim-game` | engine | The game state's small tick phases as systems over typed World stores (docs/engine/sim-world/sim-world.md) | [sim-world.md](engine/sim-world/sim-world.md), [sim-rewrite.md](engine/sim-rewrite.md) | in progress |
| `sim-havok` | engine | Ordered Havok simulation kernels over transient, Rust-owned data |  |  |
| `sim-net` | engine | Native network replication: retail's relevance, priority, rates and views as a sim-world slice, with NetTuning::RETAIL and an envelope that carries ticks, inputs and acknowledgements | [netcode-options.md](live/netcode-options.md) | in progress |
| `sim-objects` | engine | The object update in Rust: typed views over the object pool, the definition table and the object kernels (docs/engine/sim-objects/sim-rewrite-objects.md) | [sim-rewrite-objects.md](engine/sim-objects/sim-rewrite-objects.md) |  |
| `sim-players` | engine | The players pool, the players' globals and the first-person state of the native simulation, held by the World (docs/engine/sim-world/sim-world.md) | [sim-world.md](engine/sim-world/sim-world.md), [live-gamestate.md](retail/live-gamestate.md) | in progress |
| `sim-script` | engine | HaloScript threads and natives on the world's pools: the hs VM's state held as the world's scripts section, a runtime that updates it, and Rust bodies for engine builtins | [hs_vm.md](formats/hs/hs_vm.md), [sim-world.md](engine/sim-world/sim-world.md), [sim-rewrite.md](engine/sim-rewrite.md) | in progress |
| `sim-section` | engine | Simulation save section kinds, store contract, restore errors and canonical hash | [sim-world.md](engine/sim-world/sim-world.md) |  |
| `sim-sound` | engine | Sound source, scheduling and environment kernels for the native simulation | [sim-rewrite.md](engine/sim-rewrite.md), [sound-instances.md](engine/sim-sound/sound-instances.md), [dsound.md](platform/dsound/dsound.md) | in progress |
| `sim-state` | engine | Typed, read-only views of the simulation for theater, stats, Live and the agent API (docs/engine/sim-objects/sim-rewrite-objects.md section 8) | [sim-rewrite-objects.md](engine/sim-objects/sim-rewrite-objects.md) |  |
| `sim-tags` | engine | The simulation's typed tag store: Rust structs generated from the tag definitions, decoded once per map through a byte source and dropped by epoch or by a tag write (docs/engine/sim-tags/tag-store.md) | [tag-store.md](engine/sim-tags/tag-store.md) | in progress |
| `sim-world` | engine | The native simulation's World: salted slot pools, canonical save and restore, an incremental hash and the shared RNG stream | [sim-world.md](engine/sim-world/sim-world.md), [sim-rewrite.md](engine/sim-rewrite.md) | in progress |
| `ui-prim` | engine | UI primitives: a package's widget doc of base ops and data points, the one layout function, its lowering to overlay items and the native screen stack they draw through (docs/engine/ui-prim/ui-primitives.md) | [ui-primitives.md](engine/ui-prim/ui-primitives.md) | in progress |
| `actor-net` | live | Versioned actor presentation records and per-client scheduling for distributed games | [ai-networking.md](live/actor-net/ai-networking.md) |  |
| `bot-journey` | live | How a Clanker works a campaign level out for itself: what to try next from what the level offers a player (docs/live/bots/journey.md) | [journey.md](live/bots/journey.md) |  |
| `bots` | live | Multiplayer bots (Clankers): the brain that turns what a bot sees into controller input, and the phantom peers that play through the host simulation (docs/live/bots/bots.md) | [bots.md](live/bots/bots.md) |  |
| `cloud-saves` | live | Cloud saves on the Live service: merge an account's saved items into the local save storage at sign-in, and push changes as the game writes them (docs/live/cloud-saves/live-cloud-saves.md) | [live-cloud-saves.md](live/cloud-saves/live-cloud-saves.md) | in progress |
| `coop` | live | Co-op over Live, phase 0: the peer transport, the two-port pad schedule and the per-tick hash exchange (docs/live/coop/live-coop.md) | [live-coop.md](live/coop/live-coop.md) | in progress |
| `film` | live | Seekable Halo 2 engine films, presentation records and the local film library |  |  |
| `host-data` | live | The dedicated host's game data: build the owner's bundle from their disc, and fetch, verify and cache it on a host (docs/live/live-server/dedicated-host/dedicated-host.md, Game data bundle) | [dedicated-host.md](live/live-server/dedicated-host/dedicated-host.md) |  |
| `live-hle` | live | Opt-in Xbox Live public API HLE for Halo 2 retail 5849 | [live-boundary.md](retail/live-boundary.md) | in progress, opt-in |
| `live-net` | live | The network transport Live's clients run over, as a host service: ureq on the operating system's sockets natively, the page's fetch and WebSocket in the browser (docs/apps/web-runtime/wasm32-port.md, "Host services") | [wasm32-port.md](apps/web-runtime/wasm32-port.md) |  |
| `live-proto` | live | Wire types, signing and verification shared by the Xbox Live replacement's clients and server (docs/live/live-server/api/live-api.md, docs/live/live-security.md) | [live-api.md](live/live-server/api/live-api.md), [live-security.md](live/live-security.md) | in progress |
| `live-prune` (bin `live-prune`) | live | What deploy.sh deletes after a healthy deploy: old site blobs in R2 and old host image tags (docs/live/live-worker/live-worker-deploy.md, "Pruning") | [live-worker-deploy.md](live/live-worker/live-worker-deploy.md) |  |
| `live-server` (bin `h2-live-server`) | live | The Xbox Live replacement service: signed events on SQLite or Postgres behind axum (docs/live/live.md, docs/live/live-server/api/live-api.md) | [live.md](live/live.md), [live-api.md](live/live-server/api/live-api.md) | in progress |
| `live-telemetry` | live | Non-invasive Halo 2 guest-state telemetry and live ingest | [live-telemetry.md](live/live-telemetry/live-telemetry.md) | in progress |
| `live-worker` (cdylib `live_worker`) | live | The Live server as a Cloudflare Worker: live-server's routes over D1, R2 and Durable Objects (docs/live/live-worker/live-worker.md) | [live-worker.md](live/live-worker/live-worker.md) |  |
| `show-lan` | live | The show channel's LAN carrier: authenticated actor-channel datagrams between System Link peers (docs/formats/rules/rules-world-api.md, slice W11) | [rules-world-api.md](formats/rules/rules-world-api.md) |  |
| `sim-bench` | live | Sim mode's pure parts: match and batch files, bot tuning files, the paced clock and speed-up, the metrics tally and report, and the A/B comparison (docs/live/sim-bench/sim.md) | [sim.md](live/sim-bench/sim.md) |  |
| `superbounce` | live | Superbounce and forced-crouch spots found in a map's collision geometry (docs/live/superbounce/superbounce.md) | [superbounce.md](live/superbounce/superbounce.md) |  |
| `theater-state` | live | Theater from recorded state: the state track's capture from sim-state, and its playback into a FrameScene with no simulation running | [theater.md](live/theater-state/theater.md), [frame-scene.md](engine/frame-scene/frame-scene.md) | in progress |
| `agent` | extensions | The agent API server: a Unix socket in the game process, answered at tick boundaries (docs/extensions/agent/agent-api.md) | [agent-api.md](extensions/agent/agent-api.md) |  |
| `agent-proto` | extensions | The agent API's wire types: JSON-RPC 2.0 over a Unix socket, one JSON object per line (docs/extensions/agent/agent-api.md) | [agent-api.md](extensions/agent/agent-api.md) |  |
| `agent-proto-render` | extensions | The agent API's render.* and profile.gpu wire types and method names, apart from agent-proto so a new render method rebuilds only what speaks it (docs/extensions/agent/agent-api.md) | [agent-api.md](extensions/agent/agent-api.md), [agent-api-render.md](extensions/agent/agent-api-render.md) |  |
| `agent-proto-vr` | extensions | The agent API's vr.* wire types and method names, apart from agent-proto so a new VR method rebuilds only what speaks it (docs/extensions/agent/agent-api.md) | [agent-api.md](extensions/agent/agent-api.md), [vr-head-look.md](extensions/game/vr-head-look.md) |  |
| `debug-menu` | extensions | Our in-game debug menu: a tree of rows over the agent API's registries, its navigation, touchpad and pad input, and the lines the host overlay draws (docs/extensions/debug-menu/debug-menu.md) | [debug-menu.md](extensions/debug-menu/debug-menu.md) |  |
| `forge` | extensions | Local in-game Forge editing session and Objects tool |  |  |
| `game` | extensions | Our additions to the game: menus and settings screens, skulls, variants, the campaign picker, gameplay hooks and the glue to the platform crates (docs/formats/settings/settings-menu.md) | [settings-menu.md](formats/settings/settings-menu.md) |  |
| `game-core` | extensions | The core of our additions to the game: menus and settings screens, skulls, variants, the campaign picker, settings, lobbies and the glue to the platform crates, below the leaf crates (docs/formats/settings/settings-menu.md) | [settings-menu.md](formats/settings/settings-menu.md) |  |
| `game-forge` | extensions | The Forge's side of our additions to the game: the monitor's controls, glue, HUD and readout, the Forge map and screens, and the monitor's model, above game-rules and below game (docs/extensions/forge/forge-map-variants.md) | [forge-map-variants.md](extensions/forge/forge-map-variants.md) |  |
| `game-render` | extensions | The render side of our additions to the game: the glue from the guest's frame to the native renderer, the HUD and overlay draws, the loading screen, relighting, the VR grip and tuning packages and the debug views, above game-core and below game (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `game-rules` | extensions | The rules half of our additions to the game: the rules script runtime, the Firefight host, the actors' net replication and the objective HUD, above game-core and below game (docs/formats/rules/rules-engine.md) | [rules-engine.md](formats/rules/rules-engine.md) |  |
| `game-superbounce` | extensions | The Superbounce game type and the Pogo Stick in our additions to the game: the mode, its HUD, readout, guide, assist and verifier, the pogo's pose, camera, ride and sound, the practice bot and teabag, above game-core and below game (docs/live/superbounce/pogo-stick.md) | [pogo-stick.md](live/superbounce/pogo-stick.md) |  |
| `game-theater` | extensions | Theater's side of our additions to the game: the film recorder and player, the playback screens and HUD, and the Forge monitor's film, above game-forge and below game (docs/live/theater-state/theater.md) | [theater.md](live/theater-state/theater.md) |  |
| `game-vr` | extensions | The headset's side of our additions to the game: the head pose and eye stream, the hand aim, grip and interact hooks, the reticle's cast and the VR capture, above game-core and below game (docs/extensions/game/vr-head-look.md) | [vr-head-look.md](extensions/game/vr-head-look.md) |  |
| `hot-tags` | extensions | Live edits of the running game's tags in guest memory, by field path from the tag definitions, with a journal to list and revert them (docs/platform/hot-render/hot-iteration.md) | [hot-iteration.md](platform/hot-render/hot-iteration.md) |  |
| `level-air` | extensions | The weather of a level as the renderer draws it, from its sky document or its own weather tag, for the game, Studio's picture and the level-view process (docs/engine/native-render/post/weather.md) | [weather.md](engine/native-render/post/weather.md) |  |
| `level-imported` | extensions | The world of a level imported from another game as the renderer draws it: the materials its game's crate draws, the light, pictures and water its import wrote beside the map, for the game, Studio and the level-view process (docs/engine/native-render/world/imported-level.md) | [imported-level.md](engine/native-render/world/imported-level.md) |  |
| `level-mist` | extensions | The mists of a level's fog document as the renderer draws them, for the game, Studio's picture and the level-view process (docs/engine/native-render/post/mist.md) | [mist.md](engine/native-render/post/mist.md) |  |
| `level-objects` | extensions | A level's placed objects and its sky model drawn by the renderer with no game: the models read from the map, their programs, the plans and the stages, for the game, Studio and the level-view process (docs/engine/native-render/objects/native-objects-host.md) | [native-objects-host.md](engine/native-render/objects/native-objects-host.md) |  |
| `level-water` | extensions | A Halo 2 level's own water and the packages' placed water as the renderer draws them, with Halo 1, 2 and 3's styles, for the game and the level-view process (docs/engine/native-render/water.md) | [water.md](engine/native-render/water.md) |  |
| `lockstep` | extensions | Determinism harness: per-tick guest-RAM hashes, run traces and their comparison (docs/extensions/game/high-framerate.md) | [high-framerate.md](extensions/game/high-framerate.md) | done |
| `anim-edit` | tools | *(no description)* † |  |  |
| `asset-compile` | tools | Compiles a Studio vehicle document and model into Halo 2 tags | [vehicle.md](tools/asset-compile/vehicle.md) | in progress |
| `asset-flow` | tools | A new vehicle, weapon or skybox made step by step in Studio: the document that holds its concept, model, materials, marks, damage, effects and sounds, where each came from, and what is still missing before a game takes it | [new-asset-flow.md](apps/studio/new-asset-flow.md) | in progress |
| `bitmap-edit` | tools | The picture document, the brush engine and the canvas of h2studio: layers, masks, selections, painting on the flat picture or through a model's UVs, developing a picture from settings, resampling, PNG in and out and undo by shared tiles (docs/tools/bitmap-edit/picture-document.md) | [picture-document.md](tools/bitmap-edit/picture-document.md), [modeling.md](tools/mesh-edit/modeling.md) | in progress |
| `blockout-build` | tools | Block-out: the gauges read from a base map's tags, the blockout.yaml document, and its build to a brushed structure (render faces, materials, collision) for the content stage's fresh build | [blockout.md](apps/studio/blockout.md) | in progress |
| `building-chunks` | tools | New buildings from the game's own whole ones, file-free: a structure cut across where its section comes back, and its bays, storeys, wings and tops repeated, left out, mirrored or swapped (docs/apps/studio/building-tool.md) | [building-chunks.md](tools/building-chunks/building-chunks.md) | in progress |
| `building-kit` | tools | Studio's building tool, UI-free: a level's own geometry put together into modules with roles and measured joins, which modules close a join, and the floor plan a person draws (docs/apps/studio/building-tool.md) | [building-tool.md](apps/studio/building-tool.md), [building-pieces.md](tools/building-kit/building-pieces.md) | in progress |
| `building-rooms` | tools | A building put together from single pieces of a level round named rooms, file-free: its open edges, what fits one, filling them all, and whether it holds up (docs/apps/studio/building-tool.md) | [building-rooms.md](tools/building-rooms/building-rooms.md), [building-tool.md](apps/studio/building-tool.md) | in progress |
| `cine-edit` | tools | The cinematic document: camera points, shots, and a timeline of camera, actors, dialogue, sound, lights, effects, titles and events, evaluated at any time and compiled to a HaloScript cutscene | [cinematic-timeline.md](tools/cine-edit/cinematic-timeline.md), [cinematics.md](apps/studio/cinematics.md) | in progress |
| `code-edit` | tools | Text editing and language services for Studio code editors | [code-edit.md](tools/code-edit/code-edit.md) | in progress |
| `collision-build` | tools | Compiles convex polygons to a Halo 2 collision BSP (planes, 3D and 2D trees, leaves, surfaces, winged edges, vertices), opens coll BSPs as editable meshes, rebuilds their BSP physics slots, makes collision from render faces, and adds solids to a structure's level collision with its per-leaf block and MOPP (docs/tools/mesh-edit/modeling.md) | [modeling.md](tools/mesh-edit/modeling.md), [modeling-targets.md](tools/mesh-edit/modeling-targets.md) | in progress |
| `command-search` | tools | Rank names, initials and spelling corrections for the Studio command pane | [command-pane.md](apps/studio/command-pane.md) |  |
| `content-kit` (bin `content-gen`) | tools | The content kit: one tool that builds an item's content/<item>/ (parametric YAML sources, atlases, a kit.yaml manifest) into tags; the Pogo Stick, the Flood pod, the content stage and the Forge block-out pieces are its items | [content-stage.md](apps/studio/content-stage.md), [forge-blockout.md](extensions/forge/forge-blockout.md) | in progress |
| `editor-core` | tools | UI-free parts of h2studio shared by its tools: map sources, the snapshot undo stack, status messages, where game variants come from | [editor.md](apps/studio/editor.md) | in progress |
| `effect-edit` | tools | The effect documents of h2studio: an effe tag as events, items and curves on a timeline, with undo, copy and paste and templates, that writes back the same bytes when unchanged (docs/tools/effect-edit/effect-documents.md) | [effect-documents.md](tools/effect-edit/effect-documents.md), [effects.md](formats/tags/effects.md) | in progress |
| `face-desk` | tools | What the My face page decides: what each stretch of a face take comes from, which of it was guessed, when the person stopped talking, and the performance a line is given | [face-page.md](apps/studio/face-page.md) | in progress |
| `field-pictures` | tools | What a tag's numbers mean as a picture: which of a field's kinds it is by its type, unit and name, and the maths of the picture's handles (docs/apps/studio/field-pictures.md) | [field-pictures.md](apps/studio/field-pictures.md) | in progress |
| `field-shapes` | tools | What a tag's numbers look like over its model in ick: look limits as fans, an entry as a cone and a circle, offsets as arrows and bounds as a ball, the balls that change them, and which field is which shape (docs/apps/studio/field-shapes.md) | [field-shapes.md](apps/studio/field-shapes.md) | in progress |
| `film-desk` | tools | What a press on the short film pages does to a film, and how its shots and lines are laid out | [film-desk.md](tools/film-desk/film-desk.md) | in progress |
| `film-stage` | tools | One moment of a short film as plain data, and the sums on it that need no screen: camera and shake, reaching and looking, lights on a body, picking and where a dragged thing stands (docs/tools/film-stage/film-stage.md) | [film-stage.md](tools/film-stage/film-stage.md) |  |
| `firefight-kit` | tools | Offline Firefight map kit |  |  |
| `forge-build` | tools | Deterministic local Forge map materialisation over the user's Halo 2 maps |  |  |
| `forge-nav` | tools | Generate nav for a Forge map: the bots' nav mesh over the structure BSP with the map's solid objects merged in, the teleporters linked, and its problems (docs/extensions/forge/forge-design.md, F9) | [forge-nav.md](tools/forge-nav/forge-nav.md) | in progress |
| `game-errors` | tools | What a running game says is wrong, in plain words and one line for each complaint |  |  |
| `game-values` | tools | The game's own values in plain words: the areas of the globals and where each value is kept, what a jump, a fall and a shield come to, and the one list of what a level can hold on the original Xbox and in this game | [globals-editor.md](apps/studio/globals-editor.md) | in progress |
| `geometry-edit` | tools | The Modeling tool's targets and save: structure clusters, instanced geometry definitions and render-model sections opened as mesh-edit meshes, with undo, the op log, in-place and grown writes (docs/tools/mesh-edit/modeling.md) | [modeling.md](tools/mesh-edit/modeling.md), [modeling-targets.md](tools/mesh-edit/modeling-targets.md) | in progress |
| `ground-edit` | tools | Studio's ground: a height sheet cut into the game's live patches, with brushes, ramps, caves, clones, mirrors, slices, erosion, new ground from a seed, paint by hand and by rule, lakes and joins to mesh pieces, each one invertible operation, and adaptive triangles under a budget for drawing and collision | [ground.md](apps/studio/ground.md) | in progress |
| `heard` | tools | For ick's interface tests: what a press asked for, the actions, the calls of the agent API and of the editor's own methods, in order and with their values in words | [ui-hits.md](apps/studio/ui-hits.md) | in progress |
| `heard-macro` | tools | For ick's interface tests: an attribute on an impl block that tells the test which of its methods the interface called, and with what | [ui-hits.md](apps/studio/ui-hits.md) | in progress |
| `hopper-edit` | tools | The playlist (multiplayer_hopper.dat) editor's UI-free logic: the working copy, validation, presets, the variant picker's sources, undo and file handling | [editor.md](apps/studio/editor.md) | in progress |
| `hud-edit` | tools | The HUD editor's UI-free logic: a map's nhdt HUDs and their widgets, the engine's placement, a preview canvas, layout checks, edits with undo and the patched-map save (docs/tools/hud-edit/hud-editor.md) | [hud-editor.md](tools/hud-edit/hud-editor.md) |  |
| `hud-kit` | tools | HUD elements of ours drawn by Halo 2's own HUD: the element model, the compiler to nhdt widget records, the offline preview over the retail player HUD and its checks (docs/tools/hud-kit/hud-kit.md) | [hud-kit.md](tools/hud-kit/hud-kit.md) | in progress |
| `import-check` | tools | What a test of an importer over one map of a disc reports: every fault it met, judged against a checked-in list of known ones | [import-check.md](tools/import-check/import-check.md) |  |
| `join-pieces` | tools | What goes between two things that stand in a level, file-free: what a rough area on each side is joined to, the question a model is asked, its answer checked, and the solid faces it makes (docs/apps/studio/whole-levels.md, "Join") | [whole-levels.md](apps/studio/whole-levels.md) | in progress |
| `level-mood` | tools | The whole look of a level in one pick: twelve moods as light, sky, fog, weather, wind, water and picture, given to a level by a share, mixed two at a time, with rows that are left alone, and read from plain words | [level-mood.md](apps/studio/level-mood.md) |  |
| `level-palettes` | tools | Palettes for filling a level, file-free: everything the disc's maps place and the loose rocks and plants in their own geometry, sorted by what each is made of (docs/apps/studio/level-palettes.md) | [level-palettes.md](apps/studio/level-palettes.md) | in progress |
| `level-picture` | tools | One frame of an open level drawn by the renderer with no game: its stages, how it looks and what the picture lacks, for Studio, the level-view process and the browser (docs/apps/studio/level-view.md) | [level-view.md](apps/studio/level-view.md) |  |
| `level-read` | tools | The game's own levels off a disc, for the tools that build with them: each structure's faces, materials, rooms and doorways (docs/apps/studio/building-tool.md) | [building-tool.md](apps/studio/building-tool.md), [level-palettes.md](apps/studio/level-palettes.md) | in progress |
| `level-sources` | tools | Where the levels Studio can open come from: the registry seam each game crate registers its finder with (docs/dev/multi-game.md) | [multi-game.md](dev/multi-game.md) |  |
| `level-weather` | tools | A level's weather in Halo 2's own terms: which of the disc's rain, snow or blown specks a sky document becomes and how its numbers are scaled, and the dry places under a level's roofs as weather polyhedra | [weather.md](apps/studio/weather.md) | in progress |
| `light-bake` | tools | The light bake's core: the BVH, the GPU ray tracer with alpha tests, offline light transport, solve and cache (docs/engine/native-render/lighting/gpu-lightmaps.md) | [gpu-lightmaps.md](engine/native-render/lighting/gpu-lightmaps.md), [bake-cutouts.md](engine/native-render/lighting/bake-cutouts.md), [gpu-paths.md](engine/native-render/lighting/gpu-paths.md), [live-gi.md](engine/native-render/lighting/live-gi.md) | in progress |
| `mesh-edit` | tools | The modeling kernel of h2studio: a radial-edge mesh in index arenas, selection, MeshOp operations as values, import and stable export (docs/tools/mesh-edit/modeling.md) | [modeling.md](tools/mesh-edit/modeling.md) | in progress |
| `mesh-recipe` | tools | Editable solid recipes for Studio models, checked and painted from four views | [recipe.md](tools/mesh-recipe/recipe.md) | in progress |
| `mocap` | tools | Portable markerless motion capture and animation retargeting |  |  |
| `mocap-desk` | tools | What the motion capture page decides: when a recording starts and ends, its undo steps, and where the character stands over the person |  |  |
| `move-teach` | tools | The maths of moving and turning in ick's level: solid arrows and rings, the turn between two poses, the distance written on the way, and the keys that work right now (docs/apps/studio/editor-scenario.md) | [editor-scenario.md](apps/studio/editor-scenario.md) | in progress |
| `paced-work` | tools | Pieces of background work in order, and how fast they may go beside a person at work | [paced-work.md](tools/paced-work/paced-work.md) | in progress |
| `page-play` | tools | What Studio in the browser knows of the game that plays in its page: the presses, the calls and the answers | [web-play.md](apps/studio-web/web-play.md) | in progress |
| `path-array` | tools | The curve tool's maths: cubic bezier paths, an arc-length table, rotation-minimising frames and piece fitting into placements (docs/tools/path-array/studio-path-tool.md) | [studio-path-tool.md](tools/path-array/studio-path-tool.md) | in progress |
| `perf` | tools | Performance tooling: guest-aware sampling profiler, timeline capture, benchmark harness | [profiling.md](tools/perf/profiling.md) | done |
| `perf-cli` | tools | Command handling and reports for h2 profile and h2 bench | [profiling.md](tools/perf/profiling.md) | done |
| `perf-recording` | tools | A recording of the game's frames: read from the agent API's answers, a lab bench or a trace, what took the time in it, its hitches, and two side by side | [profiler.md](apps/studio/design/profiler.md) | in progress |
| `plan-gen` | tools | Sketch to terrain: plan.yaml (regions, paths and points with tips) and the deterministic generator that turns it into a candidate block-out document and a receipt of what each mark made | [blockout.md](apps/studio/blockout.md) | in progress |
| `play-changes` | tools | Which steps of a level were made during play, each a row with what it goes with | [play-changes.md](tools/play-changes/play-changes.md) | in progress |
| `play-check` | tools | Unattended level checks and reports over the game agent API |  |  |
| `reference-kit` | tools | The visual bible's reference cards: the card schema, its checks, the index revision, and a card joined with this machine's measures (docs/apps/studio/visual-bible.md) | [visual-bible.md](apps/studio/visual-bible.md) | in progress |
| `rules-steps` | tools | A game type's handler or function as steps, and the edits a step makes to the text |  |  |
| `scenario-core` | tools | A Halo 2 scenario as data: typed scnr placement blocks, undoable edits written as patched .map files, and the structure, markers and art a picture of it is made from |  |  |
| `scenario-edit` | tools | Sapien-style scenario placement editor: typed scnr placement blocks, undoable edits written as patched .map files, a UI-free session and an offscreen wgpu viewport | [scenario-editor.md](tools/scenario-edit/scenario-editor.md) | in progress |
| `script-names` | tools | Typed names and their definitions for the Studio script editors |  |  |
| `script-steps` | tools | A level script as steps, where its names are used, and what it waits for | [script-steps.md](tools/script-steps/script-steps.md) | in progress |
| `shader-edit` | tools | The shader documents of h2studio: a retail shader tag as named slots, curves and passes that writes back the same bytes, and shaders of our own as nodes compiled to WGSL (docs/tools/shader-edit/shader-documents.md) | [shader-documents.md](tools/shader-edit/shader-documents.md), [shader-instances.md](formats/tags/shader-instances.md) | in progress |
| `short-film` | tools | Portable short film documents, staging, camera and sound plans | [short-film.md](tools/short-film/short-film.md) | in progress |
| `sky-edit` | tools | Studio's sky: a panorama or layers of gradient, sun, moon, planets, ring, stars, clouds, distant ground, and pieces cut from the game's own skies, each number keyed over the day and each edit invertible; the light and the fog colour it gives the map, fog areas, rain, snow, lightning and wind, and which of it the game draws | [water-and-sky.md](apps/studio/water-and-sky.md) | in progress |
| `sky-weather` | tools | One picked weather, or plain words such as "raining at dusk", as the changes to a sky document that set its clouds, sun, sky light, fog, wind, rain, snow, lightning, sound and hour together, and the weather a document has | [sky-weather.md](apps/studio/sky-weather.md) |  |
| `skybox` | tools | 3D skies for Studio: the game's own sky models read as pieces, cut, named and listed; a sky document's pieces placed at an hour; and all of it built into a sky model the game draws (docs/apps/studio/design/skybox.md) | [skybox.md](apps/studio/design/skybox.md) | in progress |
| `sound-dsp` | tools | Block processors and signal generators for the sound workbench |  |  |
| `sound-edit` | tools | Waveform edits as a list: trim, fades, gain, normalise, silence, and a sound's permutations as files (docs/apps/studio/studio-redesign.md, "The sound editor") | [studio-redesign.md](apps/studio/studio-redesign.md) | in progress |
| `spark-guide` | tools | What Guilty Spark says in ick and when: his lines, the 24 hints, the ready-made walks, the steps of a guided one and the names of controls | [spark.md](apps/studio/spark.md) | in progress |
| `spark-motion` | tools | How Guilty Spark moves in ick: springs, how he is turned, where he and his box go, his eye and the beam he points with | [spark.md](apps/studio/spark.md) | in progress |
| `spark-portrait` | tools | Guilty Spark's picture in ick: his light, his eye, his shadow and the glow, smooth at the display's own pixels, and the layer that draws him alone over a page that has not changed | [spark.md](apps/studio/spark.md) | in progress |
| `starter-map` | tools | File > New map: a playable starter map built from a template (content/new-map), block-out pieces and the content stage's fresh build | [editor.md](apps/studio/editor.md) | in progress |
| `starter-templates` | tools | Built-in map template sources and their multiplayer shader roles |  |  |
| `structure-import` | tools | Structure import and export: reads a mesh file (glTF, OBJ) with its materials into a neutral scene, builds the scene into a brushed structure (render faces, materials, collision) for the content stage's fresh build, and writes a scene back out as a GLB (docs/apps/studio/structure-import.md) | [structure-import.md](apps/studio/structure-import.md) | in progress |
| `structure-pack` | tools | Ready-made structures cut from a level, file-free: the recipe that names and bounds each, the finder that proposes them, and the cut that takes one out (docs/apps/studio/structure-pack.md) | [structure-pack.md](apps/studio/structure-pack.md) | in progress |
| `tag-document` | tools | A level's tags as the tag editor holds them: fields by name, edits and undo, what uses what, and the search of a level's values, for Studio and the browser's workers | [editor-tags.md](apps/studio/editor-tags.md) | in progress |
| `tag-links` | tools | Field paths and usage for Studio's tag link picker |  |  |
| `tag-pictures` | tools | Small pictures of a map's own things, drawn on the CPU: a bitmap's image, a model at rest in Studio light, and the game's picture for each kind of thing, for Studio and the browser's workers | [component-kit.md](apps/studio/component-kit.md), [web-editor.md](apps/studio-web/web-editor.md) | in progress |
| `texture-upscale` | tools | Local texture processing and disc pack builder |  |  |
| `texture-upscale-run` (bin `texture-upscale-run`) | tools | Local Real-ESRGAN texture inference program |  |  |
| `texture-upscale-wire` | tools | Local texture inference pipe protocol |  |  |
| `try-range` | tools | Where a vehicle, a weapon or a thing with health is tried: the grid room as a map of its own, its stage of ramps, and the places on it | [try-range.md](tools/try-range/try-range.md) | in progress |
| `voice-teach` | tools | Teaching a voice from its own lines: which lines are fit to learn from and why the others are not, how far the learning is, the points it is heard at, and what is kept of it | [voice-teach.md](apps/studio/design/voice-teach.md) | in progress |
| `water-edit` | tools | Studio's water: a look for the map's water level, rectangles, outlines, lakes that fill the ground and rivers that run down it, each one invertible edit; the surfaces they make with depth, shore, flow and foam, and what is drowned or can be forded | [water-and-sky.md](apps/studio/water-and-sky.md) | in progress |
| `weapon-glyph` | tools | Pickup glyphs drawn from a weapon's own model, for any game: orientation from its markers, one scale clamped to retail's range, line work, the glyph set file and its font patch (docs/platform/input/button-icons.md) | [button-icons.md](platform/input/button-icons.md) |  |
| `workspace` | tools | The package build: the builder registry, Layered tag sources and the build of a package set onto a map's TagSet (docs/apps/studio/studio-redesign.md, "Packages") | [studio-redesign.md](apps/studio/studio-redesign.md), [tag-workspace.md](tools/workspace/tag-workspace.md) | in progress |
| `xtask` (bin `xtask`) | tools | The workspace's test and check runner, `cargo xtask`: a branch's affected crates in one nextest run, their doctests, the disc tier, the web tests and the pre-merge checks (docs/dev/build-speed.md) | [build-speed.md](dev/build-speed.md), [crate-structure.md](dev/crate-structure.md) |  |
| `campaign-evolved-convert` | games | Campaign Evolved scenario conversion inputs |  |  |
| `campaign-evolved-game` | games | Halo: Campaign Evolved's manifest: its answer to every engine capability (docs/dev/game-capabilities.md) | [game-capabilities.md](dev/game-capabilities.md) | in progress |
| `campaign-evolved-import` | games | Campaign Evolved levels into the playable tag store |  |  |
| `campaign-evolved-map` | games | Halo: Campaign Evolved (UE5) container reader: the IoStore .utoc/.ucas pairs and legacy .paks (docs/games/campaign-evolved/containers.md) | [containers.md](games/campaign-evolved/containers.md) |  |
| `campaign-evolved-tags` | games | Campaign Evolved tag definitions loaded at run time, and the typed trees their payloads decode to (docs/games/campaign-evolved/tags.md) | [tags.md](games/campaign-evolved/tags.md) |  |
| `campaign-evolved-view` | games | What Studio shows of a Campaign Evolved level, read-only from its UE5 containers |  |  |
| `h1-assets` | games | Halo 1 assets as Halo 2 tags: bitmaps, models, sounds, skies and text, read from Xbox cache files (docs/games/h1/README.md) | [README.md](games/h1/README.md) |  |
| `h1-campaign` | games | Halo 1 campaign levels converted to Halo 2 v8 maps (docs/games/h1/campaign/campaign.md) | [campaign.md](games/h1/campaign/campaign.md) |  |
| `h1-contract` | games | The names both Halo 1 halves share: what the converters write and the game's Halo 1 hooks read (tag layouts, markers, script slots, function names) | [text.md](games/h1/campaign/text.md), [script-builtins.md](games/h1-runtime/script-builtins.md), [crate-structure.md](dev/crate-structure.md) |  |
| `h1-convert` | games | Halo 1 multiplayer maps converted to Halo 2 tags: collision, shaders, objects ([multiplayer.md](games/h1/multiplayer/multiplayer.md)) † | [multiplayer.md](games/h1/multiplayer/multiplayer.md) | in progress: all 13 disc maps convert |
| `h1-game` | games | Halo: Combat Evolved's manifest: its answer to every engine capability (docs/dev/game-capabilities.md) | [game-capabilities.md](dev/game-capabilities.md) | in progress |
| `h1-import` | games | The Halo 1 import into the tag store, for the h2 CLI and the browser (docs/games/h1/asset-store.md, "Import CLI") | [asset-store.md](games/h1/asset-store.md) |  |
| `h1-map` | games | Halo 1 Xbox cache (v5) reader ([map-format.md](games/h1/assets/map-format.md)) † | [map-format.md](games/h1/assets/map-format.md) | done |
| `h1-objects` | games | Halo 1 sandbox objects converted to Halo 2 tags |  |  |
| `h1-render` | games | Halo 1's side of the engine's render seams: its shader family (looks, world and object passes) and which converted levels' models read the live reflection probe (docs/engine/native-render/h1-shaders.md, h1-live-reflections.md) | [h1-live-reflections.md](engine/native-render/h1-live-reflections.md), [h1-shaders.md](engine/native-render/h1-shaders.md) | in progress |
| `h1-runtime` | games | Halo 1 in the game: the converted maps' command atoms, conversations, flags, glow, lightning, particle physics, recordings, squads, sound promotion, HUD text, script builtins, cinematic screen effect, projectile velocity curves and scope zoom, registered by the native and browser hosts (docs/games/h1/README.md) | [README.md](games/h1/README.md) | in progress |
| `h1-sim` | games | Halo 1 vehicle and biped physics as a native sim system (docs/games/h1/physics.md) | [physics.md](games/h1/physics.md) | in progress |
| `h1-store` | games | *(no description)* † |  |  |
| `h1-tags` | games | Halo 1's tag layouts and script slots as the converter writes and the runtime reads them | [multi-game.md](dev/multi-game.md) | in progress |
| `h1-view` | games | What Studio shows of a Halo 1 map, read-only: a disc image or a folder of Halo 1 maps as a source, a map's structure BSP triangles, multiplayer placements, base maps and lightmap pages | [editor.md](apps/studio/editor.md) | in progress |
| `h2-game` | games | Halo 2's manifest: its answer to every engine capability (docs/dev/game-capabilities.md) | [game-capabilities.md](dev/game-capabilities.md) | in progress |
| `h3-assets` | games | Halo 3 assets as Halo 2 tags: bitmaps and sounds read from Xbox 360 cache files (docs/games/h3/bitmaps.md, docs/games/h3/sound.md) | [bitmaps.md](games/h3/bitmaps.md), [sound.md](games/h3/sound.md) |  |
| `h3-convert` | games | Halo 3 (Xbox 360) tags converted to Halo 2 tags for the tag store: the structure BSP's render geometry and collision, its lighting as a lightmap bundle, and the multiplayer scenario |  |  |
| `h3-game` | games | Halo 3's manifest: its answer to every engine capability (docs/dev/game-capabilities.md) | [game-capabilities.md](dev/game-capabilities.md) | in progress |
| `h3-import` | games | Halo 3 disc conversion for the CLI and browser |  |  |
| `h3-map` | games | *(no description)* † |  |  |
| `h3-mission` | games | Halo 3 campaign missions translated whole: their scripts, squads, zones and points written for Halo 2 (docs/games/h3/missions.md) | [missions.md](games/h3/missions.md) |  |
| `h3-render` | games | Halo 3's side of the engine's render seams: its material families (world, objects, probes, lights, water) and its luminance-driven exposure as a frame stage (docs/games/h3/materials.md) | [materials.md](games/h3/materials.md) | in progress |
| `h3-sim` | games | Halo 3 biped movement as a native sim system, beside Halo 2's shields and damage (docs/games/h3/bipeds.md) | [bipeds.md](games/h3/bipeds.md) | in progress |
| `h3-tags` | games | Halo 3's tag layouts as the store and a built map hold them | [materials.md](games/h3/materials.md) | in progress |
| `h3-water` | games | Halo 3's water on a level that is not Halo 3's: the settings of its three multiplayer waters and its ripples, their maps read from the player's own Halo 3, and maps made in code for when there is none (docs/engine/native-render/water.md) | [water.md](engine/native-render/water.md) | in progress |
| `app` (bin `h2-app-demo`) | apps | Host shell for h2recomp: window, presentation, live input, audio device and guest-thread lifecycle (macOS first) | [app.md](apps/app/app.md) | done; `h2 play` runs the game in it |
| `app-icon` | apps | The app icons: the game's for the unbundled Mac windows (content/app-icon) and ick's mark |  |  |
| `ark-install` | apps | Install discovered sources into the local store for h2 import and Studio (docs/apps/cli/import.md) | [import.md](apps/cli/import.md) |  |
| `boot` | apps | The composition root: a built module run on the runtime with the kernel HLE, the hooks and every feature attached | [BOOT.md](runtime/boot.md) | done |
| `cli` (bin `h2`) | apps | `h2` binary: `build`, `run`, `play`, `info`, `ls`, `extract`, `analyze`, `symbols`, `lift`, `emit`, the tag decoders and more (`cargo h2` lists them) † |  | done |
| `cli-common` | apps | What the h2 and h2-tools binaries share: the default disc, opening it and its maps, and no-clobber exporter output (docs/apps/h2-tools/cli-tools.md) | [cli-tools.md](apps/h2-tools/cli-tools.md) |  |
| `cli-help` | apps | The one help format of the h2 and h2-tools commands: sections rendered uniformly, closest-flag suggestions, and the test that a command's help names every flag its parser reads (docs/apps/cli/help.md) | [help.md](apps/cli/help.md) |  |
| `cmd` | apps | The shared h2 command modules: bitmap export, play sessions, the tunnel, the web build and the Live account store (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `cmd-dev` | apps | H2's developer commands: the agent client, emit, films, lockstep, memory, movies, parity and the store (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `cmd-drive` | apps | H2's driven-game commands: the bots and co-op tests, their drives and verdicts, follow and watch (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `cmd-h1` | apps | H2's Halo 1 commands: h1 and the Halo 1 import and its package (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `cmd-host` | apps | H2's dedicated-host commands: the host supervisor and the server's map (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `cmd-import` | apps | H2's import picker: finds what the disc folder holds and shows it, to import it (docs/apps/cli/import.md) | [import.md](apps/cli/import.md) |  |
| `cmd-live` | apps | H2's Live commands: accounts, admin, art, maps, mods and their captures, the Map Pack and lighting (docs/dev/crate-structure.md) | [crate-structure.md](dev/crate-structure.md) |  |
| `device-link` | apps | What a person's computer and the game on their own device say to each other: the pairing, what the device holds by hash, its log, and the agent API of the game there (docs/apps/device-play/device-link.md) | [device-link.md](apps/device-play/device-link.md) | in progress |
| `device-pack` (bin `device-pack`) | apps | Device bundle layout, disc selection and cross-platform clang module packer |  |  |
| `device-play` (bin `h2-device`) | apps | Playing on a person's own iPhone, iPad, Apple TV, Quest or Xbox: works out what is stale, builds, signs, installs, sends what changed, starts the game and follows it (docs/apps/device-play/device-play.md) | [device-play.md](apps/device-play/device-play.md) | in progress |
| `film-view` (bin `film-view`) | apps | A short film's scene at one moment as a picture: posed people, props, lights and a stage or a level, drawn by the game's renderer with one depth (docs/apps/film-view/film-view.md) | [film-view.md](apps/film-view/film-view.md) |  |
| `h2-lab` (bin `h2-lab`) | apps | The lab's program: a remote job host on Unix, and the driver's commands everywhere (docs/apps/cli/lab.md) | [lab.md](apps/cli/lab.md) |  |
| `h2-lab-client` | apps | The driver's side of the lab: finds a host, pairs with it, sends it jobs and relays a game's session (docs/apps/cli/lab.md) | [lab.md](apps/cli/lab.md) |  |
| `h2-tools` (bin `h2-tools`) | apps | Offline map, tag and script commands forwarded by h2 (docs/apps/h2-tools/cli-tools.md) | [cli-tools.md](apps/h2-tools/cli-tools.md) |  |
| `h2-web` (cdylib `h2_web`) | apps | The browser build's Rust half: reads a disc image, an XBE and maps the page hands it, through the same format crates the game uses (docs/apps/h2-web/web-play.md) | [web-play.md](apps/h2-web/web-play.md), [web-intro.md](apps/h2-web/web-intro.md), [web-editor.md](apps/studio-web/web-editor.md) | in progress |
| `h2host` (staticlib `h2host`) | apps | The tvOS and iOS apps' Rust half: a static library the UIKit hosts (ship/platform/tvos, ship/platform/ios) call to boot the game into their CAMetalLayer | [tvos.md](apps/h2host/tvos.md), [ios.md](apps/h2host/ios.md) | in progress |
| `incursion-live` | apps | The live Incursion Director: drives one Incursion run over a game link, in the game process or from Studio (docs/apps/studio/incursion-neural.md) | [incursion-neural.md](apps/studio/incursion-neural.md) |  |
| `level-view` (bin `level-view`) | apps | The level drawn by the renderer alone, in a process of its own: Studio's World before the game is up and after it ends (docs/apps/studio/level-view.md) | [level-view.md](apps/studio/level-view.md) |  |
| `lift-web` (cdylib `lift_web`) | apps | The browser's lifter: wasmgen's whole pipeline for wasm32, so the page lifts the visitor's own default.xbe into the module the web runtime runs (docs/apps/web-runtime/web-runtime.md) | [web-runtime.md](apps/web-runtime/web-runtime.md), [wasm-tier.md](recompiler/wasmgen/wasm-tier.md) | in progress |
| `live-mirror` | apps | The editor's live object and player stream, sample store and interpolation |  |  |
| `map-pack` (bin `device-mappack`) | apps | Convert the Multiplayer Map Pack disc into individual content offers for desktop and device installs |  |  |
| `quest-host` (cdylib `quest_host`) | apps | Quest NativeActivity bridge to the embedded game and Touch controllers |  |  |
| `studio` (bin `h2studio`) | apps | h2studio: the editor suite on Dear ImGui (docking) + wgpu + winit: scenario placements, game type scripts, playlists | [editor.md](apps/studio/editor.md) | in progress |
| `studio-director` (bin `region-export`, bin `region-train`) | apps | Studio Director observations, encounter planning and offline Incursion geometry |  |  |
| `studio-proto` | apps | The studio agent API's names, short forms and client: JSON-RPC 2.0 over a local Unix socket, as the game's agent API (docs/apps/studio/agent-api/agent-api.md) | [agent-api.md](apps/studio/agent-api/agent-api.md) |  |
| `studio-web` (cdylib `studio_web`) | apps | Studio in the browser: the wasm32-unknown-unknown module of the editor at /ick (docs/apps/studio-web/web-editor.md) | [web-editor.md](apps/studio-web/web-editor.md) | in progress |
| `uwp-host` (bin `h2uwp`) | apps | The Xbox (UWP, Dev Mode) app: a CoreApplication view that runs the game into a composition swap chain, and the Mac-side packaging helpers (AppxManifest, package identity, the app-container API check) | [xbox.md](apps/uwp-host/xbox.md) | in progress: boots on a Series X (DX12, audio); out of memory in App mode |
| `web-runtime` (cdylib `web_runtime`) | apps | The runtime the lifted game needs in the browser: guest RAM in linear memory, the cooperative kernel stepped a frame at a time, the disc and saves through the page (docs/apps/web-runtime/web-runtime.md) | [web-runtime.md](apps/web-runtime/web-runtime.md) | in progress |

† Written here by hand. The text belongs in the crate's `Cargo.toml` `description`; `cargo xtask crate-table --strict` fails until it is there.
<!-- crate-table:end -->
