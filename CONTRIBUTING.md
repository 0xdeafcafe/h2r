# Contributing

## Building

You need a stable Rust toolchain. Build the workspace with `cargo build
--workspace`. The `h2` command-line tool is available as `cargo h2 <command>`.

## The disc

Put your own disc image in `disc/`, which is
git-ignored, or point `H2_DISC` at it. The `h2` commands pick it up from there.
Tests that need the disc are marked `#[ignore]`. Downloaded tool data lives in
`.tools/`, which is git-ignored too.

Except for the presentation media listed below, do not commit game data or anything derived from it. That includes disc
images, extracted files, XBE or map files, Zword stores and exports, Ghidra projects, and
any output produced from them, even small snippets. If you are unsure whether
something is derived from the disc, leave it out.

The project includes the web menu's presentation assets in Git LFS: the room (`room.glb`, `xbox.glb`, `env.webp`, `cover.webp`, `xbox-boot.mp4` and the sounds under `sound/`) under `web/public/halo2/room/`. What's whose is listed in `THIRD_PARTIES.md`.

The finished ick app icon at `crates/apps/app-icon/assets/ick.png` and its
splash portrait at `crates/apps/studio/assets/about/cortana.png` are
also presentation media. Keep source captures and game data out of Git.

Scripted documentation screenshots and gameplay footage are also permitted.
Render them from your own disc with a script in `scripts/` and commit the
finished media under `docs/images/`. Images go through Git LFS by default.
`.gitattributes` keeps ick's embedded icon, portrait and About photo in regular Git.
Run `git lfs install` once.
Keep raw frame sequences, one-off screenshots, debug frames and test captures
out of Git.

### README media

On macOS, use `jq` and `sips` to reproduce the README stills.
Set `IMAGE_DIR` to the directory containing your game build.
The game shots use a Clang image built at `H2_OPT=2` and the game API's
`render.view` and `render.capture`. The Studio shot uses `h2 tags extract`
(from `h2-tools`) to index Outskirts, then opens the Warthog animation
through `shell.open`, `chain.open` and `shell.capture`. Both use
temporary data directories. Pass `--disc` if your ISO is outside `disc/`
and `--dest` to preview the results outside the checkout.

```sh
scripts/readme-screenshots.sh --out-image "$IMAGE_DIR" --only coagulation,zanzibar,midship --settle 1
scripts/readme-screenshots.sh --only studio --editor target/release/h2studio
```

`scripts/readme-video.sh` captures a six-second clip per level from an
existing game image. Pass the image with `--out-image`, match its build's
`H2_OPT` (default 2), and pass your ISO with `--disc` if needed. The
script uses `h2 serve` and `jq` to wait for gameplay, hide the HUD, move
the camera and capture the display through the agent API.

`--fps 30|60|120` selects the capture rate (default 30). The camera moves
at the game's 30 Hz tick rate and the game renders the in-between
frames. `--size 3840x2160` takes a centered 16:9 crop of the 6× render.
`--scale` can increase the game's render scale for a smaller output.
Use `--dest` to keep the raw frames outside the checkout.

`scripts/readme-art.sh` takes the captured frame folders via `--frames`.
It writes `header.webp`, `header@2x.webp` and `gameplay.webp` under
`docs/images/readme/` by default. The embedded gameplay WebP uses 1280×720
at 30 fps. If a level has no clip, the script uses its JPEG from
`scripts/readme-screenshots.sh`. Install `jq` and `webp` with Homebrew.
The images are built by `scripts/agent-drive readme-art` (Go), encoding through `cwebp` and `img2webp`.

`--master <dir>` also writes a `clip-<level>.mp4` for each captured level
and a joined `gameplay.mp4`. FFmpeg with libx265 encodes the source
dimensions and frame rate, including 3840×2160 at 120 fps. Keep the
masters outside Git and commit only the final documentation media
under `docs/images/**` in Git LFS.

## Docs

A change that alters behaviour, an interface, a switch, an environment
variable or a path that a doc names updates that doc in the same branch. The
rules are the section "Keep the docs current" in [AGENTS.md](AGENTS.md) and
[docs/meta/docs-style.md](docs/meta/docs-style.md). Every `H2_*` variable the
code reads is listed in [docs/runtime/switches.md](docs/runtime/switches.md).
Run `cargo xtask docs-check` before you push; it needs only git and
the xtask build. To see or drive the running game or the editor, use the agent API
(`h2 agent`, [docs/extensions/agent/agent-api.md](docs/extensions/agent/agent-api.md);
[docs/apps/studio/agent-api/agent-api.md](docs/apps/studio/agent-api/agent-api.md)) rather than screen
scraping or one-off debug hooks.

## Checks

Run `scripts/check.sh` before you push. It runs `cargo fmt --check`, `cargo
clippy` with warnings treated as errors, and `cargo test --workspace`, and it
stops at the first failure.

- `scripts/check.sh --fix` applies `cargo fmt` and `cargo clippy --fix` first.
- `scripts/check.sh --crate <name>` limits the checks to one package.
- `just check` runs the same script; `just test` runs the workspace tests.

Tests that need the disc are skipped by default. To run them, put the disc in
place and run:

```sh
cargo test -- --ignored
```

## Crates

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for what each crate is for
and how they fit together.

## Commits

Write the subject in the imperative mood, for example "Add tag loader for
bitmaps", and keep it short. If the change needs explaining, add a plain body
after a blank line: a few sentences of prose saying what changed and why.
