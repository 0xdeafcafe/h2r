# Live co-op: h2 coop test

## 12. One command on one Mac: `h2 coop test`

Section 10.4 takes three terminals and a list of variables. `h2 coop test`
(`crates/apps/cmd-drive/src/coop_test_cmd.rs`) does all of it and reads the logs back:

```sh
h2 coop test --disc disc/halo2.iso --auto
```

It:

1. Starts a Live server in its own process on `127.0.0.1:8075`
   (`--server-port`), with the file store under `--root` (by default
   `%LOCALAPPDATA%\h2recomp\coop-test` on Windows and
   `~/Library/Application Support/h2recomp/coop-test` on Unix), so accounts,
   friends and profiles last between runs. The web app is served there
   too when it is built.
2. Makes an account per game: Alpha hosts, Bravo joins (`--players N`, up
   to 16, adds Charlie, Delta and on through the NATO alphabet to Papa;
   past 2 the host is started with `H2_COOP_MAX_PLAYERS=N`, §13). Each game's key goes in its own Live
   directory (`<root>/<gamertag>/live`, given to the game as
   `H2_LIVE_DIR`), never in your own `accounts.json`. Every guest is made
   the host's friend. A second run reuses them; `--fresh` forgets the
   server and the accounts (not the game data).
3. Opens the host's window with `h2 play <disc> --data <root>/alpha/data
   --live-server http://127.0.0.1:8075 --gamertag Alpha`, and once it says
   `live: playing as Alpha` (after any build into `--out`) the guests'
   windows, the same way with their own data. `--dry-run` prints these
   lines, variables included, and starts nothing.

   Each game's data folder keeps only what is its own
   (`coop_test_cmd::OWN`: `disk` and `metadata`, since two games on one
   `disk/Partition5` corrupt it, `cloud-saves`, `films`, `logs`,
   `settings.toml`). Everything else, the imported games, maps, packages,
   nav meshes and their stamps, is a link into the main data folder
   (`<app data>/data`, `coop_test_cmd::link_shared`), so the games share
   one import with each other and with the main game. A folder already
   copied into a game's data is left alone and named; remove it to share.
   `--own-data` gives each game its own imports instead (about 100 GB a
   game with `--extras` and Halo 3 on the disc). A run of Halo 1 or Halo 2 sets
   `H2_HALO3=0` in every game, so it never imports Halo 3.
4. Once the host is at its main menu (it asks the host's agent socket:
   `session.wait {"phase":"menu","map_ticks":60}`, up to 10 minutes),
   prints one line saying what to press next, for example:
   `coop test: next, on Bravo's window: Xbox Live (to sign in). Then on
   Alpha's window: Xbox Live > Co-op Campaign > pick a level and
   difficulty; Bravo get the invitation and join by themselves; then Start
   Game on Alpha.` If the socket can't be asked, the same line comes with
   "once at the main menu".
5. Writes every line of each game to `<root>/logs/<time>/<gamertag>.log`
   and its co-op lines (`coop-live`, `coop-probe`, `coop-auto`, `skulls`,
   `session`, `game start: options`, `live: playing as`, `custom games`,
   `agent: listening`, the join's steps `live: join`, `live: qos` and
   `live: xnet`, `guest thread exited`, panics) to `coop.log` there, as `[+SECONDS]
   GAMERTAG | line`, also shown on the terminal as they come. A game logs
   its co-op lines under its log target (`INFO coop_live: ...`); each is
   written without the level and as `coop-live: ...`, the spelling the
   checklist, the driver and this page wait for (`coop_verdict::as_step_spelled`).
   Boot-time
   dumps that only name a co-op hook are left out: the `feature plan:`
   lines, each hook's first `feature: ... active`, `health:` lines and the
   features' `hooks installed via feature plan` summaries.
6. When the last window closes (Ctrl-C closes them; twice exits at once),
   prints the checklist and the log's path.
