# Meta Quest 3 (native, Android)

Status: Design. Nothing here is built; the streamed viewer (`ship/platform/quest/`, [vr-head-look.md](../../extensions/game/vr-head-look.md)) is what runs on the headset today.
Code: planned in `crates/apps/app/src/xr.rs`, `crates/apps/quest-host`, `ship/platform/quest/app/src/main/cpp/xr_vk.c`; the emit target in `crates/recompiler/emit/src/compile.rs`. Tests: none yet.
Switch: `H2_EMIT_TARGET=android` (planned), and `ship/platform/quest/build.sh --native` (planned), see [switches.md](../../runtime/switches.md) once built.

The Quest app becomes Halo 2 itself: the runtime, the native renderer on
wgpu/Vulkan and the clang-tier game module, built for
`aarch64-linux-android`, loaded by the NativeActivity, drawing the eyes into
the OpenXR swapchains on the headset's own GPU. It is the iOS app's pattern
([ios.md](ios.md), [tvos.md](tvos.md)) with an OpenXR frame loop in place
of a display link. The one rule: the headset path is the same code as the
streamed one from the pose onwards (`head_pose_server::apply_immersive`,
`native_render::immersive`), so a fix on one is a fix on both.

```
 Quest 3 process (com.h2recomp.quest.game)
 +--------------------------------------------------------------------+
 | C: main.c, xr.c (session, actions, spaces), xr_vk.c (new)          |
 |   xrWaitFrame -> locate head, eyes, hands, pad (pose.c, unchanged) |
 |        | h2quest_sample()                 ^ h2quest_frame()        |
 |        v                                  | eye + HUD images, poses|
 | Rust: libh2quest.so (crates/apps/quest-host)                       |
 |   head_pose_server::apply_immersive -> immersive pose, hands, pad  |
 |   app::xr shell: GuestHost on its thread, frame owner, XrRing      |
 |   native-render on wgpu (Vulkan, made from OpenXR's VkDevice)      |
 |   cpal -> AAudio          vfs::DirDiscBackend <- files/disc        |
 |        | dlopen                                                    |
 |        v                                                           |
 | libh2game.so (the clang tier, H2_EMIT_TARGET=android, in the APK)  |
 +--------------------------------------------------------------------+
```

## The build chain

| Piece | Built by | Precedent |
| --- | --- | --- |
| `libh2game.so` | `boot::build` with `H2_EMIT_TARGET=android`: the same lift and C emission, compiled by the NDK's clang for `aarch64-linux-android32` against the NDK sysroot | the Linux module ([linux.md](../app/linux.md)); `Arch::X86_64Linux` in `compile.rs:219-220`, its `--sysroot` in `linux_target_args` (`compile.rs:411-418`) |
| `libh2quest.so` | `cargo build -p quest-host --target aarch64-linux-android --release`, the NDK clang as linker | `ship/platform/apple/build.sh:71-77` (cross target dir, `-Zbuild-std` when no prebuilt std) |
| the APK | `ship/platform/quest/build.sh --native`: CMake + ninja for the C side, aapt2, zipalign, apksigner, both `.so` files and the OpenXR loader under `lib/arm64-v8a` | `ship/platform/quest/build.sh` (the streamed APK, unchanged) |
| the disc and boot cache | `pack --platform quest` (`crates/apps/h2host/examples/pack.rs`), then `adb push` | `pack --platform tvos` |

### The emit target

`Arch` (`crates/recompiler/emit/src/compile.rs:202-221`) gains
`Arm64Android`, mirroring `X86_64Linux`:

