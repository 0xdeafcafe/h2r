# Campaigns in Studio

Status: Built, not yet played in the game. Studio edits and saves a campaign; the game lists one saved in a package and plays its missions on their settings.
Code: `crates/apps/studio/src/app/game_setup/campaign.rs` (`CampaignEditor`), `campaign_levels.rs` beside it (`App::campaign_levels`, `App::campaign_play`; the browser's are `crates/apps/studio/src/app/browser/campaign_levels.rs`), `ui/screens/setup/` (`campaign.rs`: the page and its properties; `missions.rs`: the rows and the list of levels). Tests: `app/game_setup.rs` and `ui/screens/setup/tests.rs`.
Switch: none.

The Campaigns page of game setup ([game-setup.md](game-setup.md)) edits an
ordered list of missions of Halo 1, 2 or 3 and saves it as a `data` item.
Saving, the unsaved-changes question and the saved list are the page's
shared ones ([game-setup.md](game-setup.md#where-a-set-or-a-campaign-saves)).

## How it works

A campaign lists its missions in play order. Each mission is a level of
Halo 1, 2 or 3 from the level catalogue the play path opens from
(`App::campaign_levels`, `App::level_catalog`): the scanned sources and
the disc or map opened by hand. A level is in one of five states,
from the catalogue's own reason (`campaign::LevelState`,
`campaign.levels`' `state` and `why`); of two sources of one level, the
one nearest to opening decides:

| State | Meaning | Marked | Action offered |
|---|---|---|---|
| ready | it opens | nothing | **Show in editor** |
| importing | its source is being imported (`campaign::IMPORTING`) | **Importing** | none: it opens when the import ends |
| needs import | its source is not imported yet | **Needs import** | **Games** |
| unsupported | its source is one Studio cannot open, for the catalogue's reason | **Can't open** | none |
| missing | no game file Studio has holds it | **Missing** | **A disc or a map…** |

The **Campaigns** dock groups saved campaigns by package. Search matches
campaign names. Each row shows the first mission's picture and the number
of missions.

**Add mission…** (or N) focuses the level search in the lower dock.
Search matches level, map and game. Available levels are grouped by game,
with a picture, availability and an add icon. Return adds the first
available match. Escape clears the search. Levels already in the campaign
have their own section below the disc, map and folder pickers.
On desktop, the **Add a mission** pane menu opens **Games**.

A level is in a campaign once, by its map name: the list and
`CampaignEdit::Add` share the check (`campaign::mission_taken`). The
levels are read again when a source opens or closes, when the content
folder is read again (a disc or map added, a level imported) and when an
import starts or ends.

A mission is a row with its level's picture, its name and what it is
played on. The order is the order of the rows: drag one, or press
Option+Up and Option+Down. Delete takes the picked one out. A mission
whose level does not open has its state at the row's right, with why as
its tooltip.

With no mission the page offers **Add a mission**. With no campaign level
to add either, it has a card for each way to get some.

The numbered line shows difficulty bars and the mission's skulls.
Pick a mission to expand its picture, start location and ending volume
in the mission order.
**Show start in level** frames the numbered starting location when that
Halo 2 level is open and the location has a position.

The toolbar holds the campaign name and mission count. The **Mission** pane
holds the difficulty, player limit, level and campaign folder. A reset mark
returns a setting to the player's or level's choice. Click the save
destination in the status bar to see its package and path.
**Find a skull** searches names and effects across the **Skulls** and
**Extra skulls** sections. **Clear selection** takes all the mission's skulls
out. **Choose a set…** copies a saved set's selected skull keys in one undo
step. The saved set can change independently.
**Show in editor**, on the **Level** row, opens the level the mission is
played in. When the level is open, **Start the mission** starts the
editor's own game on it with the settings above
([Play from Studio](#play-from-studio)).
When a level cannot open, the pane gives the reason and offers the relevant
source action.

**Take out** keeps the whole mission. **Put back** and `campaign.edit`'s
`undo_remove` put it back in its place with its settings and the
selection it had (`CampaignEditor::removed`). Edit > Undo and Redo while
the page is in front take the campaign's own history
(`CampaignEditor::steps`): every change is a step, the letters typed
into one field one step, a mission taken out among them. A
new campaign nobody has touched is clean: no unsaved mark, nothing to ask
on close.

The campaign is the manifest the game's picker
reads ([campaign-picker.md](../../games/h1-runtime/campaign-picker.md)),
saved at `campaigns/<key>/campaign.toml`. A mission's settings are
optional `[[level]]` fields (`LevelInfo::check_setup`):

| Field | Value |
|---|---|
| `game` | `halo1`, `halo2` or `halo3` |
| `difficulty` | `easy`, `normal`, `heroic` or `legendary`; none: the player's |
| `skulls` | skull keys, each once |
| `coop` | 1 to 4 seats |
| `start` | a starting location index |
| `end` | a trigger volume name, up to 31 bytes |
| `film` | `true` for a level that holds only a film: a new game, the next mission and progress pass it over |

## Play from Studio

**Start the mission** and `campaign.play` (`App::campaign_play`) start the
editor's own game on the open level as the selected mission, with its
settings as the page has them, saved or not
(`play::pair::Request::StartMission`).

| Step | Code |
|---|---|
| Studio writes the mission, one `[[level]]` on its own, to `mission.toml` in the launch folder | `launch::write_mission` |
| the game starts with `h2 play --editor --level MAP --mission FILE` | `Launch::command`, `play_cmd/editor.rs` (`start_mission`) |
| the level's settings are the file's, over any an installed campaign gives it; a level the game goes on to has its own | `level_boot::set_mission`, `campaigns::State::setup_of` |

The player starts where the mission or its level starts, whatever **Spawn**
says. The game has one player, so `coop` has nothing to bound. With the
difficulty left to the player it is Normal, the level boot's own. A
relaunch of the same map for an edit plays the mission again on the same
settings; Play after the game has ended is the level alone.

Where Play goes to a [device](design/devices.md#from-anywhere) the mission is
played there (`App::mission_there`). The device gets the same `[[level]]` as
text with the start (`device_link::wire::Start::mission`), and each new start
there plays it again until its game has ended. A level of Halo or Halo 3 is
refused, for a device is sent Halo 2 levels only.

A multiplayer map is refused, and so is a mission whose settings need a
feature that is off (`campaigns`, `campaign-missions`, `skulls`), by name.

## What a mission's settings do

The game lists the campaigns of the packages that are on, after the
imported ones, in the campaign picker
([campaign-picker.md](../../games/h1-runtime/campaign-picker.md#a-campaign-on-disk)).
One it cannot list is there by name with the reason, and cannot be
opened. A mission plays on what the campaign gives it
(`content::campaign_list::Setup`), and on the player's choice for the rest:

| Field | In the game | Code |
|---|---|---|
| `difficulty` | replaces the one chosen, as the mission is queued; a resumed run keeps its own | `campaign_menu::options` |
| `skulls` | on with the players' own, found or not | `skulls::with_mission` |
| `coop` | the co-op lobby takes no more consoles than this; a one-seat mission does not start with two players on one console, and the lobby's status line says why | `coop_live::Lobby::max_players`, `lobby_mode::seats_refusal` |
| `start` | the first player spawns there, each other on the nearest free starting location, then on a grid around it | `campaign_menu::mission`, `coop_players::spots` |
| `end` | a player who enters the volume from outside wins the mission, as the level's scripts do with `game_won` | `campaign_menu::mission` |

Review Mission names what the campaign sets. With more players signed in
than the mission has seats it says so and Play does nothing.

A `start` the level lacks, or in a BSP that is not loaded, is refused in
the log and the level's own is used. An `end` the level lacks, or one
parented to an object, is refused in the log and the level ends as it
does by itself.

In co-op over Live the settings are part of the level's fingerprint
(`Lobby::fingerprint_of`): a guest whose copy of the campaign sets a
mission otherwise, or a host that sent no fingerprint for a mission this
copy sets, is refused before the lobby. System Link needs no check: it
offers no co-op campaign (`lobby_tabs::Reason::CoOpNotOnSystemLink`).
The feature `campaign-missions` holds the start and the end
([switches.md](../../runtime/switches.md)). With it off every player
starts by the level: `campaign_menu::mission::start_of` names no start for
the co-op grid either.