7. When a game stops while others run (its `app: guest thread exited`
   line, or its process ending in failure), closes the others (SIGTERM)
   and prints the checklist at once. The stopped game's window stays open
   on its last frame until you close it; a game closed normally is no
   stop.

### 12.1 What `--auto` does

The host's Live code invites the guests to its advertised lobby as soon as
it has one and they are online, and each guest's Live code accepts the
host's invitation as soon as it arrives, through the same requests as the
friends list's Invite and Accept (`crates/live/live-hle/src/auto.rs`; switched
on by `H2_COOP_AUTO_INVITE=<gamertags>` on the host and
`H2_COOP_AUTO_ACCEPT=<host>` on a guest). Once per lobby and per
invitation. They print `coop-auto: invited Bravo to session <id>` and
`coop-auto: accepting Alpha's invitation to session <id>`.

The lobby's session is the newest advertisement carrying a co-op campaign,
else the one advertised last (`Sessions::lobby_id`), so a session a game
opens on its way (the Xbox Live menu's, a custom game's) is never taken for
it:
a lobby that re-advertises gets a new random id, so the host invites
again to that one, and a guest accepts only an invitation newer than the
last it accepted. An older invitation names a session the host left; a
newer accepted one replaces it in the queue the title reads.

When the title reads the accepted invitation
(`XOnlineFriendsGetAcceptedGameInvite`, from its reader `0x0022f3b5`), the
guest prints `coop-auto: joining Alpha's session <id> (the game took the
invitation)` (without `--auto`: `live: join: the game took ...`). If it
hasn't after 20 s, it says so once: queued but untaken, or never confirmed
by the server (the 011442 run said neither, as the wait was dropped before
the server's answer queued it). If the title took it but never looked the
session up (FindFromID) within 15 s, it is offered again, up to three times.

The reader is a delegate on UI screen 9 (made by `0x0022f11e`); when it
finds an invitation it opens the two-button dialog for error `0x7d`
(`0x0019b5af`, first button `0x0022f36f`). Screen 9 is the main menu:
`0x001483c3`, which the shell calls to put up the root menu (at boot and
after a game), opens it unless it is the first boot's intro
(`0x0014741b`) or the case at `0x001484c0` (`0x002310b7`). The delegate
is an event, not a per-frame poll.

So `h2 coop test --auto` tells the guests to join from the
friends list (Y, the host, Join Game), the path the 023244 run took to the
host's QoS.

Two paths look a session up (`0x000900e0`, FindFromID at `0x00090121`):
the friend view's updater (`0x002b65b8`, call `0x002b6690`), which looks a
friend's session up, probes it (QoS) and decodes its data to show it; and
the join itself (`0x0006f4b0`, call `0x0006f6d9`), which then probes the
squad's id and decodes (states 3: no result, 4: no probe, 5: no QoS info,
6: no data). The result parser (`0x00090160`) copies the slot counts
without checking them; it drops the result unless the title's own Live
logon is done (`0x000901c1`, `0x0006cd50() == 1`). On the main menu,
before Xbox Live, that fails and the friend view looks again the next
frame.

