# Multiplayer map selection

Status: Built. The category dialog, the separate mod slots, Custom Maps, the live refresh, the pane's list of modes and a map's page of variants are in the code; the game checks under "Game verification" are open.
Code: `crates/extensions/game-core/src/map_select.rs` (`map_select::MapSelect`, `Catalogue`, `page`), `crates/extensions/game-core/src/map_select/watch.rs` (the maps folder watcher), `crates/extensions/game-core/src/map_select/agent_api.rs` (`maps.list`, `maps.rescan`), `crates/extensions/game-core/src/map_modes.rs` (the modes each map and map variant supports). Tests: `crates/extensions/game-core/src/map_select/tests.rs`, `crates/extensions/game-core/src/map_select/watch.rs`, `crates/extensions/game-core/src/new_maps/tests.rs` (`a_studio_map_is_marked_custom_and_lists_under_custom_maps`), `crates/extensions/game-core/src/map_modes/tests.rs`.
Switch: none.

Game Setup's **Change Map** uses the game's Select Map dialog to show
categories (Halo: CE, Halo 2, Halo 3, Mods, Custom Maps; a category with no
maps is left out). Choose a category with **A**, then choose a map. **B** or
**Back** in a map list returns to the categories with the opened category
focused. From the categories, **B** or **Back** closes the picker.
**A** on a map applies the selection and dismisses the picker; on a map
with saved map variants it opens [the map's page](#a-map-with-variants).

```text
Select Map            Halo 2                 Lockout
  Halo: CE    (A) ->    Lockout     (A) ->     Lockout
  Halo 2                Midship                Castle Keep
  Halo 3                Ascension              Lockout Towers
  Mods
  Custom Maps
        (B) <-                (B) <-
```

| Category | Maps | Order |
|---|---|---|
| Halo: CE | The tag store's official Halo 1 multiplayer levels: the Xbox disc's and Halo PC's six ([asset-store.md](../../games/h1/asset-store.md), "Sources and dedup") | Name, then list ID |
| Halo 2 | Maps from the Halo 2 disc, then the Multiplayer Map Pack's (installed by `h2 import-mappack`; `map_select::is_map_pack` tells them apart for the Live browser's own Map Pack filter) | The game's order |
| Halo 3 | The tag store's Halo 3 multiplayer levels (`h2 import halo3`) | Name, then list ID |
| Mods | Community packages, downloads and imports, including mods based on disc and Map Pack maps | Name, then list ID |
| Custom Maps | Maps made in Studio on this machine (`[package] tool = "studio"`), and the tag store's community Halo 1 levels (imported from community Custom Edition maps) ([the rule](#custom-maps)) | Name, then list ID |

A store level's category is its game's (`map_select::Category::of_game`): `category_of` asks `sandbox::level_paths` for the level behind the offer's path (`halo3/zanzibar`) and takes the game from that. A game the store holds needs its row in `of_game`.

