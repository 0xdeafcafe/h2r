# Building every target with `just`

Status: Built. A guide to the root `justfile`.
Code: `justfile`, `scripts/doctor.sh`. Tests: `scripts/tests/just_test.sh`.
Switch: `H2_ISO`, `H2_DISC`, `H2_MAPPACK`, `H2_OPT` and the toolchain variables, see [switches.md](../../runtime/switches.md).

The root `justfile` is one front door for building each target from your own
disc. It is a thin layer: each recipe resolves the disc image and the
arguments, then calls the command the platform's own doc describes
(`cargo h2`, `platform/*/build.sh`, `xcodebuild`, `devicectl`). Those docs
stay the reference for what each piece is: [app.md](../app/app.md) for the Mac,
[tvos.md](../h2host/tvos.md), [ios.md](../h2host/ios.md), [windows.md](../app/windows.md) and
[xbox.md](../uwp-host/xbox.md).

```sh
brew install just
just              # the recipes, grouped, one line each
just doctor       # what is installed and what is missing, with the install command
```

## Inputs

| Input | From, in order | Default |
| --- | --- | --- |
| the Halo 2 disc | `iso=PATH` on the recipe, `just iso=PATH <recipe>`, `H2_ISO`, `H2_DISC` | `disc/halo2.iso` |
| the Multiplayer Map Pack disc | `mappack=PATH`, `just mappack=PATH <recipe>`, `H2_MAPPACK` | `disc/mappack.iso`, when it is there |

`H2_MAPPACK=0` (or `false`, `no`, `off`) means no map pack, as it does for
`h2 play`. A path that does not exist stops the recipe with the variable it
came from. `just inputs` prints what the recipes would use.

Recipes take `key=value` arguments after their name, in any order:
`just tvos maps=all module=skip`. An unknown key or a bare word stops the
recipe and lists the keys it takes.

## Recipes

| Recipe | What it runs | Needs (`just doctor` checks) |
| --- | --- | --- |
| `doctor` | `scripts/doctor.sh`: each target's prerequisites, ok or MISSING with the install command; free disk | nothing |
| `inputs` | prints the disc and map pack the recipes would use | |
| `mac [iso=]` | `cargo h2 build`: the game module for this Mac, in `$TMPDIR/h2boot` | Rust (the pinned version), clang |
| `mac-play [iso= mappack= out= profile= perf= timings=]` | Builds and runs `h2 play` in the checkout's Cargo target. Imports a map pack kept elsewhere first. | as `mac` |
| `mac-install [iso=]` | `ship/platform/macos/install.sh` packages the installed `h2` executable and the disc path in `~/Applications/Halo 2.app` and registers Live session links with macOS | macOS, the desktop CLI on PATH, the player's disc |
| `tvos [maps= module= iso= mappack=]` | `ship/platform/tvos/build.sh`: runtime, module, disc and boot cache in `ship/platform/tvos/build/` | Xcode, the appletvos SDK, rust-src |
| `tvos-install [device=]` | `xcodebuild`, `devicectl device install app`, then `devicectl device process launch --console` | a signing team in `ship/platform/tvos/Local.xcconfig`, a paired Apple TV |
| `ios [maps= module= iso= mappack=]` | `ship/platform/ios/build.sh`, as `tvos` | Xcode, the iphoneos SDK, rust-src |
| `ios-install [device=]` | as `tvos-install`, for `H2iOS` | a signing team in `ship/platform/ios/Local.xcconfig`, a paired iPhone or iPad |
| `windows-dll [iso= out=]` | `ship/platform/windows/env.sh`, then `H2_EMIT_TARGET=windows cargo h2 build` into `out` (default `$TMPDIR/h2windows-gen`): `h2game.dll` and its stamp | llvm@22, lld@22, xwin and its splat |
| `xbox [module= iso=]` | `ship/platform/xbox/build.sh`: the signed `h2recomp.msix` | as `windows-dll`, plus makemsix, osslsigncode, openssl |
| `xbox-deploy [ip=]` | `ship/platform/xbox/deploy.sh` with `H2_XBOX=ip` (default: `H2_XBOX`) | a console in Dev Mode, its Device Portal password in the keychain |
| `test [cargo args]` | `cargo test --workspace` | Rust |
| `check [--fix \| --crate NAME]` | `scripts/check.sh`: fmt, clippy, tests | Rust |
| `check-windows` | `cargo check -Zbuild-std --target x86_64-pc-windows-msvc --workspace` under `env.sh` | as `windows-dll` |
| `clean-device-builds` | removes the `build` directories under `ship/platform/tvos`, `ship/platform/ios` and `ship/platform/xbox`, and the `DerivedData` of tvOS and iOS | |

### Arguments

- `profile=play|release` selects the Mac play build. The default `play`
  profile enables incremental compilation. `release` selects the lab's
  Rust profile for a paired build comparison.
- `perf=on` enables the CPU sampling profiler for Mac play. `timings=on`
  writes Cargo's compilation timeline and prints its path.
- `out=DIR` passes the existing game image directory to `h2 play`. Reusing
  it with the same tier and optimisation lets play check the existing stamp.