The title passes zero slot counts to `XOnlineMatchSessionCreate` for its
co-op lobby. Its join uses the host's QoS reply for admission. For a web
[join link](../live-custom-games.md#join-in-halo-2), the host's lobby pinger
in `crates/extensions/game-core/src/coop_live.rs` publishes the observed player
count and available seats on the current Live advertisement.

A new console
needs both a free peer and a free player slot, within `coop.max_players`.
Explicit title slot counts, including reserved seats, take precedence.
A host with no observed capacity offers no link.

Repeated identical find
lines are logged once per 30 seconds.

The lobby re-advertises once it settles (a new random id, the old one deleted by the title's own call), so the host invites again to the new one and the guest accepts the newer invitation.

The reader drops a record whose FILETIME at +100 is not before the guest's own KeQuerySystemTime (`0x0022f3d7`) or is 15 minutes or more before it. The guest's clock starts at the NT epoch (the kernel's `epoch_100ns` is 0), so the HLE stamps the record a second before the guest's clock as it is read.

Menus are still yours: `--drive` (12.6) presses
them for you. With `--auto`, press: on every window, Xbox Live (that signs the game in
to Live; until then the host sees nobody online and a guest can't take an
invitation); on the host, Co-op Campaign, a level and difficulty, then
Start Game. Without `--auto`, invite from the lobby's Y (friends list) and
accept on the guest, as on a console.

Still not established without a game run: that the title reads an invitation
accepted this way (`XOnlineFriendsGetAcceptedGameInvite`, which the
retail flow reads after its own Accept) and joins at that moment, rather
than only when its friends list is open. The test
`coop_auto_invites_the_named_friend_and_the_guest_accepts_by_itself`
(`crates/live/live-hle/tests/server.rs`) shows the accepted record is there,
naming the host's lobby, without a press.

#### "UNABLE TO JOIN ... network problems"

The dialog's title is `unable_to_join` (`0x0e00169d`, mainmenu) and its
text "You aren't able to join this party because we're having network
problems." is two strings: `error_join_qos_failure` (`0x160016e2`) and
`error_join_data_decode_failure` (`0x1e0016e3`). Both come after the
title's session lookup (`XOnlineMatchSessionFindFromID`, its only call at
`0x00090121`) found the session, at the QoS probe: `XNetQosLookup` (one
call, `0x0007b558`, synchronous: no event, no flags) to the host's XNADDR
with the session's XNKID. The HLE answers it on the host's XNet base + 2
(`crates/live/live-hle/src/qos.rs`), and only for a session the host listens
for (`XNetQosListen`, `0x00073243`: enable, then its lobby data at
`0x000732bb`). No answer leaves the target uncontacted (flags 1:
`qos_failure`); an answer without the lobby data fails the decode.

Each step is now in the games' logs and `coop.log`:

| Line | Step |
|---|---|
| `live: session <id> advertised for <ip>:<port>` / `deleted` | the host's lobby on the server |
| `live: xnet: key for session <id> registered` / `unregistered` | XNetRegisterKey on either side |
| `live: qos: listening for session <id> on <ip>:<port+2>: on, N bytes of data` | the host's QosListen, on each change |
| `live: qos: <guest> asked about session <id>, which this console isn't listening for (listening: ...)` | the host, once per unknown session: the usual cause |
| `live: join: find session <id>: <host> hosts it at <ip>:<port> ...` (or `no such session`, `the session is <state>`) | the guest's FindFromID |
| `live: join: qos lookup: <ip>:<port+2> session <id>: contacted, N bytes of data` (or `no answer in 3 tries ...`, `nothing on that port`) | the guest's QoS probe; a host behind the guest's own NAT shows its LAN address first, then the public one if the LAN address did not answer |
| `live: join: <ip>:<port> for session <id>: address made` / `connecting to ...` | XNetXnAddrToInAddr and XNetConnect |

The host listens on two ids: its squad's XNKID (made by the title, listened on with no data: `XNetQosListen` flags 5, `0x00073243`) and the session id the server gave its advertisement (with the 172-byte lobby data). A joining guest probes the squad's id; with no data the title's join decode (`0x0006f5f5`, state 6) fails with `error_join_data_decode_failure`. The HLE's responder answers an enabled listener without data with the newest lobby data the console listens with (`qos::answer`).

Peers are told apart by IP and base port ([live.md](../live.md), XNetXnAddrToInAddr): a game on this Mac's IP is `169.254.(base >> 8).(base & 255)` to the others, so `address made` lines show those addresses.

A peer the host first hears on a game channel arrives with key id 0, so the host's XNetInAddrToXnAddr cannot place it in its session. The peer carries the session that address last probed (`qos::Asked`) instead. The first datagram each way between a game and a peer is logged: `live: xnet: first packet to <ina>:<port> (at <ip>:<port>)` and `live: xnet: first packet from <ip>:<base> (as <ina>) on port <port>, session <id>`, a failed send each time, and an XNetInAddrToXnAddr for an address that is no peer.

A probe tries three times, 100 ms each: three games on one Mac run at a few frames a second, and a single short window could be missed. If a join fails, look for the host's `asked about session` line or the guest's `no answer`.

### 12.2 Two games on one Mac

Checked in the code, not by a run:

| Shared thing | How the games keep apart |
|---|---|
| XNet ports | Base 31000 and 31010 (`--port`, 10 up per game) on `--ip` (this Mac's default-route address when a datagram sent to it arrives; else the first Wi-Fi or Ethernet address that delivers to itself, since a VPN's tunnel address swallows datagrams to itself and the games never find each other; else loopback). Each game binds base to base+6 (title channels +0, +1, +5, +6; QoS and the co-op ping +2; the co-op channel +4); `NetworkConfig::validate` wants bases 7 apart on one IP. `H2_XNET_LOOPBACK_PEERS` names the others for discovery. |
| Data | `--data <root>/<gamertag>/data` each: profiles, settings, saves. |
| Live account | `H2_LIVE_DIR` each: `accounts.json` and `play-accounts.json` (the one account handed to the game). Without it two games on one Mac write the same `play-accounts.json`, and the one that reads last may sign in as the other. |
| The game image | One `--out` (default `$TMPDIR/h2boot`), read by both. Only the host may build it: the guests open after the host's `live: playing as`, which `h2 play` prints after its build. Set `H2_OPT` as you do for `h2 play`, or the image rebuilds. |
| Agent socket | `H2_AGENT` each: `~/Library/Caches/h2recomp/coop-<gamertag>.sock`. A live socket at a path is an error, so one each is required. `h2 agent --socket <path> status` (or `watch phase map`) reads each game. |
| Pipeline cache | `~/Library/Caches/h2recomp`'s pipeline store is made for several processes (`d3d::pipeline_store`). |
| Input | Each window takes the keyboard while focused. Pads go to the host (`--pad guest`: to the first guest); the other games get `--no-gamepads`. |
| Sound | The guests run `--no-audio`. |
| Map pack, Halo 1 | Not installed into the games' data (`--no-mappack --no-halo1`) unless `--extras`. |

Each window's title names its game and role (`Halo 2 - Alpha (host)`,
`Halo 2 - Bravo (guest)`; `h2 play --title`), and the windows sit side by
side across the main screen, the host leftmost: `h2 play --tile I/N`
sizes a window to column I of N (the largest 4:3 that fits under the menu
bar) and places it there (`app::tile`).

### 12.3 The checklist

`h2 coop verdict <coop.log> [--auto]` prints it again
(`crates/apps/cmd-drive/src/coop_verdict.rs`). Each step is seen when every game it
is for printed its line, and where a step counts, the count is N (the games in the lobby, host included):

| # | Step | Game | Line |
|---|---|---|---|
| 1 | signed in to Live | each | `live: playing as <tag>` |
| 2 | the disc's campaign levels read | each | `coop-live: N campaign levels (` |
| 3 | Co-op Campaign opens the game's own lobby | host | `coop-live: Live menu row ... in co-op mode` |
| 4 | hosting in that lobby | host | `coop-live: hosting a co-op campaign in the game's own lobby` |
| 5 | the lobby is in co-op mode | host | `... lobby: mode 2 (custom game) set as 0 (co-op campaign)` |
| 6 | level and difficulty advertised | host | `coop-live: the lobby holds ... ; advertised` |
| 7 | the host invited every guest | host | `coop-auto: invited <tag>`, one per guest, N-1 (only with `--auto`) |
| 8 | the guest accepted | guests | `coop-auto: accepting` (only with `--auto`) |
| 9 | the guest is in the host's session | guests | `coop-live: guest: joined` |
| 10 | ping | each | `coop-live: ping N ms` |
| 11 | the co-op check passed for every console | host | `coop-live: lobby start state 7 ... answered 9 for N consoles` (`for 1 console` alone) |
| 12 | the session start counted the peers | host | `session start: campaign with N peers` (`1 peer (alone)`) |
| 13 | the session started | each in the lobby | `session start returned 1` |
| 14 | the host simulates | host | `simulation mode sync-server` |
| 15 | the guest follows | guests | `simulation mode sync-client` |
| 16 | one checkpoint tick | each in the lobby | `checkpoint save at tick T`, the same T on every game (each game's first) |
| 17 | players 3 to N placed | host | `coop-players: player I placed`, one per player of index 2 to N-1, none `REFUSED` on any game |
| 18 | no desync | each | no `OUT OF SYNC` line |

A step not seen comes with the likely reason in plain words, most often a
press nobody made: for step 3, "Alpha never opened the Xbox Live menu" (no
`custom games:` line from the Live menu), "opened the Xbox Live menu but
never picked Co-op Campaign" (rows drawn, no co-op row chosen), "picked
another of its rows", or that the co-op hooks are off; for steps 4 and 5,
"picked Co-op Campaign but the lobby did not open in co-op mode"; for step
6, what the host's `coop-live: the lobby's level is not advertised: ...`
line says (no squad session, a session that holds no campaign, or a
console that does not host it;
[live-coop-crate.md 11.2](live-coop-crate.md#112-what-the-hooks-do)); for step
7, which guest never opened Xbox Live (so the host had nobody online to
invite); for step 9, accept by hand, or (with `--auto`) accepted but not
joined; for step 11, nobody pressed Start Game, or the lobby's start check
never asked about co-op. For steps 3 to 6, when the host walked none of
its path but a guest did (picked a lobby mode, a campaign's difficulty,
one of our Live rows), it says "you drove Charlie's window (it started a
campaign or lobby itself); drive Alpha (host), the leftmost window".

After the steps come two checks over the whole log
(`coop_verdict::Verdict::checks`); a check that fails ends the report with
a `FAILED:` line:

| Check | Holds when |
|---|---|
| every game loaded the requested level | each game's last `coop-live: level loaded: campaign K stem S` line (logged at game start, `coop_live::loaded_level_line`) has K equal to the run's `# game` and, with a `# level`, S the requested map (or `<game>_<map>`, the file the game opens it by); a game with no such line fails it |
| the simulations hashed alike at the same ticks | every guest's `coop-probe: sim hash at tick T: H` lines (the whole game-state block, every 60 ticks and at the first tick after a checkpoint save or revert or a BSP switch, `coop_probe::says_hash`) equal the host's at the same tick (the n-th time a tick came up, after a revert); the first tick that differs is named; no tick with both fails it |

`Verdict::passed` is true when every step is seen and every check holds.

It ends with the first step not seen ("stopped at step 9: ...", with its
reason) and lines
that look like trouble (`OUT OF SYNC`, `ping: no answer`, `returned 0 (refused)`,
`could not invite`, `could not accept`, `did not open`, panics). What to
send back: `coop.log`, and the two whole logs if it stopped early.

### 12.4 What is tested

`cargo test -p cli --bin h2 coop` and `-p live-hle` cover the arguments, each game's ports, data, Live directory, socket, pads and `--auto` variables, accounts made against an embedded server, the checklist from canned logs (including each reason a missing press explains), the log filter, the auto invite and acceptance between two HLEs and a server, a stopped game closing the others, and QoS probes for unlistened sessions.

### 12.6 `--drive`: nobody presses

`h2 coop test --players 3 --auto --late --drive` runs the whole test
without a press. The three parts of 12.5:

1. **Input.** `input.pad` already exists on every game's agent socket
   (the agent's tap at XAPI, merged over the live pad, so the keyboard
   still works). The harness sends one short step per press: the button
   for 150 ms and at least two pad reads.
2. **Screens.** With `H2_UI_WATCH=1` (which `--drive` sets), a game prints
   `ui: screen 0x09 (window 5, slot 4)` whenever the screen that takes
   player one's input changes, and `ui.screen` answers it on the agent
   socket (`h2 agent --socket <path> ui`). On the Xbox Live menu the line
   adds the row the menu restores its cursor to (`, live menu row 3`,
   `0x510a18`). A `ui: screen none` line with a dialog up (windows 0
   to 4, which read as no screen) ends with the dialog's id and tag
   name (`, dialog 0x14 dialog_live_signin (window 3, slot 4)`), and
   `ui.screen` answers it as `dialog`. `boot::ui_watch` holds the layout. [local] It is read
   statically: the input dispatcher `0x147dbe`, the push `0x147f6d`, the
   channel test `0x1473b6` and the delivery `0x23515d`. [guess] It has
   not been seen in a run. The focused row is not read: list focus goes
   through widget virtual calls (`0x24c447` → `0x24bae6` → `0x22ed7a`).
   The driver counts its own moves from the restored row instead.
3. **The script** (`crates/apps/cmd-drive/src/coop_drive.rs`). There is one driver
   per game. Each reads its game's `ui: screen` lines and every game's
   co-op lines, and asks for one press at a time, at least 0.7 s apart.
   A press happens only once a screen has held for 1.5 s, or after a line
   it waited for. Every step has a timeout of 15 s per two games (`coop_drive::step_ms`: 120 s for sixteen) and up to 4 tries; after
   that the driver says `coop-drive: <tag>: stuck: ...; press on its
   window` and stops for that game. Each press goes into coop.log as
   `coop-drive: Alpha: press a on screen 0xba row 3 (Co-op Campaign)`.

| Game | Path |
|---|---|
| every game | No press until the main menu, which a data folder with a signed-in profile reaches by itself about 19 s after the agent socket is up. Without one (a fresh or cloned data folder), the game stops on the title screen: from 25 s after the first chance, once the screen has held 4 s with no press, A on the title screen and each new-profile dialog, and DOWN, A on the account picker (`dialog 0x14`), at most 12 presses (`coop_drive::BOOT_PRESSES`). Main menu: DOWN, A (Xbox Live). That opens the players' screen `0x1e` in mode 3; A there opens the Live menu. If what opened says the cursor was on another row (`0xee` for Campaign, mode 1 for Split Screen, mode 2 for System Link), the driver presses B and moves to Xbox Live. The guests come back to Xbox Live a second time with A, corrected the same way |
| host | Live menu (`0xba`): from the restored row to row 3 (Co-op Campaign, directly above Custom Game), A. Wait for `coop-live: hosting`; `custom games: opening the browser` means it landed on row 7, so B and try again. Wait for every lobby guest's `coop-live: guest: joined`, then A on Start Game (the lobby's row 0, `0x250fb3` → `0x251050`). If `session start returned 1` or `simulation mode sync-server` doesn't follow, UP, A |
| guest | Live menu: B back to the main menu, where the invitation reader runs (12.1). Once `coop-auto: accepting`: DOWN, UP (the reader runs on an event, perhaps a controller event). If the game hasn't joined 20 s after the acceptance (or 5 min with no acceptance), from the main menu's row DOWN to Xbox Live, A, then the Live menu's row 6 (Custom Game Browser), A. Once a lookup reached a host (`live: join: qos lookup: ... contacted`) and 1.5 s have passed, DOWN past Create New Game (the browser's row 0) and A on the first game. No host answering, or a join that didn't take: B out of the browser and in again for a fresh list, never A on Create New Game. Done at `coop-live: guest: joined` |
| late guest | As a guest, but the browser fallback waits until 120 s after the host invited it, so it joins in progress |

