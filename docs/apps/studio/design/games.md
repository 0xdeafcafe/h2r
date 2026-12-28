# Games

Status: Built. One list of every disc and folder there is, with what is in it, whether it opens, and what it needs next. "Not built" lists what is left.
Code: `crates/apps/studio/src/app/games.rs` (the list and what is done to it), `ui/screens/games/` (the page; `browser.rs` in the browser), `ui/kit/things.rs` (the rows, the banner and the level cards), `app/content_sources.rs` (the look in each place), `app/imports.rs` (what was converted), `api/games.rs` (`games.*`), `crates/tools/level-sources/src/facts.rs`, `crates/apps/ark-install/src/discovery.rs`, `crates/apps/ark-install/src/level_card.rs` (what a loose Halo 2 map says of itself). Tests: `app/games_tests.rs`, `app/games_start_tests.rs`, `app/games_away_tests.rs`, `app/games_keep_tests.rs`, `ui/screens/games/tests.rs`, `api/games.rs`.
Switch: none.

**File > Sources > Games** opens the page (`LinkPage::Games`, key `games`, body
`page:games`). So do Games at the foot of Home, a conversion in the status bar,
and every address and call that asks for `imports`.

```text
 [Add a game…] [Look in a folder…]  [All|Need you 1|Ready]            [search]
+------------------------------------------------------------------+  +-----------+
|      Game            Levels in it          State      Size       |  | Details   |
| Halo 2   opens as it is, straight from the disc                  |  |  banner   |
|  (o) Halo 2          15 campaign, 12 ...   * Ready    4.3 GB Open|  | the level |
| Halo 3   converted once, then opens like the rest                |  | Where it  |
|  (o) Halo 3          9 campaign, 11 ...    * 37%      7.3 GB     |  |  is       |
+-- Levels | Log --------------------------------------------------+  | Left out  |
|  picture cards: name, state                                      |  |           |
+------------------------------------------------------------------+  +-----------+
```

Converting is not a page of its own. A conversion is a state one of these games
is in, its results are levels in the same list, and its failures are fixed
where the game is. What a conversion writes and the `imports.*` calls are in
[imports.md](../imports.md). Cmd+F focuses the Games search. It matches games,
levels and the folders that hold them.

| Size | Points |
|---|---|
| A game | 36 in the full table and 40 in the compact list, with the location below the name and the full path in the tooltip |
| A group's heading | 24 |
| Levels pane | 268: two whole rows of cards under its title and tools, and over its tabs |
| A level's picture | 50 high |
| Details | the kit's right pane |

## Where the list is from

| Row | Its state is read from |
|---|---|
| A disc or folder in the disc folder, or in a place somebody added | the installer's look at it, and what the tag store has of its levels |
| A place that is not where it was | the list itself, which keeps what was there |
| Levels converted from a disc that is not here | the tag store |
| A disc or a file that is open and in no place | the open source |
| Campaign Evolved | the folder that was added; without one, a row that asks for it |

Under a game's heading the game itself is first, then the Multiplayer Map Pack,
then downloaded levels, and what was made for Windows last
(`Row::place_in_group`). Until one is picked, the first that needs you is; with
none, the first of the list.

With no games, the page asks for a disc and hides Levels and Details.

The list is `<data>/studio/games.json`: the places added, what was taken off,
and the levels left alone. Taking a game off takes nothing off the disk. The
places are looked in at the start and every 5 seconds.

## A game's name

A disc or folder is called by its kind (`app/games.rs`, `known_as`). A folder
with only the six levels Halo for Windows added is **Halo for Windows**,
though ick reads them from their Custom Edition files. One with a map
somebody made is **Halo Custom Edition**. Two folders with one name have the
folder's own name after it.

## A level's name and picture

Both are read from the game's files as they are, so a level has them before it
is converted (`map_cards::source_levels`, read once for each look at the
places). A level shows its map file's name only when nothing below names it: a
Halo 2 map as the file is, one of Halo or Halo 3 as words (`dark_forest` is Dark
forest). Its tooltip says the map file, and the search finds it by either
name. **Level details** in the card's menu shows the file name and a preview
when a picture is available.

