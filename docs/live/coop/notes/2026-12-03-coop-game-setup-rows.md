# Co-op Game Setup rows: the Cooperative Setup, Clanker Options in it, and the skulls under the level description

Evidence for [live-coop-clankers.md](../live-coop-clankers.md). Two owner
asks (2026-12-03): play a co-op campaign alone with Clankers set up in the
co-op Game Setup, and a skulls and modifiers menu whose choice shows under
the lobby's level description.

## 2026-12-03: the trace, and the design on it

Read from the retail XBE with
`/Volumes/Builds/targets/h2recomp/main/debug/h2 disasm <addr> <count>` on
the owner's disc, from the code at commit `6a76820e3b`, and from one
read-only look at the running co-op lobby (`h2 agent --socket
/Users/afr/Library/Caches/h2recomp/coop-alpha.sock ui.stack` and
`render.capture '{}'`; no input was sent, nothing was launched). To
reproduce the lobby reading: the same two agent calls; the host sits in
the co-op pregame lobby. Labels: **E** confirmed in the XBE, **C** the
code at the commit, **S** strong but not every path read, **D** design.

### 1. The Cooperative Setup is the Game Setup dialog (E)

There is one dialog, not two. The pregame lobby's Game Setup button
(`0x25102e`, taken only in start state 9, `0x251056`) opens the squad
settings dialog through `0x2bbacb`, which builds it with screen id 0x17
(**screen 23**, `squad_settings_dialog`, `push 17h` at `0x2bbb17`) and
then calls the list constructor `0x2bb4d2`. The same path serves every
lobby kind; only the rows differ.

The constructor reads the lobby kind from `0x19989d` (it asks
`0x19a84e` for the session's campaign, the squad session `0x649c0` and
its mode `0x64160`) and fills the "squad setting list" datum array at
handler `+0x70` (a row's action word at datum `+2`, 4-byte datums):

| kind | lobby | rows built |
|---|---|---|
| 0, 2 | co-op campaign, not networked (`0x2bb6d2`) | 2, 3, 7 |
| 1, 3 | custom game, not networked (`0x2bb670`) | 0, 1, 4, 6 |
| 4 | co-op campaign on Xbox Live (`0x2bb624`) | 2, 3, 7, 8 |
| 5 | custom game on Xbox Live (`0x2bb5a8`) | 0, 1, 4, 6, 8 |
| 6 | matchmaking (`0x2bb570`) | 9, 6 |

Actions (E, the text table `0x2bb74f` reads through `0x24c75c`): 0
Change Map (string `0x0a0005d3`), 1 Change Rules, **2 Change Level
(`0x0c0005d5`)**, **3 Change Difficulty (`0x110005d6`)**, 4 Quick
Options, 6 to 8 the Switch To rows, 9 the matchmaking roster. So the
COOPERATIVE SETUP the owner sees is the co-op kinds' list: Change
Level..., Change Difficulty... and, until our arrangement drops it,
Switch To: Custom Game. `lobby_mode::arrange` (C) already rewrites this
list: its outermost `after` on the constructor drops the Switch To rows
from every Game Setup, co-op included, leaving 2 and 3.

- **Row text** is `SQUAD_SETTINGS_ROW_TEXT` `0x2bb74f`: a table of nine
  (action, string id) pairs; an action not in it leaves the row's text
  as it was, which is why our rows' `before` hooks draw their own.
- **The press** is `SQUAD_SETTINGS_ROW_CHOSEN` `0x2bb801`: the row's
  action at `[[list+0x70]+0x44] + index*4 + 2`, then `jmp
  [action*4 + 0x2bb884]`. The table has ten entries (0 to 9, entry 5
  null) and no bounds check, so an action past 9 must never reach it;
  our hooks answer first and return.
- **Change Level** (table entry 2, handler `0x2bb83d`) calls
  `0x2bb912`, which opens the level list: `0x1a47fd(0xe3c)` makes the
  screen, built with **screen id 11** (`0x2b13b3`, `push 0bh`),
  `[edi+0x6c] = 1` marking it as the lobby's, pushed by `0x147f6d`. The
  request comes from `0x149f49(mask, 3, 4, 0x2b136d)`: window 3, slot 4,
  the dialog's own stack.
- **Change Difficulty** (entry 3, `0x2bb847`) calls `0x2bb945`:
  `0x1a47fd(0x8b8)`, **screen 12** (`0x2bb48d`, `push 0ch`), the same
  difficulty list class as the campaign menu's (constructor `0x2c9c12`,
  row chosen `0x2c9d38`, vtable `0x45d688`), with `[edi+0x8b4] = 1` and
  its list mode byte at `+0x2a0` set for the lobby.
