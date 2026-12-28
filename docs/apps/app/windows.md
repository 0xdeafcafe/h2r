# Windows desktop and Xbox Dev Mode

Status: The Windows desktop host targets x86-64 MSVC. Playing a disc through to the menu on a PC still needs hardware verification. The UWP host runs on Xbox Series X in Developer Mode.
Code: `crates/apps/app/src/shell.rs`, `crates/recompiler/emit/src/compile.rs`, `ship/platform/windows/env.sh`.
Switch: [switches.md](../../runtime/switches.md).

## The packaged build

Nothing is published: a PC builds its own (below). `windows.yml`'s
`package` job assembles the release build as a zip, kept as that run's
artifact, to check that it starts on a machine with no LLVM. It holds:

| File | What |
| --- | --- |
| `h2.exe` | the game and its command line, release build |
| `h2studio.exe` | Studio, the editor |
| `level-view.exe` | what Studio draws a level with before its game is up ([level-view.md](../studio/level-view.md)); Studio looks for it in its own folder |
| `texture-upscale-run.exe` | the local texture model runner, kept beside Studio ([Larger Pictures](../studio/design/upscale.md)) |
| `lld-link.exe` | links the generated game module |
| `README.txt`, `LICENSE`, `THIRD_PARTIES.md` | |

Needs Windows 10 version 1803 or later and a DirectX 12 GPU. No LLVM, Rust
or Visual Studio is needed. Use your own disc image:

```bat
h2.exe play "D:\Games\Halo 2.iso"
```

With no `clang` on `PATH`, the default tier (`auto`) builds the fast
(Cranelift) module and links it with the `lld-link.exe` beside `h2.exe`.
The first start takes minutes, the next none, and it runs slower than the
clang tier ([cranelift-tier.md](../../recompiler/clif/cranelift-tier.md)).
With LLVM installed and `clang` on `PATH`, `auto` builds the clang module,
and `--tier clang` asks for it. Ctrl-C in the console stops the run like
closing the window.

## Playing on a PC from source

Install stable x64 MSVC Rust, Visual Studio Build Tools with the Desktop
development with C++ workload and Windows SDK, and LLVM 22 for x64 Windows.
Open an **x64 Native Tools Command Prompt**. Put the LLVM bin directory on
PATH. Clang uses the installed CRT headers and the linker uses the MSVC
and Windows SDK libraries.

```bat
set "PATH=%ProgramFiles%\LLVM\bin;%PATH%"
cargo build --release -p cli
target\release\h2.exe play "D:\Games\Halo 2.iso"
```

Use your own disc image. The window handles keyboard, mouse and resize
events through winit. Resizing reconfigures the wgpu surface to the
window's physical pixel size. The Metal live-resize helper is macOS-only.
The Xbox app embeds a DX12 surface in a XAML panel and uses its own
packaging and controls. See [xbox.md](../uwp-host/xbox.md).

## Windows CI

