# Captures

Status: Built. The films, the screenshots and the clips as pictures, a film on
its timeline, and a screenshot large. It is drawn on invented films in the
tests; no real film session has been played in it.
Code: `crates/apps/studio/src/ui/screens/captures/` (`Captures`), `crates/apps/studio/src/app/films/gallery.rs` (`Key`, `Only`, `Facets`, `trim_clip`, `step`), `crates/apps/studio/src/api/films.rs` (`films.page`).
Tests: `crates/apps/studio/src/ui/screens/captures/tests.rs`, `crates/apps/studio/src/app/films/tests.rs`, `crates/apps/studio/src/headless/frame_shots.rs` (`films_and_screenshots_render_the_browser_player_and_viewer`), `crates/apps/studio/src/headless/narrow_pages.rs`.
Switch: none.

What is read from the disk, the film session and its limits are in
[films.md](../films.md).

```text
 [All 34][Films 24][Screenshots 10][Clips 6]  Order [Newest first v]            [Find a capture] [Again]
+-Show---------------+--------------------------------------------------------+-Properties-----------+
| 12 of 34         x | v Today                                              3 | +------------------+ |
| v Levels         9 |  +----------+ +----------+ +----------+               | |    (picture)     | |
|   Ascension      4 |  | (picture)| | (picture)| | (picture)|               | +------------------+ |
|   Lockout       12 |  |     10:12| |     15:05| | 1280x720 |               | [     Watch it     ] |
|   ...              |  | Lockout  | | Ascension| | Zanzibar |               | v Game               |
| v Players       18 |  | Slayer...| | CTF ...  | | 10:11 ...|               |   Level      Lockout |
|   Chief         24 |  +----------+ +----------+ +----------+               | v Players          8 |
| v Folders        2 | v Yesterday                                          8 | v Clips            2 |
|   data          30 |  +----------+ ...                                      | v File               |
+--------------------+--------------------------------------------------------+----------------------+
 Return opens it. Shift and Command pick more                                      1 picked | 34 shown
```

## The library

Each stands with its picture, its name, how long or how large it is, and one
line. They stand under their days, or under their levels when the order is by
map. A film's picture is a screenshot taken from it, or else its level's.

| Gesture | Does |
|---|---|
| Click, or the arrows | Picks it. Shift picks all up to it, Command one more |
| Double-click, Return | Watches a film, opens a screenshot, plays a clip in its film |
| Right click | Open, open without playing, its film, its level, rename, its file, delete |
| Command+A, Escape | All that is shown; none |
| Delete | Deletes what is picked. Files are asked about first |

**Show** narrows it to a level, a player or a folder, with how many each has.
The numbers follow the kind and the search, not what is already picked in
Show, so another level is one press away. With nothing in the folders there is
no Properties pane.

## A film

```text
 [Free][Follow][First person]  [Chief v]                                      [Take a picture]
+-Captures--+--------------------------------------------------------+-Properties-+
|  (list)   |                    (the game's picture)                |            |
+-----------+--------------------------------------------------------+            |
| [|<][<][>][>>]  Speed [1x v]  [Start here][End here][Save]           [Fit] |            |
|            0:00      1:00      2:00      3:00                      |            |
| Kills      |    '         '  '        '                            |            |
| Clips      |   [ Clip 1 ]            [ Triple kill ]               |            |
+--------------------------------------------------------------------+------------+
```

A film can be opened without playing it (**Open without playing**, or a press
in the list at the left). Its tab takes the film's name from that list. Its
timeline works then too: a clip is marked, named, moved, trimmed and deleted
with no game running. **Watch** starts the film's
own game. Kills, camera controls, speed and **Take a picture** need playback.
The frame fits the available space at its own aspect ratio.

The left pane groups films, screenshots and clips in picture rows. Films and clips
show their duration at the right. Screenshots show the time they were taken when it
is known. Search and refresh work without closing the film. **All captures** or B
returns to the gallery.
Picking a clip keeps its bounds in Properties beside the game's details,
players and other clips. The recording time uses the local clock, with
**Today** or **Yesterday** for recent recordings. **Start here** and **End here**
mark a new clip.
The file's reveal row also has a menu to request deletion.
On the web, Studio explains that playback needs the desktop game.

| Key | Does |
|---|---|
| B | Back to all captures |
| Space | Plays or pauses; starts the game when none has the film |
| Left, Right | 10 seconds back, on |
| `,` and `.` | A tick back, on |
| Home, End | Its start, its end |
| `-` and `=` | Slower, faster |
| I, O | A clip starts here, ends here |
| C, X | Save the clip, clear the marks |
| T | Stop the film |
| P | Takes a picture |
| 1, 2, 3 | Free camera, follow, first person |
| F | The clip picked, or the whole film |
| Delete | Deletes the clip picked |

In Free, a drag on the picture looks and W A S D, Q and E move, faster with
Shift. A press on a kill goes three seconds before it.

**Fit** at the right of the Timeline toolbar frames the selected clip, or
the whole film when no clip is selected. It stays visible when the other
tools move into the overflow menu.

A clip on the timeline drags whole or by its ends and is written once, when it
is let go. Its name, start and end are fields in Properties. Every edit of a
clip is a step of Undo. The clips are Theater's own list, so a step is refused
once Theater has written that list since, and the page reads it again.

## A screenshot

Drag moves it, the wheel goes nearer, a double-click changes between all of it
and its own size (F and 0). The arrows go to the ones beside it in the
library's order. **Open the level here** puts the World's camera where the
picture was taken, for a picture that says where that was.

## What it asks before

| It asks | When |
|---|---|
| Stop the running game? | A film is to be watched while Studio's game runs |
| Delete? | A film or a screenshot is among what is picked. A clip alone is not asked about: Undo puts it back |

## For an agent

`films.page` reads what the page shows and sets it: the kind, the order, the
search, what it is narrowed to and what is picked
([films.md](../films.md), "Interfaces"). No method deletes a film or a
screenshot: they are the owner's recordings.
