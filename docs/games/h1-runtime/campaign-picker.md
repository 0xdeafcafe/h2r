# More than one campaign in the menus

Status: **Built.** Level lists, level select and progress are confirmed in a
game run. The picker flow and checkpoint isolation are covered by tests and
not yet run in the game.
Code: `crates/extensions/game-core/src/{campaigns,campaign_menu,campaign_cards,campaign_info,hires}.rs`, `crates/formats/campaign-cards/src/lib.rs`, `crates/formats/content/src/campaign_list.rs`.
Feature: `campaigns` (with it off, or with no installed store mission, Campaign takes the retail path and installs no hook or artwork rewrite).
Measurements: [notes/campaign-picker.md](notes/campaign-picker.md).

With Halo: Combat Evolved installed, Campaign on the main menu opens a game
picker. Each game has its own Campaign Options, level list and Resume.

Labels: **E** read from the retail XBE with `h2 disasm`, **V** measured on
the owner's disc (the ignored tests below), **S** inference. Addresses are 1.0's.

```mermaid
flowchart LR
  M[Main menu: Campaign] -->|SCREEN_REQUEST| P[Picker: Halo 1, Halo 2, others]
  P -->|0x19c6d0 campaign, 0x149f1e| O[Campaign Options]
  O --> R[Resume]
  O --> N[New Game]
  O --> S[Select Level 0x2b130a]
  O --> C[Co-op]
```

## 1. How 1.0 builds its campaign level list

Three lists in `mainmenu.map`'s globals (start levels at `+0x170`, level-select campaigns and levels at `+0x178`) each have free slots; `0x19c6d0(array, campaign)` builds the level array for one campaign, with a 20-dword stack buffer and no bound. Lookup, start and following-level lookup are keyed by campaign id, so a second campaign works as data; three things assume campaign 1 and are hooked, and **map ids must be unique across campaigns**. Limits: at most 20 levels a campaign, map ids at least `0x69`. Element layouts and the address table: [reference](notes/2026-12-05-campaign-picker-reference.md#1-how-10-builds-its-campaign-level-list).

## 2. How progress is kept (E)

Progress is a bare map id in the profile's `0x1e0`-byte block (highest finished per difficulty at `+0xec`, last started at `+0x5c`) with no campaign id, so a second campaign's levels can't live there and per-campaign progress is kept outside the profile. Fields, writers and addresses: [reference](notes/2026-12-05-campaign-picker-reference.md#2-how-progress-is-kept-e).

## 3. Where a campaign level's map comes from (E)

`0x214db0` turns a scenario path into the file the cache loader opens: a path
starting `t:\` or `w:\` becomes `<path>.map`; anything else becomes
**`d:\maps\<basename>.map`**. A level's map file is named by the basename of
its record's path.

`h2 import halo1` and the automatic import put each level in the tag store
([campaign.md](../h1/campaign/campaign.md) §10). `vfs::LevelMapBackend`
serves it as `maps\<name>.map`, using the disc's `mainmenu.map` metadata
resized to the selected level's length. A Halo 1 level's record holds the store scenario's folders and the level's map name, `levels\a30\halo1_a30`
(`campaigns::build_installed`), so the file is `maps\halo1_a30.map`; the game copies the map into a campaign cache slot.

## What we do

### A campaign on disk

`<data>/campaigns/<key>/campaign.toml` (`content::campaign_list`):

```toml
format = 1

[campaign]
key = "halo1"                 # = the folder's name
name = "Halo: Combat Evolved"
description = "..."           # optional
order = 10                    # optional: the picker's order (then key)