- `module=build|skip` (default `build`): `skip` keeps the existing game
  module (`build.sh --no-module`). The module build is the slow part, a
  full-image lift, emit and clang; rebuild it whenever the generator, the
  runtime ABI or `Cargo.lock` changes, or the app refuses the stamp.
- `maps=demo|all` (default `demo`), for `tvos` and `ios`; see below.
- `device=NAME`: the name `xcrun devicectl list devices` shows. Without it,
  the one paired, reachable device of the right kind is used; with none or
  several, the recipe says so and lists them.
- `ip=ADDRESS`: the Xbox's address, as `H2_XBOX` takes it.

## Maps on Apple TV and iPhone: `maps=demo|all`

`maps=demo` is what the apps have always carried: the menu, the shared maps,
The Heretic and Zanzibar (`h2host::layout::DISC_FILES`, about 1 GB).
Choosing another level fails to load it.

`maps=all` carries every map:

- **The disc**: the packer (`crates/apps/h2host/examples/pack.rs --maps all`)
  copies the whole disc into `build/disc/`, which the app serves as D:
  (`vfs::DirDiscBackend`), as the Mac serves the image itself.
- **The map pack**: it is not disc content but hard-disk content. On the Mac,
  `h2 play` imports `mappack.iso` into the data root's emulated hard disk as
  nine 1.0 content packages, one per map, each with its own `patch.lvl`
  ([../game/map-pack.md](../../formats/content/map-pack.md) section 8):
  `<data>/disk/Partition1/TDATA/4D530064/$c/<offer id>/`. `build.sh` runs the
  same import (`h2 import-mappack --no-update`) into
  `build/bootcache/h2data/`, which the bundle carries. At launch the app
  copies that tree into its data root (`h2host::maps::seed`, from
  `Layout::prepare`): Caches on tvOS, Documents on iOS. Files already there
  with the right size are kept, and the game's own writes are never touched.
  On APFS the copy is a clone, so it takes no extra space until one side
  changes.

Size: the whole disc is about 4.3 GB as an XISO, and the map pack's maps come
on top. Expect 7 GB or more in `platform/<target>/build`, in the app and on
the device, and a long install over the network. On tvOS the map pack is in
Caches, which tvOS may purge when it is short of space; the app copies it
back from the bundle at the next launch (saves in Caches are not restored).
On iOS it is in Documents, so it counts towards device backups.

Going back to `maps=demo` removes what `all` added: the packer deletes the
disc files it does not want (`h2host::maps::prune`) and `build.sh` removes
the seed. A device that already has the map pack in its data root keeps it.

## Prerequisites by target

`just doctor` checks all of these and prints the install command for each
one that is missing:

- **Inputs**: the disc image; the map pack image (optional).
- **Mac**: `rustc` at the version in `rust-toolchain.toml` or newer; clang.
- **Apple TV, iPhone and iPad**: Xcode selected (`xcode-select -p`), the
  appletvos and iphoneos SDKs, rust-src (`-Zbuild-std`), a
  `DEVELOPMENT_TEAM` in each `platform/<target>/Local.xcconfig`, an Apple
  Development signing identity, and a paired device of each kind
  (`devicectl`). xcodegen only matters to regenerate the Xcode projects.
- **Windows**: llvm@22 (`clang-cl`, `llvm-lib`), lld@22 (`lld-link`), xwin,
  and the CRT and SDK splat in `H2_XWIN` (default `$TMPDIR/xwin`).
- **Xbox**: `ship/platform/xbox` on the checkout, makemsix (`H2_MAKEMSIX`, `PATH`,
  then `$TMPDIR/msix-tools/bin`), osslsigncode, openssl.
- **Disk**: 12 GB free for the repository (a `maps=all` device build) and
  5 GB in `$TMPDIR` (the generated C and objects). `just clean-device-builds`
  and deleting `$TMPDIR/h2*-gen` free most of it.

## Target directories

The cross builds use cargo target directories of their own, because
`RUSTC_BOOTSTRAP` and `-Zbuild-std` would otherwise invalidate the host
build's artifacts, and back. Each can be moved (to another volume, say):

