# The connection to the game on a device

Status: Built. It was run only between two ends on one machine.
Code: `crates/apps/device-link/src/host.rs` (`begin`, the device), `client.rs` (`Client`, the computer), `wire.rs` (`Ask`, `Answer`), `store.rs`, `pairing.rs`; `crates/apps/h2host/src/link.rs`. Tests: `crates/apps/device-link/src/tests.rs`.
Switch: the cargo feature `link` of `h2host` and `quest-host` (off).

One TCP port, 4722, carries files, the start of the game, its log and its
agent API between a person's computer and their device.

**A device listens only when all three hold:** the app was built with `link`,
which no package given to others is; the person paired this computer; and the
other end proves the key of that pairing
([paired-link.md](../../platform/paired-link/paired-link.md)).

## Pairing

The computer makes both halves and keeps its own. The device's goes into the
app's folder through Apple's or Android's own trusted copy, so there is no
code to type and nothing for others on the network to see.

| File in the shared folder | From | Is |
|---|---|---|
| `pair.json` | computer | the device's half; the app moves it to its private folder |
| `unpair` | computer | the pairing is taken back |
| `hold` | computer | the next start waits for `Start` |
| `state.json` | device | where it listens |

A Quest listens on itself alone and is reached through `adb forward`. An Apple
device listens on its network, for its cable is one too.

## What is said

One JSON value a line, an `Ask` and its `Answer`. A failure is an answer, and
the connection goes on.

| Ask | Does |
|---|---|
| `status` | The build, what the app does now, how it was started, the free room |
| `files`, `plan` | What a set holds; which of some files it lacks |
| `put` | One file by its blocks' hashes. The device names those it lacks, and only they follow |
| `commit`, `remove`, `get` | Makes the files what the set holds; takes some away; reads one back |
| `after` | Names what the computer sends once the game plays, which a held app shows |
| `queue` | Names the maps that are not there yet. The device keeps it for its next start (`queue.json`) |
| `watch` | Whether the game is played, and which maps the person picked. While it is asked, every second or so, the game says that its maps come |
| `start` | Begins the game that was held: the level, its game type, its bots or its mission, settings of this run (`Start`) |
| `quit`, `unpair` | Ends the app; ends the pairing, after which nothing listens |
| `agent` | The connection is the game's agent API from here on. The game runs in the same app, so the two are joined by a pair of connected sockets (`local_socket/inside.rs`, `H2_AGENT=inside:game`): tvOS refuses a socket at a path |
| `log` | The app's output from a line on |

## What a device holds

`Set` names the kinds, each with a folder of its own: the disc, what is put in
the game's folders at its next start, the module (Quest), the open level, maps,
packages, baked light, saves, pictures.

A file is made in `incoming/` from the version that is there and the blocks
that are not, and takes its place once it is whole. A lost connection loses at
most the block under way. When the computer stops a transfer, it finishes sending
at a block boundary and waits for the device to close the connection after it
has saved the blocks it received.

A block is packed with zstd where that makes it smaller, and goes as it is where
it does not (`parts::pack`): a film gains nothing, the menu's map loses more than
half. Its hash is of the block itself, and the device checks it after unpacking.
The computer reads and packs a few blocks ahead on a thread of its own
(`Client::put`), so the network does not wait for either.

| Before each block | Bytes | Is |
|---|---|---|
| index | 4 | which block of the file |
| length | 4 | of what follows; the top bit says that it is packed |

When a write fails for lack of room, the device answers `Full` at once, with how
many bytes of files it holds, and takes the half file away: the game needs room
too. It reads on without keeping anything until the computer hears that and stops
(`Client::put` looks for an answer between two blocks). What is whole stays, and
the queue says `full` until a computer sends a new one.

`SPEAKS` names the version of all of this in the TLS handshake. An app and a
computer of different versions do not connect: the computer hears
`NoLink::Version`, and the Devices page says that the app is from another version
of ick, and that Play puts this one's there.

## The game that runs

`h2host::link::tick` joins the two ends a few times a second, inside the app:

```text
computer ─ queue, watch ─> Host ─ following ─> game::maps_coming ─> lobby, copy machine, panel
computer <─ plays, picked ─ Host <─ wishes ─── game::maps_coming <─ the copy machine's hook
```

## Rules and limits

- While the game runs, the disc takes new files and nothing else: what is there
  is open, and neither changes nor goes (`Store::only_adds`). A new file takes
  its name once it is whole. The module does not change.
  The seed does not change while the game starts, when it is read.
- A held app shows what it needs (Halo 2, and nothing else), which map is under
  way, how much is here and what follows (`Host::coming`,
  `h2host::link::held`): iPhone, iPad and Apple TV in `HeldView.swift`, the headset on
  its card. When the computer is lost it says so and waits.
- tvOS does not tell an app how much room its disk has. The device then
  answers `free` as unknown, and the files are sent.
- A held app that no computer speaks to for 45 s goes on by itself once Halo 2
  is there (`h2host::link::ready`), and waits for as long as it is not.
- Half a file in `incoming/` that nobody went on with for a day is taken away.
- At most 16 connections. A line is at most 4 MiB, the log 20,000 lines.
- An app without `link`, and one that was never paired, makes no file and
  opens no port.
