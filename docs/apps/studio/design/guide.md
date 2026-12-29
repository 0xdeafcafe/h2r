# The guide

Status: Built. Sound has a numbered diagram. Where a topic has no illustration the guide uses its name and icon.
Code: `crates/apps/studio/src/app/guide.rs` (the pages, the ten things to make and what a try opens), `crates/apps/studio/assets/guide/` (the pages' words), `crates/apps/studio/src/app/practice.rs` (Practice), `crates/apps/studio/src/ui/screens/guide/` (`begin.rs` Getting started, `opens.rs` its right pane, `page.rs` a page, `tree.rs` the list, `first.rs` the first steps, `tools.rs` the document bar, `illustration.rs` examples), `crates/apps/studio/src/ui/kit/prose.rs` (its parts), `crates/apps/studio/src/ui/guide.rs` (icons, the steps' words, what is new). Tests: beside each, `ui/screens/guide/tests.rs`, `app/practice_tests.rs`, `api/guide.rs`.
Switch: none.

A page of the strip (`LinkPage::Guide`, key `guide`), opened by **Help > The
guide** (F1), **Read** on [Home](start.md) and `shell.open {page: "guide"}`.
Its address names the page, `guide:sound`, so Back and Forward go between
pages. Its tab has the name of the page.

```text
+-- Guide -------+--------------------------------------------+ What it opens +
| [ search     ] | First steps                    3 of 4 done |  picture      |
| Getting started|  [disc] [level] [change] [play]            |  what you make|
| > Make      10 +--------------------------------------------+ What you will |
| > The editors  | What do you want to make?                  |  do    1 2 3 4|
| > Keeping ...  |  [card] [card] [card] [card] [card]        | It opens      |
| Every key      |   Read  Try it                             | Needs         |
| When something |  [card] [card] [card] [card] [card]        |  Read  Try it |
|   is wrong     |                                            | Practice      |
+----------------+--------------------------------------------+---------------+
```

## Getting started