**What runs showed** (with `H2_UI_WATCH=1`):

- A signed-in profile needs no boot presses; a fresh one stops on the title screen ("PRESS START"), then the profile name keyboard and the account picker, all of which read as no screen (run 20261214-131520). The main menu reads as no screen after `coop-live: lobby mode 4294967295`; it is pushed as id 9 on window 5, slot 4 by `0x1483c3`. The driver takes "no screen after `lobby mode`" as the main menu. A window whose list has no screen for player one passes the input on to player one's own slot.
- The Live menu reads as no screen too (run 20261214-153656, window 5, list value `0xe2780000` on row 0). The driver learns it as the first window 5 screen after A on the players' screen, under the main menu's lobby mode (the lobby reuses its address), and reads its cursor from the list value's low 16 bits, as `bots_drive` does.
- Campaign has focus when the main menu opens. The retail rows (`0x230827`,
  chosen row at `0x510a14`) are 0 Campaign, 1 Xbox Live, 2 Split Screen,
  3 System Link and 4 Settings. With Theater installed, it occupies row 4
  and Settings row 5, so the rows the driver presses keep their places.
  The driver uses the players' screen mode to correct the path back to
  Xbox Live.
- A on Campaign gives `0xee` (window 1), then `0xd1` (window 5), then the
  level. The driver backs out of `0xee`.