[[level]]                     # play order; 1 to 20
map = "a10"                   # maps\a10.map
name = "The Pillar of Autumn"
description = "..."           # optional
scenario = "..."              # optional; default scenarios\solo\<map>\<map>
picture = "01b_spacestation"  # optional: a Halo 2 level whose picture it shows
game = "halo1"                # optional: halo1, halo2 or halo3
difficulty = "heroic"         # optional: easy, normal, heroic or legendary
skulls = ["iron"]             # optional: skull keys, each once
coop = 2                      # optional: 1 to 4 seats
start = 0                     # optional: a starting location index
end = "tv_end"                # optional: a trigger volume name, up to 31 bytes
```

Studio's Campaigns page writes and validates the optional `game`,
`difficulty`, `skulls`, `coop`, `start` and `end` fields
([game-setup.md](../../apps/studio/game-setup.md#campaigns)). The picker
uses `game` for the source. The other optional launch settings are parsed only.

`campaign_list::HALO1` is Halo 1's ten levels (a10, a30, a50, b30, b40, c10,
c20, c40, d20, d40), with descriptions written for this project.
`campaign_list::FIXTURE` is a test campaign of three retail Halo 2 levels,
listed after Halo 2 (`order = 90`).

A campaign is listed when its manifest parses, its key matches the folder and
at least one level is available. Each level uses its explicit `game` or
the campaign key's store. The `halo1` and `halo3` sources require a campaign
entry in that game's store. Other campaign keys default to the disc.

`campaigns::boot_state` reads the Halo 2 disc once a manifest names a
stored mission. Missing levels are counted in the log. The start record
uses the source game's qualified filename even when another sandbox
supplies the player. A direct start resolves the same campaign and map IDs
by that filename.

### Ids

Campaign ids follow the largest the disc uses (Halo 1 is 2 when alone). Map
ids are `0x1000 * (n + 1) + 1 + level` for the `n`th campaign in picker
order: rising in play order, above Halo 2's and at least `0x69`.
`campaign_list::check` refuses a shared map id or more than 20 levels;
`check_built` refuses ids out of order or below `0x69`.

### The lists (`campaigns::extend`)

Our records go into the free slots first. When those run out (Halo 1's ten
levels need more than five), the whole list is copied into guest memory with
ours after the retail ones and the block repointed. A level-select record
takes its `picture` level's picture, else its slot's own, else the list's
first. `extend` runs before each hooked reader, so it follows map loads; it
does nothing when the lists already hold our first campaign or the map has no
list. A campaign level's own globals have a start list too, which the hook on
the lookup of the following level extends the same way.

### Pictures (`campaign_cards`)

The level select's pictures are mainmenu's
`ui\code_global_bitmaps\campaign0` to `campaign19`, one per list slot: 220x207
linear `ARGB8888` (rows padded to 896 bytes, LOD `0x2d480`). The last five
belong to free slots and are not reused.

| When | What |
|---|---|
| import | `h2 import halo1` renders each level's card at 880x828 (`h2 h1 cards`, [level-cards.md](../h1/level-cards.md)) into `<data>/campaigns/halo1/cards/<level>.png` |
| boot | `game::campaign_cards::read_cards` reads each level picture. Boot passes the cards, datum table and `game::campaign_cards::register_large` callback to `workspace::kits::Cards` |
| first VFS serve of `maps\mainmenu.map` | the `campaign-cards` kit of the `halo1` package (`content/halo1/`) adds one `bitm` per card (`campaign_cards::add_cards`) inside `workspace::PackageRewrite`, before the set's other mainmenu items. A mainmenu that holds every card's tag is served as it is. The result is cached in `<data>/packages/cache` under `workspace::kits::cards_key` |

Each card is scaled to cover 220x207, framed from `campaign0`'s alpha, added as a `bitm` by the `campaign-cards` kit inside `workspace::PackageRewrite` (tag memory grows one page), and kept at 880x828 in `game::hires` for the native overlay's 4x draw; if the rewrite fails, mainmenu is served as it is and levels keep their pictures. The rewrite steps, the frame-in-the-pixels evidence and the draw-size substitute: [reference](notes/2026-12-05-campaign-picker-reference.md#pictures-campaign_cards).

**Descriptions.** `campaigns::installed` fills a manifest's missing
descriptions from the built-in one (`CampaignManifest::fill_from`); a user's
own is kept. They go to the record's `+0x250` in all nine languages.

**Only the first level listed.** This is retail's level-opening rule per
campaign. The constructor (`0x2c4ea0`) adds levels up to and including the
first above the progress it is given. For our campaigns `PROGRESS_MAX`
answers our progress (`progress.toml`), which counts a level only when
**won** (`PROGRESS_RAISE`). With nothing won it answers `-1` and the list is
the first level alone, as Halo 2's is on a new profile. A started level
shows as `finished = [-1, -1, -1, -1]` with `last` set; finishing it lists
the next.

### Hooks (`campaign_menu::Campaigns`, feature `campaigns`)

Ten hook points (`CAMPAIGN_LEVEL_LIST`, `LEVEL_SELECT_NEW`, `PROGRESS_MAX`, `CAMPAIGN_START`, `NEXT_LEVEL`, `CAMPAIGN_LEVEL_LOOKUP`, `PROGRESS_RAISE`, `LAST_LEVEL_SET`, `SCREEN_REQUEST`, `CAMPAIGN_OPTION_ITEM_COUNT`) extend the lists, switch the campaign argument to the one that owns the map and keep our progress out of the profile. Address, kind and effect per point: [reference](notes/2026-12-05-campaign-picker-reference.md#hooks-campaign_menucampaigns-feature-campaigns).

### The lookups by `(campaign, map)`

Seven 1.0 callers of `0x19c270` and `0x19c440` pass campaign 1 or a stale one; both lookups are hooked at entry and the campaign becomes the one that owns the map. Caller table: [reference](notes/2026-12-05-campaign-picker-reference.md#the-lookups-by-campaign-map).

### The picker (`campaign_menu::PickerRows`, screen `campaigns`)

Our own list class ([feature-engine.md](../../hooking/hooks/feature-engine.md)
"UI step b", as the Skulls screen is), titled "Campaign": campaigns whose
`order` is below 20 (`campaign_list::HALO2_ORDER`; Halo 1's is 10), then
"Halo 2", then the rest. A press sets the game.

The kit's `open_retail` calls
`0x19c6d0([0x4ee4e8], campaign_id)` to refresh the level array, then
`0x149f1e(player_mask, 0x230616)` to open Campaign Options on window 5, slot 4,
with the mask from the local player in the press event. B returns to the
picker. The retail restricted-Campaign dialog at `0x230895` keeps its path.

### Game-specific Campaign Options

Main menu row zero calls `0x230888`, which opens screen `0xda`. Its list
constructor (`0x2b14dc`) builds four-byte action records (up to four) and
three `0x80`-byte item widgets at `list+0x88`, then the press record at
`list+0x208` (callback `0x2b166d` at +0x14). The add-items method (`0x24bb60`)
asks slot 19 (`0x2b160c`, the datum count) how many widgets to link; the hook
caps it at three, since a fourth would treat the callback as a widget and send
it to the player-mask setter (`0x22ee92`). Scrolling (`0x24c515`) compares the
full datum count, so the fourth action stays reachable.

| Action | Behaviour |
|---|---|
| Resume | Halo 2 offers the native checkpoint action exactly when its constructor does. For Halo 1 a saved checkpoint uses that action; without one, a previous launch restarts the recorded level at its saved difficulty. A new game or profile has no Resume row |
| New Game | The first installed mission of the game: preloads its scenario like `0x2c514d`, then opens the native difficulty loader `0x2bb3ed` |
| Select Level | Opens `0x2b130a` with this game's level array; retail's per-difficulty opening rules apply |
| Co-op | The retail action at `0x2b16a1` opens player selection. Lobby Continue (`0x199a92`) uses this game's last or first level; the session map setter (`0x19a6f2`) receives that level's campaign |

### The picker's detail pane (`campaign_info`)

Laid out as the level select is (`skulls_menu::LIST_LAYOUT`, `FRAME`,
`DESCRIPTION_TEXT`). For the focused campaign:

- **Picture** in the 220x207 frame. Halo 1 uses the earliest available card in
  mission order (`h1_contract::campaign::CAMPAIGN_ORDER`). Halo 2 uses Cairo
  Station from `ui\code_global_bitmaps\campaign2` in `maps/mainmenu.map`, with
  the baked frame and cut corner trimmed (`campaign_cards::cover` crops to the
  centre); with no Cairo Station it uses its first level's. Other campaigns use
  their first level's. A row with no picture clears the area.
- Boot writes the pictures to `<data>/campaigns/game-picker/{halo1,halo2}.png`
  and logs missing or unreadable sources. The mainmenu rewrite adds their
  framed bitmaps and `PickerRows::picture` selects one.
- **Description** (`campaign_info::Info::text`): the campaign summary, release
  facts, level count, signed-in profiles' progress, and Halo 1's Assets and HUD
  choices, wrapped by the description widget. Halo 2's progress lives in the profile.

The texts are our strings (family `campaign picker info`), installed as
placeholders of `INFO_ROOM` bytes and rewritten in place while the picker is
up (`PickerRows::live_text`). Profiles and pictures are read as the picker
opens, in the `SCREEN_REQUEST` hook. `Describe for PickerRows` (screen
`campaigns` in `ui_kit::screens`) lets `h2 ui preview campaigns` draw it, with
the level select's placeholder bitmap in the picture box. The agent API's
`ui.campaign` reads `card.description` and `card.picture_datum` per row
([agent-api.md](../../extensions/agent/agent-api.md)).

### Progress (`campaigns::Progress`)

`<data>/campaigns/progress.toml`, per profile name (a slot's profile name,
`default` when no one is signed in), per campaign key:

```toml
[Chief.halo1]
finished = [-1, 4099, -1, -1]   # highest map id finished, easy .. legendary
last = 4100                     # last level started
last_map = "b30"                # stable when a partial import gains maps
difficulty = 2                  # last launch, 0 easy through 3 legendary
checkpoint = true               # this profile saved a checkpoint for this game
```

Written whole through a rename when it changes; an unreadable file is
reported and never overwritten. Older progress with only a numeric last level
resumes the level on Normal; newer records resolve by map basename, and a
removed mission has no Resume.

**Independent saves.** An imported campaign's checkpoint is a sibling file in the profile container named `cp-<32 hex of SHA-256(campaign key)>.bin` (`campaigns::legacy_checkpoint`); retail's profile and `auxilary.bin` keep their meanings. **Migration.** A retail checkpoint holding a converted mission is copied into the game's scoped file on entering Campaign Options. Addresses and rules: [reference](notes/2026-12-05-campaign-picker-reference.md#independent-saves-and-migration).

### A map whose import failed

`live_halo1::installed` reads the import stamp's `done` map
(`h1_import::Stamp`) and returns each failed job in `Found::failed`
(`FailedMap`: job key and the converter's reason). The picker lists it as a
greyed row that can't be picked, with the help line `Import failed: <reason>`
cut to 80 characters (`FailedMap::help`). An older build of that level's
`.map` on disk is not offered. The next import retries it.

## Tests

Unit tests sit beside the code (`campaign_list::tests`, `campaigns::tests`,
`campaign-cards`, `campaign_cards_tests`, `campaign_menu::tests`, `tags` `rgba_bitmap::tests`,
`vfs` `campaign_maps::tests`, `live_halo1::tests`). `campaigns::tests` checks
each extension through transcriptions of the game's readers and covers every
caller in the lookup table (`every_lookup_caller_finds_a_halo1_level`). The
disc tests are ignored and need `H2_DISC=disc/halo2.iso`:
`the_disc_s_mainmenu_takes_ten_cards`, `real_disc_lists_take_both_campaigns`,
`picker_tiles_match_the_pngs_and_halo2_works_without_halo1_art`.

## What's left

| Item | State | Where |
|---|---|---|
| Picker flow and checkpoint isolation in a game run | tests only | `campaign_menu`, `campaigns::legacy_checkpoint` |
| Cache-slot copier and header checks accept a converted map served this way | S: only a run shows it | `vfs::LevelMapBackend` |
| Mainmenu with its index tail cleared and one more tag-memory page | S: converted maps already pass; pictures need a run | `campaign_cards::add_cards` |
| Lobby level select (`0x2b136d`, co-op) keeps the last picked campaign's list until Halo 2 is picked or the menu reloads | open: the lobby has no picker | `campaign_menu` |
| A campaign's last level (no next id) returns to the menu as `0x163610` returns 0 | unchecked in a run | `0x163610` |
| Whether the free slots' own pictures are blank or images | unchecked; Halo 1 doesn't use them | `campaign_cards` |
| Campaign record names (campaign 1 has none on the disc) | we fill ours; nothing known reads them | `campaign_list` |
