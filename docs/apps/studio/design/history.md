# History

Status: Partly built. The page and its parts are drawn on an invented
history, in every state below. It reads no real history yet, so the page
that opens for a person is still [the project's Git page](../project-history.md).
Code: `crates/apps/studio/src/ui/screens/history/` (`History`), `crates/apps/studio/src/app/past.rs` (`Past`, `Book`, `Entry`, `Detail`, `Ask`), `crates/apps/studio/src/app/past/rows.rs` (`of`), and the kit's `moment.rs`, `compare.rs`, `compare/`, `delta.rs`, `either.rs`, `when.rs` in `crates/apps/studio/src/ui/kit/`.
Tests: `crates/apps/studio/src/headless/past_shots.rs` (a picture of every state), and in the files above.
Switch: none.

History answers three questions in one place. What changed? Who did it? Can I
have it back? It is one list of everything that was done, in plain sentences
with a picture each. Pick one and it shows the thing itself before and after.
Going back is a new entry, so nothing is ever lost.

There is nothing to set up. The first edit is the first entry.

What a package changes of Halo 2 is another question. That is on
[the package's page](package.md).

## The page

```text
+-History------------2 waiting-+-------------------------------------------------------------+
| [Find in History           ] | Battle rifle has a longer barrel [a]  [Undo it][Look at it then]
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
| ...                          | Barrel length   0.42 -> 0.55 m   [====|==  ]     Undo it     |
|                              | [Save point...]  | .|.<>||  .|| | .|||.  <>|.||     v  Now   |
|                              | [Try something]  | 12 Dec    | Yesterday | Today            |
+------------------------------+--------------------------------------------------------------+
 The arrows go from entry to entry                      2 waiting for you | 1 not saved | 214 entries
```

| Part | What it is |
|---|---|
| The list | Everything, the newest first, 332 wide. A search and three filters stand on it: what, who, which package |
| The words | What the entry did, as a sentence. The label beside them renames it |
| The line under them | Who, when, how many edits, which package, and what took it back |
| The cards | One for each thing the entry changed, when there are more than one |
| The picture | The thing before and after |
| The values | What changed as names and units a form uses, each with its own **Undo it** |
| The strip of time | Every entry from left to right, evenly apart, with its days and save points. Drag it to look at an earlier time |

The picture gets the room. The cards go first when there is little, and the
values take four rows until **Show all**. There is no bar of tools and no
pane at the right.

## The list

| Group | Holds |
|---|---|
| **Waiting for you** | What an assistant or another agent made in a copy. It is in no package until it is kept |
| **Now, not saved** | Edits that are made and not saved |
| **Today**, **Yesterday**, **Friday**, **12 December** | What was saved, by day |

A day has sittings. A sitting ends when nothing was done for an hour, and its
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

## Before and after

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

There is nothing to list, so there is no list. No path is asked for.

```text
                               (clock)
                   What you change shows here
   Every change is kept from the first one, with a picture of it before and after
                          [Open a level]
```

### Waiting for you

What an assistant made is shown like any other entry, with what it was asked
for and a field to say what to change. **Keep this one** leaves a part out.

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
that entry. Nothing can be edited. Later entries stand faint in the list. The
two sides are **Then** and **Now**.

```text
+(i) This is how everything was, 26 December 21:14   [Back to now] [Bring this back...]+
|    Nothing can be edited here. What came later is still in the list and stays there. |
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
| **Undo it** at a value | Takes that value back alone |
| **Do it again** | Puts back what was undone |
| **Look at it then** | Shows everything as it was after it, read only |
| **Bring this back...** | Makes everything as it was then |
| **Bring back only this** | Makes one thing as it was then |

Each of them but **Look at it then** makes a new entry.

A save point is a moment with a name, such as "Before the new base". `S`
makes one. ick makes one by itself before a build, a replace, an import, an
assistant's work and going back.

**Try something** works on in a copy. At the end it is kept or dropped.

## Keys

The list has them in `app/shortcuts.rs` (`Context::History`).

| Key | Does |
|---|---|
| Up, Down | The entry above, the entry below |
| Left, Right | Moves the line |
| `1`, `2`, `3` | Line, side by side, blink |
| `K` | Keeps what waits, or saves what is not saved |
| Delete | Undoes the entry, or discards what waits |
| `T` | Looks at everything as it was then, and back |
| Escape | Back to now |
| `S` | Makes a save point |
| F2 | Renames the entry |
| `/` | Finds |

## How it works

`Past` (`App::past`) holds the list (`Book`), what each entry that was looked
at changed (`Detail`), and what the page shows (`Page`). The page draws it and
holds nothing else but the zoom and what is being typed. Every press is an
`Ask`. `Past::turn` answers one that only changes what is shown, and
`App::run_past` does the rest.

`rows::of` makes the list's rows from the book, the filter and the hour. They
are made again when one of those changes. Only the rows in sight are drawn.

## Not verified

- It is drawn on an invented history only (`ui/screens/history/sample.rs`).
- Nobody has worked with it.

## Related

[Component kit](../component-kit.md), [Changes](changes.md),
[the project's history](../project-history.md),
[the package's journal](../../../tools/workspace/package-journal.md).
