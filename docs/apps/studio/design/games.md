# Games

Status: Planned. One list of every disc and folder the owner has added, with
what is in it, whether it opens, and what needs doing.
Code: `crates/apps/studio/src/ui/imports_page.rs`, `crates/apps/studio/src/app/imports.rs`, `crates/apps/studio/src/app/content_sources.rs`, `crates/apps/ark-install/src/lib.rs`.
Switch: none.

```text
 [Add a game...] [Look in a folder...]  [All|Need you 1|Ready]            [search]
+------------------------------------------------------------------+  +-----------+
|      Game            Levels in it          State      Size       |  | the game  |
| Halo 2   opens as it is, straight from the disc                  |  |  band     |
|  (o) Halo 2          15 campaign, 12 ...   * Ready    4.3 GB Open|  | Where it  |
|  [ ] Downloaded ...  2 multiplayer         * Ready    142 MB Open|  | the level |
| Halo 3   converted once, then opens like the rest                |  | Left out  |
|  (o) Halo 3          9 campaign, 11 ...    * 37%      7.3 GB Open|  |           |
+-- Levels in Halo 3 ----------------------------------------------+  |           |
|  picture cards, ten a row: name, state                           |  | tabs      |
+------------------------------------------------------------------+  +-----------+
```

Converting is not a page of its own. A conversion is a state one of these games
is in, its results are levels in the same list, and its failures are fixed
where the game is. The `imports.*` calls and what they read are in
[imports.md](../imports.md).

| Size | Points |
|---|---|
| A game | 36, name over place |
| A group's heading | 24 |
| Levels pane | 238: two rows of cards |
| A level's picture | 50 high |
| Details | 304 |

## What each part does

| Part | Click | Else |
|---|---|---|
| **Add a game** | Choose a disc image, a folder or `.map` files | A drop anywhere on the page does the same |
| **Look in a folder** | Lists the games found in it, ticked, those already added not | |
| A game | Its levels below, its details beside | Twice: opens the level last open. Right click: open, show its files, convert again, take away |
| The word at the end of the row | The one thing it needs next: Open, Convert, Update, Fix, Find | |
| A level | Its state and what was left out | Twice: opens it. A drag on to the tabs does too |
| **Start a level from it** | A new level with this one's ground | |
| **Take away** | Removes what was converted, after asking | The disc, the folder and packages stay |

| Key | Does |
|---|---|
| ↑ ↓ | Through the games. → goes into the levels, ← back |
| ⏎ | Opens |
| U, N, L | Update or convert, the next that needs you, the log |

## The states of a game

| Dot | State | Shows | Next |
|---|---|---|---|
| Green | Ready | Its levels | Open |
| Ring | Not converted | How many levels, that it is done once | Convert |
| Blue | Converting | The share, and the level in progress. It can't stop part way | Open, for what was there before |
| Ring | Waiting | Which game is before it | |
| Amber | From an older ick | How many still open | Update |
| Red | Some failed | How many are ready, and which failed | Fix |
| Amber | The file has gone | That what was converted still opens | Find it |

The converter says the share and the level in progress, not which levels are
finished, so no level turns green until the whole game is done. A game converts
as a whole.

## A failure

The band at the top of the details says what failed, why in one sentence, and
has the button that puts it right. **Leave it out** ends the red without fixing
it. The log opens in the levels pane's place, at the line; a click on a red line
picks its level. **Try again** does only what failed.

## Narrow, and in the browser

| Where | Changes |
|---|---|
| Under 900 | The details go under the list, as **Levels, Details, Left out, Log**. The number of levels and the size go under the name |
| Browser | Discs open and their levels can be changed. Halo and Halo 3 need ick on the computer to convert, and Play is not there. The browser asks for the disc again each time |