| Part | Press | Notes |
|---|---|---|
| A first step | Its button goes there: Games or Home for the disc, the level picker, the level, Play | The first that is not done stands out. Each ticks itself (`App::first_steps`), and its button's tooltip says when |
| A card | Picks it. The right pane says what is done, what opens and what is needed | Its picture is a level's or [the game's own](../component-kit.md#the-games-own-pictures) for its kind, and with no disc its small icon |
| **Read** | Its page | Space |
| **Try it** | The real editor, on something of the disc | Return. Its tooltip says what it opens and needs. Off with the reason: no disc, a level opening, or changes that are not saved |

Arrows go between the cards, Escape goes to Home, Cmd+F to the search
(`app::shortcuts`, "Guide"). Five cards stand side by side, or three, or two:
no word is cut.

**On this page** shares the right dock with **What it opens**. Pick a heading
to scroll to it, or a topic to reveal its card and show what a try opens.
In the right pane the Sound and Voice previews show the waveforms of two example clips from
the project. It lists the Practice package alongside what the
exercise opens on the computer. The browser and desktop use the same picture sources as Home.

## The list of pages

**Search the guide** over the list leaves the pages that have every word typed,
in any order, the last one half typed or a letter wrong (`guide::saying`). It is
the search [Guilty Spark](../spark.md#how-it-finds) answers from: one index
(`app/guide/index.rs`), of the pages alone in the browser. An address may name a
heading after its page, `guide:tags/what-a-weapon-fires`, and the page opens
there.

## A page

The document bar follows the same history as Back and Forward. It shows
the path to this page. **Copy page** (C) puts its text on the clipboard,
including the generated list on **Every key**. **Fit page** (F) hides and
restores the Guide panes.

The Sound article centres on a picture of the
editor with its two example waveforms. Its numbered parts correspond
to the descriptions in **What is where**. The shortcuts under each article
and on **Every key** come from the current shortcut table. The guide also
lists the keys used by controls that already have focus.

The words of an editor's page are a text file in
`crates/apps/studio/assets/guide/`. They are the only guide there is: the pages on
GitHub are written from them ([On GitHub](#on-github)).
The first line is its title and the next what is done there. Then come its head
and its sections:

| In the file | On the page |
|---|---|
| `opens: a; b` | The ways to open the editor |
| `keys: sound` | The keys of that place, read from the shortcut table |
| `next: voice = why` | **Read next** |
| `- *Name*: about` | A name and what it is, side by side |
| `1. *Name*: about` | A numbered step |
| `- words` | A note in a box |
| `*Save*`, `` `Cmd+S` `` | A name in bold, a key in a cap as this keyboard writes it |

A test reads every file and refuses a page that leads to one that is not there.
Another refuses a row such as `*Game > Running game > Session*` that the menu bar does
not have. The names of buttons and tools are not checked: search `assets/guide/`
for one when you change it.

A page of something to make has its words in `TOPICS`, and **Every key** comes
from the shortcut table. The page of an editor that something is made in has
**Try it** too.

## On GitHub

`cargo xtask studio-docs` (`crates/tools/xtask/src/studio_docs.rs`) writes [ick's home page](../README.md)
and [its guide](../README.md#the-guide). It reads the sources and builds nothing. `--check` writes nothing and
fails when a page is out of date, and runs in CI beside the crate table.

| On GitHub | Written from |
|---|---|
| A page of the guide | Its file in `assets/guide/`: menu items and buttons in bold, keys in code, **Read next** as links |
| Getting started | `STEPS` of `ui/guide.rs` and `TOPICS` of `app/guide.rs` |
| Every key | `app/shortcuts.rs` |
| The home page | `crates/tools/xtask/src/studio_docs/home.md`, with the table from `assets/guide/features.toml` |

`features.toml` has a line for each thing a person can do in ick: what it is,
where it is, its keys, what of it the browser has and the methods an agent uses. The command refuses a menu item, key, page
or method that ick does not have.

It also refuses a page of the window, a menu item or a place with keys that no
line names, so a new one needs its line in the same change. What the browser
has is not checked: read `crates/apps/studio/src/web/gated.rs` and
`crates/apps/studio/src/ui/screens/mod.rs`.

## Practice

**Try it** (`Action::TryIt`) makes the package **Practice** (`ick-practice`)
if there is none, has saves go to it, opens the level the topic is tried in
and then its editor. The disc is never written to, and no other package gets a
save while Practice does.

| Button | Does |
|---|---|
| **Save to ... again** | Saves go to the package they went to before the first try |
| **Start it again** | An empty Practice in its place |
| **Throw it away** | No Practice. Saves go where they went before |
| **Put Practice back**, in the status bar | The one last taken away, in the place of the one there is |

What is taken away is kept in `<data>/studio/practice-before` until the next is.
Each is refused while something is not saved, since an unsaved change belongs to
the package it was made for. A level that is open keeps what it shows until it
is opened again, and the status bar says so.

## In the browser

The same pages. A try is on the level that is open, so what needs another
editor says **Not in the browser**. There are no packages, so there is no
Practice: the pane says how to keep a copy.

## Agent API

| Does | Call |
|---|---|
| The pages, or the words of one | `guide.read` |
| Try it | `guide.try` |
| Practice, and its buttons | `guide.practice` |
| Show the Sound card on Getting started | `shell.open {"page":"guide:start/sound"}` |
| Show a page | `shell.open {page: "guide:sound"}` |

## What each page is to hold

A page is written when its editor is finished and has been looked at in the real
window. Until then its place in the list is grey and says so.

| Page | For | Its own sections | From |
|---|---|---|---|
| Getting started | The first ten minutes | The four steps, the ten cards | [start.md](start.md) |
| **Make** | | | |
| A level | Ground, a base, weapons, starts, played | Start from one, or from nothing; the ground; a base; starts and weapons; play | [world.md](world.md), [blockout.md](../blockout.md) |
| A building | Rooms that fit | Pieces, doors, stairs, light, put it in a level | [building-tool.md](../building-tool.md) |
| Sky and fog | Turn day to night | The hour, sun and moon, clouds, mist, look at it from the ground | [water-and-sky.md](../water-and-sky.md), [clouds-editor.md](../clouds-editor.md) |
| A model or a vehicle | Change a Warthog and drive it | A new look, a part, how it breaks, how it drives | [model.md](model.md) |
| Colours and textures | Recolour a level, paint a weapon | Many at once, paint on the model, the wrap, this level only | [colour.md](colour.md), [wrap.md](wrap.md) |
| A sound | Trim a gate and hear it there | Trim, fade, even out, put it in | [sound.md](sound.md) |
| A voice line | A new line, and their mouth | Whose voice, the words, takes, the mouth, where it plays | [voice.md](voice.md) |
| A cinematic | Three shots with a line in them | Shots, people, words, music, play it | [cinematic.md](cinematic.md) |
| A HUD | Move the shield bar | A piece, split screen, a state, a menu's words | [hud-ui.md](hud-ui.md) |
| A game type | Rules from a sentence to a game | A rule, a test, options, play it with friends | [game-types.md](game-types.md) |
| **The editors** | | | |
| Level | Everything in a level | Moving about, picking, adding, layers, Show, checks | [world.md](world.md) |
| Geometry | Walls and floors | Points, edges and faces; cut, push, join; making it solid; what the game needs | [bsp-editing.md](../bsp-editing.md) |
| Ground and paint | The land and what grows on it | Shaping, handles, water, weather, the other half, layers, things | [ground.md](../ground.md) |
| Building | Rooms from pieces | Pieces, sets, doors, light | [building-tool.md](../building-tool.md) |
| Sky, fog and light | The air over a level | Pieces of a sky, sun and moon, clouds, mist, baking light, Retail and Evolve | [water-and-sky.md](../water-and-sky.md), [lighting-editor.md](../lighting-editor.md) |
| Model | One thing and its parts | Looks, Damage, Shape, Wrap, Bumps, bringing one in | [model.md](model.md), [wrap.md](wrap.md) |
| Rig and animation | Bones and clips | Pose, bones, match, a clip, its events | [rig.md](rig.md), [animation.md](animation.md) |
| Material | What a surface does | Its pictures, shine, glow, see-through, moving ones | [material.md](material.md) |
| Effect | Sparks, smoke, explosions | Parts, time, where it starts, its sound and light | [effect.md](effect.md) |
| Picture | Painting | Layers, brushes, decals and stripes, glow and bumps, on the model, sizes the game takes | [picture.md](picture.md) |
| Sound | One sound on tracks | Tracks, changes, goes into, in the game | [sound.md](sound.md) |
| Voice and lips | Lines and mouths | Voices, takes, the mouth by hand, what was measured | [voice.md](voice.md), [lips.md](../lips.md) |
| Cinematic | One timeline | Shots, people, face, camera, sound, subtitles | [cinematic.md](cinematic.md) |
| HUD and menus | What is flat over the game | Pieces, states, shapes, menus, packages | [hud-ui.md](hud-ui.md) |
| The game in a headset | How it feels to wear it | Looking round, comfort, holding a gun, the buttons, whether it is smooth | [vr.md](vr.md) |
| Game types | Scripts | Words of the language, options, tests, publishing | [game-types.md](game-types.md) |
| Tags | Every field | Units, names, lists, links, changing it in 3D, Preview, a command pane | [tags.md](tags.md) |
| **Keeping and sharing** | | | |
| Packages | Where work is kept | What is in one, this level only, changes, history, sharing | [package.md](package.md) |
| Games | Your discs | Adding, converting, what was left out, fixing one that failed | [games.md](games.md) |
| Playing and trying | From ick to the game | Play, bots, changes while it runs, on another machine | [editor-play.md](../editor-play.md) |
| Consoles, phones and headsets | Putting it on one | An Xbox, a phone, a headset, how long each takes | [vr-editor.md](../vr-editor.md) |
| For the original Xbox | Halo 2 from 2004, on a console | What the file leaves out, the two files, the two ways the game finds a map, what only a console can show | [xbox-export.md](../xbox-export.md) |
| Assistant and review | Having an agent do some of it | Signing in, asking, looking at what it made, deciding | [assistant.md](../assistant.md) |
| **At the end** | | | |
| Every key | One list to print | By editor, with a search | The key table ick reads |
| When something is wrong | From what you see to what to do | By symptom: won't open, looks wrong, no sound, won't play, looks different in the game | What ick says, and its checks |