[The Windows workflow](../../../.github/workflows/windows.yml) runs on
`windows-latest` on demand and through [CI](../cli/building.md#ci) for pull requests
and scheduled checks, on the Rust toolchain `rust-toolchain.toml` pins.
Release packaging starts alongside the desktop job. A failure in either
job cancels its partner. The desktop job checks the workspace with test
targets, runs synthetic CPU and module tests, and starts the linked
desktop executable. The separate wgpu backend
PR owns device and surface setup, render passes, shaders, GPU readback and
Metal integration. The desktop host uses Direct3D 12
(`gfx::GpuHost::backends`; `WGPU_BACKEND` names another). The `gfx` tests
share a Direct3D 12 texture between two processes on the runner's software
adapter, and `host-shell`'s watch and end other processes. `h2-lab-client`'s
pair with and drive a lab host made in the test. Studio's tests are
built once and run in three groups beside the other jobs. Those that need a
disc, and those that draw Studio's own pages, are left out by name: the
runner's one adapter is a software one, and `studio.yml` draws the pages on a
Mac. Disc boot, hardware swap-chain presentation,
controller input, WASAPI playback and Studio's window need a Windows PC.

## Studio

Studio is one program on every system. What it asks of the system is in
`crates/platform/host-shell` ([host-shell.md](../../platform/host-shell/host-shell.md)):

| Part | On a Mac | On Windows |
| --- | --- | --- |
| The World's picture | three IOSurfaces | three named Direct3D 12 textures ([game-view.md](../studio/game-view.md#frames)) |
| Local sockets | Unix sockets | Winsock's `AF_UNIX` |
| The game and `level-view` end with Studio | they see their parent change | they wait on Studio's process handle |
| Stop ends a job and all it started | its process group | its job object; the job also ends if Studio crashes, and so does a server it left running |
| The Live sign-in, and the generators' keys | the login Keychain | Credential Manager, a generic credential of the same name: `cmdkey /generic:openai /user:me /pass` |
| Open a file, show it in its folder | `open`, the Finder | Explorer |
| A picture copied and pasted | the pasteboard | the clipboard's `PNG` |
| Less motion | Reduce Motion | Animation effects off |
| Holding back a warm game | the memory pressure level | nine tenths of the memory in use |
| Building the game again while it runs | the build's own file runs | a copy beside it runs (`h2.running-*.exe`, `play/running_copy.rs`): Windows does not let a running program's file be written |
| The game's crash report | macOS writes it | `h2` writes it to `%LOCALAPPDATA%\h2recomp\cache\crashes` (`agent-proto`'s `crash.rs`): modules and offsets, no symbols |
| A generator's sandbox | `sandbox-exec` | an AppContainer in a job ([asset-makers.md](../studio/asset-makers.md)) |
| The Terminal's shell | the user's | `pwsh`, else Windows PowerShell |
| Programs by name (`codex`, `code`, `adb`, `go`) | `NAME` | `NAME.exe`, then `NAME.cmd` |
| The menu bar | the system's and the window's | the window's |
| A game on a lab machine (`lab://`) | `h2-lab` beside Studio, Bonjour through the system | `h2-lab.exe` beside Studio, a multicast DNS query of its own ([below](#a-lab-from-windows)) |

### The console

`h2studio.exe` is a console program, as it is a command too, and Windows opens
a console window for one that is double-clicked. Studio then starts itself
again on a console with no window and leaves (`console_window.rs`,
`H2_STUDIO_NO_CONSOLE`), so the game, the renderer and `git`, which share its
console, open none either. Started from a terminal it stays there and prints.
A start that fails with no console to say so shows a message box.

What Studio cannot do on Windows is in [unfinished.md](../../unfinished.md#studio-on-windows).

### A lab from Windows

A PC drives a lab on a Mac ([lab.md](../cli/lab.md)). It cannot be one.
The zip leaves `h2-lab.exe` out, as no install holds the lab. Build it into
the folder `h2.exe` and `h2studio.exe` are in:

```bat
cargo build --release -p h2-lab
target\release\h2.exe lab pair laptop PASTE_CODE_HERE
target\release\h2.exe lab status --host laptop
```

If the name is not found, pair with the Mac's address instead, as in
`h2.exe lab pair 192.0.2.7 PASTE_CODE_HERE`, and use `lab://192.0.2.7/player`
in Studio. `h2 lab host status` on the Mac lists its addresses. The commands
that send a branch need `git` on `PATH`. Fetched runs are unpacked by Windows'
own `tar.exe`.

## Toolchain (on the Mac)

```sh
brew install llvm@22 lld@22 xwin
xwin --accept-license --arch x86_64 --cache-dir "$TMPDIR/xwin-cache" \
  splat --output "$TMPDIR/xwin"          # ~650 MB, plus ~1 GB of downloads
. ship/platform/windows/env.sh                # run from the repository root
cargo check -Zbuild-std --target x86_64-pc-windows-msvc --workspace
```

- **Headers and import libraries** come from an `xwin splat` of the MSVC CRT
  and Windows SDK. cargo-xwin is the same tool behind a cargo wrapper. Doing
  the splat ourselves keeps one copy in a known place, the emitter can point
  clang at it (`H2_XWIN`), and cargo stays plain. A MinGW-free clang alone
  is not enough: the generated C includes `<math.h>` and `<string.h>`, and
  build scripts (ring, zstd) compile C, so the CRT headers are needed even
  for `cargo check`.
- **std**: Homebrew's Rust ships only the host std, so `env.sh` sets
  `RUSTC_BOOTSTRAP=1` and the commands pass `-Zbuild-std`, as for tvOS.
  With rustup, `rustup target add x86_64-pc-windows-msvc` replaces both.
- **C compiler for build scripts**: `clang-cl` from llvm@22 with `/imsvc`
  paths into the splat (`CC_x86_64_pc_windows_msvc`, `CFLAGS_...`).
- **Linker**: `lld-link` from lld@22 (`CARGO_TARGET_..._LINKER`, plus
  `-Lnative` paths into the splat). It is only needed for a real
  `cargo build`, not for `check`.
- `CARGO_TARGET_DIR` is `target/windows-cross` (or `H2_WINDOWS_TARGET_DIR`),
  so the bootstrap flags never invalidate the host build.
- `just check-windows` and `just windows-dll` wrap these steps
  ([building.md](../cli/building.md)).

## The generated module

`H2_EMIT_TARGET=windows` (or `h2 emit --arch windows`) selects
`emit::compile::Arch::X86_64Windows`:

| | macOS | Windows |
| --- | --- | --- |
| compile | clang `-target arm64-apple-macos11` | the same clang, `-target x86_64-pc-windows-msvc -fms-runtime-lib=static -isystem $H2_XWIN/crt/include -isystem $H2_XWIN/sdk/include/ucrt` |
| codegen | `-O1` (`H2_OPT`) | `-O2` unless `H2_OPT` says otherwise, and `-march=x86-64-v3 -mtune=znver2 -fno-math-errno` (`Arch::default_opt`, `Arch::codegen_flags`) |
| objects | `shard.arm64.<key>.o` | `shard.x86_64-windows.<key>.o` (keyed apart) |
| link | `clang -dynamiclib` | `lld-link /dll /noimplib`, against the native or cross-toolchain libraries |
| module | `libh2game.dylib` | `h2game.dll` |
| exports | every global | only what is marked `H2_EXPORT` (see below) |
| stamp | unchanged | ends `target x86_64-pc-windows-msvc` |

**Code generation.** The Xbox package cannot pass `H2_OPT` (the console
computes the module stamp with it unset), so the Windows target's own
default is `-O2`; the stamp records the target's flags, so a cross-built
module and the console agree. `x86-64-v3` (AVX2, FMA, BMI1/2, LZCNT, MOVBE)
runs on Haswell and every Zen, the Series consoles' Zen 2 included; without
it the native x87 path's `__builtin_fma` was a call to the static UCRT's
software `fma` on every native FMUL, FDIV and FSQRT. MSVC targets default
to `errno` for math, which adds a call to every `sqrt`; the generated code
never reads `errno`, and the Apple targets already default to
`-fno-math-errno`. A CPU older than Haswell cannot load the module.

`lld-link` and `llvm-lib` are found through `H2_LLD` and `H2_LLVM` (set by
`env.sh`), then `PATH`, then Homebrew's usual prefixes
(`emit::compile::windows_tool`).

**Exports.** A DLL exports only what it marks, and at most 65,535 symbols.
The retail image has about 18,700 handlers, and they are reached through the
`h2gen_module` table anyway. `h2abi.h` defines
`H2_EXPORT` as `__declspec(dllexport)` on `_WIN32` and as nothing elsewhere.
It marks `h2gen_module`, `h2gen_module_abi_version`, `h2boot_install_v3`,
`h2x87bridge_install` and the test bridge's `h2bridge_*`. Mac objects have no `H2_EXPORT` effect.

**What was checked in the emitted C**:

- No `long` (32 bits under LLP64): the support headers use `<stdint.h>`
  types and the `ll` builtins. There is no `long double` (h2abi.h already
  forbids it).
- No sections, `visibility`, `weak` or `alias`.
- `__int128` (`h2u128`) is used only for bit operations inside C, never
  across the host boundary. It needs no compiler-rt helpers.
- `preserve_most` (h2fastmem.h's cold helpers), the `stmxcsr` and `"+x"`
  inline asm, and the native x87 and SSE paths all compile for
  x86_64-windows-msvc.

**Calling convention.** The host ABI is Microsoft x64 on both sides.
The Rust side declares every bridge and handler type `extern "C"`. Clang
compiles the C for the same triple. So both follow the platform C ABI. A
`TransferAbi` (28 bytes) is returned through a hidden pointer in RCX, and
`CpuAbi*` and the context arrive in RDX and R8. Nothing uses `sysv64`,
naked functions or hand-written trampolines. `__int128` and structs are
never passed by value across the boundary.

**Float ABI** (docs/recompiler/x87/float-abi.md). This is unaffected. Guest x87 state is
`X87Abi` bytes, native x87 and SSE use SSE2 and MXCSR as on Intel macOS,
and Windows' default MXCSR (0x1F80) is the same.

**The C runtime.** The module links the static CRT (libcmt, libvcruntime,
libucrt) and imports only from kernel32. The Xbox app container has no
desktop `vcruntime140.dll`, and the xwin splat has no Store CRT
(`vcruntime140_app`). The module keeps a CRT of its own; the generated C
passes no CRT state across the host boundary ([xbox.md](../uwp-host/xbox.md)).

## What Windows gets in the runtime

| Area | macOS / Unix | Windows |
| --- | --- | --- |
| guest RAM and faults | platform mappings and POSIX signal handlers | guarded VirtualAlloc reservations, private file views for restores, paged address translation and x64 vectored exception handling |
| local agent API | Unix domain sockets | pathname AF_UNIX sockets on Windows 10 version 1803 or later |
| generated game code | native object files and shared library | Cranelift fast tier or Clang, COFF objects and a DLL loaded through libloading |
| rendering | wgpu on Metal | wgpu default selection on desktop, DX12 in the Xbox app |
| host-owned surface (`app::embedded`) | `CAMetalLayer` | XAML `SwapChainPanel` (`app::embedded::host_surface`), the UWP seam |
| windowed shell, keyboard, mouse | winit | winit |
| gamepads | GameController, IOKit HID | gilrs, whose Windows backend is Windows.Gaming.Input, which UWP also has |
| audio | cpal on CoreAudio | cpal on WASAPI |
| data root | `~/Library/Application Support/h2recomp` | `%LOCALAPPDATA%\h2recomp` (`vfs::default_data_root`) |
| pipeline cache | `~/Library/Caches/h2recomp` | `%LOCALAPPDATA%\h2recomp\cache` |
| [utility-drive format](../../runtime/vfs/storage.md#filesystem-implementations) | descriptor-relative staged swaps and rollback | path-based staged swaps and rollback in the app's private directories |
| Live sockets (Live on) | BSD sockets | Winsock through ws2_32 (`live-hle/src/host_windows.rs`): `SOCKET` handles, `ioctlsocket`, `WSAPoll` with readiness translated to `poll`'s numbers, DWORD timeouts |
| movies (Bink, AVFoundation) | AVFoundation | compiled out: movies are skipped |
| `h2 emit` output lock | flock | std `File::lock` (LockFileEx) |
| perf sampler, HID | Mach and IOKit | x64 Windows sampler, gilrs for pads |
| Ctrl-C in `h2 play` | signal watcher | `SetConsoleCtrlHandler` (Ctrl-C, Ctrl-Break): the first stops the run, a second exits, a 20 s deadline (`play_cmd::watch_signals`) |
| live-server identity files | mode 0600 | the profile directory's ACL |

## Related

[xbox.md](../uwp-host/xbox.md) (the UWP app that runs this module), [building.md](../cli/building.md) (the `just` recipes), [linux.md](linux.md) (the other x86-64 target).
