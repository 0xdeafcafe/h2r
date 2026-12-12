# h2recomp · Halo 2 on macOS and Linux

**h2recomp (h2r) is a static recompiler for the original Xbox version of Halo 2.** It turns the executable on your disc into native code, runs it on a Rust runtime and draws the game with wgpu. No Xbox emulator required.

Play campaign co-op over [h2 live](docs/live/coop/live-coop.md), bring Halo 1 and Halo 3 maps into Halo 2, edit a level in Studio or play in VR on a Meta Quest 3.

**Bring your own Halo 2 disc image.** The executable and maps come from your copy. The build happens on your machine.

[Play](#run-it) · [Platforms](#platforms) · [Halo 1 and Halo 3](#halo-1-and-halo-3-in-halo-2) · [Studio](#studio) · [VR](#halo-2-in-vr) · [Live](https://live.forbes.red) · [Docs](docs/README.md)

<p align="center">
  <img src="docs/images/readme/coagulation.jpg" alt="Halo 2 on macOS, looking past blue base on Coagulation towards the ring" width="100%">
</p>

## What's in it

Play Slayer on Blood Gulch with Halo 2's vehicles. Take Halo 1's health bar to Guardian. Open a map in Studio, move the sun, walk the level and watch the shadows change.

Microsoft shut down Xbox Live for the original Xbox in 2010, so I wrote another. [h2 live](docs/live/live.md) has gamertags, friends, invites, OptiMatch, custom games, cloud saves and [campaign co-op](docs/live/coop/live-coop.md). Watch a match or look up a service record on [h2 Uplink](https://live.forbes.red/games/halo2). You can also [host the service yourself](docs/live/live-server/live-hosting.md).

| In the game | What you can do |
|---|---|
| [Graphics](docs/engine/native-render/post/graphics-options.md) | Pick a resolution, aspect ratio and field of view. Switch between Retail, Evolved and Dynamic lighting, with [day and night](docs/engine/native-render/lighting/day-night.md), 3D skies, clouds and reflections. |
| [Multiplayer bots](docs/live/bots/bots.md) | Fill a lobby with Clankers. They join as players and leave the local controller slots free. |
| [Game types](docs/formats/variants/community-gametypes.md) | Play Zombies, SWAT, Gun Game or Siege. Practise [superbounces](docs/live/superbounce/superbounce-guide.md) or write your own [rules script](docs/formats/rules/rules-engine.md). |
| [Firefight](docs/formats/firefight/firefight.md) | Fight waves of campaign AI on multiplayer maps. |
| [Forge](docs/extensions/forge/forge-editing.md) and [Theater](docs/live/theater-state/theater.md) | Fly the monitor, place objects and save a map variant. Replay a match through the game renderer with a free camera. |
| [Controls](docs/platform/input/input.md) | Remap the keyboard, mouse or pad. On a [DualSense](docs/platform/audio/playstation-audio.md), hear your footsteps and shield recharge through the controller speaker. |

<p align="center">
  <img src="docs/images/readme/zanzibar.jpg" alt="The beach at Zanzibar with a Warthog and a Ghost below the sea wall" width="49%">
  <img src="docs/images/readme/midship.jpg" alt="The central platform and gravity lifts on Midship" width="49%">
</p>

## Run it

Use an original Xbox Halo 2 XISO or full Redump image. Install Git LFS before cloning so Git checks out the media.

```sh
git lfs install
git clone https://github.com/0xdeafcafe/h2r.git
cd h2r
```

### macOS on Apple silicon

Install Rust with [rustup](https://rustup.rs/) and put Clang on your path. Replace `~/Downloads/halo2.iso` with the path to your image. Git ignores `disc/`.

```sh
mkdir -p disc
cp ~/Downloads/halo2.iso disc/halo2.iso
cargo h2 play disc/halo2.iso
```

The first run builds the game. Later runs reuse that build. Move with WASD, look with the mouse, press Enter for A, Escape for Start and Cmd+F for fullscreen.

To install `h2` and the offline tools, run these once from the checkout.

```sh
cargo install --locked --path crates/apps/cli
cargo install --locked --path crates/apps/h2-tools
```

| To start | Command |
|---|---|
| Offline | `h2 play disc/halo2.iso` |
| Online | `h2 play disc/halo2.iso --live` |
| Outskirts on Heroic | `h2 play disc/halo2.iso --level 03a_oldmombasa --difficulty heroic` |
| Ascension | `h2 play disc/halo2.iso --level ascension` |
| With frame timings | `h2 play disc/halo2.iso --frame-stats` |

For a Finder app, run `just mac-install iso=disc/halo2.iso`. The [build guide](docs/apps/cli/building.md) covers `just doctor`, the app bundles and the other targets.

### Linux and SteamOS

Use the [Buck2 build](docs/dev/buck.md) in a [devenv](https://devenv.sh) shell. Set the path to your ISO or a `.7z` containing it in `.buckconfig.local` at the root of the checkout.

```ini
[h2]
  disc = ~/Downloads/halo2.iso
```

```sh
devenv shell
buck2 run //ship/platform/linux:play
```

For a Steam Machine in Developer Mode, use [the SteamOS setup](docs/apps/app/steamos.md) and `buck2 run //ship/platform/steamos:run`.

## Platforms

| Target | What runs |
|---|---|
| [macOS](#macos-on-apple-silicon) and [Linux](#linux-and-steamos) | Native desktop game. The Mac renderer uses Metal. |
| [SteamOS](docs/apps/app/steamos.md) | A Steam Machine boots to the main menu. Steam Deck is untested. |
| [Windows](docs/apps/app/windows.md) | x64 desktop build. Booting from disc on a PC still needs verification. |
| [iPhone and iPad](docs/apps/h2host/ios.md) | Native app with touch controls on iOS 17 or later. |
| [Apple TV](docs/apps/h2host/tvos.md) | The menu, The Heretic and Zanzibar run at a few frames a second. |
| [Xbox Series X](docs/apps/uwp-host/xbox.md) | The Developer Mode app draws frames during boot. Controllers and levels are unverified. |
| [Meta Quest 3](#halo-2-in-vr) | The Mac runs the game and streams both eyes to the headset. |
| [Browser](docs/apps/h2-web/web-play.md) | [Open the room](https://live.forbes.red/couch) to inspect your disc and browse map tags locally. Browser gameplay is experimental. |

## Halo 1 and Halo 3 in Halo 2

Put the images you own beside `disc/halo2.iso`. The next `h2 play` imports them. [Studio’s Imports tab](docs/apps/studio/imports.md) shows which maps converted, what each conversion left out and how to retry one map.

| Image | What it adds |
|---|---|
| `mappack.iso` | The [Halo 2 Multiplayer Map Pack](docs/formats/content/map-pack.md). |
| `halo1.iso` | [Halo: Combat Evolved](docs/games/h1/README.md) for Xbox. All 13 multiplayer maps and ten campaign levels convert, including Blood Gulch and The Silent Cartographer. |
| `halo3.iso` | [Halo 3 multiplayer maps](docs/games/h3/import.md) from the Xbox 360 disc, including Guardian and Construct. |

Only Halo 2's executable is recompiled. The importers convert the other games' assets into **tags**, the records Halo uses for everything from a texture to a vehicle. Halo 2 runs the simulation. Each map keeps its own materials, textures and sky.

### Switch sandboxes

The **map** sets where you play. The **sandbox** sets what you play with. Try the same map twice with a different set of rules and equipment.

```sh
h2 play disc/halo2.iso --level bloodgulch --set game.sandbox=native
h2 play disc/halo2.iso --level bloodgulch --set game.sandbox=halo2
```

The first command loads Blood Gulch with Halo 1 equipment. The second loads the same canyon with Halo 2 equipment.

- **Custom games** → **Game Setup** → **Sandbox**. Choose **Native** to follow the map, pick **Halo 1**, **Halo 2** or **Halo 3**, or select **Custom** to mix the HUD, weapons, vehicles, characters and gameplay [independently](docs/games/h1/asset-store.md#settings).
- **Campaign** → **Skulls**. Choose the campaign sandbox and gameplay rules separately from multiplayer.
- **During play**, open the debug menu and choose **Settings → Sandbox → Apply to this game** to [reload the level](docs/extensions/agent/agent-api-sandbox.md) with your choices.

## Studio

[Studio](docs/README.md#studio) (`h2-editor`) is a native Halo 2 map and tag editor built with Rust and Dear ImGui. **World** shows the level through the game’s own camera and renderer.

Open Outskirts and select a Warthog. Follow its tags to the model, the shader and the bitmap. Turn on **World beside** to see a material change on the vehicle, then press **F5** to [play the map](docs/apps/studio/editor-play.md).

```sh
cargo run --release -p studio -- --disc disc/halo2.iso
```

| Work on | In Studio |
|---|---|
| [Maps](docs/apps/studio/blockout.md) | Start with a top-down sketch or block out a level on a grid. [Shape and paint geometry](docs/apps/studio/bsp-editing.md), edit collision, place spawns and set up [AI encounters](docs/apps/studio/encounters.md). |
| [Environment](docs/apps/studio/light-lens.md) | Move the sun, set the hour, adjust the ambient light and bounce in individual rooms, tune [clouds](docs/apps/studio/clouds-editor.md), [water](docs/apps/studio/water.md) and local lights. Compare against the original lighting and [bake a custom map](docs/apps/studio/light-bake-background.md) in the background. |
| [Tags](docs/apps/studio/tag-editing.md) | Search with Cmd+K. Browse by type or path, follow **Related** to see what uses a tag and use **Similar** to find other tags like it. Copy field groups across tags. [Preview edits](docs/apps/studio/live-editors.md) on a stage or in the level. |
| [Art and animation](docs/apps/studio/guide/editor-guide-content.md) | Edit [models](docs/apps/studio/model-editor.md), search a skeleton, key poses on a timeline and check animation loops. Preview [textures](docs/apps/studio/texture-editor.md), shaders, effects, HUDs, fonts and menu screens. |
| [Audio](docs/apps/studio/rich-editors.md#sounds-and-facial-animation) | Audition sounds, edit loops, time dialogue and lip sync, and turn text into [announcer lines](docs/apps/studio/announcer.md). |
| [Game setup](docs/apps/studio/game-setup.md) | Arrange campaign missions, skulls, variants and playlists. Edit Halo Script and game type scripts, build a Forge palette, plan Firefight dropship arrivals or stage Siege objectives. |
| [Cinematics](docs/apps/studio/cinematics.md) | Record a take, scrub the timeline, set up camera rigs and edit curves for motion and lighting. Retime shots and line up sound cues. Open [films and screenshots](docs/apps/studio/films.md) alongside the map. |
| [Playtests](docs/apps/studio/playtest.md) | Pick the sandbox and starting loadout, run bot matches and inspect routes, deaths and spawn pressure on the map. |
| [Projects](docs/apps/studio/project-history.md) | Create a local branch, review changes per asset, stage, commit and restore them in Git. Check a package before [sharing it over Live](docs/formats/content/maps.md). |
| [Chat](docs/apps/studio/studio-chat.md) | Use Claude or Codex through Rush to work in the open project, inspect changes and review renders. |

## Halo 2 in VR

For **Meta Quest 3**, the Mac renders a view for each eye. The [Quest app](ship/platform/quest/README.md#building) displays them through OpenXR and sends head and hand poses back over USB. Install the app, connect the headset, authorise ADB and run the following on the Mac.

```sh
h2 vr disc/halo2.iso --level ascension
```

If the game is already running on your Mac, open the headset app and press a Touch controller button. Confirm the **Switch to VR?** prompt to continue in the headset.

Look and aim independently, point at [menus](docs/extensions/game/vr-menu-panel.md) and use [tracked hands](docs/extensions/game/vr-head-look.md#hand-interactions) to pick things up. In [Studio’s VR editor](docs/apps/studio/vr-editor.md), switch between the headset and body cameras, adjust grips, remap controls and replay recorded motion.

## How it works

```text
Your Halo 2 disc
  ├── default.xbe → x86 → intermediate representation → C11 → Clang → native library
  └── maps        → tag store + sandbox → level
```

The [static recompiler](docs/recompiler/README.md) lifts about 18,700 functions. A [Rust runtime](docs/runtime/boot.md) supplies the Xbox kernel services, XAPI and audio. A function can be replaced at its original address, so the [Rust simulation](docs/engine/sim-rewrite.md) and the remaining recompiled game code run together.

The [native renderer](docs/engine/native-render/native-renderer.md) draws the scene with wgpu. The simulation ticks at 30 Hz. The [high frame rate work](docs/extensions/game/high-framerate.md) draws intermediate frames for 60 and 120 Hz displays.

The [game API](docs/extensions/agent/agent-api.md) lets you run a headless session with `h2 serve`, wait for a level to load and capture a frame with `h2 agent`. Studio has its own [editor API](docs/apps/studio/agent-api/agent-api.md). The [screenshot script](scripts/readme-screenshots.sh) uses both.

## Where to go next

- [Feature status and measurements](docs/features.md) · [Architecture](docs/ARCHITECTURE.md) · [Documentation index](docs/README.md) · [Short index for AI tools](web/public/llms.txt)
- [Remote builds and profiling](docs/apps/cli/lab.md) · [Command-line tools](docs/apps/h2-tools/cli-tools.md)
- [Contributing](CONTRIBUTING.md) · [Live web app](web/README.md) · [Self-hosting](docs/live/live-server/live-hosting.md)

## The legal bit

h2recomp is a free, non-commercial fan project. It is not affiliated with, endorsed by or sponsored by Microsoft, Xbox Game Studios, Bungie, 343 Industries or Halo Studios. Halo © Microsoft Corporation. All trademarks belong to their owners.

h2recomp was created under Microsoft's "[Game Content Usage Rules](https://www.xbox.com/en-US/developers/rules)" using assets from Halo 2 and Halo: Combat Evolved, and it is not endorsed by or affiliated with Microsoft.

Third-party media ships alongside the project's own code: the game's box art on the room's case and disc, the menu score, the recreated console sounds and boot animation, dashboard designs, fonts and the GitHub mark. Whose is whose, and on what terms each ships, is listed in [THIRD_PARTIES.md](THIRD_PARTIES.md). Game executables and maps come from your own disc. To play, you need your own legally obtained copy of the game, and h2recomp builds everything from that disc image on your machine. The only screenshots here are the docs' own, rendered from my disc by scripts and stored in Git LFS. [How the README media is made](CONTRIBUTING.md#readme-media)

The code here is under the [WTFPL](LICENSE). It covers this repository's own code, never Halo 2: the disc, its maps and everything derived from them stay yours to supply. Fonts bundled with the editor keep their own licences, alongside them in [crates/apps/studio/assets/fonts](crates/apps/studio/assets/fonts).
