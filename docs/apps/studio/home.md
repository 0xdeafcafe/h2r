# Home

Status: Built. Halo 3 levels open once installed, as the tag store builds them. Games lists retail Halo PC and Halo 2 Vista files without offering to open them. Headless tests cover the picker's empty state and Continue's way back after a failed open.
Code: `crates/apps/studio/src/ui/screens/home/` (the page), `app/work.rs` (where you were), `app/home_attention.rs` (problems and repairs), `ui/chain_row.rs` (the level picker and its empty state), `app/restore.rs` (the held session, `App::continue_check`, `App::continue_session`, `App::settle_continue`), `app/level_catalog.rs` (`App::content_summary`), `device_discovery.rs` (the device and content lookup), `device_build.rs` (the recipe and its carry step), `ui/games_page.rs` (the Games page), `app/content_library.rs` (the tabs' cards), `app/content_sources.rs` (the scan worker, `App::open_content`), `app/jobs/install.rs` (the install job), `crates/apps/ark-install` (the installer). Tests: `headless/frame_sidebar_shots.rs`, `app/home_attention.rs`, `ui/screens/home/tests.rs`, `app/work_tests.rs`, `app/restore.rs`, `app/level_catalog_tests.rs` (`home_counts_…`), `ui/workspace.rs` (`home_shows_the_disc_folder_by_game`, `the_games_page_rows_show_each_package_list`, `headless/games_tab_shots.rs`), `app/content_library_tests.rs`, `api/tests/gate1_tests.rs`, `api/tests/content_tests.rs`, `device_discovery_tests.rs`, `api/tests/jobs_tests.rs` (`device_build_resolves_destinations_and_carries_imports_from_the_last_lookup`).
Switch: `H2_DISC` names the disc folder (its folder when it names a file), else the checkout's `disc/`.

## Home

Home (`LinkPage::Home`, key `home`, title **Home**) is pinned
first in the strip. It opens in front on an ordinary launch and when the
last other page closes. Cmd+W, Close others and middle-click leave it
there. **View → Home** (Cmd+1) brings it forward without closing any
work. How it looks is in [design/start.md](design/start.md).

```text
+----------------+--------------------------------------------+---------------+
| New         ⌘N | Where you were   [All Levels Tags ...] [ ] | Needs you   5 |
|  Level ...     |  its picture   what it is, what was        |  what, button |
| Open        ⌘O |                changed      Carry on       |               |
|  A level ...   |  row  row  row  row      34 more           | Running now 1 |
| Read           +--------------------------------------------+               |
|  The guide ... | Getting started           steps, All of it |               |
|                |  what do you want to make? ten cards       | What's new    |
| disc    Games  |                                            |               |
| [x] Show Home  |                                            |               |
+----------------+--------------------------------------------+---------------+
```

| Part | Does |
|---|---|
| **New** | A row for each thing that can be made. Cmd+N opens the toolbar's New list there. What needs a level or a model is off until there is a disc, and says so |
| **Open: A level** | The one level picker (the bar's, `shell.dialog {id: "scenarios"}`, Cmd+O). It imports sources and opens levels. Campaign Evolved IoStore levels open their read-only inventory (`campaign-evolved-view`). With nothing to list, its empty state takes a path, or **Choose disc or map…** (which has the focus as the picker opens) and **Choose maps folder…** side by side. A typed path is checked before it opens (`chain_row::source_problem`: not found, or not a disc image or map); a path that does not open stays in the field with why under it, and the picker stays open (`App::take_source_outcome`) |
| **Open: Anything, by name** | The command bar. It is on without a disc: it runs commands too |
| **Open: A file from this computer** | A file for the package edits are saved to (`App::take_file`), as a file dropped on the window |
| **Open: A console, phone or headset** | [Devices](design/devices.md) |
| **Read** | [The guide](design/guide.md), and every key |
| The foot | What the levels are read from, and **Games** |
| **Show Home when ick opens** | Off, an ordinary launch carries on with the last session at once (`App::open_last_session`), unless the last run did not end or the session does not check out. Kept in the layout's file (`Frame::ini`, `StartHidden`) |
| **Where you were** | [What was open](#where-you-were), the last of it large |
| **Getting started** | The four steps done of a disc added, a level opened, something changed and the game played, and ten things to make. The bar goes once all four are done. A card opens [Getting started](design/guide.md#getting-started) with that thing picked |
| **Needs you** | [What needs an answer](#needs-attention), each row with its button |
| **Running now** | Each job with how far it is, and a level on its way with a cross that stops it. A press shows it where it runs (`shell::show_work`) |
| **What's new** | What this version has that the last had not (`ui::guide::NEWS`). What was not looked at yet has a dot |

With no disc, no levels and no session held, the page asks for the disc in
the place of **Where you were** (`ui/screens/home/disc.rs`): a path,
**Choose…** (Return), **Folder…**, a disc or a folder dropped on the window,
or one of the games found in the disc folder. The answer is opened and its
levels are read (`App::workspace_extract`), with how far that is in the
place of the question, and the first level opens at the end. **Later** puts
the question away; the reading goes on. **The tags are not read yet**,
**Find it** and the Library's **Set up tag library** bring the same question
back, with **Back**.

The [Library](frame.md#the-library) does not stand beside
the page. Cmd+L brings it as a pane at its left until it is closed or a tag
is opened.

### Where you were

Every document that was in front is written to `<data>/studio/work.json`
(`app/work.rs`), the newest 120: a level, its scripts, cinematics and sky, a tag,
a package, a game type, a HUD, a voice, a film, a picture taken of the game.
An entry has its level, the camera, what was picked, and what to say about
it: the base it was near, and what was changed in the package's journal
while it was open. Levels opened before there was a list come from
`tags_side::RecentLevels`.

| Action | Result |
|---|---|
| Press a row | Picks it. What is known of it shows at the top, with its button. Another press, or Escape, lets it go |
| Press it twice, or Return | Opens its level if another one is open, then its page, with the camera and what was picked as they were (`Action::OpenWork`) |
| `1` to `5` | Opens that row |
| Delete | Takes it off the list (`App::work_forget`). The status bar has **Put it back** until another goes |
| Right click | Open, **Show changes** (its package), show its files, take it off the list |
| **All**, **Levels**, **Tags**, **Packages**, and the search (Cmd+F) | Narrow the list. The search looks in the name, the kind, the level and the package |

The top is, in this order: the session held, with **Carry on**
([Continue](#continue)); what is open, and **Carry on** goes back to it; the
newest of the list, and **Carry on** opens it where it was left. With
nothing opened yet it offers three levels to start with.

### Needs attention

**Needs you** lists these, the worst first: what is wrong, then what stops
something from being opened or played, then the rest. Five show, and
**N more** shows the others.

| Row | Its button |
|---|---|
| No disc, on a first run | **Choose** |
| The session before Start safe | **Reopen**, or Forget |
| Each string a run that did not end left unsaved | **Put back**, or Discard ([Recover unsaved text](#recover-unsaved-text)) |
| The first three errors the checks found, and one row for the rest | **Show**: the Problems pane |
| A job that failed | **Try again**, or Output at what it said last |
| The problems below | Repairs it, or goes to it |
| No tag tree yet (`App::no_tag_library`) | **Set up**: asks for the disc |
| Sources that can be converted | **Show**: Games with just those sources, the first selected. **Show all sources** restores the full list |
| Things to look over | **Review** |
| An update of ick or of the game that waits for a restart | **Restart** |

The page reads the same reports and checks as the pages that can put things
right (`App::home_attention`). A source with a conversion report gets
one row even if its installation also failed. Levels awaiting their first
conversion and expected losses do not count as errors.

| Problem | Where it comes from | Action |
|---|---|---|
| A map failed to convert, has errors or has refused tags | The [Imports](imports.md) report, grouped by source | **Open Imports** selects the game and the most serious affected map, clears the search and shows problems only |
| An installation failed | The last install result | **Retry** selects the source in Games and starts the install again |
| Studio could not check an installation | The Games source check | **Retry** selects the source in Games and repeats the check. **Install** is a separate action in Games |
| An installation is out of date | The Games source check | **Update** selects the source in Games and installs the update |
| The disc folder is missing or unreadable | The folder scan | **Choose folder…** opens the same picker as Games |
| A package check failed | Current package errors in Problems | **Open package** shows the package and selects the affected item when the check names one |
| A rules script has errors | The editor's analysis of the current text | **Open script** goes to the first error |

When sources share a name, each row includes the folder or disc image
name. If those names match too, the row shows the path within the disc
folder. Retrying an installation or starting an update waits until the
current installation finishes. A failed check can be repeated independently.

The rows disappear as the checks clear.
Job history stays in Jobs. Agents can read the same list with
[`get_started.read`](agent-api/agent-api.md#get_startedread-and-get_startedcontinue).

### Continue

**Carry on** opens the session the last run left, held and not applied until
then (`App::continue_check`, `App::continue_session`). The top names its
level, its source, its tabs and what opens with it. The button's tooltip says
the check: a level is "checked" only when it is found in the open source, the
Map Pack, the tag store, or the saved folder's or loose map's own list
(`LevelCheck::Found`). Otherwise the open checks it
(`LevelCheck::Unchecked`, `ContinuePlan::check_line`). **Only the level**
opens the level without its documents and layout. When the source is gone,
**Find it** asks for the disc. After a run that did not end, **Start safe**
stands beside it ([frame.md](frame.md#the-session-and-a-safe-start)).

| Check | Result |
|---|---|
| The source is gone, the level is not in the open source or the tag store, the package is not in the data folder, the file is not a session | A blocker: **Carry on** is off with why, and nothing applies |
| An unknown tool, an unreadable navigation history, a cinematic draft no longer saved, the game's own window | Left out and named; the rest applies |

It never starts the game or reopens its window. The session stays
held, and on disk, until its level lands. A level that does not land
brings the page back with why (`App::settle_continue`, each frame),
so it can be tried again.

**Leave it** drops the held session.
Opening anything else makes that the session saved at the next close.

### Recover unsaved text

A window run journals its unsaved string drafts as they change to
`<data>/studio/drafts.json` (`app/draft_journal.rs`,
`StringDrafts::persist`): each with its map, package, language, key, text
and when it changed. The workspace session is written only at a clean
close, so the journal is what carries typed text past a crash.

| Step | Result |
|---|---|
| Next run starts (`App::begin_run`) | A journal with drafts is set aside as `<data>/studio/recovered/drafts-<newest change>.json`; an empty one is removed. This run journals afresh |
| Needs you | A row for each set-aside draft, newest first, and one for all of them |
| **Put back** | Puts the draft back among the unsaved strings with its own time (`App::settle_recovered`). Nothing is written to a package until it is saved |
| **Discard** | Drops it |
| Either | Takes it out of its file; the file goes with its last draft. A draft left unanswered is offered again at the next start |

A second Studio on the same data folder (its run marker alive) neither
sets the journal aside nor journals.

A start that names what to show (`--map`, `--disc`, `--tool`, ...) opens that page
in front of it. A restart's `--restore` applies at once. Agents read the
page with `get_started.read` and run Continue with `get_started.continue`
([agent API](agent-api/agent-api.md#get_startedread-and-get_startedcontinue)).
The safe start and saving are in [frame.md](frame.md#the-session-and-a-safe-start).

**View → Home** (Cmd+1) brings it back while the map and its edits
stay open. Imported levels reopen from their tag store, using the disc
only for shared data. A loose map of the same name keeps its own source.

### Device builds

**Open: A console, phone or headset** opens the Devices page, which builds the
game for a phone, an Apple TV, a Quest or an Xbox, puts it there and starts it
([design/devices.md](design/devices.md)). A running job shows in the status bar
wherever you are.

## The Games page

**Games** is a tab of its own (`LinkPage::Games`, key `games`, body id
`page:games`, drawn by `ui/games_page.rs`). It opens from a source on Home, **File > Sources > Games**, the Imports page's **Open
Games** and `shell.open {"page":"games"}`. Opening a level leaves Games
in the strip beside Home. Cmd+W closes Games while it is in front.

Everything ick can open, as a source list on the left and the picked
source on the right (`app::content_library`, `app::content_sources`).

```text
 Games                                  [ Search ] Change... Rescan
 ~/disc
 +------------------+ +------------------------------------------+
 | Disc folder      | | Halo 2 (Xbox disc)  4.1 GB · 33 maps     |
 | > Halo 2   [ok]  | | [Installed]                              |
 |   Map Pack [old] | | [ Lockout ] [ Ascension ] [ Midship ] .. |
 |   Vista    [new] | |                                          |
 | Halo 1           | |                                          |
 |   CE       [new] | |                                          |
 | Halo 3     [new] | |                                          |
 | Packages         | |                                          |
 |   Mine · 3       | |                                          |
 |   Downloaded · 1 | |                                          |
 |   Converted · 2  | |                                          |
 |   Unread files   | |                                          |
 +------------------+ +------------------------------------------+
```

| Part | Shows |
|---|---|
| Head | the title, the disc folder path as its subtitle, the search, **Change...** (a folder picker; its tooltip has the full path) and **Rescan** |
| Source list | 260 pt wide (220 under 760 pt of page). The disc folder's sources appear by game (Halo 2, Halo 1, Halo 3), with folder or disc names beside repeated names and a state mark on each row, then **My content**, **Downloaded**, **Converted from Halo 1** and **Unread files**. When only unread files exist, their row stands alone |
| Default pick | Keep the last pick while it is listed. Otherwise choose the first failed source, then the first out of date, then the first new, then the first row. A folder with no sources or unread files shows its own state |
| Detail | a source: its name, size and map count, its chip (**Installed**, **Out of date**, **Not installed**, **Installing**, **Probe failed**, **Not supported**), **Install**, **Update**, **Retry** or **Cancel**, the install's progress and last error (**Show log** opens the Output pane), **Reveal in Finder**, then its map cards (150 x 30 wells, a picture, the map's name and its Campaign or Multiplayer mode). A package list: its cards, or an empty state (**New scenario** for Mine, what lands there for Downloaded). Unread files: each file and why it was not read |
| Halo 3 | cards read **Install Halo 3 first** while the source is not installed |
| Search | filters every row's cards at once, grouped under the row's name; a typed path that exists gives an **Open <path>** row |
| Disc folder states | **Looking in ...** while scanning, **No disc folder yet** with **Choose folder...**, **Nothing found in ...** |

A map card keeps the map name and file name below its picture. If the
picture is missing, the illustration above them has no lettering.

A card opens its map in the editor (`Action::OpenContent`); a content
package opens the Packages page and a game type script the Game Types
hub. **Install** and **Update** run the installer `h2 import` runs.
After **Probe failed**, **Retry** rescans the disc folder without installing
anything. After **Install failed**, **Retry** repeats the installation.

**File → Imports...** lists Halo 1 and Halo 3 maps with their state,
errors and gaps ([imports.md](imports.md)). Opening a Campaign Evolved
container folder starts a read-only background inventory there.

Keys (the page draws its own focus ring, `theme::key_ring`: a row the mouse picks keeps its fill alone, the ring comes with the first key and goes with the next click):

| Key | Does |
|---|---|
| Tab, Shift+Tab | move forwards or backwards through the search, the source list, the detail's actions and the cards, skipping absent controls |
| Up, Down | in the list, the previous or next source; in the cards, a row up or down, across groups by column |
| Left, Right | in the cards, the previous or next card |
| Enter | move from a source to its cards, run the focused button or open the focused card |
| Cmd+F | focus the Games search unless the Library has the keyboard |
| typing | in the list or cards, jump to the name starting with the typed letters |
| Escape | clear the search first. With an empty search, return from the field, button or cards to the source list |
| Cmd+W | closes the tab |

## How it works

```text
App::poll_content (each frame, content.sources)
   |  first time: spawn "studio-content"
   v
watch(folder, data)                                   worker thread
   |  Snapshot::gather(folder, None), Scan::fingerprint()
   |  differs from the last sent (or asked):
   |     ark_install::Ark::from_snapshot(snapshot, data) -> each kind's Install state
   |  mpsc -> Found { snapshot, states }
   |  wait 5 s, or a Rescan / Folder ask
   v
App::content() -> ui::games_page::draw
```

1. **Scan.** The worker looks at the folder at start and every 5 seconds.
   Only a look whose fingerprint (each source's kind, path, size and
   mtime) differs from the last one sent reaches the UI, with each kind's
   install state read by a dry run of its converter (`Ark::from_snapshot`, the same
   status `h2 import --list` prints). A new ISO, a touched map or a new
   Custom Edition folder shows within the 5 seconds.
2. **Open.** A card is `Action::OpenContent { kind, path, map }`
   (`App::open_content`). The source opens first when it is not the open
   one (`App::open_source`), then the map opens as a pick from the list
   does: a Halo 2 disc or DLC folder's map with `SelectMap`, a Halo 1
   Xbox or Custom Edition map read-only with `SelectHalo1Map`, a Map Pack
   map with `OpenMapPack`, over the folder's Halo 2 disc (opened first
   when no Halo 2 source is open). The level reads on the worker
   ([loading.md](loading.md)).
3. **Install.** **Install** and **Update** are
   `Action::InstallContent(id)`: the background job `install-content`
   (`app/jobs/catalog.rs`) with the source's id. The job runs
   `ark_install::Ark::for_source` with the selected row and its snapshot.
   The installer rechecks the inputs before writing on a
   `studio-install` thread (`app/jobs/install.rs`): the Halo 2 store
   extract for the disc and its DLC, the converters for the Map Pack,
   Halo 1 and Halo 3, then the finishing steps
   ([import](../cli/import.md#discovery-and-execution)). Its events are the job's log lines
   and the row's progress. When it ends the worker looks again, so the
   chip follows.

## Interfaces

| Who | Does |
|---|---|
| `ui::games_page::draw`, `GamesUi` | the head, the source list, the detail and the cards, and the page's keys; its state lives in `Workspace.games` |
| `app::content_library::items`, `matches`, `picture` | a tab's cards, the search, a card's picture; no UI |
| `App::content`, `content_state`, `content_progress`, `content_last_install` | what the page draws |
| `App::set_content_folder`, `content_wait` | look in another folder; block for the first look (the agent API, tests) |
| `App::content_install` | starts `install-content`; refused while another install runs, for an unsupported source, for one up to date, or for one the folder does not hold |
| `content.sources`, `content.list`, `content.install` | the agent API ([The disc folder](agent-api/agent-api-workspace.md#the-disc-folder)) |
| `ark_install::Ark` | the installer shared with `h2 import`. Its converters also run for `h2 package prepare` |

## Rules and limits

- One install at a time. An install cannot be stopped part way: `job.stop`
  on it is refused.
- A source's id is its kind's slug and its path (`ce:/disc/ce`); a kind's
  slug alone names it when the folder holds one source of that kind.
- A Halo 3 level opens from the tag store once installed
  (`app::store_levels`). The agent API opens a level of the tag store as
  the game plays it with `doc.open {"level": "halo3:guardian"}`, and a
  Halo 1 level with `"halo1:a10"` (the card opens Halo 1 in its own
  read-only viewer instead).
- Games shows a file list for retail Halo PC and Halo 2 Vista sources.
  Studio cannot open those maps, so the detail offers no Install button.
  The command line can convert them for the game
  ([vista-import.md](../../formats/map/vista-import.md)).
- The install state is per converter, as `h2 import` reads it: the three
  Halo 1 kinds share one state, and the Halo 2 disc and its DLC share the
  store's ([import](../cli/import.md#discovery-and-execution)).
- Tests read no folder until they name one (`set_content_folder`).

## Not verified

- An install from the page on a full disc folder: the timings, and the
  window staying live through a Halo 1 import. Check by hand.

## Related

- [import](../cli/import.md): the scan, the kinds and the installs.
- [loading.md](loading.md): levels read off the UI thread.
- [studio-console.md](studio-console.md): the background jobs.
- [frame.md](frame.md): the frame the page leads into, the session and the safe start.
