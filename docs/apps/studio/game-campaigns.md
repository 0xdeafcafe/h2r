# Campaigns in Studio

Status: Partly built. Studio edits and saves a campaign; the game does not yet honour a mission's settings or list a campaign saved in a package.
Code: `crates/apps/studio/src/app/game_setup/campaign.rs` (`CampaignEditor`, `App::campaign_levels`, `App::campaign_play`), `ui/game_setup.rs` (`campaign_missions`, `campaign_inspector`, `add_mission_dialog`, `mission_skulls_dialog`). Tests: `app/game_setup.rs` tests.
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
| ready | it opens | nothing | **Open level** |
| importing | its source is being imported (`level_catalog::IMPORTING`) | **Importing…** | none: it opens when the import ends |
| needs import | its source is not imported yet | **Needs import** | **Imports** |
| unsupported | its source is one Studio cannot open, for the catalogue's reason | **Can't open** | none |
| missing | no game file Studio has holds it | **Missing** | **Open disc or map…** |

**Add mission…** opens a picker (`ui::game_setup::add_mission_dialog`):
a search over the level's name, map and game, then the levels to add
grouped by game (**Halo 1 to add**), each with its map faint and
its state where it does not open, then **In the campaign**, the missions
already in it, off, each marked with its state the same way.

A level is in a campaign once, by its map name: the picker and
`CampaignEdit::Add` share the check (`campaign::mission_taken`). The
levels are read again when a source opens or closes, when the content
folder is read again (a disc or map added, a level imported) and when an
import starts or ends. With no level to add the picker says so in place
of the search (**No levels to add**, or **No more levels to add** when
every level is in the campaign) and offers **Open disc or map…** and
**Imports**, the page where Halo 1 and Halo 3 maps are brought in. Drag
a row to reorder. A mission whose level does not open is marked
with its state in the list, in amber, with why as its
tooltip; the row measures that mark before it fits the name.

With no mission the centre is the page's one prompt: pick a level under
**Add mission**, or, with no campaign level installed, **Open a disc or
scenario...**; the inspector is away and the centre takes its rail until
there is a mission to select (`Studio::game_setup_windows`).

The inspector heads with **Open level** and **Remove**, then sets the
mission's difficulty, co-op seats, skulls, **Starting location** and
**Ends at trigger volume** (empty: the level's own end). For a mission
whose level does not open, one line says which state, with why as its
tooltip, **Open level** is off with the same reason, and the state's
action sits beside it. The skulls are one line, how many are on and
which, and **Choose skulls…**, a picker of all of them under **Gold**
and **Silver**, each heading with how many are on: a row a skull, its
tick box (empty while off), its name and what it does, wrapped
(`ui::game_setup::mission_skulls_dialog`).
**Open level** opens the mission's
level; once it is open the button is **Start level with defaults**, which
asks for the editor's own game on it (`App::campaign_play`). Neither sends
the mission's settings, and the tooltip says so
(`campaign::MISSION_SETTINGS_NOT_SENT`).

**Remove** keeps the whole mission: **Undo Remove** and `campaign.edit`'s
`undo_remove` put it back in its place with its settings and the
selection it had (`CampaignEditor::removed`). Edit > Undo and Redo while
the page is in front take the campaign's own history
(`CampaignEditor::steps`): every change is a step, the letters typed
into one field one step, a Remove among them. A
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