The variables are listed under Cross-build target directories in [switches.md](../../runtime/switches.md#cross-build-target-directories).

## The `h2` command

`.cargo/config.toml` defines an alias, so `cargo h2 <command>` is
`cargo run --profile play -q -p cli -- <command>`: the `play` profile is
release with incremental builds, so a local run after an edit recompiles
only what changed and shares the target's `play` objects with
`cargo build --profile play`. Perf numbers come from `h2 lab`, which builds
`--release` on its host. The offline map, tag and
script tools (`rules`, `variants`, `maps`, `tags`, `firefight`, `forge
build`, `hud`, `shader` and the rest) are a second binary, `h2-tools`, that
`h2` runs with the same words; `cargo h2-tools <tool>` builds and runs only
that one ([cli-tools.md](../h2-tools/cli-tools.md)). Install both, into one directory:

```sh
cargo install --locked --path crates/apps/cli
cargo install --locked --path crates/apps/h2-tools
```

The lab (`h2 lab ...`, [lab.md](lab.md)) is a third binary, `h2-lab`, built
only on the machines that drive or host lab jobs: `cargo build --release -p
h2-lab`, or `cargo h2-lab <command>`. It is not installed with `h2`.

```sh
cargo h2 info                    # title, sections, libraries
cargo h2 ls                      # files on the disc
cargo h2-tools maps              # map headers and tag counts
cargo h2-tools tags <map> [group] # tags in a map
cargo h2 extract                 # copy the disc's files to disc/extracted/
cargo h2 analyze                 # function discovery and coverage
cargo h2 lift --stats            # lowering coverage
cargo h2 emit --out $TMPDIR/h2gen   # generate C and build the host library
cargo h2 h1 info disc/halo1.iso  # Halo 1 map headers (your own Halo 1 disc)
```

`emit` is slow and writes about 1 GB, so point `--out` at scratch space.
Unchanged output is cached ([BUILD-CACHE.md](../../recompiler/emit/build-cache.md)).
`cargo h2` with no arguments prints every command, including the tag
decoders (`tag`, `bitmap`, `sound`, `strings`, `ui`, `hs` and more).

Profiling and benchmarks need the `perf` feature, which the alias does not
pass ([profiling.md](../../tools/perf/profiling.md)):

```sh
cargo run --release -p cli --features perf -- bench list
cargo run --release -p cli --features perf -- bench --only hot-loop
cargo run --release -p cli --features perf -- profile hot-loop/memory --seconds 5 --out $TMPDIR/prof
```

## The store

`h2 build` extracts the disc into the asset store after it has built the
image: `tag_repo_build::compile::prepare` on `<data>/tags`, with progress on
stderr, then the disc's files that are not maps copied to `<data>/disc/`
once per image (`crates/apps/cmd-dev/src/store_prepare.rs`). `h2 package prepare` runs it too, before the packages' convert items.
`h2 play`, `h2 run` and `h2 serve` only look before they boot
(`store_prepare::plan_only`, `compile::Options::plan_only`): a stale store
or a map not converted is one line naming `h2 package prepare`, nothing is
extracted or converted in a game about to draw, and the boot never fails.
With nothing stale the look costs a stat of each map file. The same step keeps
the store's asset catalogue (`<data>/tags/assets.idx`) current: rebuilt
after every extraction, written when missing or stale, with a line for
what it wrote; `h2 tags catalogue` rebuilds it by hand and prints the
variants by group. The slim host build
(`--profile host`) does not extract. The design is
[asset-store.md](../../tools/workspace/asset-store.md), "Extraction on compile".

## Ghidra

Ghidra is a second opinion and a browser. The pipeline never depends on it
at build time.

```sh
scripts/setup-ghidra.sh     # Ghidra 12.1.4 + XboxDev XBE loader + ghidra-cli, into .tools/
scripts/ghidra-export.sh    # import + analyse once, write disc/ghidra-functions.tsv
cargo h2 analyze --against disc/ghidra-functions.tsv
scripts/ghidra decompile <address>
```

Ghidra is pinned to 12.1.4 because the XBE loader only loads on the
version it was built for.

`h2 ghidra build` imports the XBE and applies what the repository knows
about it ([ghidra.md](ghidra.md)).

## CI

Public code builds in CI on every push to `master` and pull request, one
workflow per platform: [buck.yml](../../../.github/workflows/buck.yml)
(`//crates/apps/cli:h2` through Buck2, and `update-buck.py --check`,
[buck.md](../../dev/buck.md#ci)), [ios.yml](../../../.github/workflows/ios.yml)
([ios.md](../h2host/ios.md#ci)), [xbox.yml](../../../.github/workflows/xbox.yml)
([xbox.md](../uwp-host/xbox.md#building)) and
[windows.yml](../../../.github/workflows/windows.yml)
([windows.md](../app/windows.md#windows-ci)); [ci.yml](../../../.github/workflows/ci.yml)
covers the repo checks and macOS (clippy and the tests), and
[linux.yml](../../../.github/workflows/linux.yml) the Linux desktop host. Every Rust job runs the compiler `rust-toolchain.toml` pins, installed
by rustup (`scripts/ci/install-rust.sh`, on every runner) and named in
`RUSTUP_TOOLCHAIN`, and prints `rustc -V`. The Linux workflow and the
Live deploy's build jobs compile through sccache, the others with no
rustc wrapper ([build-speed.md](../../dev/build-speed.md#ci)). No workflow touches the disc,
so none builds the game module: the iOS and Xbox jobs stop at the runtime.

Jobs that need the Git LFS files pull them through `.github/actions/lfs`,
which caches them by object id; the Windows jobs share
`.github/actions/windows-toolchain` (Rust, MSVC, LLVM 22). Each workflow
cancels its older run on the same branch.

## Tests

`scripts/tests/just_test.sh` runs the justfile in a scratch copy of the
repository whose build scripts, cargo, xcodebuild and xcrun only print what
they were asked to do, and checks the arguments each recipe passes on. The
packer's `maps` logic (subset, seed, prune) is unit-tested in
`crates/apps/h2host/src/maps.rs`.
