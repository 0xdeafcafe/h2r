# Playing on a person's own devices

Status: Partly built. No device was used to check any of it; "Not verified" lists what only one can show.
Code: `crates/apps/device-play/src/run.rs` (`go`), `machine.rs` (`Machine`), `crates/apps/studio/src/app/device_machine.rs`, `crates/apps/device-play/src/bin/h2-device.rs`. Tests: `crates/apps/device-play/src/tests.rs`, with a stand-in device.
Switch: none.

One action, Play on a device, works out what is stale and does only that. The
[Devices page](../studio/design/devices.md), its API and
`cargo xtask device` use the same machinery. A game goes only to devices the
person paired with this computer; nothing here makes a package for others.

```text
        Check ─> Build ─> Install ─> Content ─> Start ─> Connect
          |        |         |          |          |        |
 tools, disc,   runtime,  the app,   what it    Start,   the game's
 pairing,       module,   if it is   lacks,     or       agent API
 device ready   sign      not there  by hash    reload   answers
```

## The stages

| Stage | Nothing to do when | Stopped, or cut off |
|---|---|---|
| Check | never skipped, and quick | begins again |
| Build | the crates it is built of, the disc and the team are those of the last build (`build::Receipt`) | each part that was finished counts |
| Install | the device has that app (`Driver::has`) | is done again |
| Content | every file there has the wanted hash | goes on with the blocks that are missing |
| Start | the same level runs with nothing under it changed: it is reloaded in place | begins again |
| Connect | never skipped | begins again |

Each stage says what it does, how far it is when that is known, and what it
took the last time on that device (`Progress`, `kept::Memory`). A failure is a
`Trouble`: what is wrong, what to do, and which button mends it. `remedy.rs`
turns the tools' words into one.

## What is used again

| What | Made again when |
|---|---|
| The runtime | a crate `h2host` (or `quest-host`) is built of changed, or `content/` |
| The translated module | a crate `device-pack` is built of changed, or the disc |
| The app | the bytes of either changed, or who signs it |
| The Map Pack | its disc changed |
| Halo 1's and Halo 3's levels | their disc or Halo 2's changed, or that game no longer goes |

- `made_of.rs` asks Cargo which crates those are, and takes from `Cargo.lock`
  only what they use. A crate's tests' own needs do not count.
- The levels stay where they were made, in `seed/levels`, and only the files
  that go are picked out of it (`seed::Part`). One that was stopped goes on
  from there, and another game is added to it. The converters leave a level
  alone that they would make the same.
- A game that ends while it starts is tried again with all of that. **Build it
  all again** in Details builds the app and sends every file anew, once; it is
  also what takes in a newer converter's levels.

## When the connection is lost

A write or an answer that fails is a `device_link::client::Lost`. `run.rs`
then connects again and goes on with the blocks that are missing
(`Does::carry`), a little later each time, and opens the app again from the
third try. A run fails after seven tries in a row in which nothing got there.

Xcode's and Android's own tools put the app there and open it. When one of
them says that the device went away (`dropped`), its stage is done again, up to
five times (`Does::keeps_at`). What is built and sent already counts.

## What the game waits for

With **Halo 2** picked, the game starts once the module, the first analysis and
the start set are there: the program, the menu, the fonts, the menu's sounds and
the first film, about 135 MB (`order::START`). The first analysis is of the
program alone, so it waits for no map. The rest goes while the game runs, on
its own connection (`run::after`, `Live::follows`), in the order of `order.rs`:

| Turn | What | Why there |
|---|---|---|
| 1 | `shared.map` | every multiplayer map needs it |
| 2 | the multiplayer maps, one at a time | the smallest that can be played |
| 3 | `single_player_shared.map` | every campaign map needs it and `shared.map` |
| 4 | the campaign maps, in the campaign's order | |
| 5 | what else is on the disc, and the two long films last | they are never needed |
| 6 | the Map Pack, and the levels of Halo 1 and Halo 3 | in the game from its next start on |

