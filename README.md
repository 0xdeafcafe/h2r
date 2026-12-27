# h2recomp · Halo 2 on macOS and Linux

Halo 2. The original Xbox one, from 2004. Recompiled to run natively on macOS and Linux. Bring your own disc.

On top of that: bots, the original multiplayer back online, a rewritten lighting and simulation engine with dynamic bounce lighting, VR, and [ick](#studio), a whole new editing suite built so agents can drive it as well as you can.

I wrote a static recompiler that takes `default.xbe` off your Halo 2 disc, lifts all 18,700-odd functions to C and gets Clang to compile the lot into a native library. A Rust runtime stands in for the Xbox underneath it, with a [wgpu renderer](docs/engine/native-render/native-renderer.md). No emulator in sight.

You can also play Blood Gulch from Halo 1, with Halo 2's vehicles, in VR. Or play Slayer on Guardian from Halo 3 with Halo 1's health bar. Any level from any of the three games, with any game's weapons, vehicles, enemies, HUD and physics. It's all running in Halo 2.

[Play](#run-it) · [Browser](#in-the-browser) · [Platforms](#platforms) · [Halo 1 and Halo 3](#halo-1-and-halo-3-in-halo-2) · [Studio](#studio) · [Lighting](#dynamic-lighting-and-day-night-cycles) · [VR](#halo-2-in-vr) · [Live](https://live.forbes.red) · [Docs](docs/README.md)

<p align="center">
  <img src="docs/images/readme/coagulation.jpg" alt="Halo 2 on macOS, looking past blue base on Coagulation towards the ring" width="100%">
</p>

## What's in it

**Xbox Live.** Microsoft turned it off for the original Xbox in 2010, so I wrote another one. [h2 live](docs/live/live.md) does gamertags, friends, invites, OptiMatch, ranked games, custom games and cloud saves. You can even [play the campaign co-op over Live](docs/live/coop/live-coop.md) (the original only did split screen).

[h2 Uplink](https://live.forbes.red/games/halo2) is the stats site. Look someone up, go through their games and watch one back. The whole thing runs on Cloudflare Workers, or you can [host it yourself](docs/live/live-server/live-hosting.md).

**Clankers.** [Bots](docs/live/bots/bots.md) that join the lobby as players. You can fill a game with them and still have all four controller ports free.

**[Forge](docs/extensions/forge/forge-editing.md), [Firefight](docs/formats/firefight/firefight.md) and [Theater](docs/live/theater-state/theater.md).** Fly about as the monitor, move things around and save your own map variant. Fight waves of campaign AI on a multiplayer map. Watch the whole thing back through the game's renderer, from wherever you like.

**[Game types](docs/formats/variants/community-gametypes.md).** Zombies, SWAT, Gun Game, Siege and quite a few more. Each one's a [script](docs/formats/rules/rules-engine.md), so you can write your own. There's an entire game type for [practising superbounces](docs/live/superbounce/superbounce-guide.md).

**[Controls](docs/platform/input/input.md).** Keyboard and mouse, or a pad. You can remap the lot. If you've got a [DualSense](docs/platform/audio/playstation-audio.md), your footsteps and shields recharging come out of the speaker on the controller.

<p align="center">
  <img src="docs/images/readme/zanzibar.jpg" alt="The beach at Zanzibar with a Warthog and a Ghost below the sea wall" width="49%">
  <img src="docs/images/readme/midship.jpg" alt="The central platform and gravity lifts on Midship" width="49%">
</p>

## Run it

You'll need your own copy of Halo 2 for the original Xbox. An XISO or a full Redump image will do. Install Git LFS before you clone the repo.

```sh
git lfs install
git clone https://github.com/0xdeafcafe/h2r.git
cd h2r
```

### macOS on Apple silicon

Get Rust via [rustup](https://rustup.rs/) (the repo pins the version) and Clang on your `PATH`. Stick the ISO in `disc/`. It's git-ignored.

```sh
mkdir -p disc
cp ~/Downloads/halo2.iso disc/halo2.iso
cargo h2 play disc/halo2.iso
```

The first run compiles the game from your disc. You only pay for that once per build. WASD to move, mouse to look, Enter for A, Escape for Start and Cmd+F for fullscreen.

If you'd like `h2` and Studio on your `PATH`, install them and the offline tools from the checkout. `cargo h2 update` builds `h2` and `h2studio` in the checkout's own target, copies both into `~/.cargo/bin` and builds the game from your disc.

```sh
cargo h2 update
cargo install --locked --path crates/apps/h2-tools
```

After a pull, `h2 update --pull` rebuilds only what changed, updates the game image only when the recompiler or its inputs changed, and reinstalls both (`--dry-run` says what would rebuild). See [Fast update](docs/apps/cli/building.md#fast-update).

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

### In the browser

[live.forbes.red/couch](https://live.forbes.red/couch) is a room with an Xbox in it. Click the Xbox and open your own Halo 2 ISO. The page reads it on your machine and nothing is uploaded. Playing there is experimental: the page recompiles your disc's code to WebAssembly in the tab and draws with WebGPU, so use a Chromium browser.

To run the page from a checkout, build the game's modules and start the dev server.

```sh
scripts/game-web.sh      # needs the wasm32-unknown-unknown target, wasm-bindgen-cli 0.2.130 and LLVM's clang
cd web && bun install && bun run dev
```

Then open http://localhost:5174/couch. `bun scripts/halo2/game-boot.mjs --iso ../disc/halo2.iso --out shots` boots it in Chrome and reports how far it got. The [browser guide](docs/apps/h2-web/web-play.md) has the rest.

### Windows

Build it on the PC. Install stable x64 MSVC Rust, Visual Studio Build Tools (the "Desktop development with C++" workload and a Windows SDK) and LLVM 22 for x64 Windows. Then, in an **x64 Native Tools Command Prompt** at the checkout:

```bat
set "PATH=%ProgramFiles%\LLVM\bin;%PATH%"
cargo build --release -p cli
target\release\h2.exe play "D:\Games\Halo 2.iso"
```

The first start builds the game from your disc, which takes a few minutes. It needs Windows 10 version 1803 or later and a DirectX 12 GPU. Booting a disc through to the menu on a real PC is still unverified; [the Windows page](docs/apps/app/windows.md) says what is checked. The helper scripts (`just`, `scripts/`) are bash and are not needed for this.

## Platforms

| Target | What runs |
|---|---|
| [macOS](#macos-on-apple-silicon) and [Linux](#linux-and-steamos) | Native desktop game. The Mac renderer uses Metal. |
| [SteamOS](docs/apps/app/steamos.md) | A Steam Machine boots to the main menu. Steam Deck is untested. |
| [Windows](#windows) | x64 desktop build, built on the PC. Booting from disc on a PC still needs verification. |
| [iPhone and iPad](docs/apps/h2host/ios.md) | iOS 17+, touch or controller. Load the disc from Files or bundle it. |
| [Apple TV](docs/apps/h2host/tvos.md) | Controller and remote support, full disc or separate ISO. Performance is experimental. |
| [Xbox Series X](docs/apps/uwp-host/xbox.md) | The Developer Mode app draws frames during boot. Controllers and levels are unverified. |
| [Meta Quest 3](#halo-2-in-vr) | Stream stereo from the Mac or try [standalone](docs/apps/h2host/quest.md) on a virtual screen. |
| [Browser](#in-the-browser) | [Open the room](https://live.forbes.red/couch) to inspect your disc and browse map tags locally. Browser gameplay is experimental. |

Use **Studio → Home → Device builds** to package, install and debug.
From the root, `just doctor` checks the tools. `just ios-install maps=external`
builds from your disc and keeps the ISO outside the signed app. Pick it in
Files on the device, or use `just ios-data` to send it with the map pack.
See [device recipes](docs/apps/cli/building.md) for every target.

## Halo 1 and Halo 3 in Halo 2

Got the other discs? Stick the images next to `disc/halo2.iso`. The next time you run `h2 play` it'll pick them up. [Games in Studio](docs/apps/studio/design/games.md) tells you what converted and what got left out, and tries again what failed.

| Image | What it adds |
|---|---|
| `mappack.iso` | The [Halo 2 Multiplayer Map Pack](docs/formats/content/map-pack.md). |
| `halo1.iso` | [Halo: Combat Evolved](docs/games/h1/README.md) for Xbox. All 13 multiplayer maps and ten campaign levels convert, including Blood Gulch and The Silent Cartographer. |
| `halo3.iso` | [Halo 3](docs/games/h3/import.md) from the Xbox 360 disc. Includes 11 multiplayer maps and experimental imports of the nine campaign missions. |
| `h3x/` | A folder of loose Halo 3 Xbox 360 `.map` files, such as DLC maps. They [import with `halo3.iso`](docs/games/h3/import.md#loose-maps), which has the shared maps they need. |

I've only recompiled Halo 2. The importers take the maps, textures, models, sounds and so on from the other discs and turn them into Halo 2 **tags** (Halo's name for the bits of data that describe everything from a bitmap to a Warthog). Halo 2 runs the game. [Conversion and playthroughs are tracked separately](docs/features.md).

### Mix and match

Say you want to play Blood Gulch. Which Warthog do you get? That depends on the sandbox.

```sh
h2 play disc/halo2.iso --level bloodgulch --set game.sandbox=native
h2 play disc/halo2.iso --level bloodgulch --set game.sandbox=halo2
```

The first one's Halo 1's. Quit and run the second command and you've got Halo 2's Warthog, on exactly the same map.

That's the whole lot at once. You can also pick each part on its own. Take a level from any game, then say where each of these comes from: **Halo 1**, **Halo 2**, **Halo 3** or **Native** (whatever the level came with).

| Pick | What it swaps | Setting |
|---|---|---|
| Level | Any multiplayer map or campaign mission from any disc you've imported | `--level` |
| HUD | The HUD, its alarms and the announcer | `game.sandbox.hud` |
| Weapons | Guns, grenades, equipment and your first-person arms | `game.sandbox.weapons` |
| Vehicles | Warthogs, Ghosts, Banshees and the rest | `game.sandbox.vehicles` |
| Player | Who you play as, falling damage, the sounds you make in water | `game.sandbox.bipeds` |
| Enemies | The campaign's Grunts, Elites, Jackals and Flood. They keep the level's AI and get the other game's bodies | `game.sandbox.characters` |
| Physics | Movement, vehicle handling, damage and health. Halo 1 gets you health packs and a health bar. Halo 2 and 3 recharge | `game.sandbox.gameplay` |

The campaign has its own copy of each (`game.sandbox.campaign.hud`, `.weapons`, `.vehicles`, `.bipeds`, `.gameplay`), so missions and custom games can play differently. A few to try:

```sh
# Old Mombasa from Halo 2, played as Halo 1: the pistol, the health bar, Halo 1's Warthog
h2 play disc/halo2.iso --level 03a_oldmombasa --set game.sandbox=halo1

# The Silent Cartographer from Halo 1, with Halo 2's Covenant and Halo 3's guns
h2 play disc/halo2.iso --level b30 --set game.sandbox.characters=halo2 --set game.sandbox.campaign.weapons=halo3

# Guardian from Halo 3, with Halo 1's HUD and Halo 1's physics
h2 play disc/halo2.iso --level halo3_guardian --set game.sandbox.hud=halo1 --set game.sandbox.gameplay=halo1

# Coagulation from Halo 2, with Halo 3's vehicles and Halo 1's weapons
h2 play disc/halo2.iso --level coagulation --set game.sandbox.vehicles=halo3 --set game.sandbox.weapons=halo1
```

Only the games you've imported show up. If a game has nothing to swap in for something, the level keeps its own or leaves it out. The [sandbox table](docs/games/h1/asset-store.md#mixed-sandboxes) has the details.

The same picks are in the menus:

- **Custom games** → **Game Setup** → **Sandbox**. Choose **Native** to follow the map, pick **Halo 1**, **Halo 2** or **Halo 3**, or select **Custom** to mix the HUD, weapons, vehicles, characters and gameplay [independently](docs/games/h1/asset-store.md#settings).
- **Campaign** → **Skulls**. Choose the campaign sandbox and gameplay rules separately from multiplayer.
- **During play**, open the debug menu and choose **Settings → Sandbox → Apply to this game** to [reload the level](docs/extensions/agent/agent-api-sandbox.md) with your choices.

## Dynamic lighting and day-night cycles

You can play at whatever resolution, aspect ratio and field of view you like. For [lighting](docs/engine/native-render/post/graphics-options.md), **Retail** uses the lightmaps the game shipped with. **Evolve** lights the level as you play, right down to the light bouncing off the walls.

Set **Video → Graphics → Lighting** to **Evolve** and try a game of Siege on Zanzibar with **Game Setup → Quick Options → Day-night cycle** set to **On**. The shadows move with the sun. The sky, fog and clouds change colour as it sets and eventually the moon takes over. By default you get a whole day in 24 minutes of game time.

If you want it to be half five in the afternoon every time you load the map, open [**Environment**](docs/apps/studio/time-of-day.md) in Studio, pick **Static**, set the time to **17:30** and hit **Save environment**. That's saved locally for that map. **Cycle** lets you pick the start time and how long a day takes.

A game type can turn the clock on with `day_night = true` in its [settings block](docs/formats/variants/rules-variants.md#quick-options-in-the-lobby). **Map default** gives you the [map's own lighting](docs/engine/native-render/lighting/day-night.md#map-and-match-defaults) back.

## Studio

[Studio](docs/README.md#studio) is ick (the binary is `h2studio`, launched with `h2 studio`), the editor. It's a native Rust app built with Dear ImGui, and the level you're looking at in **World** is the actual game.

Open Outskirts, pick a Warthog and have a poke around. From the vehicle you can get to its model, from there to the shader on the tyres and from there to the bitmap. Turn on **World beside** and you can see what your edit looks like on the Warthog, in the level, as you make it. Press **P** to [play from the camera](docs/apps/studio/editor-play.md#edit-and-play). Press it again to go back to editing.

Run `h2 studio`. From a checkout, `cargo h2 studio` builds the editor beside `h2` and opens it on `disc/halo2.iso` (or `$H2_DISC`); `--disc` picks another image.

```sh
cargo h2 studio
```

To install both into `~/.cargo/bin`, run `just update` once in the checkout (`cargo h2 update` works too, but compiles the shared crates twice). After that, `h2 update --pull` keeps both current, building them in one go so the crates they share compile once. With [just](https://github.com/casey/just): `just update` (the same), `just install-studio` (a full release build of both) or `just install` (`h2` alone).

On a Mac the update also writes `~/Applications/ick.app`, with its own copy of Studio, so Studio can stay in the Dock and send notifications. Add it to the Dock once with `h2 update --app-only --dock` (or `just mac-studio-dock`); later updates replace the app in place and keep the tile ([ick in the Dock](docs/apps/cli/building.md#ick-in-the-dock)).

![Studio’s Motion editor showing the Warthog from Outskirts, its suspension rig and the scenario’s tags](docs/images/readme/studio.png)

| In Studio | What you can do |
|---|---|
| [Maps](docs/apps/studio/blockout.md) | Start with a top-down sketch or block out a level on a grid. [Shape and paint geometry](docs/apps/studio/bsp-editing.md), edit collision, place spawns and set up [AI encounters](docs/apps/studio/encounters.md). |
| [Environment](docs/apps/studio/light-lens.md) | Pick a [3D sky](docs/apps/studio/light-lens.md#original-sky-or-3d-sky), move the sun, set the hour, adjust the ambient light and bounce in individual rooms, tune [clouds](docs/apps/studio/clouds-editor.md), [water](docs/apps/studio/water.md) and local lights. Compare against the original lighting and [bake a custom map](docs/apps/studio/light-bake-background.md) in the background. |
| [Tags](docs/apps/studio/tag-editing.md) | Cmd+K finds a tag by type or path. **Related** shows what uses it. **Similar** finds others like it. Copy field groups across tags. [Preview edits](docs/apps/studio/live-editors.md) on a stage or in the level. |
| [Art and animation](docs/apps/studio/design/model.md) | Edit [models](docs/apps/studio/model-editor.md), search a skeleton, key poses on a timeline and check animation loops. Preview [textures](docs/apps/studio/texture-editor.md), shaders, effects, HUDs, fonts and menu screens. |
| [Audio](docs/apps/studio/rich-editors.md#sounds-and-facial-animation) | Audition sounds, edit loops, time dialogue and lip sync, and turn text into [announcer lines](docs/apps/studio/announcer.md). |
| [Game setup](docs/apps/studio/game-setup.md) | Arrange campaign missions, skulls, variants and playlists. Edit Halo Script and game type scripts, build a Forge palette, plan Firefight dropship arrivals or stage Siege objectives. |
| [Cinematics](docs/apps/studio/cinematics.md) | Record a take, scrub the timeline, set up camera rigs and edit curves for motion and lighting. Retime shots and line up sound cues. Open [films and screenshots](docs/apps/studio/films.md) alongside the map. |
| [Playtests](docs/apps/studio/playtest.md) | Pick the sandbox and starting loadout, run bot matches and inspect routes, deaths and spawn pressure on the map. |
| [Projects](docs/apps/studio/project-history.md) | Create a local branch, review changes per asset, stage, commit and restore them in Git. Check a package before [sharing it over Live](docs/formats/content/maps.md). |
| [Chat](docs/apps/studio/studio-chat.md) | Use Claude or Codex through Rush to work in the open project, inspect changes and review renders. |

## Halo 2 in VR

The Mac runs Halo 2 and draws it twice, once per eye. The **Meta Quest 3** displays the two views with OpenXR and sends the position of your head and hands back down the USB cable.

[Build and install the Quest app](ship/platform/quest/README.md#building), plug in the headset, authorise ADB and run this on the Mac.

```sh
h2 vr disc/halo2.iso --level ascension
```

Already in a game? Open the app on the Quest and press a button on either Touch controller. Halo 2 will ask if you want to switch to VR.

Look and aim independently, point at [menus](docs/extensions/game/vr-menu-panel.md) and use [tracked hands](docs/extensions/game/vr-head-look.md#hand-interactions) to pick things up. In [Studio's VR page](docs/apps/studio/design/vr.md), see what the headset gets, move the hands and the scope on a weapon, remap controls, replay recorded motion and find which frames came late and why.

## How static recompilation works

```text
Your Halo 2 disc
  ├── default.xbe → x86 → intermediate representation → C11 → Clang → native library
  └── maps        → tag store + sandbox → level
```

The handy bit about the [recompiler](docs/recompiler/README.md) is that I can swap out one function at a time. As far as the caller's concerned it's still calling the same address. At the other end it might get the code Clang compiled from the disc, or [a function written in Rust](docs/engine/sim-rewrite.md). That's how the game and the [runtime](docs/runtime/boot.md) fit together.

The game still ticks 30 times a second. To get [60 or 120 fps](docs/extensions/game/high-framerate.md) the renderer draws the frames in between. Coverage varies by effect.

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