A store level's map file is its game and stem (`halo3_zanzibar`, `halo1_beavercreek`; a campaign level's too, `halo1_a30`), so it is listed beside a Halo 2 map of the same name. The lobby, saves, films and the Live lists see that name ([asset-store.md](../../games/h1/asset-store.md#map-names)).

Its row reads the name its entry holds, its pane the description, and its picture is the level's (`new_maps::store_packages`; Halo 3's come from the disc: [level-info.md](../../games/h3/level-info.md); Halo 1's name and description are `ui.map`'s, written by `h2 import halo1` from the Xbox disc, `h1_import::import::menu_cards`, and its picture is its rendered card, [level-cards.md](../../games/h1/level-cards.md)). A Halo 2 or Map Pack map reads its slot's own name, description and picture. A level with none is listed by its stem. Its team counts per game type are the converted scenario's.

The pregame picker opens the catalogue even with a single category. A full
Mods category can show an overflow notice even when no mod fits.

GAME MENU's **Game Setup** offers the same categories and maps to the
party leader during a game, as a list of ours and the kit's value
picker, since the Select Map dialog's list is only filled in the main
menu ([settings-menu.md](../../formats/settings/settings-menu.md#game-setup-from-the-pause-menu),
`pause_change_map`).

**By lobby mode** (the mode is `lobby_start::Mode`,
[forge-firefight-ui.md](../forge/forge-firefight-ui.md#the-lobbies)): Multiplayer,
Forge and Firefight lobbies, and a Custom Games lobby on a Firefight or
Siege variant, all open the categories above. There is no Firefight
category and no separate list of Firefight maps. Incursion generates its
own level. Game Setup omits Change Map and Map Variant for that script.
`lobby_mode::map_locked` also blocks a pick if the host selects Incursion
while the map list is open.

## One list, with the modes each map supports

A map row reads the map's name and nothing else. The pane lists what the
focused map supports under its description, in the description's own
text block and style:

```text
Lockout                  | <the map's description>
Midship                  |
Ascension                | Supports
                         | Firefight
                         | Siege on Castle Keep
```

| Pane line | When |
|---|---|
| `No Firefight kit or AI ground`, `No Siege sites or flag stand` | first, when the lobby plays that mode and the row does not |
| `Supports` | the row supports a mode |
| `Firefight`, `Siege` | the map itself plays the mode |
| `Siege on Castle Keep` | only a variant of the map plays it |
| `Siege on Castle Keep and 2 more` | several variants do; the first by name is named |

A map that supports neither mode has no list. The text is
`map_modes::View::pane`.

The support comes from data, one function a mode
(`crates/extensions/game-core/src/map_modes.rs`):

| Mode | A map supports it when | A variant supports it when |
|---|---|---|
| Firefight | it is a kit package (`Firefight · <map>`), an installed kit package names it, or the game builds a kit for it (`lobby_start::BUILTIN_KIT_MAPS`); with a wave set made for one map, only that map (`map_modes::firefight_support`) | its document has AI ground (`forge::files::variants::Listed::ground`) and the wave set takes the map |
| Siege | its census has a `siege_site`, a territory, a `siege_goal` or the defending team's flag stand (`rules::gate::siege_objectives`, through `rules_gate::siege_supports` over the map file, [told off the game thread](#siege-told-off-the-game-thread)) | the census of the map with the variant's edits has one (`rules::gate::siege_supports_variant`) |

### Siege, told off the game thread

A Siege answer needs a census: the map file read through the VFS and
parsed (`rules_gate::Sources::census`). Select Map's constructor
(`Selection::begin_picker`) runs on the game thread, so it reads only
answers told before and never runs a census
(`crates/extensions/game-core/src/rules_gate/siege.rs`):

| Step | Where |
|---|---|
| the picker asks about each map and variant (`siege_supports`, `siege_supports_variant`) | game thread: a lookup; a map not told yet is queued and is not Siege for this open |
| the census of each queued map, once its map reads without waiting (`Sources::ready`) | the `siege-census` thread, at background QoS, a VFS background reader |
| the listed maps are queued when the catalogue is read (`prepare_sources`, `Selection::set`) and when the gate's sources are installed (`rules_gate::install`) | the caller: queueing only |

Every multiplayer Select Map entry point builds its list there, the
Xbox Live menu's Custom Game press included (it runs the retail press,
whose lobby opens the same list). No census runs until its map is
ready: `Sources::ready` asks the VFS without waiting (a `try_lock`;
held by another thread is "not now") whether the map reads without a
level resolve (`Vfs::resolves_on_use` as a background reader), and if
not asks for it (`Vfs::prepare`): the VFS level worker builds, opens and
checks it ([asset-store.md](../../games/h1/asset-store.md#resolved-ahead))
while the map stays at the head of the queue, looked at every 250 ms
(`NOT_READY`; after 20 s, `HEAD`, the next map is asked for). A census
never waits on a level resolve, on any thread
(`vfs::level_map::as_background_reader`): a level that went out of ready
between the look and the read is queued again, not answered.


An answer, a census that could not tell included, is kept by list id,
path and saved variant (file and document id), under the sandbox in
force and the tag store's revisions (`siege::Stamp`, `Sources::store_stamp`).
The worker reads that stamp every second: when it moves, every kept
answer is told again, and until then those maps read as not Siege. A new
catalogue drops the answers of the maps it no longer lists and keeps the
rest. Tests: `begin_picker_never_runs_a_census_on_the_calling_thread`,
`a_census_runs_only_once_its_map_is_ready`.

**A row supports the union** of what the map does and what its variants
do (`View::support`; `View::own` is the map's alone). The filter, the
order, the refusal and the auto-pick below all read the union.

A kit package is a map's Firefight variant (`[package] mode`,
[maps.md](../../formats/content/maps.md), "Mode variants"), listed as
`Firefight · <map>`. It is found by its base map's name
(`lobby_start::kit_base`, `same_map`) and listed under its original map,
not beside it, unless no original map is installed. In a Firefight lobby the original map's row
puts the package's list ID on the lobby, so the lobby's map carries the
kit.

When the lobby plays Firefight (the Firefight mode, or a Firefight
variant) or Siege (the Siege variant), the picker lists the maps that
play it first, each group in its category's order. The others stay
listed by name, and their pane says what they lack. A on one is refused
and the lobby's status line says why
(`lobby_tabs::Reason::MapNoFirefight`, `MapNoSiege`). Siege's variant
keeps every map in the picker; other rules scripts still hide the maps
that lack their labels (`rules::gate::map_filter`).

**Auto-pick.** When the lobby's game type becomes Firefight or Siege and
its map does not support it, the lobby moves to the map last used with
that game type in the session, else the first map the picker lists
(`map_modes::pick`, the tick hook in `map_select`). A supported map is
noted as the last used. Nothing moves once the game is starting.

### A map with variants

A map's saved map variants ([forge-map-variants.md](../forge/forge-map-variants.md))
list under it. Only variants that pass the store's checks are listed
(`lobby_mode::usable_variants`; while the map is still being hashed for
them, the pane says so and the next open has them), by name, 15 at most
(`map_modes::PAGE_VARIANTS`).

| A on a map row | Result |
|---|---|
| The lobby's mode is not in the row's union | refused, with the reason |
| The map has no variants | picked |
| The map has variants | its page opens (`map_select::opens_page`, `Mode::Variants`) |

| Page row | Reads | Pane | A |
|---|---|---|---|
| First | the map's name | what the map supports itself | plays the map with no variant (`map_variant::clear`) |
| Each variant | the variant's name | what the variant supports | makes it the lobby's map variant (`lobby_mode::choose_in_lobby`) |

Both set the lobby's map and dismiss the picker. A row that does not
play the lobby's mode is refused with the reason. **B** or **Back**
returns to the category's maps with the map focused. In a Siege lobby,
Lockout with the Siege variant Castle Keep lists with the Siege maps;
A on it opens the page, where Lockout itself is refused and Castle Keep
is picked.

Game Setup's **Map Variant...** row
([forge-map-variants.md](../forge/forge-map-variants.md#the-lobby)) still changes
the variant of the lobby's map without a visit to Change Map. A pack
member and a row of the pause menu's picker pick the map directly.

The picker's design is three steps of screens (`h2 studio ui.render`):

| Screen | Step | Rows from |
|---|---|---|
| `map.picker.groups` | the groups Change Map opens on | `map_modes::sample_groups` |
| `map.picker.slayer`, `map.picker.firefight`, `map.picker.siege` | a group's maps (Halo 2, the title), for a lobby playing that game | `map_modes::sample` |
| `map.picker.variants` | a map's page | `map_modes::sample_page` |

## Separate slots for mods

The category follows the slot's load path. The DVD's
`D:\maps\<name>.map` has its original Halo 2 slot. Map Pack maps keep their
imported `T:\$c\<offer>\<name>.map` slots. Each mod uses a separate content
offer, a separate list ID, and a free multiplayer slot. A mod based on
Lockout is listed by its own name under **Mod Downloader** while **Lockout** remains
under **Halo 2**. The same rule applies to mods based on Map Pack maps.

A fully installed Live pack appears as a folder under **Mod Downloader**. The
folder lists its base maps. Pick one to play that member and use the
pack for later map choices. In **Halo 2** (disc and Map Pack maps), a covered
base shows its name followed by the pack name. Its row selects the
member's exact offer. Uncovered maps
keep their original slots. Choose **Mod Downloader** → **Use original maps**
to clear the pack for subsequent selections. A member can still be
played individually when only part of its pack is installed.

`crates/extensions/game-core/src/map_select/packs.rs` keeps the pack IDs,
base names and member content IDs in `<data>/live-mod-packs.json` so
folders work offline. In the pause menu the value picker expands each pack in place
and labels each member with its pack and map name. Each content rescan matches them to the offers'
package markers. Only packs whose members all have usable slots become
folders. The active selection lasts for the game session.

### The slot list

Retail's list has 50 slots: the Halo 2 disc uses 12, leaving 38 free, and
the nine-map Map Pack takes 9 of them. The list is grown to fit what is
installed. The install (`new_maps::install`) counts the offers (library
packages, the store's multiplayer levels, other installed content), and the
list becomes the retail 50 plus one slot each, rounded up to a multiple of
32, at most 512 slots (`content::map_list::grown_len`, `MAX_SLOTS`).

The install knows the length (`new_maps::list_slots`) before the game's files are
served, and the one rewrite of the game's maps (`PackageRewrite`,
`KitInputs::map_slots`) serves `mainmenu.map` with the block of slots at
globals `+0x178`, element 0, `+0x10` grown to it
(`campaign_cards::rewrite_mainmenu`, `campaign_cards::map_list::grow`): the
retail slots are kept as they are, and each new one is free (map id `-1`) with
a picture of its own, a new `bitm` shaped like the level pictures'
template (the content scan copies a record's preview into its slot's own
picture, so a slot cannot share one).

The rewrite runs for the list alone
when no campaign adds cards, and its cache key holds the length, so a map
built for another length is built again. A list of 50 or fewer offers is
served as the disc's.

The ceiling is 512 slots. Each slot costs `0xc64` bytes of the map's tag
memory and about 3.4 KiB with its picture's tag, so the ceiling is 1.7 MiB
of the 8 MiB the arena has grown past retail's (`map::arena::GROWTH`); the
pictures' pixels (`0x2d480` bytes a slot) are in the map file, not in tag
memory. The Select Map dialog's string ids, the list's own array and the
readers' bounds (`mod_slots::MAX_SLOTS`, `ui_levels::MAX_LEVELS`) are sized to
it.

Retail's code reads the list by its count. The two places that hold 50
are replaced by the always-on `map-list-slots` feature
(`crates/extensions/game-core/src/list_slots.rs`):

| Retail | Holds | Replacement |
|---|---|---|
| `0x19bcd0` (`MP_LEVEL_LISTS_INIT`), the init that builds the arrays at start | the multiplayer array `[0x4ee4e4]` at `0x32` elements (`mov ebx, 0x32`, `0x19bd31`; `push 0x1e4`, `0x19bd0e`) | both arrays built in the feature's memory, the multiplayer one for 512 elements, with no allocator in the header (the dispose, `0x19bd50`, then frees nothing) |
| `0x19c7e0` (`MP_LEVEL_BUILD`), the array's build | two unbounded stack buffers, 46 dwords for the sorted ids and 50 for the locked ones | the same array from the same slots: the used ids by sort order (`+0xc4c`), the lock byte `+2` set from bit 0 of `+0xc50` |

Everything else that reads the list goes by its count or by map id:
`0x19c5f0` (the slot of a map id, called from 22 places), `0x19c580` (the
lowest id), `0x19be00` (the content scan's fill), `0x19a6f2` (the lobby's map
setter, through `0x19c970`), `0x2afd70` (a slot's name) and the Select Map
constructor `0x2c9928` (its list is sized from the array's high-water mark;
its 14 item widgets are rows on screen, not a bound). Ties in the sort order
are kept in slot order; retail's `qsort` (`0x321460`) leaves them in no set
order.

When the list fills, the category shows
`Mods (N mods not shown, list full)`. Overflow packages remain installed
and can appear when a slot becomes available.

Installed mods appear in their own slots when space allows. See [generated offers](../../formats/content/maps-new-maps.md#package-offers) for slot
allocation, IDs and load paths.

## Custom Maps

A map package is in **Custom Maps** when its manifest says Studio made it:
`[package] tool = "studio"` ([maps.md §1](../../formats/content/maps.md#1-one-idea-a-map-is-a-base-plus-layers)).
Every other content map stays where its path puts it: Mods, or Halo: CE
for a converted `h1_` map.

| Who writes the package | `tool` | Category |
|---|---|---|
| File > New scenario and block-out builds (`starter_map::write`) | `studio` | Custom Maps |
| An opened map package saved again in Studio (`Session::rewrite_package`) | kept from the package | as before |
| A Live download (`live_hle::maps`) | dropped | Mods |
| `h2 live maps import`, mod packs, content-package `map` items, test maps | none | Mods |

The install copies the flag into the offer's marker
(`new_maps::Marker::custom`), so the list reads it per offer without the
package (`new_maps::is_custom`, `map_select::Map::custom`). The path alone
never says Custom Maps (`category_of`). A Live host advertises a custom
map as a mod: the browser has no Custom Maps category.

A tag store level (Halo 1 or Halo 3) is in Custom Maps when it was imported from a
community Custom Edition map: its entry's `source` is `ce`
(`h1_store::SourceKind::official` is false). The install marks its offer
(`new_maps::Marker::community`, from `sandbox::StoreLevel::community`), and
`map_select::Map::community` moves it from its game's category to Custom Maps.

| Store level `source` | What | Category |
|---|---|---|
| `disc` | the Xbox disc's levels | Halo: CE |
| `pc` | Halo PC's six: dangercanyon, deathisland, gephyrophobia, icefields, infinity, timberland | Halo: CE |
| `ce` | any other Custom Edition map (Yoyorast Island V2) | Custom Maps |

**Live, without a restart.**

```text
Studio writes <data>/maps/<dir>/ ──> watcher sees the manifest change (1 s poll, settled one poll)
         │                                    │
         └─ paired: maps.rescan at once ──────┤
                                              v
                    new_maps::install ─> catalogue read again ─> VFS map packages reloaded
                                              v
              next main-menu tick: obsolete slots released, content scan, array rebuilt
```

| Change | When the game shows it |
|---|---|
| New Custom Map, removed one, renamed one | the next time Select Map opens (the picker snapshots the catalogue when it opens; an open list keeps its rows until it is opened again) |
| A map's contents edited and saved | its next load. The new bytes are a new `MapId`, so a new list ID: pick it again in Select Map, or `maps.load` its new `map_id` |
| The loaded map edited live (block-out instances, `edit.*`) | at once, as before ([realtime-edits.md](../../apps/studio/realtime-edits.md)); the package written afterwards follows the row above |

The watcher (`map_select::watch_packages`, started by the boot) polls
`<data>/maps` once a second (`watch::PERIOD`): each package directory
with its `manifest.toml`'s length and change time. It refreshes when the
folder differs from what the list was last read from and held still for
one poll (`watch::Watch::poll`). `maps.rescan` does the same at once;
Studio calls it on the paired game after each map it writes
(`play::send_maps_rescan`). Both go through
`map_select::publish_packages`.

## The map list over the agent API

The multiplayer map list by category, as the next Select Map lists it.
Host methods registered by
`crates/extensions/game-core/src/map_select/agent_api.rs`
(`map_select::install_agent`, from the boot).

| Method | Access | Params and result |
|---|---|---|
| `maps.list` | read | `{}` → `{generation, categories: [{category, label, maps: [{id, name, map, path, map_id}]}]}`. Categories in the screen's order, empty ones left out: `halo1`, `halo2` (disc and Map Pack), `halo3`, `mods`, `custom` (Custom Maps: Studio's maps and community Halo 1 levels). `map_id` is the package's full hash (`maps.load`'s) for a package, `null` for a disc or Map Pack map. `generation` goes up with each refresh. UNAVAILABLE before the boot read the list |
| `maps.rescan` | act | `{}` → as `maps.list`, after `<data>/maps` is read again: the offers installed again, the list refreshed, the VFS's map packages reloaded (`map_select::publish_packages`). The watcher does the same within two seconds of a write; this is for a caller that just wrote (Studio). UNAVAILABLE before the boot prepared the list and the VFS |

Check a map Studio made: `h2 studio maps.custom` names it with its
`map_id`; `h2 agent maps.rescan` (or `maps.list` a second or two later)
lists that `map_id` under `custom`.

```sh
h2 studio map.new '{"name":"Yard"}'     # custom: true, map_id
h2 agent maps.list | jq '.categories[] | select(.category == "custom")'
```

## Names, descriptions and pictures

The generated record contains the package's names and descriptions
from its manifest. The preview is the package image when available, the
base map's image otherwise, or a generated card when neither can be
read. For a Map Pack base, the fallback comes from the installed base
map's `patch.lvl` preview.

The game applies the record to a free slot and uploads the preview to
that slot's bitmap. Select Map, Game Setup and the lobby use the same
slot, so all three show the chosen mod's picture. The retail slot
retains its own name, description and bitmap. See
[Map Pack §8.1](../../formats/content/map-pack-playing.md#81-where-10-reads-patchlvl) and
[map packages §4](../../formats/content/maps.md#4-new-maps-and-the-map-pack).

## Changes during a session

A Live download or removal, a map written under `<data>/maps`
([Custom Maps](#custom-maps)) or `maps.rescan` updates the generated offers. The next
main-menu tick releases obsolete generated slots and runs the game's
content scan and multiplayer array builder. The refresh runs after the
agent and skulls wrappers and before co-op lobby setup. A joining console
can then use the offered map without opening Change Map. An install that exceeds
the budget stays on disk and counts toward the overflow notice.

`map_select::Catalogue` reads the disc slots and the offered records.
The live dialog uses the game's widgets over that catalogue, and the
offline `map_select::page` models category selection and back navigation.

## How it's built

Both steps are the retail Select Map dialog (screen `0xce`, loader
`0x2bb2db`, list handler at screen `+0x614`, vtable `0x45d618`). Each
instance lists an array of ours, and the row texts and presses are hooked
for those instances only (`map_select::MapSelect`, feature `map-select`).

- **Opening.** The multiplayer Select Map constructor snapshots the catalogue
  and the selected variant on entry from any lobby. An explicit child or Back
  request reuses the snapshot and chooses its category or pack.

- **The list's array** (`MP_LEVEL_ARRAY`, `0x19c6a0`). The Select Map list's
  constructor (`0x2c9928`, handler in ESI) asks it for `[0x4ee4e4]` at
  `0x2c9980`, then copies every element into its own list (handler
  `+0x70`): the lock byte at `+2` (it skips a locked map unless the
  profiles' progress allows it, `0x2c99cc`) and the map id at `+4`, then
  the map's picture. Called from `0x2c9985`, it returns an
  array of ours instead (`write_list`: a data array in our memory with the
  retail array's shape, 8-byte elements, filled as `0x19c7e0` fills the
  retail one) and records the handler's mode:
  - **categories**: one element per category, the id of its first map
    the game's list holds, so the dialog shows that map's picture and
    description;
  - **maps**: the compatible maps in catalogue order, with the lock byte clear.
    The Mods list groups complete packs. When a pack is selected the
    Halo 2 and Map Pack rows resolve matching bases to member slots.
  - **pack**: the selected folder's installed member slots, ordered by base.
  - **variants**: one element a row of the map's page, each with the
    map's own id, so every row shows the map's picture. A row is told
    from its place in the list, not its id.

  Every element is a map id a used slot of the loaded list holds. The
  dialog finds a row's slot with `0x19c5f0` and reads through it without
  a null check (the focus search at `0x2c9aa5`, the row text at
  `0x2c9afc` and its name), as retail's own array (`0x19c7e0`) holds
  only ids its slots hold.

  Our catalogue comes from the disc and the
  packages on the host, the game's slots from its own content scan, so
  they can differ. Before each array is written the hook reads the
  slots' ids into the visit's catalogue (`Catalogue::with_game_list`),
  and the list, its row labels, presses and focus all go by them: a map
  row the game's list lacks is left out, and a category stands on its
  first map the list holds (none: no row). The console names what was
  left out (`map_select::left_out`):
  `map select: Categories: the game's list lacks 1 of the catalogue's
  rows, left out (beavercreek (0x1048dd34))`. Nothing is said when every
  row has a slot.
- **Row text** (`MAP_LIST_ROW_TEXT` `0x2c9ac4` notes which list is
  drawing; `MP_LEVEL_NAME` `0x2afd70` answers). The row text looks up the
  row's slot (`0x19c5f0`) and calls `0x2afd70(slot)` at `0x2c9afc` for its
  name (`slot + 0xc + 0x40 * language`, the current language's UTF-16
  name). For a list of ours, called from there, the answer is our UTF-16
  category label in category mode, the release name for a pack folder
  or the base name for a pack member. Other maps use the slot's own name.
  On a map's page the row's place (the item widget's row handle at
  `+0x70`, noted at `0x2c9ac4`) picks the name: the map's, then each
  variant's (`map_select::page_label`).
- **The pane** (`UI_LANGUAGE`, `0x11cae0`). The screen's focus handler
  (`0x2c9b7c`, screen in ECX) finds the focused row's slot (`0x19c5f0`),
  sets the picture, then asks for the language at `0x2c9be6` and gives
  its description block `slot + 0x24c + 0x100 * language`. Called from
  there (return `0x2c9beb`, the screen in EDI, the slot in EBP) for a
  list of ours with something to say, the hook writes the slot's
  description and the list of modes into our memory at an address a
  whole number of descriptions past the slot's first, and answers that
  number as the language (`map_select::pane_at`, `pane_language`). The
  handler then shows our text. Each kind of list has its own pane, as a
  list and the one it opened are up together during the change.
- **A category's press** (`MAP_LIST_ROW_CHOSEN`, `0x2c9b17`, in place of
  the retail press). It finds the row's id (handler `+0x70`, element `+4`)
  and its category, then arms a maps list for it. It pushes a second
  Select Map on the pressing screen's own window and slot. Window 3 has
  one active dialog and disposes of the categories when the maps take
  over. At push the maps screen inherits the Game Setup return before the
  window frees the folders. It records whether its opener was Game Setup
  or a folder, so another lobby mode cannot change its Back target.
- **A map with variants** is pressed the same way: its page is a third
  Select Map on the same window and slot. Back on it queues the
  category's maps with the map's id as the focus.
- **A page row's press** names the row by its place, refuses one that
  does not play the lobby's mode, sets or clears the lobby's map variant,
  then runs the retail press below.
- **B or Back on a category's maps** (`SCREEN_BACK_EVENT`) queues Select
  Map in categories mode with request bit 0 set. The push hook resolves
  the opened category's representative map ID to a row handle in the
  rebuilt list. The window applies the handle after setting up the new
  screen's widgets and closes the maps with the normal Back message. If
  the category is unavailable, the list uses its default focus.
  Back on the category list closes the picker. With the lobby Back
  feature it returns to Game Setup. See [Back navigation](ui-screens.md#back-navigation).
- **A map's press** runs retail. `0x2c9b17` calls `0x19a6f2` (map id in
  ESI, campaign `-1`), which stores the lobby's map at `0x51098c` and sets
  `0x510819`. Then it sends message 3 to its own screen
  (`0x22e957(3)` on `0x22eeee(handler)`), and the screen leaves.
  Each instance's destructor (`MAP_SCREEN_FREE`) drops its list metadata.
- **Message 3 stays inside its own screen.** `0x22eeee` walks the
  widget's parents (`+0x10`) to its root, the Select Map screen.
  `0x22e957` builds a kind-3 message (`0x22e65e`) and hands it to that
  root and its children (`+0x14` first child, `+0x18` next sibling).
  It is how the retail screen leaves. It never reaches Game Setup or the
  lobby: the lobby's side of a map change is all in `0x19a6f2`.
- **The retail list's own build**, for reference: `0x19c7e0(array)`
  (stdcall, `ret 4`) collects every used slot's id, sorts them by
  `+0xc4c` (`0x321460` with comparator `0x19c9a0`) and fills `[0x4ee4e4]`.
  The main-menu refresh calls it after the content scan.

## Game verification

Use [`ui.stack`](../agent/agent-api-host.md#ui-what-the-menus-show) for
game checks. Open Change Map with at least two categories. Record the
focused row, open that category, and check that the active mode is
`maps` with a `folders` parent. Press B and check that active mode is
`folders` with the same focused row. Press B again and check that the
picker is gone. Repeat with Back and with the lobby Back feature disabled.

On a map with a saved map variant, press A and check that the active
mode is `variants` with a `maps` parent and the map's name in `folder`.
Press B and check `maps` with the map's row focused. Pick a variant and
check the lobby's panel names it under the map.

With an existing data directory,
confirm retail Lockout and a Map Pack base load from their original
categories. Pick a mod with an image and check Select Map, Game Setup
and the lobby. Check a second mod without an image for the base preview.
Download a mod while in the menu and verify it appears without a
restart. With the game running, build a map in Studio (`map.new`) and
check `maps.list` names it under `custom` with Studio's `map_id`
(`maps.custom`); open Change Map and check the **Custom Maps** row. With two Live clients, join a host whose selected mod is absent
on the guest and start the match. Switch the host back to retail and
verify the next advertisement clears the mod's content ID.

Open items:

- The pane and a map's page have not run in a game. To check: the
  description block draws the list's line breaks and all of a
  description with five lines under it; a list of several rows with one
  map id shows every row; the item widget's row at `0x2c9ac4` is the
  row's place; a variant picked on a map other than the lobby's is still
  held once the retail press has set the map (`map_variant::sync`).

- All nine Map Pack maps appear under **Halo 2**, after the disc's. The dialog has 14 row
  widgets; if a map is missing, compare the catalogue's IDs with the
  loaded list. The map-select log names rows whose IDs have no loaded slot.
- Two mods of the same base, one with an image and one using the base
  fallback: pick both, go back to the category list with B, and switch to
  the retail sibling. The Mods browser and its detail page use the base
  filename for their previews, and a missing base bitmap uses the neutral
  lobby picture.
- The Mods browser on a cold open with a multi-row catalogue, a retry, and
  a background refresh that must not replace the map under the cursor.
- The pack screen: X with no focus, an empty pack, an unavailable pack
  and a full 40-map response with Download All.
- Footers per focus and state: Download All, loading, installed, failed
  and removal rows each advertise their own commands, and the detail
  footer changes after a download finishes or a removal.
- Failed downloads show on the row, with recovery instructions on the
  button that retries; batch progress counts completed bytes.
- Detail page text: long credits and feature lists stay inside their
  columns, and the checklist heading aligns with its cells.
- A row without a slot image shows the lobby's unknown-map picture, and a
  resolved picture replaces it while focus stays put.
- B restores focus on the parent row; bitmap replacement, transition
  timing and the lobby's presentation need a run through the agent API.