- A map the person picks in the game goes before the rest, after what it needs
  (`order::next`). One that was under way is kept as it is and goes on later.
- Nothing is sent while a match or a level is played. `watch.rs` asks the game
  every second how it stands (`Ask::Watch`).
- A map that comes is in the game at once: `vfs::DirDiscBackend` looks again in
  a folder that changed, and the map cache tries it anew
  ([cache-slots.md](../../runtime/cache-slots.md#a-level-that-is-still-to-come)).
- A level that is not there does not start. The lobby's status line says
  "This map is still downloading", or that nobody sends it
  (`lobby_tabs::Reason::MapComing`, `MapNotSent`); a campaign level waits behind
  the menu's loading widget, and one that starts another way on the loading
  screen. Each asks for that level first. `game.load` answers `UNAVAILABLE`.
- An Apple TV, an iPhone and a Quest do all of this with the same code: the link is
  in `h2host`. The app's own screen before the game starts (`HeldView.swift`, the
  headset's card) has the progress of the start set alone.
- What is there of another disc goes before the game starts (`Does::drops_old`).
- With one level picked, that level and what it needs goes, and nothing follows.
- Stop, or another Play on that device, ends it, and what was sent counts.
- When ick is closed and opened again it follows the game, and does not send
  on by itself: Play goes on with what is missing.

### What the menu says

While a map is still to come, the game's main menu has a small panel at the lower
left (`hud_overlay/maps_coming.rs` in `game-render`), in the menu's font:

```text
These maps are still downloading
Zanzibar, 41%
[=======          ]
3 of 22 maps are here
```

- It counts the levels that can be played: one that is there and lacks
  `shared.map` does not count (`maps_coming::Coming::ready`).
- On a device with no room it says "This device is full" and "It stopped at
  2.1 GB".
- With no computer that sends, it says "Some maps are not here yet" and "Press
  Play in ick to go on".
- It is on the main menu alone: not under a dialog, not on a loading screen and
  never over a match or a level (`ui_watch::shows_main_menu`). It goes when the
  last map is there; the films that follow are not counted.
- A game that no computer sends to has none: the panel's words come from
  `h2host::link::tick`, in the same process, and nothing calls it elsewhere.
- `game.coming` of the agent API has the same state, and whether the panel was
  drawn ([agent-api-host.md](../../extensions/agent/agent-api-host.md#maps-still-to-come)).

## What goes over

The app, the game's module and the disc are apart, and a file is sent as 1 MiB
blocks by their hashes ([device-link.md](device-link.md)).

| What changed | Apple | Quest |
|---|---|---|
| Nothing | nothing | nothing |
| The open level | its changed blocks | its changed blocks |
| A map or a package | its changed blocks | its changed blocks |
| Rust or shell code | the app, with the module in it | the APK, without the module |
| The module | the app | the module's changed blocks |
| The first time, one level | the app, the start set, that map with what it needs, and its copy | the same, and the module |
| The first time, Halo 2 | the app and the start set, then the rest while it runs | the same, and the module |

Apple's systems run only code that is signed inside the app, so the module
(about 345 MB) is part of it there.

### A device that is full

tvOS does not say how much room there is, so the first sign is a write that fails.
Where a system does say it, a file that does not fit is not begun. Either way
sending ends, what is whole stays, and the game plays on with it (`Does::full`):

| Where | Says |
|---|---|
| The device's row, its tip and the game's log on the Devices page | "Living Room is full. It stopped at 2.1 GB. It has Lockout, Midship and 2 levels of the campaign. Take something off it, then Play again" |
| The game's main menu | "This device is full", and how many maps are there |
| The app, when the game has not started | "This device is full at 2.1 GB" |

Play tries again, and goes on with what is missing.

### Which way it goes

An Apple device is reached by the developer tunnel and by its own address on the
network. Which takes more differs from home to home, so with 32 MB or more to
send, 8 MiB or three seconds of it go over each, and the one that took the most
is used from then on (`Does::quickest`, `route.rs`). The device keeps what came
either way, so nothing goes twice.

- The other addresses get three seconds to answer. One that does not is left out.
- When the way in use breaks, the next connection takes whichever answers, and
  the two are tried again. One that broke twice is used last.
- The run's log and the game's log have what each took: "Apple's developer tunnel
  took 3.0 MB/s, the network took 9.4 MB/s. The files go over the network".
- The Devices page has the speed of the last seconds beside the file under way:
  "shared.map, 41 of 183 MB, 9.1 MB/s over the network". It counts the files'
  own bytes, not the packed ones.

## The level that is open

`play/for_device.rs` in Studio writes the copy Play starts here: with the
edits that are not saved, and the package in front, which is built in on the
run's thread. The rest goes with the start (`device_link::wire::Start`), and
another choice is a new start with no new install:

| Goes along | From | On the device |
|---|---|---|
| Game type and loadout | the Play menu | `Request::set_variant` |
| Bots, with a multiplayer level | **Played as** | `boot::editor_bots`: the device hosts the level on its own loopback, where nothing else can join |
| Difficulty, skulls, start and end | the mission started from its campaign's page | `level_boot::set_mission`; no game type and no bots |

- A level set to another game's sandbox is refused, for the device has no
  store to build it from.
- A light the person baked over a level does not go. It is no file of the
  package but lies beside the maps here (`<data>/lightmaps`), under the
  checksum of this computer's own copy. A map package's own light goes with
  its map when that is sent (`items.rs`).
- An Xbox takes only the whole game (`xbox.rs`).

A copy that is loaded over a running game is sent under a new name, since a
map that is being read is not replaced.

## The game that runs there

`live.rs` follows it over the agent API, which is a socket on this computer
too (`relay.rs`): `agents/device-<10 hex digits>.sock`. So `h2 agent --socket`
and Studio's pairing work on it as on a game that runs here.

| What | How |
|---|---|
| Log | the app's own output, as it is written |
| Picture | while the Devices page draws it: JPEGs 640 wide on one connection (`render.picture`, [asked for](../../extensions/agent/agent-api-render.md#picture-feed-renderpicture) one by one), 15 a second at most. The next is asked for once the last is here |
| Its rate | begins at 2 a second and grows while the game's frame time stays within 15 % of its best; halves each second it does not, down to 1 a second. A game that is as slow with hardly a picture is taken to be that slow (`pace.rs`) |
| A whole picture | one, as large as the game draws, when `device.picture` asks (`host.screenshot`) |
| Frame time, memory | once a second |
| Pause, resume, step | under a session claim, which is let go of with the game |
| Crashes | Apple's reports and `atos`; Android's crash log and `llvm-symbolizer`. Names are looked up only in the build the report names |
| Debugger | `lldb` in a terminal: Xcode's, or the NDK's with `lldb-server` in the headset |

## In ick

`device_machine::begin` gives the app its `Machine`, for the window and for
`--serve`. The window also connects by itself to a game that runs already
([below](#a-game-that-runs-already)); a `--serve` beside it does not, for a
game has one socket here. After Play sent a level, ick connects to the game there and edits
go to it. It does not leave a game it is connected to already: then the next
Play sends the edits.

## A game that runs already

A device that is linked with this computer may have the game open, whoever
started it: an ick that has ended since, or the person on the device itself.
`Machine::joins` looks for it, on threads, and follows it as after Play.
Nothing is built, sent, ended or opened for that.

```text
 wake the device ─> where the app listens ─> connect ─> follow it, with its log,
 (brings Apple's     (state.json, by the      tunnel      picture and socket here
  tunnel up)          same tool)               first
```

| When | What is looked at |
|---|---|
| ick starts | every device that is remembered and linked, with no list made first |
| Look again, or R | all of them at once, and one that is away and not linked is woken |
| A list has a device that was away | that one, at once |
| A followed game falls silent | that one, at once |
| Else | each after 30 s, then after twice as long each time: 2 minutes at most for one that answers, 5 for one that is away (`joining.rs`) |

One sleeping thread wakes the window for the next look. A look that is not the
first and that nobody asked for changes no words while it goes on.

- **Waking** is `devicectl device info details` with 20 s to answer. It finds
  an Apple device that the list has as `unavailable`, and brings up the tunnel,
  which goes over a cable, the network or from device to device. A headset on
  the network is connected to again (`adb connect`).
- **Addresses** are the tunnel's first, then the device's own from
  `state.json`. A refusal in the tunnel ends the look: it is that device for
  certain.
- **The pairing** is the person's own. A device without one listens on
  nothing, and is woken at most.

What keeps ick from connecting is on the device's row, on the page and in
`devices.list` as `joins` (`board::Joins`):

| `joins` | Is | What helps |
|---|---|---|
| `looking` | the first look, or one that was asked for | |
| `away` | the tool can't reach the device | wake it, same network |
| `background` | the app runs and its port refuses: its system let it sleep behind another app | **Open it there** (`Ask::Open`, `device.open`): the app is brought to the screen as it is, not started again |
| `refused` | the app runs and does not answer, or has another computer's pairing | the words say which |

## From a terminal

`cargo xtask device`, or `just device`, needs no shell, so it runs on Windows
and Linux too.

```sh
cargo xtask device list
cargo xtask device setup quest            # what is still to do, with the command for each
cargo xtask device setup quest link       # pairs this computer with it
cargo xtask device setup apple-tv pair-code  # has it show a code, and asks for it here
cargo xtask device play quest level=lockout
cargo xtask device crashes "Living Room"
```

`just quest-setup`, `quest`, `quest-install`, `quest-run` and `quest-debug`
are these commands on Linux and Windows. On a Mac they build the
self-contained app of [quest.md](../h2host/quest.md).

## Rules and limits

- **Signing is the tools' own.** Xcode signs for Apple and `apksigner` for the
  Quest. No key, certificate password or Apple ID is read here.
- **A new Apple TV** is listed by `devicectl list devices
  --include-wireless-pairable-devices`, a switch its help leaves out; a tool
  without it is asked plainly. `devicectl manage pair` gets the `identifier` of
  that list, since with a UDID it can end well and pair nothing. The list has the
  last word on whether it is paired. The tool asks `Enter pairing PIN:` and reads
  a line of its standard input, which is a pipe (`Tools::talk`).
- **The app is signed for a hardware ID.** `xcodebuild` finds no destination by
  the `identifier`, all the list has of a device paired a moment ago, so the
  device is asked with `devicectl device info details` (`apple::hardware_id`).
- **Terms are the person's.** A licence is shown in a terminal and never
  answered.
- **Disc content** goes only to a paired device, and the app keeps its mark.
  The map pack and imported levels are made from the discs (`seed.rs`), never
  from this computer's tags or saves.
- **Saves** go only when they are asked for by name, and one that is replaced
  here is kept in `<data>/saves-before`.
- Apple's devices and the Xbox need a Mac. The Xbox goes through
  `scripts/device.sh` as a whole.

## Not verified

- That `devicectl` installs only the files of an app that changed.
- That an app's port is reached over Apple's tunnel while the app is on the
  screen. A real Apple TV refused it there and on its own address with the
  app's process alive, which is taken to be the app asleep behind another.
- What macOS's Local Network permission does to ick's own connections. The
  bundle says what they are for (`NSLocalNetworkUsageDescription`).
- That `devicectl device process launch` brings an open app to the screen and
  does not start it again, and how long the tunnel stays up with nobody using
  the tool.
- How a real Apple TV that was never paired is listed, that it shows its code for
  `devicectl manage pair` with that `identifier`, and what the tool says and does
  after a wrong code.
- That a new Apple TV is listed to ick itself while macOS's Local Network
  permission is off, and what the list says then.
- That the module loads from the app's private folder on a Quest, and that
  `lldb-server` starts there through `run-as`.

## Related

[device-link.md](device-link.md), [tvos.md](../h2host/tvos.md),
[ios.md](../h2host/ios.md), [quest.md](../h2host/quest.md).
