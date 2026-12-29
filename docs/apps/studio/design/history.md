# The History page

Status: Partly built. The page reads what was really done, and goes back.
What is not built yet is [listed](#not-built).
Code: `crates/apps/studio/src/ui/screens/history/` (`History`), `crates/apps/studio/src/app/past.rs` (`Past`, `Book`, `Entry`, `Detail`, `Ask`) and the files under `app/past/`, `crates/tools/workspace/src/journal/back.rs` (`State`, `unwind`), and the kit's `moment.rs`, `compare.rs`, `compare/`, `delta.rs`, `either.rs`, `when.rs` in `crates/apps/studio/src/ui/kit/`.
Tests: `crates/apps/studio/src/headless/past_shots.rs` (a picture of every state), and in the files above.
Switch: none.

History answers three questions in one place. What changed? Who did it? Can I
have it back? It is one list of everything that was done, in plain sentences
with a picture each. Pick one and it shows the thing itself before and after.
Going back is a new entry, so nothing is ever lost.

Before the first edit, open a level or make a save point. The level card
returns to World. The list and timeline appear with the first entry.

What a package changes of Halo 2 is another question. That is on
[the package's page](package.md).

## The page

```text
+-History------------2 waiting-+-------------------------------------------------------------+
| [Find in history           ] | Battle rifle has a longer barrel [a]  [Undo it][Look at it then]
| [Everything][Anyone][Every v]| You, yesterday at 21:14, 3 edits. In Reach BR                |
|=Waiting for you============2=| +----------+ +----------+                                    |
| [pic] Outpost by the ruin    | |  [pic]   | |  [pic]   |   a card for each thing it changed |
|  o    The assistant, 14:02   | |Rifle     | |Scope     |                                    |
|=Now, not saved=============1=| +----------+ +----------+                                    |
| [pic] Moon set lower         | [Line|Side by side|Blink] | + - [ ] | what moved             |
|=Today======================4=| +---------------------------+------------------------------+ |
|  14:10 to 15:32              | | Before                    |                        After | |
| [pic] Hill by the ruin raised| |                           |                              | |
|       You, 15:32, 12 edits   | |        the thing          |          the thing           | |
| <> Before the new base --14:58 |        as it was         <|>         as it is            | |
|  09:05 to 09:40              | |                           |                              | |
| [pic] Battle rifle hits harder +---------------------------+------------------------------+ |
|=Yesterday==================9=| 3 values changed                                             |
| ...                          | Barrel length   0.42 -> 0.55 m   [====|==  ]     Restore value     |
|                              | [Save point...]  | .|.<>||  .|| | .|||.  <>|.||     v  Now   |
|                              | [Try something]  | 12 Dec    | Yesterday | Today            |
+------------------------------+--------------------------------------------------------------+
 The arrows go from entry to entry                      2 waiting for you | 1 not saved | 214 entries
```

| Part | What it is |
|---|---|
| The list | Everything, the newest first, in a 332-point pane. Search and three filters stand above it: what, who and which package. In a pane made narrower the filters go on to another line |
| The words | What the entry did, as a sentence. The label beside them renames it |
| The line under them | Who, when, how many edits, which package, and what took it back |
| The cards | One for each thing the entry changed, when there are more than one |
| The picture | The subject named in the comparison bar fills the document width |
| The values | Aligned pairs in 24-point rows below the picture, in two columns when there is room. Each separately restorable value has a **Restore value** action |
| The strip of time | A 44-point ruler in the 60-point footer. It shows saved entries from left to right. Blue marks the selection and gold marks save points. Drag to look back. Now has its own mark |

The picture gets the room. The cards go first when there is little, and the
values take four rows until **Show all**. There is no bar of tools and no
pane at the right.

## The list

Fold a group by its heading. Its count stays visible. Navigation follows the visible entries. A save point has a name and a gold line. The strip still covers the full saved history.

| Group | Holds |
|---|---|
| **Waiting for you** | What an assistant or another agent made in a copy. It is in no package until it is kept |
| **Now, not saved** | Edits that are made and not saved |
| **Today**, **Yesterday**, **Friday**, **12 December** | What was saved, by day |

A day has sittings. A sitting ends when nothing was done for an hour and a half, and its
hours stand over it when the day has more than one. A save point is a line
with a gold diamond across the list.

An entry is what was done together. Its sentence is written from the edits:

| Edits | Sentence |
|---|---|
| One value of a weapon | Battle rifle hits harder |
| Heights of the ground near an object with a name | Hill by the ruin raised |
| A sky and its moon | Night sky, moon low |
| Several objects of one kind | 4 crates moved |
| Nothing it has words for | Battle rifle: 3 values |

A person's own words win. Empty, the entry gets its own back.

| Mark | Means |
|---|---|
| Blue dot | It waits for you |
| Yellow dot | It is not saved |
| Faint | It was undone, or it is later than what is looked at |

## Saved entries

**Its history** on a package opens History filtered to that package. **Saved
entries**, in the package's About pane and in History for a package, opens
every save on its own. Each row says who saved it, when, how many rows it
changed and which levels it reaches. Search by name, author, level or field.
Choose **Anyone**, **You** or **Agents**, or press a column heading to sort.

Pick a save and press F2 to rename it. Return or leaving the field keeps
the name. Escape cancels the draft and keeps Saved entries open.
Copy on a focused save row copies its visible columns.

Follow a related save or undo the picked save. Its rows show the game's
value and the value before and after the save. Pick a text row to see its
lines, with additions and removals marked. Up, Down, Page Up, Page Down,
Home and End move through the lines. Hold Shift to extend the selection.
Copy takes the lines picked, or all the lines. Escape clears a line
selection before closing the dialog. Undoing an individual save adds
another. If a later save wrote the same place, the reason stands by the save.

## Before and after

An entry with several things has a card for each. In a short window a picker
keeps every thing in reach and leaves room for the picture.

| Thing | Shown as |
|---|---|
| Level, object, sky | One view of the level that has the change in it, before and after. Things that moved have a box where they stood (dashed) and where they stand |
| Model | The model from its own three quarters, in one light |
| Texture | Its own pixels, up to 32 points for one |
| Menu, HUD | The screen as the game draws it |
| Sound | Two waves on one scale, each with **Play**. A press on a wave plays from there |
| Script | Its lines in two columns, or in one. Lines that are the same are folded |
| Anything else | Its values alone |

There are three ways to look at a picture:

- **Line**: one lies over the other, with a line to drag across.
- **Side by side**: both at once. They zoom and move together.
- **Blink**: one after the other, 0.8 seconds each. With reduced motion a
  press changes them.

The wheel, a pinch, `+` and `-` go nearer and farther. `0` is all of it. Near,
a drag moves the picture. Where a thing was not there before, its side says so.

## Every state

### The first time

With no entries, **Open a level** opens the level picker. If a level is
open, the same place offers **Save point…**, also available with `S`.

```text
                               (clock)
                   What you change shows here
   Every change is kept from the first one, with a picture of it before and after
                          [Open a level]
```

### Waiting for you

What an assistant made is shown like any other entry, with what it was asked
for and a field to say what to change. **Keep this one** leaves a part out.
The review state filter at the foot of the **Everything** menu also finds
proposals after a verdict or a request for changes. **View > Review** opens
History on proposals.

A proposal's detail has its note, its target and the controls for what it is.
Pictures can be made again. Concept boards have Key, Pick and Settle, and
look proposals have the measured outlines to confirm. **Open it** goes to
an editable target. The owner gives the verdict in History.

```text
Outpost by the ruin [a]                                          [Keep] [Discard]
The assistant made this, 27 December 14:02, 9 edits. In Reach BR
(o) You asked: "a small outpost by the ruin, two crates in front"
[Say what to change                          ] [Send]
+----------+ +----------+ +-Left out-+
| Outpost  | | 2 crates | | Lamp     |
+----------+ +----------+ +----------+
[Line|Side by side|Blink] | + - [ ] |                          [x] Keep this one
```

### Now, not saved

```text
Moon set lower [a]                                               [Save] [Undo it]
Not saved, 2 edits. In Reach BR
```

### A sound

```text
Before    |.|||||||||||..|||.....                         |
1.20 s    |                                               |
[>]
After     |.|||||||||||||||||||||||...|||....             |
1.65 s    |                    ^ where it plays           |
[>]        0 s        0.5 s        1 s        1.5 s
```

### A script

```text
[Side by side|In one]
  Before                              |  After
   12  on kill(player, victim)        |   12  on kill(player, victim)
 - 13    score(player, 1)             | + 13    score(player, 2)
                                      | + 14    say("Double")
   14  end                            |   15  end
  ... 24 lines that are the same      |
```

### Looking at the past

A drag on the strip, or **Look at it then**, shows everything as it was after
that entry: a card for each thing that changed since, in whichever package.
What was changed and changed back is not there. Later entries stand faint in
the list. The two sides are **Then** and **Now**. Another entry picked is
looked at the same way.

```text
+(i) This is how everything was, 26 December 21:14   [Back to now] [Bring this back...]+
|    Below is what changed after it, then and now. What came later stays in the list.  |
+--------------------------------------------------------------------------------------+
[Line|Side by side|Blink] | + - [ ]                              [< Bring back only this]
```

Escape, `T`, or the right end of the strip goes back to now.

### A clash

Going back can change a place that changed again since. Both ways stand side
by side and a person picks one. It is never refused. Where nothing clashes
this is not shown.

```text
2 places changed again since. Choose what stays     All as they are   All as they were
 Barrel length   A value
 +-(o)-0.60 m--------------------------+  +-( )-0.42 m--------------------------+
 |     As it is. You, today 11:20      |  |     As it was, 12 December           |
 +-------------------------------------+  +--------------------------------------+
 Hill by the ruin   The level
 +-( ) [pic] As it is. The assistant --+  +-( ) [pic] As it was ----------------+
 +-------------------------------------+  +--------------------------------------+
------------------------------------------------------------------------------------
[Bring it back] [Cancel]   Choose for 1 place more
```

### A search

The list keeps its days, and has only what fits every word. Where nothing
fits, it says so and offers **Show everything**.

```text
| [warthog                 x] |
|          (glass)            |
|  Nothing has "warthog" in it|
|      [Show everything]      |
```

### Narrow

At 1000 wide the list keeps its width. The values go from two columns to one
from 860 points of document down, and the cards go when the picture would have
less than 180 points.

## Going back

| Button | Does |
|---|---|
| **Undo it** | Takes this entry back and keeps what came after it |
| **Restore value** | Takes that value back alone |
| **Do it again** | Puts back what was undone |
| **Look at it then** | Shows everything as it was after it, read only |
| **Bring this back...** | Makes everything as it was then |
| **Bring back only this** | Makes one thing as it was then |

Each of them but **Look at it then** makes a new entry. A value or a thing
goes back even where it changed again since, for that is what was pressed. The
status line says so, and what it was over is in the list. **Bring this back**
does the same with everything. Undo of a whole entry asks first
([A clash](#a-clash)).

What waits is kept or discarded. Discarded, it stays in its day, and **Put it
back** has it wait again. What is not saved goes back by Undo, so Redo has it
again. Where an editor has its own Undo, the page brings that editor to the
front.

An open level shows what went back at once. An unsaved edit of the same value
stays, and a notice says what the package has there now
([editor-tags.md](../editor-tags.md), "The document").

**Open it** brings what the entry changed to the front, where it is edited.

A save point is a moment with a name, such as "Before the new base". `S`
saves everything and makes one. It holds the last change every package had, so
going back to it is exact. **Forget it** takes it off the list and changes
nothing else. Until ick closes it stands in its day as undone, and **Put it
back** puts it back. The one that something is tried from can't be forgotten.

ick makes one by itself before a package is built for every level, before a
map takes another's place or gets a new structure, before a file or a package
is brought in, before an assistant's work is kept, and before going back. Files that are brought in
one after the other have one. It makes none where nothing changed since the
last one. It keeps the newest 100 of its own, and every one that a person made
or renamed.

A file that is brought in is an entry of its package, and **Undo it** takes
the file out again. A package from a file that takes the place of one with the
same id is one entry too, so the old one comes back whole. A package that was
not here before starts with no history: it is off until it is turned on.

A sound or music that is replaced again keeps the file it had, so **Undo it**
has that one back. The same holds for a mix, a mouth, and the words of a line.
The game plays it once its map is loaded again.

**Try something** saves everything and marks the moment. Then a person works
and plays as always. The page says since when, with **Keep it** and **Drop
it**. Drop it, and everything goes back to that moment as a new entry, so what
was tried can be brought back too. What was not saved in the level goes back
by Undo, and Redo has it.

### Maps

A map made here is no package with a journal: its level is a folder. When
another map takes its place, or a mesh takes the place of its structure, the
level as it was is kept whole
([In place of another map](../editor-scenario.md#in-place-of-another-map)),
and that is an entry.

| What was done | Reads as | **Undo it** |
|---|---|---|
| A new map got its name | "Yard was replaced by another map" | Puts the earlier map back, with its labels and what packages had for it alone |
| A mesh took the place of its structure | "Yard has a new structure" | Puts the level back as it was. Its labels, and what packages have for it, stay |
| One of them was undone | "Undid: Yard has a new structure" | Does it again |

- The whole level goes back, with what was edited in it since. How it was
  until then is kept too, so **Do it again** has it.
- The last three of each kind are kept for a map. An entry whose level is gone
  says so when it is undone.
- A save point knows which level each map had. **Bring this back** puts those
  back first, then the packages.
- A map that is open with unsaved edits stays as it is, and so does everything
  else. Save them or let them go first.

## Versions saved outside Studio

Versions saved outside Studio in a package's own folder appear by author.
One shows up to 60 files before and after. The controls for those versions
are in [the package's About pane](../project-history.md#keep-a-package-in-git).

## Keys

The list has them in `app/shortcuts.rs` (`Context::History`).

| Key | Does |
|---|---|
| Up, Down | The entry above, the entry below |
| Left, Right | Moves the line |
| `1`, `2`, `3` | Line, side by side, blink |
| `+`, `-`, `0` | Zoom in, zoom out or fit the focused picture |
| `K` | Keeps what waits, or saves what is not saved |
| Delete | Undoes the entry, or discards what waits or a save point |
| `O` | Opens what the entry changed |
| `T` | Looks at everything as it was then, and back |
| Escape | Back to now |
| `S` | Makes a save point |
| F2 | Renames the entry |
| `/` | Finds |

## How it works

`change.timeline` reads the History list and sets a selection and comparison mode. The same selection drives the list, document and strip. It leaves verdicts to the owner. See [the agent calls](../agent-api/agent-api-workspace.md#changes).

`Past` (`App::past`) holds the list (`Book`), what each entry that was looked
at changed (`Detail`), and what the page shows (`Page`). The page draws it and
holds nothing else but the zoom and what is being typed. Every press is an
`Ask`. `Past::turn` answers one that only changes what is shown, and
`App::run_past` does the rest.

```text
 journal.yaml of each package --+
 what waits (app::review) ------+
 what is not saved -------------+--> past_follow --> Book --> rows::of --> the list
 points.json -------------------+        |
 git log, on a thread ----------+        +--> Source of each entry
                                                 |
                    past_detail(key) ------------+--> Detail --> the document
```

| File | Does |
|---|---|
| `app/past/read.rs` | Reads the book when something in it changed, a journal only when that journal did. Changes of one save, within 3 seconds, are one entry |
| `app/past/kept.rs` | A journal as it was read last: its changes, the entries they are, and what the file was known by |
| `app/past/pages.rs` | Reads long journals on a thread, from the newest change back |
| `app/past/says.rs` | Writes the sentence from the rows |
| `app/past/detail.rs` | Makes the things and their values from the rows. A field changed twice is one value, from the first to the last |
| `app/past/level.rs` | Reads what stands in a level and changed, from the two states of its document |
| `app/past/shots.rs` | Says which pictures are drawn of an entry, in what order, and puts them on the page and in the list |
| `app/past/shoot.rs` | Draws them and keeps them on disk |
| `app/past/act.rs` | Does what a press asks for |
| `app/past/points.rs` | The save points, in `<data>/studio/history/points.json`. They are of this machine |
| `app/past/maps.rs` | The maps that were replaced and came back, in `<data>/studio/history/maps.json` |
| `app/past/waits.rs` | What waits for a verdict |
| `app/past/commits.rs` | The commits |
| `app/past/alone.rs` | The browser, where nothing waits and there is no Git |

A value reads as its form writes it (`app/field_says.rs`), with no map open:
an angle in degrees, a number with its unit, and a choice, a switch or a tag
by the name its picker lists. A package keeps an angle in radians, a change
set in degrees. A field that no definition has is shown as it stands.

What a file was like before and after is in its package's journal
([`journal.blobs/`](../../../tools/workspace/package-journal.md)). One file is
read a frame: the one in front first, then those of the first 12 cards. What
the last 24 entries changed is held, and 600 small pictures.

### Pictures that are drawn

A texture is its own picture. A level, an object, a model, a sky, a menu and
a HUD are drawn, before and after, when they are first in sight:

```text
 an entry in sight --> its package as it was, twice   (journal::back)
                            |
                            v
        a Studio with no window opens the level with it (studio_proto::own)
                            |
                            v
        two pictures, from one camera --> kept on disk --> the page, the list
```

| What changed | What is drawn |
|---|---|
| Things in a level | The level, from where they can be seen. What moved is marked where it stood and where it stands |
| A level's sky, water or fog | The level, from where it opens |
| A model or an object | The model, in the open level's light |
| A weapon, equipment or a projectile | Once, as it is: its numbers do not show |
| A menu or a HUD | It, on the open level or the main menu |

- The package is drawn alone, on the player's own disc. What other packages
  do to the level is not in the picture.
- Both pictures have one camera. A thing that went out of its sight has both
  drawn again from farther away.
- The entry that is looked at goes first, then the list, the newest asked for
  first. The other Studio starts with the first picture and ends when none
  was wanted for 45 seconds.
- Pictures are kept in `studio/history/` of the cache directory by the hash
  of all they were drawn from, up to 512 MB. The ones not seen for longest go
  first. Deleting the folder loses nothing: they are drawn again.
- A tag that names no level is drawn in the open one. With none open the page
  says so.
- The browser draws none. It has no second Studio.

A step back reads the package as a `State` (its patches and its manifest),
puts rows back in it, and writes what is different as one change. The files
and the manifest are written together or not at all. No change is ever taken
out of a journal.

### Thousands of entries

| | |
|---|---|
| Journals of 128 KB or less together | read as the page asks for them |
| Longer ones | read on a thread, 200 changes of each package first, then twice as many each time. The list shows what there is, and the status says "so far" until all of it is |
| A journal that got longer | only the new changes are read from their text. The others are known by the mark of theirs |
| A save | puts its change after the others. It reads none of them |
| The rows | `rows::of` makes them from the book, the filter and the hour, again when one of those changes. Only those in sight are drawn |
| The strip of time | draws no more entries than it has points across, and always the first of a day and the save points |

The browser has no other thread and reads a journal whole. Two tests hold
this with 20,000 entries: one counts the changes that are read
(`app/past/pages.rs`), one the entries that are on the page
(`headless/past_shots.rs`).

## Not built

- What is not saved, or waits for a verdict, has no picture of the level or
  the model before and after. Its values show.
- A menu or a HUD that a package brings as files of its own has no picture.
- A thing of a level's document can't be put back alone. The whole edit of
  the level can.
- **Look at it then** shows what is different. The open level itself stays as
  it is now.
- A map that was replaced has no picture before and after. What it holds is
  said in words.

- A game that is converted is no entry. Converting it again makes the same
  levels again, and the Games page has a deleted one back
  ([games.md](games.md)). It could be one by a log beside `maps.json`, with
  **Undo it** and **Do it again** as the Games page's own delete and put back.

## Not verified

- Nobody has worked with it.

## Related

[Component kit](../component-kit.md), [Package](package.md),
[the package's journal](../../../tools/workspace/package-journal.md).
