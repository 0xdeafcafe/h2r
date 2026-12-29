# Home

Status: Built. Halo 3 levels open once converted, as the tag store builds them. Headless tests cover the picker's empty state and Continue's way back after a failed open.
Code: `crates/apps/studio/src/ui/screens/home/` (the page), `app/getting_ready.rs` and `ui/screens/getting_ready/` (the disc being read), `app/work.rs` (where you were), `app/home_attention.rs` (problems and repairs), `ui/chain_row.rs` (the level picker and its empty state), `app/restore.rs` (the held session, `App::continue_check`, `App::continue_session`, `App::settle_continue`), `app/level_catalog.rs` (`App::content_summary`), `device_discovery.rs` (the device and content lookup), `device_build.rs` (the recipe and its carry step). Tests: `headless/frame_sidebar_shots.rs`, `app/getting_ready_tests.rs`, `ui/screens/getting_ready/tests.rs`, `app/home_attention.rs`, `ui/screens/home/tests.rs`, `app/work_tests.rs`, `app/restore.rs`, `app/level_catalog_tests.rs` (`home_counts_…`), `api/tests/gate1_tests.rs`, `api/tests/content_tests.rs`, `device_discovery_tests.rs`, `api/tests/jobs_tests.rs` (`device_build_resolves_destinations_and_carries_imports_from_the_last_lookup`).
Switch: `H2_DISC` names the disc folder (its folder when it names a file), else the checkout's `disc/`.

## Home

Home (`LinkPage::Home`, key `home`, title **Home**) is first in the
document list. Its tab shows on Home, Games and the Guide, including
Getting started. Other editors use the space for their documents.
Cmd+W, Close others and middle-click leave Home available. **View → Home** (Cmd+1) brings it forward without closing any
work. How it looks is in [design/start.md](design/start.md).

```text
+----------------+--------------------------------------------+---------------+
| New         ⌘N | Where you were   [All Levels Tags ...] [ ] | Needs you   5 |
|  Level ...     |  its picture   what it is, what was        |  what, button |
| Open        ⌘O |                changed      Carry on       |               |
|  A level ...   |  row  row  row  row      34 more           | Running now 1 |
| Read           +--------------------------------------------+               |
|  The guide ... | Getting started           steps, Open      |               |
|                |  ten cards, five across                    | What's new    |
| disc    Games  |                                            |               |
+----------------+--------------------------------------------+---------------+
```