- Xbox Live (when signed in, `0x2308e0`) gives `0x1e` on window 5. That
  is the players' screen (`0x2524cc`, vtable `0x45a490`), one class in
  five modes (`+0x610`, now on the line): 1 Split Screen, 2 System Link,
  3 Xbox Live, 4 an accepted invitation (from the invitation dialog's
  first button `0x22f36f`). A or START (`0x25286d`, buttons 0 and 0xc)
  goes on by mode: mode 3 opens the Live menu (`0x2310b7`) and mode 4
  joins. B with one player goes back.
- A guest waiting for the invitation presses A on any screen that comes
  up after the acceptance (the invitation dialog) and on the players'
  screen in mode 4, at most 4 times. It presses B on the players' screen
  in any other mode.

[guess] Not seen in a run: whether `0x1e`'s A opens the Live menu at once (static: mode 3 → `0x2310b7`), the lobby's id, and whether the Live menu reads as a screen (`0xba`) or as none.

Tests: `cargo test -p cli --bin h2 coop_drive`, `-p boot --lib ui_watch`. A model of the menus runs three games (with and without the invitation reader, with a late guest), and two recorded runs (`coop_drive/run-092343.log`, `coop_drive/run-023244.log`) are replayed.

### 12.7 `--solo-start`: the host starts alone

