<p align="center">
  <img src="docs/images/readme/header.webp" alt="A panorama of Old Mombasa, Delta Approach and Ascension" width="100%">
</p>

# h2recomp

Halo 2 for the original Xbox, statically recompiled into a native Mac game. No emulator. The XBE is lifted to C (all 18,700-odd functions), clang builds it into a native library, and a Rust runtime stands in for the Xbox underneath: kernel, Direct3D and DirectSound swapped out, a native GPU renderer drawing the frame on Metal.

That's the base. On top of it sit a replacement for Xbox Live, bots, Forge and Firefight, 60 and 120 fps, and Halo 1 running in the Halo 2 engine. You need your own Halo 2 disc; none of the game is in this repo.

<p align="center">
  <img src="docs/images/readme/oldmombasa-4x.jpg" alt="Old Mombasa at 4x render scale" width="32%">
  <img src="docs/images/readme/deltaapproach-4x.jpg" alt="Delta Approach at 4x render scale" width="32%">
  <img src="docs/images/readme/ascension-4x.jpg" alt="Ascension at 4x render scale" width="32%">
</p>

## What's in it

**Playing it**

- **60 and 120 fps** over a game that ticks at 30, any resolution or aspect, and a render scale you set. The shots above are 4x. [High frame rate](docs/extensions/game/high-framerate.md) · [resolution](docs/engine/native-render/post/high-resolution.md)
- **A native GPU renderer.** Scene lists built in Rust, geometry kept on the GPU between frames, the game's own draw handlers skipped. On by default. [Renderer](docs/engine/native-render/native-renderer.md)
- **Halo 1 in the Halo 2 engine.** The 13 multiplayer maps on Halo 2 base maps, and the campaign with Halo 1's health model. All ten levels convert at import; none has been played through yet. [Campaign](docs/games/h1/campaign/campaign.md) · [multiplayer](docs/games/h1/multiplayer/multiplayer.md)
- **iPhone, iPad, Apple TV and Linux.** Touch controls on iOS, a Steam Deck build, and an Apple TV build that's still slow. [iOS](docs/apps/h2host/ios.md) · [tvOS](docs/apps/h2host/tvos.md) · [SteamOS](docs/apps/app/steamos.md)
- **In a browser, partly.** Open your own disc at [live.forbes.red/halo2](https://live.forbes.red/halo2): a 2002 living room with an Xbox in it, the disc's tags, and the main menu's scene drawn on WebGPU. The game itself doesn't run there yet. [Web play](docs/apps/h2-web/web-play.md) · [the room](docs/apps/h2-web/web-room.md)

**Xbox Live, back**

- **A new Live.** Microsoft shut the original off in 2010, so I wrote another. Gamertags, friends, Teams, invites, OptiMatch, Ranked, a custom games browser with filters, and cloud saves. Ours runs on Cloudflare Workers at [live.forbes.red](https://live.forbes.red). [Live](docs/live/live.md) · [Workers](docs/live/live-worker/live-worker.md)
- **One party lobby.** Multiplayer, Custom Games, Forge, Firefight and Co-op are tabs in the same lobby. [Party lobby](docs/extensions/game/party-lobby.md)
- **Co-op campaign over Live.** Retail only did split screen on one console. [Co-op](docs/live/coop/live-coop.md)
- **Dedicated hosts.** Small hosts start for a match and stop after, with native code only for what the match runs. [Dedicated hosts](docs/live/live-server/dedicated-host/dedicated-host.md)
- **A dashboard and h2 Uplink.** The dashboard looks like the original Xbox one. [Uplink](https://live.forbes.red/games/halo2) is the stats site, in the spirit of mid-2000s Bungie.net: service records, carnage reports, the Medal Chest, leaderboards and a 3D viewer that watches matches live or replays them. [Web app](docs/live/web/web-app.md) · [3D viewer](docs/live/web/web-viewer.md)
- **Theater.** `h2 play` films every session, dedicated hosts film every Live match, and films play back through the game's own renderer with director cameras and seeking. [Theater](docs/live/theater-state/theater.md) · [film format](docs/live/film/film-format.md)

**Game modes**

- **Clankers.** Bots that join System Link and Live matches as phantom players, so every controller port stays free for a person. A gamertag picks a Clanker's emblem, colours and personality, and Clankermatch is a matchmaking playlist of them. [Bots](docs/live/bots/bots.md)
- **Forge and Firefight.** Edit a multiplayer map in game as the monitor and save it as a map package. Firefight throws waves of the campaign's AI at you on multiplayer maps. [Forge](docs/extensions/forge/forge-editing.md) · [Firefight](docs/formats/firefight/firefight.md)
- **Superbounce.** The engine's famous bug, measured and made a game type, with `h2 superbounce scan` to find the spots in a map's collision. [Superbounce](docs/live/superbounce/superbounce.md)
- **A Pogo Stick.** A weapon of our own, Superbounce's secondary. Written and tested, not yet ridden in a game. [Pogo Stick](docs/live/superbounce/pogo-stick.md)
- **18 built-in game variants.** The community classics (Zombies and SWAT included), our scripted Siege, Gun Game, Race and VIP, and Superbounce's practice modes, plus [Skulls](docs/extensions/game/skulls.md) per profile. [Variants](docs/formats/variants/community-gametypes.md)
- **Game types as scripts.** A small rules language, checked against a tick budget before it ships. Every variant of ours is one. [Rules engine](docs/formats/rules/rules-engine.md)
- **Mods and map packs.** Maps as packages with their own slots, a Mods screen in the game, and joining a Live lobby fetches the layers you're missing. [Maps](docs/formats/content/maps.md) · [Map Pack](docs/formats/content/map-pack.md)

**Tooling**

- **Studio.** `h2-editor` moves things around a map in 3D, edits any field of any tag, builds game variants and the 16 matchmaking playlists, and renders models, textures, HUDs and UI screens offline or in a paired running game. [Editor guide](docs/apps/studio/guide/editor-guide.md) · [paired editing](docs/apps/live-mirror/live-mirror.md)
- **An agent API.** `h2 serve` runs the game with a JSON-RPC socket. `h2 agent` asks it what's in the level and where the frame time went, presses buttons, waits for things to happen, and saves and restores state. [Agent API](docs/extensions/agent/agent-api.md)

Everything, including what's only partly done and the measured speed numbers, is in [docs/features.md](docs/features.md).

## Run it

You need a Mac with Apple silicon, Rust via rustup (`rust-toolchain.toml` pins the version), clang on your `PATH`, and a Halo 2 disc image of your own (XISO or a full Redump image). Nothing from the game is in this repo.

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

The first run starts on a quick Cranelift build while clang builds the full-speed one in the background. The window says when it's ready, and later runs reuse it from `$TMPDIR/h2boot`. WASD and the mouse to move and look, Enter is A, Escape is Start, Cmd+F for fullscreen. `--follow` keeps you on the latest master. A `mappack.iso` or `halo1.iso` next to the disc gets imported too. Every flag is in [docs/apps/app/app.md](docs/apps/app/app.md), and the fast start is in [docs/recompiler/clif/cranelift-tier.md](docs/recompiler/clif/cranelift-tier.md).

`just mac-install iso=disc/halo2.iso` installs `~/Applications/Halo 2.app` and makes the **Join in Halo 2** links on the Live site open the game.

Studio, the editor:

```sh
cargo run --release -p studio -- --disc disc/halo2.iso
```

Poke a running game from a script:

```sh
h2 agent status
h2 agent query '{"kind":["actor"],"near":{"player":0,"radius":30},"fields":["pos","team"]}'
```

`h2 lab` does the same on a second Mac: build a branch there, replay inputs, bring back frame timings, profiles and logs ([Lab](docs/apps/cli/lab.md)). To run your own Live, use `h2 live serve` on a Mac, Docker behind a Cloudflare Tunnel, or Cloudflare Workers ([Hosting](docs/live/live-server/live-hosting.md) · [web app](web/README.md)).

## How it works

The XBE is analysed, every function is lifted from x86 to an IR and emitted as C11, and clang builds that into a library. The generated code is never edited by hand, only regenerated. The Rust runtime underneath replaces the Xbox kernel, XAPI, Direct3D 8 and DirectSound, with threads scheduled on a logical clock, and draws through wgpu on Metal. The native renderer skips the game's own draw handlers and falls back to the Direct3D path for anything it can't take yet. The hot parts of the game get rewritten in Rust a piece at a time, each overriding the lifted function at the same address.

<p align="center">
  <img src="docs/images/readme/render-pipeline.svg" alt="Render pipeline before and after: guest front-end, D3D translate, two copies; then native scene lists and one native render" width="100%">
</p>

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


Where to go next:

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): the whole design
- [docs/recompiler/README.md](docs/recompiler/README.md): x86 to IR to C11
- [docs/engine/native-render/native-renderer.md](docs/engine/native-render/native-renderer.md): the GPU renderer
- [docs/live/live.md](docs/live/live.md): the Xbox Live replacement
- [docs/README.md](docs/README.md): every doc, by area

## Building everything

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

Run `devenv shell`, then `buck2 run //ship/platform/linux:play`. A Steam Machine or Steam Deck in Developer Mode uses `buck2 run //ship/platform/steamos:run` ([docs/apps/app/steamos.md](docs/apps/app/steamos.md)).

## The legal bit

h2recomp is a free, non-commercial fan project. It is not affiliated with, endorsed by or sponsored by Microsoft, Xbox Game Studios, Bungie, 343 Industries or Halo Studios. Halo © Microsoft Corporation. All trademarks belong to their owners.

h2recomp was created under Microsoft's "[Game Content Usage Rules](https://www.xbox.com/en-US/developers/rules)" using assets from Halo 2 and Halo: Combat Evolved, and it is not endorsed by or affiliated with Microsoft.

Third-party media ships alongside the project's own code: the game's box art on the room's case and disc, the menu score, the recreated console sounds and boot animation, dashboard designs, fonts and the GitHub mark. Whose is whose, and on what terms each ships, is listed in [THIRD_PARTIES.md](THIRD_PARTIES.md). Game executables and maps come from your own disc. To play, you need your own legally obtained copy of the game, and h2recomp builds everything from that disc image on your machine. The only screenshots here are the docs' own, rendered from my disc by scripts and stored in Git LFS. [How the README media is made](CONTRIBUTING.md#readme-media)

The code here is under the [WTFPL](LICENSE). It covers this repository's own code, never Halo 2: the disc, its maps and everything derived from them stay yours to supply. Fonts bundled with the editor keep their own licences, alongside them in [crates/apps/studio/assets/fonts](crates/apps/studio/assets/fonts).