Desktop and browser Home share the [kit containers](component-kit.md#containers)
in `ui/screens/home/parts.rs`. The left and right columns take 240 and 304
points including their dividers. Below 1,000 points of inner width, the
right column follows the cards in the middle scroll area. The cards fit
five per row, or as many as show their words whole: four at 1440 with the
Library out, whose pictures are then square. In a short window the links and their foot scroll
together so the disc and the checkbox stay within reach.

| Part | Does |
|---|---|
| **New** | A row for each thing that can be made. Cmd+N opens the New dialog with Level selected. What needs a level or a model is off until there is a disc, and says so |
| **Open: A level** | The one level picker (the bar's, `shell.dialog {id: "scenarios"}`, Cmd+O). It imports sources and opens levels. Campaign Evolved IoStore levels open their read-only inventory (`campaign-evolved-view`). **Browse**, in **More** when sources are available, takes a path or offers **Choose disc or map** and **Choose folder**. A typed path is checked before it opens (`chain_row::source_problem`: not found, or not a disc image or map); a path that does not open stays in the field with why under it, and the picker stays open (`App::take_source_outcome`) |
| **Open: Anything, by name** | Opens the command bar. The Home link waits for a disc. Cmd+K still runs commands |
| **Open: A file from this computer** | A file for the package edits are saved to (`App::take_file`), as a file dropped on the window |
| **Open: A console, phone or headset** | [Devices](design/devices.md) |
| **Read** | [The guide](design/guide.md), and every key |
| The foot | What the levels are read from, and **Games** |
| **Where you were** | [What was open](#where-you-were). The last level has a large picture even on its own |
| **Getting started** | Four steps in the heading until all four are complete. **Open** always opens the guide. Each card below has a picture, name and short description. A card opens [Getting started](design/guide.md#getting-started) with that thing picked |
| **Needs you** | [What needs an answer](#needs-attention), each row with its button |
| **Running now** | Each job with how far it is, and a level on its way with a cross that stops it. A press shows it where it runs (`shell::show_work`) |
| **What's new** | Five entries from `ui::guide::NEWS`, four before the first disc. **Show me** opens an editor, **Read** opens the guide and **All of it** opens the change list |

With no disc, no levels and no session held, the page asks for the disc in
the place of **Where you were** (`ui/screens/home/disc.rs`). **Choose…**
offers a disc image or map file and a folder of maps. Return outside the
field opens the file picker. A typed path, a disc or folder dropped on
the window and **Use this** beside a discovered game also work.
If the path is invalid, Home keeps it in the field and explains the problem.
When reading begins (`App::workspace_extract`), the count, percentage and
progress bar replace the question. The first level opens when reading
finishes. **Later** closes the question while reading continues. **The tags are not read yet**,
**Find it** and the Library's **Set up tag library** bring the same question
back, with **Back**.

The [Library](frame.md#the-library) does not stand beside
the page. Cmd+L brings it as a pane at its left until it is closed or a tag
is opened.

### Getting ready

`LinkPage::GettingReady` (key `getting-ready`, title **Getting ready 35%**)
is a tab beside Home while the disc is read for the tag library
(`app/getting_ready.rs`, `ui/screens/getting_ready/`). The first time the
levels come off the disc (`Workspace::disc_reading`) and then their tags
are listed (`App::index_reading`): one bar, half for each. A later start
with no library kept has only the second. With the library kept there is no
tab.

| Part | Does |
|---|---|
| The tab | Opens once a reading the library waits for has gone on for 0.4 s (`App::tick_getting_ready`): in front of Home, behind anything else that is open. Its ring and number are the bar's. It closes when the reading ends, and Home comes forward if it was in front. Closing it does not stop the reading, and a session does not keep it |
| The bar and its line | How many levels are read, of how many, and which is next. A file the levels share counts as one and has no tile |
| A tile | A Halo 2 level by its picture on the disc and its name. One that is read has a tick and opens with a press, or with Return once the arrow keys are on it. The one being read has an outline and its own bar, which sweeps while the disc's reader gives no number. The others are grey. A level with no picture read is a plain dark tile |
| **You can already** | The level picker, the New level dialog and Home |
| **When it is done** | What the library adds |
| A reading that stops | Why, and **Try again** (`App::read_again`) |

The levels opened last have their tags listed first. The order the levels
come off the disc is fixed: the first file to hold a tag is the one its
main copy is read from (`tags::repo::store::extraction_order`).

The Library has the count and the bar over its tags, or alone while there
are none to list. A press on it, or on the reading in the status bar, brings
the tab back. The browser reads the tags of its levels only when it is asked
to, in the Library, and has no such page.

#### In the background

The rest that is made of the disc is made before it is asked for
(`app/ready_work.rs`), in one queue that
[paces itself](../../tools/paced-work/paced-work.md). The tab lists it under
the levels while they are read, and above them after that
(`ui/screens/getting_ready/work.rs`).

| Row, and its key | A unit | Kept in |
|---|---|---|
| **Your disc**, `disc` | A level, or two seconds of checking the files | The tags tree, level by level |
| **The tag library**, `tags` | A level | `<data>/workspace/index`, once all are read |
| **Palettes**, `palettes` | A map | `<cache>/studio/palettes/<disc>.parts`, until the catalogue is whole |
| **Pictures of things**, `pictures`, after the palettes | A thing | `<cache>/studio/object-pictures` |
| **Plans of the levels**, `plans` | A level | `<cache>/studio/bsp-pictures/v3`, with a mark for a level drawn whole |
| **Building pieces**, `building-pieces` | A style of the [Building tool](building-tool.md) | `<cache>/buildings` |
| **Ready-made structures**, `structures` | A level | [The pack](structure-pack.md), one level at a time |

| Part | Does |
|---|---|
| The line | How fast it goes and why: `Going slowly while you work`, `Full speed: nothing else is using this Mac`, `Waiting: on battery` |
| A row | Its name, what it is at or what it waits for, its bar and how many are done. A row that is not counted yet has no number. Units that did not work out are counted, with why the last did not |
| **Pause**, **Go on** | Nothing starts until **Go on**. A unit under way ends. ick starts with it going on |
| **Do this first**, **Put back** | One row in front of the rest, after what it needs |
| **Settings > General > Get things ready in the background** | Automatically, Only when the Mac is quiet, or Only when I ask (`<data>/studio/getting-ready.json`). **What is ready** below it opens the tab |

- The window tells the queue of the machine once a second, and at once when
  the person starts or stops, a game starts or a build does. A run with no
  window (`--serve`, a test) starts nothing by itself and holds nothing back.
- A page that waits for a kind of work puts it in front (`ReadyWork::wants`):
  a page that shows the palettes, one with a picture still to draw, this tab,
  and the first reading of a disc.
- The levels opened last go first in the lists of levels.
- Everything is kept by the disc's own maps, so another disc has its own and
  neither is made again. A list goes on after a restart with what it lacks.
  The tag library alone starts again if it was stopped part way.

### What is in front at the start

ick opens on Home every time.

| Start | In front | Behind it |
|---|---|---|
| Nothing to reopen | Home (`App::start_on_home`) | |
| A saved workspace, after a crash too | Home, from the first frame | What was open, as tabs. **Carry on** goes to the page that was in front (`App::back_from_home`) |
| A saved workspace whose disc or folder is gone | Home, which says what is missing | Nothing: the workspace is [held](#continue) |
| A restart the person asked for (**Restart to update**) | The page they were on | |
| A level or file on the command line or double-clicked | That document | |
| A new visit in the browser | Home | Its tabs |
| A reload of the browser's tab | The page it was on | |

The tabs load while Home can be used. A page opened meanwhile stays in
front. Closing the last document later leaves the empty document area.

The Library and the Package are folded to their names while Home is in
front ([Docking](frame.md#docking)).

### Where you were

Every document that was in front is written to `<data>/studio/work.json`
(`app/work.rs`), the newest 120: a level, its scripts, cinematics and sky, a tag,
a package, a game type, a HUD, a voice, a film, a picture taken of the game.
An entry has its level, the camera, what was picked, and what to say about
it: the base it was near, and what was changed in the package's journal
while it was open. A level of a package goes on the list as it opens
(`App::remember_package_level`), and so does one just made, also in a run
with no window. Levels opened before there was a list come from
`tags_side::RecentLevels`.

| Action | Result |
|---|---|
| Press a row | Picks it and shows its details and button at the top. Another press, or Escape, lets it go |
| Press it twice, or Return | Opens its level if another one is open, then its page, with the camera and what was picked as they were (`Action::OpenWork`) |
| `1` to `5` | Opens that row |
| Delete | Takes it off the list (`App::work_forget`). The status bar has **Put it back** until another goes |
| Right click | Open, **Show changes** (its package), show its files, take it off the list |
| **All**, **Levels**, **Tags**, **Packages**, and the search (Cmd+F) | Narrow the list. The search looks in the name, the kind, the level (its name and its map file) and the package |

**Carry on** resumes the [held session](#continue), returns to an open
workspace or opens the most recent level where it was left. If the history
has no level, the newest item takes its place. The picture does the same.
**Only the level** opens a known level on its own. The name stands above
the last visit and up to three changes. For an open workspace, unsaved
edits come first, followed by entries from the package journal. The other
open documents appear beside the buttons. A level
with no recorded changes still has its picture and a line about the visit.

The seven rows below show a thumbnail, name and kind, changes, package
or game, and time. **N more** expands the list and **Fewer** folds it.
Filtering includes the top item in the results. With no history, up to
three starter levels appear above **Getting started**. Pictures come from
the level catalogue or package. A kit icon fills a missing recent preview.
A card in **Getting started** with no level's picture has
[the game's own](component-kit.md#the-games-own-pictures) for its kind.

### Needs attention

**Needs you** lists these, the worst first: what is wrong, then what stops
something from being opened or played, then what waits for your yes or no,
then the rest. Five show, and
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
| Sources that can be converted, listed by edition | **Show**: [Games](design/games.md), with the first of them picked |
| Things to look over | **Review** opens the proposals waiting for you in History |
| An update of ick or of the game that waits for a restart | **Restart** |

The page reads the same reports and checks as the pages that can put things
right (`App::home_attention`). A source with a conversion report gets
one row even if its installation also failed. Levels awaiting their first
conversion and expected losses do not count as errors.

| Problem | Where it comes from | Action |
|---|---|---|
| A map failed to convert, has errors or has refused tags | The [conversion's report](imports.md), grouped by source | **Show it** opens Games on the game, with the most serious level picked, the search empty and only the games that need something listed |
| An installation failed | The last install result | **Retry** selects the source in Games and starts the install again |
| Studio could not check an installation | The Games source check | **Retry** selects the source in Games and repeats the check. Converting is a separate action in Games |
| An installation is out of date | The Games source check | **Update** selects the source in Games and installs the update |
| The disc folder is missing or unreadable | The folder scan | **Choose folder…** picks another |
| A package check failed | Current package errors in Problems | **Open package** shows the package and selects the affected item when the check names one |
| A rules script has errors | The editor's analysis of the current text | **Open script** goes to the first error |

The source summary counts copies of an edition together. Games identifies
individual copies by folder or disc image. Retrying an installation or
starting an update waits until the current installation finishes. A
failed check can be repeated independently.

The rows disappear as the checks clear.
Job history stays in Jobs. Agents can read the same list with
[`get_started.read`](agent-api/agent-api.md#get_startedread-and-get_startedcontinue).

### Continue

A session is held when it cannot simply be opened behind Home: its disc is
gone, or it was open in two unexpected exits. **Carry on** opens it, and it is
not applied until then (`App::continue_check`, `App::continue_session`). The top names its
level, its source, its tabs and what opens with it. The button's tooltip says
the check: a level is "checked" only when it is found in the open source, the
Map Pack, the tag store, or the saved folder's or loose map's own list
(`LevelCheck::Found`). Otherwise the open checks it
(`LevelCheck::Unchecked`, `ContinuePlan::check_line`). **Only the level**
opens the level without its documents and layout. When the source is gone,
**Find it** asks for the disc. If the same workspace is implicated in two
unexpected exits, **Start safe** stands beside **Carry on**
([frame.md](frame.md#the-session-and-a-safe-start)).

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
and when it changed. The workspace checkpoint keeps its undo and redo
stacks. If the journal contains a newer draft, Home offers that text.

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
in front of it. A plain launch and a relaunch reopen the workspace. Agents read the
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

**Games** lists every disc and folder ick reads levels from, and converts those
of Halo and Halo 3: [design/games.md](design/games.md). A level opened from it
leaves Games in the strip beside Home.

## Related

- [import](../cli/import.md): the scan, the kinds and the installs.
- [loading.md](loading.md): levels read off the UI thread.
- [studio-console.md](studio-console.md): the background jobs.
- [frame.md](frame.md): the frame the page leads into, the session and the safe start.