A level has this one name everywhere: Games, Open level, the tabs, Home, the
Library, Play and the World panel all ask `app/level_names.rs`
(`App::level_name` for a map of a source, `App::name_of_map` for the map the
editor has open), whether or not its source is open. The names read are kept in
`<data>/studio/level-names.json`, by source, game and map file, so the next start
has them before it has read a disc. A source that is not there keeps the names
it had.

| Levels of | Name | Picture |
|---|---|---|
| Halo 2, the Map Pack | The menu's | The menu's |
| Halo 2, downloaded or for Windows | The one in the map itself: `needle` is Uplift, `street_sweeper` is District | The one in the map. One for Windows may have it in `mainmenu.map` or `shared.map` beside it |
| Halo | The shipped maps' (`imports_titles::known`) | `ui.map`'s |
| Halo Custom Edition | The shipped maps'. A map somebody made is called what its file is, as it was written | `bitmaps.map`'s, beside `ui.map`, for the shipped maps. A map somebody made has none |
| Halo 3, on the disc or downloaded | The shipped and the downloaded maps' (`imports_titles::known`), else the one its conversion wrote down (`[info.names]` in the store) | The disc's, else the official one that comes with ick |
| Campaign Evolved | The mission's, by the number of its container (`imports_titles::evolved_title`): `pakchunk230-windows` is The Silent Cartographer. A mission Halo has not is its number, such as E10 | None |

A level with no picture has the poster of its game.

Every map file of a game is a level but its menus and its shared files
(`imports_titles::no_level`). One that is not known to be of the campaign or of
multiplayer is listed as the others are.

## What each part does