- **What they write** (E): a level pick sets the session's campaign and
  map through `LOBBY_SET_MAP` `0x19a6f2` (it stores the lobby map id at
  `0x51098c` and `[0x510819] = 1`); a difficulty pick sets
  `LOBBY_SET_DIFFICULTY` `0x19a76d`. The readers: `0x19a84e` returns
  the session's campaign and map through `0x64970` (which gates on the
  session state `+0x741c` in 3 to 8 and delegates to `0x5b0d0`), and
  the difficulty is the word at session `+0x5dd0` read by `0x64a10`.
- **The update** `SQUAD_SETTINGS_UPDATE` `0x2bbbf6` (jump table
  `0x2bbea8`) sets, for the focused row, the description (text 2) and
  the "current" label and value beside the picture (texts 3 and 4). For
  action 2 it uses `0x110005e2` (the description the owner quoted:
  choose a different campaign level, only levels the host unlocked),
  `0x0d0005ee` (the label; the owner read it as a row, "Current
  Level") and `0x050005f5` (the value, filled from the level record
  `0x19c1f0`'s `+0xc`); for action 3, `0x160005e3`, `0x120005ef` and
  the difficulty's name by the word `0x64a10` returns. **S**: the
  string ids are the update's; their wording is the owner's reading of
  the screen, not read from the locale tables.

**Rows can be added there.** The mechanism is exactly the one the
multiplayer rows use (C, `h1_options_row.rs`, `clankers.rs`): an
`after` on `SQUAD_SETTINGS_LIST_CTOR` adds datums with our action
numbers, `before` hooks on the row text and the press draw and answer
them, `game_setup_help` gives them a picture and a description, and the
press opens a screen of ours on the dialog's own stack
(`h1_options_row::open_from_setup`, reading the dialog screen's
`+0x74`/`+0x78`, window 3 in the lobby). Every hook runs for every list
the constructor builds, so the co-op kinds' lists pass through them too;
today they add nothing there only because the gates ask for Change Map.

### 2. Why the Clanker Options are withheld from a co-op lobby (C)

Three gates, all pointing at one reason:

- `clankers::wants_row` demands action 0 (Change Map), which only the
  custom kinds' lists have; the co-op list has none, so no row is added.
- `clankers::admits_page` admits `RetailMode::Custom` only, and the
  driver stands the page's bots down in every other lobby
  (`Driver::set_lobby`, `Seating::of` zeroes the count when not
  admitted). `bot_glue`'s frame hook feeds it
  `lobby_tabs::header::retail_now`.
- `party-lobby.md`'s rule: "the co-op lobby keeps its seats for people".

The reason underneath was real before this branch: a phantom could join
only a distributed multiplayer session (the four gates in
`phantom/session.rs`: options mode, world mode 4, protocol 2, class 4).
The session lift removed it: `coop_session` takes a running synchronous
campaign, `coop_lobby` its pregame lobby, `Phantoms::tick` tries the
co-op pair first, and `bots.add` is admitted in a co-op campaign's lobby
or game (`editor_bots::hosts_game`). What still stands the bots down is
only the page's own gate; the seating beneath it is built and, at the
time of writing, running: the host's lobby reads one human (Alpha) and
two Clankers (Rivet Nozzle, Diode Sprog), added with `bots.add`.

### 3. One player, Clanker Options, Start (D on C)

**The owner's first ask, answered.** No second human is needed. Retail's
co-op start check (`0x19a3ed`..`0x19a41c` behind start state 7) wants
exactly two players, both on this console: split screen. `coop_live`
lifts it two ways (C): `lift_coop_check` passes state 7 for a networked
campaign of 2 to `coop.max_players` consoles with one player each, and
`lift_solo_start` (on with `coop.join_in_progress`, the default) passes
a host alone, friends joining the running game. A Clanker is a peer with
one player, so one human plus N Clankers reads as N+1 consoles with N+1
players and should take the first lift with `coop.max_players` at least
1 + N; whether the session's peer and player counts carry the phantoms
through that check is the one untested step (section 5, slice 1's game
run; `live-coop-clankers.md` section 7 asks it too).

What the row needs, on the built paths:

| change | where | what |
|---|---|---|
| the row | `clankers::wants_row` | a second arm: a list with action 2 and no action 0 (the co-op kinds' lists) gets the row, reusing `ROW_ACTION` 11, its text and press hooks and its page unchanged |
| admission | `admits_page` / `clankers::frame` | admit a co-op lobby or game this console hosts, the same predicate `editor_bots::hosts_game` uses (`coop_lobby` or `coop_session`), so Split Screen co-op (no synchronous session) still takes none |
| the cap | `Driver::apply` or `Want` | in a co-op lobby, seat at most `coop.max_players` minus the people in it, so the lifted start check's `peers <= max` holds; the page's Count stays 1 to 15 and its help says the co-op cap |
| the start | none | `lift_coop_check` as built; verify, do not change, that phantom peers count |

What `h2 agent bots.add` does that the row should do too (C): both seat
through `bots::phantom::global`; `bots.add` seats through `Seater::add`
(names from the roster draw, skill by difficulty, host-made xuids from
`XUID_BASE`), the page through `Driver::apply` (the same names and
skills, and the Live roster when Live answers). The row needs no second
path: it writes the settings and the driver keeps that many, as in a
custom lobby. The gate is the part worth copying, not the seater.

### 4. Skulls and modifiers in a co-op campaign

**What exists (C).** The skull array is the 15 bytes at `0x4f55dc`, one
per skull, 1 = on; only the pickup `0x1df3e0` and our campaign start
write it. The choice is per profile in the settings store
(`skulls.<name>`, retail's fifteen and ours at indices 15 to 20), and
the campaign start (a `before` on `OPTIONS_QUEUE` `0x18e790`) writes the
array as the union of the signed-in profiles' on skulls. Our six
(Acrophobia, Low Gravity, Fall Damage, Unlimited Ammo, Unlimited
Grenades, Invincible) are campaign-only code of ours with no byte in the
array; nothing else in the project is a campaign modifier today (D: the
"modifiers" of the menu's name are these; a wider set has nothing to
list yet). The Skulls page is our own list class; the difficulty list's
press hook (`skulls_screen`, on `0x2c9d38`) already opens it from the
co-op Game Setup's Change Difficulty (list mode 1), where Start Level
stores the lobby's difficulty and returns.

**How co-op already stays in lockstep (C).** The host's lobby
advertises its campaign with the host's skulls: `coop_live` builds them
from the signed-in profiles (`host_campaign_skulls`) and
`live.set_coop(campaign, skulls)` puts them on the wire; the lobby's
tick re-reads the profiles and re-advertises, so a page edit follows
within a tick. A guest's campaign start applies the host's set, never
its own (`skulls::apply_selection` asks `coop_live::guest_skulls()`),
and the host applies its own union, so every console writes the same
bytes into its own array at the same point of its own start. That is the
whole lockstep argument, and none of it is new.

**The design (D).**

- **The row.** "Skulls and Modifiers..." on the Cooperative Setup, a new
  action past every one in use (17; 10, 11, 12, 13, 15 and 16 are taken,
  14 is free and would do as well), added by the same constructor `after`
  as the Clanker row, its text and press drawn by the same `before`
  hooks, its picture and description through `game_setup_help::register`
  (image 1 of `xbox_live.bitm`, the roster, is free). The press opens
  the page through `h1_options_row::open_from_setup`, on the dialog's
  own stack, as the other rows do.
- **The page** is a third instance of the Skulls screen beside the
  campaign and multiplayer ones (`SkullsScreen::coop`): every skull,
  retail's locked until collected and ours listed as the modifiers, A
  opening the value picker, the first row "Done" instead of Start Level
  (there is no kept difficulty press to run in this context). A press
  writes the profile's `skulls.*` values as the campaign page does.
- **Where the host's choice lives: unchanged.** The pressing player's
  profile values are the store; the host's union is what plays and what
  the advertisement carries. The page's help says the host's choice is
  the one that plays, so a guest editing its own profile is not misled;
  the same wrinkle exists today on the difficulty-list page a guest can
  open, and the row is where it should finally be said. A guest console
  draws the row and the page; only the host's edits matter.
- **The line under the level description.** The co-op pane's description
  block (string `0x1d00181c` with the `coop_level_description` token
  `0xe427`) is drawn by the native renderer through the token port in
  `crates/rewrites/render-bridge/src/native_hud/ui_overlay/text/tokens.rs`,
  where the sibling lane is porting the three co-op name tokens and
  leaves a function returning the description text. The skulls line is
  appended there: two line breaks, then "Skulls: " and the names of the
  set the campaign start would apply, or "Skulls: none". The line's
  source is the same held set the advertisement carries (the host's
  union on the host, the cached host set on a guest, both already in
  `coop_live`), so the line and what plays cannot disagree; the
  render-bridge is memory-only, so the composed line reaches it the way
  every text of ours does, written into guest memory and read back by
  id (the `layout_glue` slot pattern; **D**, the one open plumbing
  choice, named in section 6).

### 5. Staged plan

| # | slice | size | tests without a game | only a game run |
|---|---|---|---|---|
| 1 | **Clanker Options in the Cooperative Setup**: the row's co-op arm (action 11 on the [2, 3] list), admission by `hosts_game`'s co-op predicate, the count cap by `coop.max_players` minus the people, the log lines | S to M | `wants_row` takes the co-op list and not a Split Screen one; `admits_page` with and without the co-op session; the cap math (1 human, `coop.max_players` 4, count clamped to 3); `lobby_mode::rows_to_write` keeps [2, 3, 11]; the plan's hook text unchanged | the row shows and opens over the co-op lobby; the Clankers appear in the roster; Start with one human and N Clankers passes `lift_coop_check` (peers and players count the phantoms, class nonzero); the game starts and they move |
| 2 | **The skulls line under the description**, on the sibling's token seam | S | the line composed from a set of indices and from none; the appended text on a fake description; host and guest compose the same line from the same held set | the line draws under the level description on both consoles, and changes when the host edits the page |
| 3 | **The Skulls and Modifiers row and page**: action 17, the `SkullsScreen::coop` instance (Done row, the skulls, ours marked as modifiers), `game_setup_help`'s registration, the guest's help line | M | the page's rows, strings and legends as the other two instances are tested; the press opens on the dialog's stack (`open_from_setup` paths); a store write reaches `skulls::selection` and the advertisement's `host_skulls` on the next lobby tick; the plan text | the page over the co-op lobby on host and guest; the edited set applied at the campaign start on both consoles alike; the lobby line follows a change |
| 4 | The roster line beside the skulls line (the Clanker count under the description), the wider modifiers set if one is ever wanted | S, later | as slice 2 | as slice 2 |

Slice 1 alone answers the owner's first ask; slices 2 and 3 the second.

### 6. Not verified, and the open choices

- Whether the session's `peers` and `players` as `coop_probe::read_session`
  reads them carry the phantoms through `lift_coop_check` (slice 1's game
  run; the live lobby's party list shows them, which is promising but is
  the panel's read, not the check's).
- The wording of the update's string ids (`0x0d0005ee` and its neighbours)
  was not read from the locale tables; the owner's screen reading stands
  in. Which string id names the dialog's title (GAME SETUP versus
  COOPERATIVE SETUP) was not traced.
- The plumbing of the skulls line into the memory-only render-bridge:
  recommended is the slot pattern (the game crate writes the composed
  line, the token handler reads it back by id); the alternative is the
  game crate owning the description widget outright (the `lobby_options`
  pattern), which needs no token change but draws nothing on a guest
  whose locale id is not served. Pick when slice 2 lands with the
  sibling's function in hand.
- Whether a guest can open the co-op Game Setup at all in retail (the
  button is drawn for every console; the rows' presses on a guest
  console were not traced). The design draws the row everywhere and says
  in the page whose choice plays, which is safe either way.
