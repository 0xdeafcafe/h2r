# More than one campaign in the menus

Status: **Built.** Level lists, level select and progress are confirmed in a
game run. The picker flow and checkpoint isolation are covered by tests and
not yet run in the game.
Code: `crates/extensions/game-core/src/{campaigns,campaign_menu,campaign_cards,campaign_info,hires}.rs`, `crates/formats/content/src/campaign_list.rs`.
Feature: `campaigns` (with it off, or with no installed Halo 1 mission, Campaign takes the retail path and installs no hook or artwork rewrite).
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

### The data (V)

Three lists in the globals tag (`matg`) of `mainmenu.map`, each with free
slots (as the multiplayer list has 38 for downloaded maps,
[map-pack.md](../../formats/content/map-pack.md) 8.1):

| list | where | element | on the owner's disc |
|---|---|---|---|
| start levels | `+0x170`, element 0, block `+0` | `0x108`: `+0` campaign id, `+4` map id, `+8` scenario path (`0x100`) | 20 slots: 15 of campaign 1, 5 free |
| level-select campaigns | `+0x178`, element 0, block `+0` | `0xb44`: `+0` campaign id, `+4` nine names (32 UTF-16 units), `+0x244` nine descriptions (128 units) | 4 slots: campaign 1 (no name), 3 free |
| level-select levels | `+0x178`, element 0, block `+8` | `0xb50`: `+0` campaign id, `+4` map id, `+8` picture (`bitm` reference), `+0x10` nine names, `+0x250` nine descriptions | 20 slots: 15 used, 5 free, each free slot with a picture of its own |

A free slot has campaign id and map id `-1`. Block `+0x10` of the `+0x178`
element is the multiplayer list. Campaign 1's map ids are `100 * chapter + n`
(`0x1`-`0x325`) and don't follow play order everywhere.

### The code (E)

| Address | What |
|---|---|
| `0x19c190` | refreshes the UI level lists (through the function table at `0x43ca94`): `patch.lvl` (`0x19c120`), `0x19c6d0([0x4ee4e8], 1)`, then the multiplayer list `0x19c7e0([0x4ee4e4])` |
| `0x19c6d0` | stdcall `(array, campaign)`: gathers the map ids whose campaign id matches into a **20-dword stack buffer with no bound**, sorts them (`0x13de30`), clears the data array (`0x16b7a0`) and adds one element a map id (`0x16b840`) |
| `0x19c670` | returns the campaign data array `[0x4ee4e8]` |
| `0x2c4ea0` | level select constructor (screen 11): **writes `0x54e7c0 = 1`**, takes the highest progress over the signed-in profiles (`0x190565`), adds each map id of `0x4ee4e8` in order and stops after the first above that progress. Each row's record comes from **`0x19c1f0(map id)`, which matches the map id alone**; its picture through `0x23625d`. With the lobby's second argument set, ids below `0x69` are skipped and progress is at least `0x68` |
| `0x2b130a` / `0x2b136d` | the main menu's / the lobby's level-select loader (constructor flag 0 / 1); opened at `0x2b16d4` (via `0x149f49`) / `0x2bb923` |
| `0x23643f` | the menu's campaign start: `0x19c270(0x54e7c0, 0x54e7c4)`, the scenario path copied into the options (`+0x1c`), ids into `+0x14`, `+0x18` ([level-boot.md](../../apps/app/level-boot.md)) |
| `0x19c270` | `(campaign, map)` to the start record: both ids compared |
| `0x19c320` | scenario path to the start record, by basename |
| `0x19c440` | `(campaign, map)` to the next level: smallest map id above it in the same campaign |
| `0x19c4e0` | a campaign's largest map id |
| `0x163610` | after a win, the next level's path from the options' campaign and map ids |
| `0x199a92` | Continue: **writes `0x54e7c0 = 1`**, map = the profile's last level (at least `0x69`) |

Looking a level up, starting it and finding its successor are keyed by campaign id, so a second campaign
id works there as data alone. Three things assume campaign 1 and need code:
the list build asks for campaign 1 only, every writer of the selection
writes 1, and the level select finds a record by map id alone, so **map ids
must be unique across campaigns**. Limits: at most 20 levels a campaign
(`0x19c6d0`'s buffer), map ids at least `0x69` for the lobby's level select.
Nothing validates the records (no version, no CRC, unlike `patch.lvl`).

## 2. How progress is kept (E)

Local player slots are 4 x `0xc70` at `0x54e8e0`; `+0` bit 4 is signed in and
`+0x18` the profile's `0x1e0`-byte block, which is what is saved (`0x2153dd`
through `0x2173d0`, [xapi.md](../../platform/xapi/xapi.md)). Setters change a
copy and hand it to `0x18fcc4`, which in a game marks the slot dirty
(`0x18fb34`, flag `0x40`) and otherwise saves at once (`0x18fd20`).