```sh
h2 coop test --players 3 --auto --solo-start
```

Alpha is alone in its lobby and starts at once
([live-coop-join.md](live-coop-join.md) 13.4); every guest accepts 120 s
after its invitation (`H2_COOP_AUTO_ACCEPT_DELAY`, as `--late`'s guest)
and joins in progress (14.9). It needs `--auto`; `--late` adds nothing.
With `--drive` the host presses Start Game with nobody in the lobby, and
every guest is a late guest (12.6).

The log's header names every guest `# late`, so the lobby steps (12.3)
count N = 1. The checklist adds a part after them:

| Step | Game | Line |
|---|---|---|
| started alone | host | `answered 9 for 1 console (alone` |
| a co-op game | host | `session start: campaign with 1 peer (alone)` |
| stayed joinable | host | `coop-jip: host: a console joins the running game`, one per late guest |
| each newcomer by the squad | host | `coop-players: player P joins in progress: placed next to player A`, one per late guest, no `joins in progress: REFUSED` |
| each newcomer follows | late guests | `simulation mode sync-client` |
| no revert | each | no `coop-probe: checkpoint revert` after the first join |

Then the join-in-progress part as for `--late` (14.7): each guest's
`joined in progress at tick T`, and the host's admissions.

Tests: `coop_test_cmd::tests::solo_start_holds_back_every_guest_and_leaves_the_host_alone_in_the_lobby`,
`coop_verdict::tests::a_solo_start_passes_its_own_steps_and_the_lobby_steps` and
`a_solo_start_fails_on_a_revert_a_misplaced_newcomer_or_a_closed_game`.

### 12.8 `--game` and `--level`: an imported campaign's level

`h2 coop test --auto --drive --extras --game halo1 --level a30` plays Halo 1's
`a30` instead of the lobby's default Halo 2 level. `--game` is `halo1`,
`halo2` (the default) or `halo3`; `--level` is a level's map or name in that
campaign (default: its first) and needs a game other than Halo 2.

The level resolves against the campaigns installed in the host's data
(`<root>/alpha/data/campaigns/<key>/campaign.toml`, through the runtime's own
`game_core::campaigns::installed`, so a level with no map in the store or on
the disc, and a campaign left with none, are not offered; `--extras` adds
Halo 1's built-in manifest, unfiltered because the game installs it on
start), in the order the
campaign picker lists them (`coop_level::picker_keys`: `order` below 20,
then Halo 2, then the rest). A game that is not installed or a level it
does not list stops the run before any window opens, naming what is
installed. `--dry-run` prints the resolved level and its picker row.

With `--drive` the host (`coop_drive::Driver::with_target`):

1. On the main menu, A on Campaign. The campaign pages read as no
   screen, so the harness reads `ui.campaign` every 400 ms while the host
   picks, and the driver goes by its `page`, `rows` and `focused_row`:
   on `home`, to `new_campaign`, A; on `picker`, to the game's key
   (`halo1`), A, which sets the game (the lobby's level list shows the
   last game picked, [campaign-picker.md](../../games/h1-runtime/campaign-picker.md));
   on `levels` with that `game`, B three times; on `other`, the main
   menu. Xbox Live and Co-op Campaign follow as in 12.6.
2. On `coop-live: hosting`, in the lobby, by the focused list's rows
   that `ui.audit` reads (the harness feeds them to `Driver::rows`; the
   lobby and its dialogs read as no screen):

   | Where | Rows | Press |
   |---|---|---|
   | lobby (screen 14) | START GAME, GAME SETUP side by side; no focus for about 2 s after it opens | wait for the focus, RIGHT to GAME SETUP, A |
   | Game Setup (dialog 0x17) | Change Level..., Change Difficulty... | A on Change Level |
   | Select Level (dialog 0x0b) | the campaign's levels, named up to the host's progress, `Mission NN` after | the level's name, else DOWN to its place; A |
   | NOT UNLOCKED YET | Cancel, Continue | DOWN, A |
   | the level list over the lobby | | B |
   | lobby | | LEFT to START GAME; then the usual wait for the guests |

   `coop-live: the lobby holds NAME on DIFFICULTY` says which level the
   lobby took. A phase that times out backs out to the lobby and tries
   again.

The lobby's list offers only the levels the host's progress has opened
(campaign-picker.md "Only the first level listed"), so a level past the first
needs the progress in the host's `progress.toml`; a list too short leaves the
cursor on its last level. The rows and screens are as the docs name them, not
yet seen in a run. Guests take the host's lobby and press nothing extra.

The log's header carries `# game` and `# level`, and the verdict's first line
names them (`run: halo1, level a30 (Halo)`). A log without them is a Halo 2
run.

Tests: `coop_level::tests`, `coop_test_cmd::tests::game_and_level_default_to_halo_2_and_parse`,
`the_level_resolves_against_the_hosts_campaigns`,
`the_run_header_names_the_game_and_level_and_the_verdict_says_so`,
`coop_drive::tests::an_imported_campaign_is_picked_before_xbox_live` and
`the_level_is_picked_in_the_lobby_before_the_guests_are_waited_for`.