| Part | Click | Else |
|---|---|---|
| **Add a game...** | Picks a disc image or a map file. A map file adds the folder it is in | A drop anywhere on the page does the same |
| **Look in a folder...** | Picks a folder and lists what is in it, to tick ([below](#looking-in-a-folder)) | |
| **All, Need you, Ready** | Which games are listed | |
| A game | Its levels below, its details beside | Twice: opens the level of it that was open last. Right click: what it needs, open, cancel a conversion, its log, show it in Finder, take it off. **Converted** shows what opens and the last conversion time when recorded. **Where converted levels are** shows the converted-level folder and lets you move it |
| The word at the end of a row | The one thing it needs next: Open, Convert, Update, Fix, Check again, Find, Add | |
| A level | Its state and what was left out, or the failure banner | Twice: opens it. Right click: open, start a level from it, convert it by itself, what was left out, leave it out, delete it, see its map file and preview |
| A level, dragged | Onto the tabs over the page: opens it. Onto the World's tab: brings the World in front after 0.6 s, where letting go opens it too. The card says why one can't be opened | |
| A box dragged from between level cards | Picks levels that can be converted or updated together | Shift adds. The primary shortcut modifier toggles. The box scrolls at the pane edge |
| A red line of the log | Picks its level | |
| **Remove from list...** | Asks, then takes the game off | Its disc, the levels converted from it and the packages stay. A line at the end of the list puts back what was taken off |

| Key | Does |
|---|---|
| ↑ ↓ | Through the games. → goes into the levels, where the arrows go through them; ← or Esc goes back |
| ⏎ | What the game needs next, or opens the level |
| U | Converts or updates the game, one level or the picked levels in the Levels pane |
| S | Starts a level from the one that is picked |
| R | Tries again what failed, and nothing else |
| N | The next one that needs you |
| L, E | The log; only what went wrong in it |
| D | Asks which converted levels of the game to delete |
| Z | Has deleted levels back |
| ⌫ | Takes the game off the list. On a level that is converted, deletes that level |
| ⌘O | Adds a game |

Details shows one level. S, ⏎ and ⌫ act on that level. U converts the picked
levels together when there is a box selection.

## The states of a game

| Dot | State | Shows | Next |
|---|---|---|---|
| Green | Ready | Its levels | Open |
| Green | Ready, in the game only | Halo 2 for Windows: the game plays it, ick does not open it | |
| Green | Converted, the disc is not here | Its levels | Open |
| Ring | Not converted | How many levels, that it is done once | Convert |
| Amber | Some converted | How many of them | Convert |
| Blue | Converting | The share, the level in progress, and how long is left | Cancel, or Open for a level that is ready |
| Ring | Next | Which game is before it | Open, for what was there before |
| Amber | From an older ick | How many open | Update |
| Red | Some failed | Which, why, and what to do | Fix |
| Red | It stopped | Why, and that what was done is kept | Fix |
| Amber | It could not be checked | | Check again |
| Amber | Not where it was | That what was converted still opens | Find |
| Grey | Not a game ick reads | Why | |

A game is from an older ick when a level of it is: one whose converter had
another version, or whose textures are gone (`ark_install::current_levels`). The
installer may also have something to look at when no level is older, such as a
disc that was moved; the game is Ready then.

## Converting

One conversion runs at a time (`Games::queue`). **Cancel** stops it at the
next level or file boundary and keeps the units that are already complete.
Each game uses the Halo 2 files prepared by the workspace. The status bar,
Output and the converting game's row menu offer cancellation while there is
work to stop.

| Asked for | Converts |
|---|---|
| **Convert**, **Convert the rest**, **Update** | The levels that are not there and those an older ick made. Two discs or folders of the same game are each done by themselves |
| **Convert it**, **Update it** on a level | That level |
| **Convert picked** in Levels | The visible picked levels eligible to convert, update or try again |
| **Try again** | The levels that failed. After a stop, whatever is left |
| **Convert it again** on a level, **Do all again** | That level, or all of them, from the start |

A level asked for while its game waits is added to what waits.

The converter says each level as it starts, so the one before it is done: it
turns green, and the share is the levels done of those to do
(`games::far_of`). How long is left is said from the second level on
(`games::time_left`). Each level that waits is taken to need as long as those
done of its kind, story or multiplayer, since a story level takes minutes and
the others do not. After the last level the lightmaps and textures of all of
them are finished, which has no measure: it says "Nearly done".

Each line of the log has the time it came, by the clock here, and a level's
heading says how long the level took under the pointer. The converters write
a line `  at <seconds>` before the lines of each second
(`h1_import::console::Lines`), which the page reads as a time and does not
show (`app::imports::log_all`).

| What the page says | What is true |
|---|---|
| "If you close ick, what is done is kept, and converting it again goes on from there" | Each file and level is written whole, and a level's entry last. A game or level that is finished is skipped the next time; the one that was being made begins again |
| "There is no room left on the disk. The levels already done are kept" | A file that could not be written whole is not there at all, so no level is half made |
| "Your own levels stay as they are" | A conversion writes its own files, and never a package |

## A level of your own

**Start a level from it...** asks what the new level is called, copies the
whole level into a map package of its own and opens it in the World.

| | |
|---|---|
| Where it is | `<data>/maps/<name>/`, as one that File > New scenario makes |
| Its name | What was typed; the map's own name is made of it, and never one there already |
| Save | Goes to it, since it is open from its package |
| In the game | Under Custom Maps |
| Its lighting | The level's own, which came with the copy: its `copy_of` keeps the light bake off it |
| Its textures | Halo 2's shared maps, so a Halo 2 disc has to be there |
| Not in the copy | What ick keeps by the level's name beside it: the sharper textures of a Halo 3 level |
| The level it is from | Only read. Converting it again changes nothing of the copy |

It is a package of its own and not an item of the one that takes new changes,
because an item can only change a map the game's own disc has.

## Deleting converted levels

**Delete levels...** in a game's row menu lists its converted levels with a tick
and the room each gives back. **Delete it** in a level card's menu does one.
This is for Halo and Halo 3,
whose levels are converted one by one with a receipt of what each reads.

| | |
|---|---|
| At once | The levels are in no list, here or in the game. Every file stays |
| **Undo** | Has the last ones back as they were, then the ones before. So does **Put it back** on one level, and converting it |
| The room they take | On a line under **Undo** and **Free it now**. It is worked out after the press, and moves no button as it comes |
| Their files go | When a conversion starts with less than 20 GB free, when the disk has less than 5 GB free, or with **Free it now** |
| Asked first | With less than 20 GB free, since they go at once and can't come back; and for a game whose disc is not here, since it can't convert them again |
| After that | They are grey, and are converted again only when somebody asks for them. An update of the game or **Do all again** leaves them |
| Refused | For the level that is open, and while levels of the same game are converted |

What goes is found from the converter's own index and level entries, never by
a name or a folder ([asset-store.md](../../../games/h1/asset-store.md#deleting-a-level)).

| Stays | Why |
|---|---|
| What another converted level reads | It would not open |
| Weapons, vehicles, characters and equipment, and all they read | Any level can have them |
| What a package, a level or anything else of the player's names, and all that reads | Theirs stay whole |
| Light bakes of one's own, and the pictures and skies kept for the level | ick did not convert them |

The room is worked out from the files, which takes a while the first time:
the page says so until then.

## Keeping converted levels elsewhere

What ick converted, of every game, is in one folder: `<data>/tags`. In a
game's row menu, **Where converted levels are** shows the folder. **Keep them
elsewhere...** picks another, such as one on a bigger disk, and moves what is
there. **Keep them with ick again** moves it back.

| Step | |
|---|---|
| Copies | each file under another name, reads it back, and gives it its own name once it is the same. Too little room is said before the first |
| Turns | to the new folder, once all of it is there. What changed meanwhile is copied first |
| Removes | the files that were copied, from where they were |

| While it moves | |
|---|---|
| Levels | open and play |
| Converting, deleting | wait until it is done |
| **Stop** | after the file it is on. **Go on** starts where it stopped, also after ick was closed |
| **Leave them where they were** | removes the copies, until ick has turned to the new folder |

When the folder can't be reached, the page says where it was, nothing is
converted, and nothing is written in its place. **Look again** is for a disk
that was connected, **Find it...** for a folder that has another name.

The light and the texture lists of Halo 3 levels, and the levels as the game
built them, stay in the data root (`lightmaps`, `materials`, `store`).

## A failure

The banner at the top of the details says what failed, why in one sentence, and
what to do. **Try again** converts the levels that failed and no others.
**Leave it out** ends the red without fixing it: the level stays in the list in
grey, and **Count it again** takes that back. **Show the log** brings the Log
pane to the front at the level.

Below it **Converted** says when that was and how many levels open, with
**Try again** and **Do all 6 again**, which makes every level from the start.

### A file that is missing

A Custom Edition level keeps its pictures and sounds in `bitmaps.map` and
`sounds.map` beside it. One whose conversion found neither there nor in
another folder of the list has **Find bitmaps.map…** or **Find missing files…**
in its banner, which picks a folder or a disc. **Try again** and **Show the log**
are in the game's row menu when the banner asks for files.

| Step | |
|---|---|
| Looks | in the folder and three deep in it, for a file of that name |
| Checks | that the file is whole, and that every level that lacks it finds its parts in it. A picture a level reads by its place in the file has to be a picture at that place, since one from another version of Halo gives wrong pictures and no error |
| Copies | under another name first, then to its own. One that is there already is never written over |
| Tries again | the levels that lacked it, once a look at the folder has the file |

The file itself dropped on the page, or picked with **Add a game...**, is
taken the same way.

What does not fit is not copied, and the page says why. This is the one time
ick writes in a folder of games.

## Looking in a folder

**Look in a folder...**, and **Look in Downloads** on the empty page, look in
the folder and its immediate subfolders on a worker. What is there comes up as
a list, **Found in Downloads**, before anything is added.

| A row | |
|---|---|
| Ticked | A disc or a folder of maps, with its game and how many levels it has |
| **Added already** | It is on the list, so it has no tick to give |
| Grey, with the reason | A kind ick does not read |

**Add 2** puts what is ticked on the list. Where the folder itself holds loose
maps and is ticked, what was left unticked inside it stays off the list.
A folder with no game in it says so. One dropped on the page is added whole.

## Campaign Evolved

Its row's details have what can be brought in: the level e10 as a grey box, and
its weapons and player. **See its files** lists what is in its containers in a
**Files** pane beside Levels. Its Container choice filters the same entries
table at every width, and selecting a tag opens its read-only facts and root
fields. **One file...** does so for one `.utoc` or
`.pak`, and **Definitions...** picks the folder that says how its tags are read
([import.md](../../../games/campaign-evolved/import.md#studio-import)).

## Narrow, and in the browser

| Where | Changes |
|---|---|
| A narrow list | Size moves to Details first. With less room the level count and headings disappear. The action stays in place and the tooltip keeps the full row, with when the game was converted and by which converter. |
| A window under 900 points wide | There is no column at the right. The lower half is one part, with Levels, Details, Left out and Log as its tabs. Moving or closing a pane there leaves the wide window as it was |
| Browser | The Halo 2 disc or folder that is open, then the discs of Halo and Halo 3 with the levels of the one that is picked: a tick, how it stands and Open on each, and Convert for those that are ticked. The converted levels are also with the disc's on Home. One disc of each game is held at a time. A pane at the right says that the disc stays on the computer, and what is only in the app |

## How it works

```text
App::poll_content (each frame, and each content call)
   |  first time: spawn "studio-content"
   v
watch(folder, places, data)                           worker thread
   |  Snapshot::gather_with(folder, None, places), Scan::fingerprint()
   |  differs from the last sent (or asked):
   |     ark_install::Ark::from_snapshot(snapshot, data) -> each kind's Install state
   |  mpsc -> Found { snapshot, states }
   |  wait 5 s, or a Rescan / Folder / Places ask
   v
App::games_rows() -> ui::screens::games
```

| Step | Does |
|---|---|
| The look | Only one whose fingerprint (each source's kind, path, size and time) differs from the last reaches the page, with each kind's install state from a dry run of its converter, the status `h2 import --list` prints |
| Open | `Action::OpenContent { kind, path, map }` for a Halo 2 disc, its downloaded levels, the Map Pack, and a Halo 1 map; the source opens first when another is open. A converted level is `App::open_store_level`. The level reads on the worker ([loading.md](../loading.md)) |
| Convert | The background job `install-content` with the source's id (`app/jobs/install.rs`), which runs `ark_install::Ark::for_source` ([import](../../cli/import.md#discovery-and-execution)). Its events are the job's log and the row's share. When it ends the worker looks again |

| Who | Does |
|---|---|
| `App::games_rows`, `games_picked`, `games_pick`, `games_show` | the list, what is picked in it, and Games on one of them |
| `App::games_add`, `games_moved`, `games_take_off`, `games_put_back` | the places |
| `App::games_look_in`, `games_found`, `games_add_found` (`app/games_look.rs`) | what a folder holds, ticked before it is added |
| `App::games_convert`, `games_leave_alone`, `games_open` | what is done with a game or a level |
| `App::games_start` (`app/games_start.rs`) | a level of one's own from another |
| `App::games_copy_in` (`app/games_shared.rs`), `h1_store::shared_maps` | a missing file, looked for, checked and copied |
| `App::games_keep_in`, `games_keeping` (`app/games_keep.rs`), `ark_install::keep` | the folder of the converted levels |
| `App::games_delete`, `games_undo_delete`, `games_free_room`, `games_room` (`app/games_away.rs`), `ark_install::away` | converted levels deleted, had back and removed, and their room |
| `games.list`, `games.add`, `games.take_off`, `games.convert`, `games.leave_alone`, `games.start_level`, `games.copy_in`, `games.keep`, `games.room`, `games.delete`, `games.undo_delete`, `games.free_room` | the same as [socket calls](../agent-api/agent-api-workspace.md#games) |
| `content.sources`, `content.install`, `content.list` | the disc folder and the package cards ([The disc folder](../agent-api/agent-api-workspace.md#the-disc-folder)) |

A source's id is its kind's slug and its path (`ce:/disc/ce`); a kind's slug
alone names it where there is one source of that kind. The install state is per
converter: the kinds of Halo 1 share one, and the Halo 2 disc and its downloaded
levels share the store's.

## Not built

| What | Why |
|---|---|
| Deleting the levels of Campaign Evolved, the Map Pack and Halo 2 for Windows | They are not converted level by level, so there is no receipt of what one reads |