| Field | What | Written by |
|---|---|---|
| `+0xec`, 4 dwords | highest map id **finished**, per difficulty (0 easy .. 3 legendary) | `0x19043f` (stdcall `(slot, difficulty)`, map id in ESI), only raising it; called per slot by `0x1388e0` when a campaign game is won |
| `+0x5c` | last level **started**, a map id | `0x19040d` (map id in EAX): every signed-in slot, and `0x510840` for no profile; called at launch (`0x18f0a0`) and by the level select's confirm (`0x2c5143`) |

`0x190565` answers the highest `+0xec` over all difficulties and signed-in
profiles (`-1` none); `0x1a06f0` the same for one profile, counting only ids
with a level-select record. **No campaign id is stored anywhere**: progress
is a bare map id compared with `>`, so a second campaign's levels (ids above
Halo 2's) would open every Halo 2 level once one is finished. Per-campaign
progress can't live in the profile.

## 3. Where a campaign level's map comes from (E)

`0x214db0` turns a scenario path into the file the cache loader opens: a path
starting `t:\` or `w:\` becomes `<path>.map`; anything else becomes
**`d:\maps\<basename>.map`**. A level's map file is named by the basename of
its record's path.

`h2 import halo1` and the automatic import put each level in the tag store
([campaign.md](../../tools/h1/campaign/campaign.md) §10). `vfs::LevelMapBackend`
serves it as `maps\<name>.map`, using the disc's `mainmenu.map` metadata
resized to the selected level's length. Records keep
`scenarios\solo\<map>\<map>`; the game copies the map into a campaign cache slot.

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
```

`campaign_list::HALO1` is Halo 1's ten levels (a10, a30, a50, b30, b40, c10,
c20, c40, d20, d40), with descriptions written for this project.
`campaign_list::FIXTURE` is a test campaign of three retail Halo 2 levels,
listed after Halo 2 (`order = 90`).

A campaign is listed when its manifest parses, its key matches the folder and
at least one level is available. Halo 1 needs a verified store entry; other
campaigns use disc maps. `campaigns::boot_state` reads the Halo 2 disc only
after the Halo 1 manifest passes. A failed level leaves the imported ones
available, and the log gives the missing count. The picker reads this list,
not the import stamp.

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
| import | `h2 import halo1` renders each level's card at 880x828 (`h2 h1 cards`, [level-cards.md](../../tools/h1/level-cards.md)) into `<data>/campaigns/halo1/cards/<level>.png` |
| boot | `campaign_cards::read_cards` reads the cards of the listed levels and hands them to the rewrite (`workspace::kits::Cards`) |
| first VFS serve of `maps\mainmenu.map` | the `campaign-cards` kit of the `halo1` package (`content/halo1/`) adds one `bitm` per card (`campaign_cards::add_cards`) inside `workspace::PackageRewrite`, before the set's other mainmenu items. A mainmenu that holds every card's tag is served as it is. The result is cached in `<data>/packages/cache` under `workspace::kits::cards_key` |

The rewrite:

- decomposes the disc's map with every tag where it was (`TagSet::from_map`)
  and gives the index room for more tags;
- scales each card to cover 220x207 (centred, overflow cropped, bilinear);
- shapes each card like `campaign0` (`tags::rgba_bitmap`): header and image
  record copied, its own pixels as a new raw resource and datum, cache handles
  `-1`, named `ui\code_global_bitmaps\<key>_<level>`;