| Method | `Arm64Android` |
| --- | --- |
| `name` | `arm64-android` |
| `triple` | `aarch64-linux-android32` (API 32, the streamed app's `ANDROID_PLATFORM`, `ship/platform/quest/build.sh:36`) |
| `target_args` | `-target` and `--sysroot=$ANDROID_NDK/toolchains/llvm/prebuilt/darwin-x86_64/sysroot` (a new `H2_ANDROID_NDK`, beside `H2_LINUX_SYSROOT` at `compile.rs:281`) |
| `module_file_name` | `libh2game.so` (`compile.rs:302-308`) |
| `install_name` | the SONAME, as Linux (`compile.rs:355`) |
| `codegen_flags` | `-fPIC -fvisibility=hidden`, the Linux config (`configs/x86_64-unknown-linux-gnu-clang.cfg`), and `-Wl,-z,max-page-size=16384` on the link |
| `default_opt` | `2`, as Windows (`compile.rs:372-377`): the app computes its stamp with `H2_OPT` unset, and the headset is CPU-bound |
| `host()` / `target_from` | `cfg!(target_os = "android")` and `"android"` (`compile.rs:311-346`) |

The object cache (`H2_OBJ_CACHE`) and the stamp key on the target's flags
(`cflags_for`, `compile.rs:119-128`), so Android objects never collide with
the Mac's. The clang is the NDK's (`H2_CLANG` or the NDK path), not Apple's:
Apple's clang has no Android target headers.

### The Rust runtime

`aarch64-linux-android` is a tier 2 Rust target with a prebuilt std, but
this machine's pinned toolchain (`rust-toolchain.toml`, 1.98.1) has only
`aarch64-apple-darwin` installed. Either add the target's std, or build it
with `-Zbuild-std` and `RUSTC_BOOTSTRAP=1` as the Apple build does
(`ship/platform/apple/build.sh:71-77`). The linker is
`$NDK/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android32-clang`
(`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER`).

`target_os` is `"android"` there, not `"linux"`, so every Linux gate misses
it. The gates the build meets, by crate:

| Gate | Where | Effect on Android | Fix |
| --- | --- | --- | --- |
| `compile_error!` unless Apple or Linux | `crates/live/live-hle/src/host.rs:4-5` | the build stops | `any(target_os = "linux", target_os = "android")` (bionic has the same sockets) |
| fault PC from `ucontext` | `crates/recompiler/hostfault/src/unix.rs:61-64`, `84-88` | no arm for Android, the handler cannot read the PC | widen the `linux, aarch64` arms to Android: bionic's `ucontext_t` on arm64 has `uc_mcontext.pc` too |
| flat arena, guard pages | `crates/runtime/runtime/src/guest.rs:165-168`, `window.rs:466` | off, as on tvOS and iOS | none at first; later the Linux arm (`MAP_NORESERVE`) |
| copy-on-write RAM | `crates/runtime/runtime/src/cow.rs:44-62` | falls to `Heap` and `FilePrivate`, the iOS arms | none |
| embedded shell | `crates/apps/app/src/lib.rs:21-22`, `crates/apps/h2host/src/lib.rs:40-43` | not built | the new `app::xr` shell (below) instead |
| winit shell, keymap | `crates/apps/app/src/lib.rs:27-28`, `39-40` | built, and winit on Android needs `android-activity` | gate out on Android as on tvOS |
| gilrs, HID | `crates/platform/input/Cargo.toml` (default features) | gilrs has no Android backend (a guess; unchecked) | `default-features = false`, the headset backend alone |
| GPU host | `gfx::GpuHost::DESKTOP` (`crates/platform/gfx/src/context.rs:120-126`) | `Unix`: Vulkan alone | none |

The Linux headless host already builds `boot` off Apple
(`cargo check -p cli --no-default-features --features host`, AGENTS.md), so
the gates above are the expected fallout, not the whole runtime. Expect
more in a first `cargo check --target aarch64-linux-android -p quest-host`;
that check is stage Q1's first job.

### wgpu on OpenXR's Vulkan device

OpenXR with `XR_KHR_vulkan_enable2` creates the `VkInstance` and `VkDevice`
(`xrCreateVulkanInstanceKHR`, `xrCreateVulkanDeviceKHR`), so wgpu cannot
make its own. The plan wraps them: wgpu-hal's Vulkan `Instance::from_raw`,
`Adapter` exposure and `device_from_raw`, then `Instance::from_hal` and
`Adapter::create_device_from_hal` give the `wgpu::Device` that `GfxContext`
holds; each swapchain `VkImage` becomes a `wgpu::Texture` through
`Device::create_texture_from_hal`. These are the wgpu 30 entry points by
their current names (a guess on exact signatures; `Cargo.lock` pins wgpu
30.0.2). `GfxContext::new` (`context.rs:47-63`) gains a sibling,
`GfxContext::from_vulkan(raw)`, with the same feature intersection.

The order across C and Rust:

| Step | Side | Call |
| --- | --- | --- |
| 1 | Rust | `h2quest_vk_instance_extensions()`: wgpu-hal's desired instance extensions |
| 2 | C | `xrCreateVulkanInstanceKHR` with them; `xrGetVulkanGraphicsDevice2KHR` |
| 3 | Rust | `h2quest_vk_device_extensions(physical)`: what wgpu-hal needs on that device |
| 4 | C | `xrCreateVulkanDeviceKHR`; `xrCreateSession` with `XrGraphicsBindingVulkan2KHR` |
| 5 | Rust | `h2quest_start(instance, physical, device, queue family, queue index, paths)`: the context, the guest, audio |
| 6 | C | swapchains (eyes: one two-layer array or two images; HUD: 1280x960), then `h2quest_swapchain(images, format, extent)` per swapchain |

## The frame

The guest draws at its own rate (the tick is 30 Hz; the made frames fill
between, [vr-head-look.md](../../extensions/game/vr-head-look.md), "The
present-rate refresh"); the headset displays at 72 or 90 Hz. The two meet
the way the streamed path's render record meets the decoder: each drawn
pair carries the poses it was drawn at, and the compositor reprojects.

```mermaid
sequenceDiagram
  participant X as XR thread (C)
  participant R as Rust (quest-host)
  participant F as frame owner (render thread)
  X->>X: xrWaitFrame, locate views, hands, pad
  X->>R: h2quest_sample(sample)
  R->>R: apply_immersive (latch, recentre, hands, pad)
  F->>F: Renderer::draw (latches the pose), present
  F->>R: XrRing: newest eye pair + HUD + record
  X->>R: h2quest_frame(acquired image indices)
  R->>X: record (poses, fovs, mode, hud flag)
  X->>X: xrEndFrame: projection layer (+ HUD quad)
```

| Piece | Rule | Built on |
| --- | --- | --- |
| Pose in | the C sample becomes the `ImmersivePose` the HTTP path parses, and `head_pose_server::apply_immersive` takes it: the latch, the recentre, `input_hands::hands::set_at`, `Headset::push`, `set_eye_extent`, `set_pose` | `crates/extensions/game-vr/src/head_pose_server.rs:190-222` |
| Eye extent | the swapchain's own size: no H.264 cap, so `EYE_CAP` (`head_pose_server.rs:230`) and overscan no longer bind; overscan drops to what reprojection needs (a guess: 0 to 4 degrees) | `immersive::set_eye_extent` (`native-render/src/immersive.rs:267`) |
| Draw | unchanged: `Renderer::draw` walks both eyes at the latched pose | `renderer.rs:180`, `immersive::latch` (`immersive.rs:197`) |
| Present | a new presenter kind, `gfx::Presenter::xr`, publishes the eye targets and the HUD layer into `app::xr::XrRing` (three slots) with the drawn record, as `Presenter::sink` publishes a view today | `crates/platform/gfx/src/presenter.rs:115-119`, `172`; `Renderer::present` (`renderer.rs:257`) |
| Submit | `h2quest_frame` copies the newest slot into the acquired swapchain images on the shared queue (a copy per eye, a guess of about 1 ms at 2064x2208 on Adreno) and returns its record; a held slot is resubmitted with its own poses | the streamed app's "held picture" rule (vr-head-look.md, "The app's submission") |
| HUD | the slot's HUD layer copies into the HUD quad swapchain when its flag is set; the quad is `xr.c`'s today | `native_render::hud_layer` (`hud_layer.rs:50`), `hud_layer.h` |
| Later | the renderer draws straight into the acquired image (no copy) once the guest holds the display rate; not needed for a first frame | |

The first two eye-pair copies are the only new GPU work. Everything the
streamed path adds to get pictures over a cable (the readback, the encoder,
the SEI records, the decoder, the QOI tiles) is not used in-process.

## What is shared with the streamed path

| Kept, the same code | Replaced in-process | Dropped in-process |
| --- | --- | --- |
| `pose.c` (pad bits, grip hysteresis, Menu tap and recentre), `xrmath.c`, `hud_layer.h`, the actions and spaces in `xr.c` | JSON post (`stream.c`'s pose loop) by `h2quest_sample` | `stream.c` `/eyes`, `codec.c`, `limits.c` |
| `head_pose_server::apply_immersive`, `recentred`, `latch` | GL binding (`gl.c`, `XR_KHR_opengl_es_enable`, `xr.c:184`) by Vulkan (`xr_vk.c`) | `record.c` (the record is a struct) |
| `native_render::immersive`, `stereo`, `hud_layer`, the HUD plane, scope, reticle | `audio.c` and `audio_buf.c` by cpal's output in-process | `head_eyes`, `head_audio`, `render_record` |
| `input_hands::hands`, `input_hands::headset::HeadsetPads` (port 0, `crates/apps/app/src/lib.rs:550`), hand aim | `x-h2-rumble` by a direct read of the game's motors | `adb reverse` |

`xr.c` splits once, in stage Q3: `xr.c` keeps the session, actions, spaces,
the loop and the layers; `xr_gl.c` holds the GL binding and blits for the
streamed APK; `xr_vk.c` the Vulkan binding and the calls into Rust. The
streamed APK (`com.h2recomp.quest`) builds as today; the native one is a
second package id (`com.h2recomp.quest.game`), so both install side by side.

## Input, audio and data

| Need | Plan | Evidence |
| --- | --- | --- |
| Pad, sticks, triggers | the C sample's pad fields go to `Headset::push` through `apply_immersive`; the backend is already port 0's first pad | `headset.rs:115`, `app/src/lib.rs:540-556` |
| Hands | `input_hands::hands::set_at` through the same call | `crates/platform/input-hands/src/hands.rs:138` |
| Rumble | `h2quest_frame` returns the game's motor levels; `xr.c`'s `apply_rumble` drives them | `head_pose_server::rumble_header` (`head_pose_server.rs:574`) reads the same source |
| Audio | `app::audio_out` over cpal 0.18; cpal's Android host is AAudio (a guess on 0.18's default; check its feature list). A failed open runs silent, as the Apple hosts do | `crates/platform/audio/Cargo.toml:32`, `crates/apps/h2host/src/host.rs:178-195` |
| Disc | a directory (`vfs::DirDiscBackend`) at `/sdcard/Android/data/com.h2recomp.quest.game/files/disc`, pushed with `adb push` | `crates/runtime/vfs/src/dir_disc.rs:29`; the tvOS layout (`h2host::layout`) |
| Data root, saves | `files/h2data` (app-private, survives updates, not purged) | `h2host::Layout` (`crates/apps/h2host/src/layout.rs`) gains `for_android` |
| Module | `libh2game.so` inside the APK (`lib/arm64-v8a`, stored uncompressed, page-aligned): external storage is mounted `noexec` on Android, so a pushed module cannot be `dlopen`ed from `files/` | `crates/runtime/recomp/src/native_load.rs:2` (`dlopen`) |
| Movies | not at first: Bink plays through AVFoundation on Apple only; Android needs a MediaCodec backend beside it | `crates/platform/bink-hle/src/avfoundation.rs` |

The planned user steps (nothing here is built yet):

```sh
ship/platform/quest/build.sh --native /abs/path/halo2.iso   # APK + pack
adb install -r ship/platform/quest/app/build/native/h2quest-game.apk
adb shell mkdir -p /sdcard/Android/data/com.h2recomp.quest.game/files
adb push ship/platform/quest/build/disc /sdcard/Android/data/com.h2recomp.quest.game/files/
adb push ship/platform/quest/build/bootcache /sdcard/Android/data/com.h2recomp.quest.game/files/
adb logcat -s h2quest h2game
```

## Risks

| Risk | Evidence | Weight | Plan |
| --- | --- | --- | --- |
| **CPU speed.** The guest is CPU-bound; the XR2 Gen 2's cores are phone-class | tvOS on an A15 reaches 3 to 4 fps in a level ([tvos.md](tvos.md), "Known gaps"), without the flat arena that is also off on Android (`guest.rs:165`); Windows on Zen 2 is CPU-bound enough to default to `-O2` (`compile.rs:365-377`) | **highest** | `-O2`, `H2_CPU` for the Cortex cores (`pgo::for_arch`, arm64 only), the flat arena's Linux arm on Android; measure the tick first (stage Q5). Reprojection hides a slow picture, not a slow tick |
| **x87 and SSE on arm64** | the emitted C never uses `long double` (`crates/runtime/runtime/include/h2abi.h:3`; [float.md](../../recompiler/float.md) 2.1): x87 is integer ext80 helpers plus guarded binary64, SSE is guarded NEON or integer soft-float. Apple silicon already runs it on arm64 | low | none beyond the build: Android arm64's `long double` is binary128, which the generated code never touches. FTZ and rounding live in guest state, not the host's FPCR |
| **Memory**, 8 GB shared by CPU and GPU | headless sim: peak RSS 981 MiB, 791 MiB of it the mmapped disc, guest RAM 64 MiB, `__TEXT` 414 MiB ([sim-mode.md](../../live/sim-bench/notes/sim-mode.md)); the world cache's GPU budget 128 MiB ([native-world-walk.md](../../engine/native-render/world/native-world-walk.md)) | high | the trimmed disc as a directory (pages per file, not one image); see the textures row; the app's own limit is a guess (several GB; read `ActivityManager.getMemoryClass` and `/proc/meminfo` in stage Q2) |
| **No BC textures** | the renderer asks for `TEXTURE_COMPRESSION_BC` and, without it, uploads decoded RGBA8 (`crates/engine/native-render/src/gpu.rs:454-458`): DXT1 grows 8x, DXT5 4x. Adreno's Vulkan driver is not known to expose BC (a guess; stage Q2 logs the adapter's features) | high | transcode DXT to ASTC or ETC2 at pack time (`wgpu::Features::TEXTURE_COMPRESSION_ASTC`, `_ETC2`); the decode path is the fallback |
| **Other GPU features** | wanted, not required: `DEPTH_CLIP_CONTROL`, `ADDRESS_MODE_CLAMP_TO_BORDER`, `DEPTH32FLOAT_STENCIL8`, polygon modes, timestamps (`crates/platform/gfx/src/translate.rs:57-66`); limits are wgpu's defaults (`context.rs:57-62`), which a Vulkan 1.1 Adreno meets (a guess) | medium | log the adapter's features and limits in Q2; each missing one already has a fallback in `Capabilities` |
| **Fill rate and heat** | two eyes at the headset's recommended size (about 2064x2208 each, vr-head-look.md "Resolution") through the full stage list; the 4K Enhanced particle stage alone costs 1.7 ms on an M3 Pro ([2026-12-03-gpu-stage-times.md](../../engine/native-render/notes/2026-12-03-gpu-stage-times.md)) | medium | Retail settings, a render scale on the eye extent, fixed foveation (`XR_FB_foveation`) later |
| **Module size** | about 345 MB for tvOS ([tvos.md](tvos.md), "Building") | low | stored uncompressed in the APK; an install is about the module plus the runtime |
| **16 KB pages** | the runtime reads the page size (`cow.rs:356-362`) and the Mac already runs 16 KB pages | low | link with `max-page-size=16384` |
| **Live sockets** | `compile_error!` for Android (`live-hle/src/host.rs:4-5`) | low | widen the gate in Q1 |

## Stages

Each stage is one lane, with what boots at its end.

| Stage | Files | Ends with |
| --- | --- | --- |
| **Q1 target plumbing** | `crates/recompiler/emit/src/compile.rs` (`Arm64Android`), `crates/apps/boot` (stamp), `crates/apps/cli/tests/emit_options.rs`; the gates in the table above (`live-hle/src/host.rs`, `hostfault/src/unix.rs`, `app/src/lib.rs`, input features) | `cargo check --target aarch64-linux-android -p boot` clean; `H2_EMIT_TARGET=android h2 build` writes an ELF `libh2game.so` |
| **Q2 hello APK** | new `crates/apps/quest-host` (cdylib `libh2quest.so`, `h2quest_*` C ABI, `__android_log_write`), `ship/platform/quest/app/src/main/cpp/h2quest_native.h`, `ship/platform/quest/build.sh --native`, a second manifest (package `com.h2recomp.quest.game`, `hasCode=false`) | the headset logs the adapter's name, features, limits and memory class from Rust |
| **Q3 a frame** | `xr.c` split into `xr.c` + `xr_gl.c` + `xr_vk.c`; `GfxContext::from_vulkan` (`crates/platform/gfx/src/context.rs`); swapchain images as wgpu textures | wgpu clears both eyes to a colour; the streamed APK still builds and plays |
| **Q4 the game on screen** | `crates/apps/app/src/xr.rs` (`XrRing`, the shell: `GuestHost`, frame owner, `Presenter::xr` in `crates/platform/gfx/src/presenter.rs`); `h2host::Layout::for_android`; `pack --platform quest`; the module in the APK | the main menu in both eyes, from the pushed disc |
| **Q5 play** | `h2quest_sample` into `apply_immersive`; rumble out; cpal on AAudio | The Heretic plays with the Touch controllers, with sound; the tick's rate logged |
| **Q6 memory and textures** | DXT to ASTC/ETC2 in the pack and `gpu.rs`'s upload | a level's RSS and GPU memory logged under the app's limit |
| **Q7 speed** | `H2_CPU` for the XR2's cores, `-O2`, the flat arena's Linux arm on Android, render scale | 30 ticks a second in a level, or a dated note of where the time goes |
| **Q8 movies** | a MediaCodec backend beside `bink-hle/src/avfoundation.rs` | the intro plays |

## Not verified

- Every wgpu-hal entry point name above against wgpu 30.0.2.
- Adreno's Vulkan features (BC, depth clip, clamp-to-border) on the Quest 3.
- cpal 0.18's Android backend and its build needs.
- The app's memory limit on the Quest 3.
- Whether the guest's tick holds 30 Hz on the XR2 Gen 2 at all.
- The copy cost of an eye pair per display frame.

## Related

- [vr-head-look.md](../../extensions/game/vr-head-look.md): the immersive pose, hands, pad, HUD layer and the streamed app.
- [ios.md](ios.md), [tvos.md](tvos.md): the hosted runtime on Apple devices, the closest precedent.
- [xbox.md](../uwp-host/xbox.md): a cross-built app with its own GPU binding seam.
- [linux.md](../app/linux.md): the Linux module and Vulkan.
- [build-speed.md](../../dev/build-speed.md): the object cache the module build uses.
