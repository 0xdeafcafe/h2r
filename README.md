<p align="center">
  <img src="docs/images/readme/header.webp" alt="A panorama of Old Mombasa, Delta Approach and Ascension" width="100%">
</p>

# h2recomp

Halo 2 for the original Xbox, statically recompiled into a native game. No emulator. The XBE is lifted to C (about 18,700 functions), clang builds it into a library, and a Rust runtime stands in for the Xbox underneath: kernel, XAPI, DirectSound and Bink replaced, and a native GPU renderer drawing the frame through wgpu (Metal on a Mac). Microsoft shut Xbox Live off in 2010, so I wrote another.

You need your own Halo 2 disc. None of the game is in this repo.

<p align="center">
  <img src="docs/images/readme/oldmombasa-4x.jpg" alt="Old Mombasa at 4x render scale" width="32%">
  <img src="docs/images/readme/deltaapproach-4x.jpg" alt="Delta Approach at 4x render scale" width="32%">
  <img src="docs/images/readme/ascension-4x.jpg" alt="Ascension at 4x render scale" width="32%">
</p>

## What's in it

- **The game, natively.** Any resolution or aspect, a render scale you set (the shots above are 4x), and 60 and 120 fps over the 30 Hz tick, which is still partly built. [Renderer](docs/engine/native-render/native-renderer.md) · [high frame rate](docs/extensions/game/high-framerate.md)
- **A new Xbox Live.** Gamertags, friends, invites, OptiMatch, a custom games browser, cloud saves and co-op campaign, on Cloudflare Workers at [live.forbes.red](https://live.forbes.red) or on your own Mac. [Live](docs/live/live.md)
- **Clankers, Forge, Firefight, Theater.** Bots that join matches as phantom players. In-game map editing. Waves of campaign AI on multiplayer maps. Films of every session, played back through the game's renderer. Forge and Theater are partly built. [Bots](docs/live/bots/bots.md) · [Forge](docs/extensions/forge/forge-editing.md) · [Firefight](docs/formats/firefight/firefight.md) · [Theater](docs/live/theater-state/theater.md)
- **Game types as scripts.** A small rules language, checked against a tick budget. The 18 built-in variants are each one. [Rules engine](docs/formats/rules/rules-engine.md)
- **Halo 1 in the Halo 2 engine.** The 13 multiplayer maps load in the game. The ten campaign levels convert, but none has been played through. [Multiplayer](docs/games/h1/multiplayer/multiplayer.md) · [campaign](docs/games/h1/campaign/campaign.md)
- **Studio.** `h2-editor`, a native Rust editor (Dear ImGui) for maps, tags, game types, playlists, UI screens and HUDs. It draws the open map with its own renderer and starts no game until you ask for one. [Studio](docs/apps/studio/editor.md)
- **An agent API.** `h2 serve` runs the game with a JSON-RPC socket, and `h2 agent` queries state, drives input and waits on conditions. Studio has its own. [Agent API](docs/extensions/agent/agent-api.md) · [Studio API](docs/apps/studio/agent-api/agent-api.md)
- **Other places.** Mac and Linux (SteamOS included) run it. iPhone and iPad have touch controls. Apple TV boots to the menu and plays slowly. In a browser you can open your own disc and browse its tags and menu scene, but the game doesn't run there yet. [iOS](docs/apps/h2host/ios.md) · [tvOS](docs/apps/h2host/tvos.md) · [SteamOS](docs/apps/app/steamos.md) · [web](docs/apps/h2-web/web-play.md)

What's partly done, and the speed numbers, are in [docs/features.md](docs/features.md).

## Run it

You need a Mac with Apple silicon, Rust via rustup (`rust-toolchain.toml` pins the version), clang on your `PATH`, and a Halo 2 disc image of your own (XISO or a full Redump image).

```sh
git clone https://github.com/0xdeafcafe/h2r && cd h2r
mkdir -p disc && cp -c ~/Downloads/your.iso disc/halo2.iso
cargo install --locked --path crates/apps/cli
cargo install --locked --path crates/apps/h2-tools
```

`disc/` is git-ignored, and `cp -c` clones the image without using extra space. Then play:

```sh
h2 play disc/halo2.iso
h2 play disc/halo2.iso --live
h2 play disc/halo2.iso --level ascension
```

The first run builds the game with clang, which takes a while. Later runs reuse the build from `$TMPDIR/h2boot`. WASD and the mouse to move and look, Enter is A, Escape is Start, Cmd+F for fullscreen. `--follow` keeps you on the latest master. A `mappack.iso` or `halo1.iso` next to the disc gets imported too. Every flag is in [docs/apps/app/app.md](docs/apps/app/app.md).

`just mac-install iso=disc/halo2.iso` installs `~/Applications/Halo 2.app`. Studio and the agent:

```sh
cargo run --release -p studio -- --disc disc/halo2.iso
h2 agent status
```

`h2 lab` does the same on a second Mac: build a branch there, replay inputs, bring back frame timings, profiles and logs ([Lab](docs/apps/cli/lab.md)). To run your own Live, use `h2 live serve` on a Mac, Docker behind a Cloudflare Tunnel, or Cloudflare Workers ([Hosting](docs/live/live-server/live-hosting.md) · [web app](web/README.md)).

### Other targets

The root `justfile` builds every target (`brew install just`):

```sh
just doctor          # what each target needs and what's missing
just mac-play        # build and play on this Mac
just tvos            # the Apple TV app; then just tvos-install
just ios maps=all    # the iPhone/iPad app with every map and the map pack
just check           # fmt, clippy and tests, as before a push
```

`cargo h2 <command>` runs the CLI straight from the checkout. Every recipe is in [docs/apps/cli/building.md](docs/apps/cli/building.md), and [CONTRIBUTING.md](CONTRIBUTING.md) has the rules.

On Linux, [Buck2](https://buck2.build) builds everything inside a [devenv](https://devenv.sh) shell. Point `.buckconfig.local` at your disc (an ISO or a `.7z` holding one):

```ini
[h2]
  disc = ~/Downloads/halo2.7z
```

Run `devenv shell`, then `buck2 run //ship/platform/linux:play`. A Steam Machine in Developer Mode uses `buck2 run //ship/platform/steamos:run` ([docs/apps/app/steamos.md](docs/apps/app/steamos.md)). It has booted to the main menu on a Steam Machine; a Steam Deck hasn't been tried.

## How it works

The XBE is analysed, every function is lifted from x86 to an IR and emitted as C11, and clang builds that into a library. The generated code is never edited by hand, only regenerated. The Rust runtime underneath replaces the Xbox kernel, XAPI and DirectSound, with threads scheduled on a logical clock.

Rendering is Rust. The frame step reads the game's memory into a scene and the native renderer draws it with wgpu. The guest makes no Direct3D draw calls and there is no Direct3D device. A draw the renderer can't take yet is logged once by name and draws nothing.

The simulation is part native, part lifted. Animation, collision, objects, sound, effects, seats and rules and more of Havok run as Rust rewrites, each replacing the lifted code at the same address. The rest still runs as lifted guest code. [sim-rewrite.md](docs/engine/sim-rewrite.md) says where each piece stands.

```mermaid
flowchart LR
  subgraph Offline["Offline: your disc, at build time"]
    XBE["disc XBE"] --> Lifter["lifter<br/>crates/recompiler"]
    Lifter --> Shards["C11 shards"]
    Shards --> Clang["clang"]
    Lifter --> Clif["Cranelift"]
    Clang --> Image["game image<br/>h2 build"]
    Clif --> Image
    DiscMaps["disc maps"] --> Store["map store<br/>crates/formats/content"]
    H1ISO["halo1.iso"] --> H1["Halo 1 conversion<br/>h2 import halo1"]
    H1 --> Store
  end

  subgraph Runtime["Runtime: h2 play, h2 serve"]
    App["shell and window<br/>crates/apps/app"] --> RT["Rust runtime<br/>kernel, XAPI, input"]
    RT <--> Guest["guest code<br/>from the image"]
    RT --> DS["DirectSound mixer<br/>platform/audio, cpal"]
    Guest <--> Rewrites["Rust sim rewrites<br/>sim-bridge, sim-*"]
    Rewrites --> Scene["frame step<br/>scene-extract, frame-scene"]
    Scene --> Native["native renderer<br/>native-render, wgpu"]
    Rules["rules engine"] --> Rewrites
    Forge["Forge"] --> Rules
    Theater["Theater<br/>.h2film"] --> Rewrites
    Agent["agent API<br/>socket"]
  end

  subgraph Tools["Tools"]
    HAgent["h2 agent<br/>and tests"]
    Studio["Studio<br/>h2-editor"]
    Lab["h2 lab<br/>driving Mac"]
    LabHost["lab host<br/>second Mac"]
  end

  subgraph Online["Online: Xbox Live replacement"]
    LiveHLE["Live client HLE<br/>live-hle"]
    Local["local server<br/>live-server"]
    CF["Cloudflare Workers<br/>live-worker"]
    Hosts["dedicated hosts<br/>h2host"]
    Uplink["Uplink web app"]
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
  Uplink <--> CF
  Uplink <--> Local
  Studio --> Store
```

## Where to go next

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): the whole design
- [docs/recompiler/README.md](docs/recompiler/README.md): x86 to IR to C11
- [docs/engine/native-render/native-renderer.md](docs/engine/native-render/native-renderer.md): the GPU renderer
- [docs/live/live.md](docs/live/live.md): the Xbox Live replacement
- [docs/README.md](docs/README.md): every doc, by area

## The legal bit

h2recomp is a free, non-commercial fan project. It is not affiliated with, endorsed by or sponsored by Microsoft, Xbox Game Studios, Bungie, 343 Industries or Halo Studios. Halo © Microsoft Corporation. All trademarks belong to their owners.

h2recomp was created under Microsoft's "[Game Content Usage Rules](https://www.xbox.com/en-US/developers/rules)" using assets from Halo 2 and Halo: Combat Evolved, and it is not endorsed by or affiliated with Microsoft.

Third-party media ships alongside the project's own code: the game's box art on the room's case and disc, the menu score, the recreated console sounds and boot animation, dashboard designs, fonts and the GitHub mark. Whose is whose, and on what terms each ships, is listed in [THIRD_PARTIES.md](THIRD_PARTIES.md). Game executables and maps come from your own disc. To play, you need your own legally obtained copy of the game, and h2recomp builds everything from that disc image on your machine. The only screenshots here are the docs' own, rendered from my disc by scripts and stored in Git LFS. [How the README media is made](CONTRIBUTING.md#readme-media)

The code here is under the [WTFPL](LICENSE). It covers this repository's own code, never Halo 2: the disc, its maps and everything derived from them stay yours to supply. Fonts bundled with the editor keep their own licences, alongside them in [crates/apps/studio/assets/fonts](crates/apps/studio/assets/fonts).