- grows tag memory one page (`0x1d3000` to `0x1d4000`), past the builder's
  main-menu bound, which is only the largest retail main menu (the arena holds
  a campaign map's `0xc24000`), so the bound is lifted for this rebuild;
- rebuilds the map with a fresh checksum (its one reader is the cache copy's
  compare at `0x214618`, which passes) and puts the datums in `State::cards`.

Retail tags keep their bytes and addresses. On the owner's disc the map stays
under the rewrite's 64 MiB limit
(`campaign_cards_tests::the_disc_s_mainmenu_takes_ten_cards`); if the rewrite
fails, mainmenu is served as it is and levels keep their pictures.
`campaigns::extend_with_cards` gives a level with a card that picture, ahead
of its `picture` level's.

**The frame is in the pixels (V).** Halo 2's level pictures show a pale
border with the bottom-right corner cut off. The screen draws none of it: the
picture widget is one plain bitmap block (`[177 39 -30 259]`,
`h2 ui mainmenu load_level`) and every used picture (`campaign0` to
`campaign14`) carries the frame, with the same alpha (834 opaque border
pixels, 136 clear pixels past the cut, the picture at alpha 191); the free
slots' five are fully clear.

`campaign_cards::framed` takes `campaign0`'s
pixels from the disc's mainmenu at rewrite time (`Template::rgba`) and keeps
the template's where it is opaque, clears where clear, and puts the card's
colour at the template's alpha elsewhere. Nothing of the frame is in the
repository. A template with no frame (`has_frame`) leaves the cards plain and
the log says so.

**Draw size and the 4x substitute.** The level select draws the widget at
220x207 on a 640x480 canvas scaled by `min(w/640, h/480)` (about 660x621 px at
1440p). The guest side stays 220x207.

- `campaign_cards::register_large` keeps each card at 880x828 (covered to 4x,
  the template's frame repeated 4x4 so the cut and border line up at every
  fourth pixel) in `game::hires`, keyed by the card's datum in mainmenu (image 0).
- The native overlay takes the substitute instead of the decode for that
  datum (`game_render::hud_overlay`, only for the loaded map `mainmenu`).
- The rewrite calls `register_large` (`kits::Cards::register_large`) with the
  disc's mainmenu and the datum table whether the map was built, read from
  the cache or held the cards already.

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

| Point | Kind | What |
|---|---|---|
| `CAMPAIGN_LEVEL_LIST` `0x19c6d0` | before | the lists; the campaign argument becomes the picked campaign (1 until the picker says otherwise) |
| `LEVEL_SELECT_NEW` `0x2c4ea0` | before, after | the lists; after, `0x54e7c0` is the picked campaign instead of the constructor's 1 |
| `PROGRESS_MAX` `0x190565` | after | while the level select is built for one of our campaigns: our progress for the signed-in profiles (`-1`: first level only) |
| `CAMPAIGN_START` `0x23643f` | before | the lists; `0x54e7c0` becomes the campaign the selected map id belongs to |
| `NEXT_LEVEL` `0x19c440` | before | the lists (in the level's own globals); the campaign argument becomes the map's campaign (`0x24a9e9` passes 1) |
| `CAMPAIGN_LEVEL_LOOKUP` `0x19c270` | before | the lists; the campaign argument becomes the map's (`State::lookup_campaign`) |
| `PROGRESS_RAISE` `0x19043f` | before | a map id of ours is kept in our progress for that slot's profile and the original skipped, so the profile keeps Halo 2's progress only |
| `LAST_LEVEL_SET` `0x19040d` | before | for an imported map, skips the Halo 2 profile write and records map, basename and difficulty at launch (return to `0x18f0b7`); backing out of difficulty keeps the previous launch |
| `SCREEN_REQUEST` `0x149f49` | before | the main menu's request for Campaign Options (return to `0x2308d1`, loader `0x230616`) opens the picker on the shared menu stack |
| `CAMPAIGN_OPTION_ITEM_COUNT` `0x2b160c` | after | caps the item widgets Campaign Options links at the three its constructor builds |

### The lookups by `(campaign, map)`

Every 1.0 caller of `0x19c270` and `0x19c440` (found by scanning the XBE):

| Call | Campaign passed | Map |
|---|---|---|
| `0x2c5118` (level select, a press) | **1** | the pressed level's |
| `0x199ab7`, `0x199ac5` (Continue) | **1** (`0x54e7c0` set to 1) | the profile's progress |
| `0x148d6d` | `0x54e7c0` | `0x54e7c4` |
| `0x18e9ec`, `0x18e9da` (game won) | the game options' | the next level |
| `0x163664`, `0x163658` (`0x163610`) | the level's own | its next |
| `0x19c98a` (`0x19c960`) | its caller's | its caller's |
| `0x24a9e9` (`0x19c440`) | **1** | `[ebp+0x68]` |

The callers passing 1 find no record for one of our levels (a press once
faulted at `0x2c5125` on the null record). Map ids are unique across
campaigns, so both lookups are hooked at entry and the campaign becomes the
one that owns the map; a retail map asked under one of ours goes back to 1.
The multiplayer lookup `0x19c5f0` takes a map id alone and reads the
multiplayer list, which campaign ids never reach.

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
([agent-api.md](../agent/agent-api.md)).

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

**Independent saves.** Halo 2's native Resume reads the profile's checkpoint
flag (`0x1904cb`), loads and validates the header (`0x2b170f`), then starts
with its saved map and difficulty and sets the restore flag (`0x2b17c3`). For
an imported campaign the read and write helpers (`0x2174b0`, `0x217520`)
queue a sibling file in the same profile container named
`cp-<first 32 hex digits of SHA-256(campaign key)>.bin`
(`campaigns::legacy_checkpoint`). The accepted save path (`0x19048c`) records
checkpoint presence for that profile and game, and beginning a level clears
the previous marker unless restoring. Retail's profile and `auxilary.bin`
keep their meanings.

**Migration.** On entering Campaign Options the feature reads a signed-in
profile's retail checkpoint file (the local U: directory `0x216800` resolves;
saved options at header `+0x130`, `0x124520`). A converted mission found there
is copied into the game's scoped file and its progress recovered before Resume
is offered. The original stays, newer scoped saves win, and `0x2b178e` rejects
a foreign campaign header that arrived through an unmigrated slot. Recovery
covers the local hard disk; other profile devices use the per-game filename routing.

### A map whose import failed

`live_halo1::installed` reads the import stamp's `done` map
(`h1_import::Stamp`) and returns each failed job in `Found::failed`
(`FailedMap`: job key and the converter's reason). The picker lists it as a
greyed row that can't be picked, with the help line `Import failed: <reason>`
cut to 80 characters (`FailedMap::help`). An older build of that level's
`.map` on disk is not offered. The next import retries it.

## Tests

Unit tests sit beside the code (`campaign_list::tests`, `campaigns::tests`,
`campaign_cards_tests`, `campaign_menu::tests`, `tags` `rgba_bitmap::tests`,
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
