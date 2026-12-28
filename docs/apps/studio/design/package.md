# Package

Status: Built. What a package changes in the game, before and after, what it
is made of, its words, and the way it gets to a game, to a file and to Xbox
Live. The pictures before and after have been drawn on invented ones only.
Code: `crates/apps/studio/src/ui/screens/package/` (`Package`; `beside.rs`, the pane beside a document; `browser.rs`, the browser's Sharing pane), `crates/apps/studio/src/ui/screens/changes/` (`Changes`; `cards.rs`, `compare.rs`, `rows.rs`, `levels.rs`), `crates/apps/studio/src/app/past/holds.rs` (`Holds`, `App::value_out`), `crates/apps/studio/src/app/changes_view.rs` (`ChangesPage`), `crates/apps/studio/src/app/package_doc/document.rs` (`receipt`), `crates/apps/studio/src/app/package_doc/manifest.rs` (`picture`), `crates/apps/studio/src/app/package_share.rs` (`check`, `recipe_of`), `crates/apps/studio/src/app/live_account/send.rs` (`publish`, `list`), `crates/apps/studio/src/api/packages.rs`.
Tests: `crates/apps/studio/src/ui/screens/package/tests.rs`, `crates/apps/studio/src/headless/package_page_shots.rs` (a picture of every state), `crates/apps/studio/src/app/past/holds.rs`, `crates/apps/studio/src/app/package_share_tests.rs`, `crates/apps/studio/src/api/tests/packages_tests.rs`.
Switch: none.

```text
 [Save] [Work on it] [On] | [Send to a game v] [Share] [Export v] | [More v]            [Find in the package]
+-Packages-----+-------------------------------------------------------+-About--Sharing: 1 to put right-+
| Yours, in    | [What it changes|Levels|What it is made of] | [As a   | +-----------------------------+ |
| order      3 |  list] | [Move to][Turn off][Take out]  [Its history] | |      (its picture)          | |
|  Reach BR 14 | v Levels                                            1 | +-----------------------------+ |
|  Unsorted  5 | +----------+                                          | v Words                         |
|  Night   off | | (picture)|                                          |   Name         Reach BR         |
| With the     | | Coast    |                                          |   Description  ...              |
| game       2 | | 4 values |                                          | v Who made it                   |
|  ...         | +----------+                                          | v Changes                    14 |
|              | v Models                                            2 |   14 changes, all saved         |
|              | +----------+ +----------+                             |   [Its history]                 |
|              | | (picture)| | (picture)|                             |                                 |
|              | | Rifle    | | Crate Off|                             |  while a card is picked, this   |
|              | +----------+ +----------+                             |  pane is of what is picked      |
|              +-Before and after--------------------------------------+                                 |
|              | [Line|Side by side|Blink] | + - [ ]                   |                                 |
|              | +---------------------------+ 3 values changed        |                                 |
|              | | Halo 2     |  The package | Barrel 0.42 > 0.68 Undo |                                 |
|              | |        <   |   >          | Scope  Short > Long Undo|                                 |
|              | +---------------------------+ ...                     |                                 |
+--------------+-------------------------------------------------------+---------------------------------+
 Return opens it where it is edited. Shift and Command pick more                 9 things | 3.3 MB
```

## What it changes

What is different from Halo 2 with the package on. A card for each thing, with
its picture as the package makes it, under the sort of thing it is: levels,
skies, objects, models, textures, menus and HUD, sounds, scripts, words,
values, other files. Two changes of one tag are one card. The corner of a card
says how its changes stand when the game doesn't get them all.

Pick a card and **Before and after** has it large, as Halo 2 has it and as the
package makes it: a line to drag across, side by side, or blink. A sound is two
waves to play. A script is its lines. It is the same picture that
[History](history.md) shows of an entry. Its values stand beside it, each with
**Restore value**, which makes that one value the game's own again. That is a new
entry of History, so it can be undone too. A value whose change also adds or
takes away an element of a list goes only with its whole change, and says so.

Before is the game with nothing of this package, whatever was saved on the way.
A file the package brings, such as a script, has no before.

| Gesture, key | Does |
|---|---|
| Click, the arrows | Shows it before and after. **About** is of what is picked |
| Shift, Command and click | Picks up to it; picks it as well |
| Double-click, Return | Opens it where it is edited: the tag on that field, on a level that has it, or the item's own page |
| M, **Move to** | Puts what is picked in another package, or in a new one, as a save would (`App::move_rows`). What can't move stays, and the Log says why |
| O, **Turn off** | The package keeps it and the game does without. A file has no switch of its own: the package's is its switch |
| Delete, **Take out** | Out of the package. Its files stay, and History puts it back |
| Command+A, Escape | Every one shown; none |
| Left, Right in Before and after | Moves the line |
| 1, 2, 3, 4 | What it changes, its history, Levels, What it is made of |

**As a list** has a row for each value in place of the cards: the game's, the
package's, the levels it is for and how it stands. A press on a column's head
sorts by it: down, up, then by tag again.

| A change is | When |
|---|---|
| On | The game gets it |
| Off | The package keeps it and the game does without |
| Overridden | A package that loads later sets the same field |
| Waiting for a reload | The game that runs gets it when its level is loaded again |
| Skipped on 1 level | A level holds another value than the change was made for, or lacks the tag |

On the package that gets the saves, what is edited and not saved stands first
(`App::unsaved_rows`): a press goes to it, and the mark at its end saves it.

A picture is drawn once its card is in sight, one at a time, by a Studio with
no window, and kept on disk ([history.md](history.md)). It needs the player's
own disc, and a model needs an open level that has it. Until then a card has
the icon of its sort, and **Before and after** says what is missing. A weapon
has a picture on its card and none before and after: its values show nothing
that can be seen.

## Levels

What each level gets: a band per level, the one that is open unfolded. Its
fields that end up other than the disc's, the other changes that reach it, and
the changes it skips with why. Changes resolve as the build resolves them
(`workspace::patches::resolve`), so what is skipped here is skipped in the
build. Until the game's tags are read, only the open level and those a change
names are listed, and the page says so. It is one package alone.
`package.diff` answers for the whole load order.

## The other packages

At the left, yours in the order they load, then those that come with the game.
A press opens another one's page. Where two set the same field, the one that
loads last has the last word: **Load it earlier** and **Load it later** change
that (Option+Up, Option+Down). Each row has a switch, and saves go to the one
marked **Saves go here**. **New** makes a package. **Import** reads a `.h2pkg`
and says what it would do before anything is written.

Unsorted holds what was saved with no package chosen. It can't be exported or
released: its changes are moved into a package first.

## What it is made of

A card an item, by what it is: levels, models and animation, pictures and
materials, sounds, tags, menus and HUD, game types, other. The picture is the
item's own file, or the level it is for. Everything else has the icon of its
kind. A package that comes with the game shows this alone.

| Gesture | Does |
|---|---|
| Rest on a card | Its kind, its levels, its path and the first values it changes |
| Click, Return | Opens it where it is edited, in the open level when it is for that one |
| Right click | Open, Take out |
| Delete | Takes it out. Its file stays in the folder |

What stops it from building stands above the cards, each with its reason. The
other views say the first of them in a line.

## Beside a document

**Package** is the third tab at the left, after Level and Library: what is in
the package saves go to, as a tree, in the groups of **What it is made of**. A
press on an item opens it where it is edited, and one on the package opens its
page. **Its history** goes to [History](history.md) with this package alone.

## The tools

| Tool | Does | Off when |
|---|---|---|
| Save | Saves every open edit into the package being worked on | Everything is saved |
| Work on it | What is saved from here on goes in it | It comes with the game |
| On, Off | Whether the game and the World have it | It comes with the game |
| Send to a game | Builds it on a level and plays it, in Studio's own game or the paired one. Its own levels are first in the list | It is off, or no disc is open |
| Share | Opens the Sharing pane. It sends nothing | It comes with the game |
| Export | One `.h2pkg` file, or its folder | It comes with the game, or it is Unsorted |
| More | Checks it, builds every level it changes | |

## About

| Part | Holds |
|---|---|
| Picture | A PNG or JPEG of at most 512 KB, or what the World's view shows. Kept in the package as `picture.png` or `picture.jpg`. Its menu also leads to the [open level's own picture](level-picture.md) |
| Marks | Built from your disc, comes with the game, what you save goes in it, off and why |
| Words | Name, description, and the ID that never changes |
| Who made it | Makers, release, day, page, notes |
| Changes | How many, how many are not saved, and the way to its [history](history.md) |
| Saved entries | Each save with its author, time, levels and changed rows, in [History](history.md#saved-entries) |
| Show its folder | Opens the local package's folder on the desktop |
| Keep in Git | Repository controls for a local package that is safe to share ([Keep a package in Git](../project-history.md#keep-a-package-in-git)) |

While something it changes is picked, the pane is of that: what it sets, its
levels, the levels that skip it, the packages that set the same field, and what
can be done with it. Escape has the package again.

A field is written when it is left or on Return. Escape leaves it as it was.

## Sharing

The pane says everything that keeps the package here at once, each with a
button that puts it right. Nothing is sent before **Share** is pressed, and
nothing is sent while one reason stands.

| It says | Button |
|---|---|
| It, or a named file in it, is [built from your own disc](../structure-pack.md#built-from-your-disc) | |
| A named file is one of the game's own | Show it |
| A folder in it that a package can't hold | |
| What the build found wrong with it, by item | Show it |
| Something only the built-in packages hold | Show it |
| What Live's own check of the document refuses (`live_proto::packages::check`) | Fill it in |
| Nobody is signed in to Live | Sign in |

These are worth knowing and stop nothing: edits that are not saved, no
picture, no description, nobody named as its maker, packages it needs that
don't come with the game, and models, which Live takes only from accounts an
admin approved.

What is in a shared package never changes. Sharing it again after a change to
that adds another beside it. The pane says which one Live has:

| Live has | It says | Button |
|---|---|---|
| None of it | Not on Live | **Share** sends its files, then the document |
| The same contents, words and picture | On Live as it is here, and since when | **Share** sends nothing |
| The same contents with another title, description or picture | Its description is newer here, naming each part that is | **Update on Live** sends those, and the picture's file when it is a new one |
| The same contents with another credit | Its credit is newer here | **Share** is off: Live keeps the credit it was shared with |
| Only other contents | How many older ones, and the last one's day | **Share** sends its files, then the document |

A `PackageId` leaves out the title, description, picture and credit, so Studio
compares those with Live's own copy (`GET /v1/packages/{id}`). **Update on
Live** (`PUT /v1/packages/{id}/words`) leaves its id, its day and what is in it
as they are. The pane then says what went, and that Live has it as it is here.
A credit is what the publisher signed for at the share, and an admin can
correct it. It goes along with the next change to what is in the package.

A package built from the disc is shared as its recipe, which others build
from their own disc. `recipe_of` is where a recipe comes from. It has none to
give, so such a package stays on this Mac and the pane says so.

## In a browser

The same page, over the packages in the page's own files
([web-editor.md](../../studio-web/web-editor.md#packages)). An item of a level
opens in the World while its level is open, and the page says which level to
open while it is not.

| Part | In a browser |
|---|---|
| Send to a game | Off: a page can't start a game |
| Build every level | Builds a level at a time out of the visitor's disc ([web-editor.md](../../studio-web/web-editor.md#a-package-built)), and opens Sharing. Off with no disc open |
| Sharing | Says that Live is reached from `h2studio`, with **Export**, or why the package is not given out. Below it **Build every level**, or **Stop** and how far the build is, then what was built: a level a row, with **Download** or why it was not built |
| Export | One `.h2pkg`, as a download. One built from the disc is refused, so it never leaves the page |
| Picture | A PNG or JPEG. The view and the level's own picture are off |
| A level's card | Has the icon of its kind: the page does not read the main menu's pictures |
| What it changes | The cards, the list, the values and a script's lines. Nothing is drawn before and after |
| Keep in Git | Available in the desktop app |

## States

| State | The page |
|---|---|
| Nothing in it | Says that what is saved while working on it goes here |
| Nothing is picked | **Before and after** says to pick a card |
| It is off | Says so over the cards: the game has none of this |
| It comes with the game | Every field and every change is off, and says why |
| A search with no match | Says so |
| Sharing | A bar of the files Live has, in the pane |
| The last thing done | The status line has what it did, or why it was refused |

## Keyboard

| Key | Does |
|---|---|
| Tab, arrows, Return | Every card, tool and field |
| ⌘Return | Sends it to a game, on the level picked last |
| Delete | Takes the item out |
| Escape | Leaves a field as it was |

## Calls

`package.*` do all of this ([the calls](../agent-api/agent-api-workspace.md#packages)).
`package.share.check` answers what the Sharing pane shows. `package.share` and
`package.share.words` (**Update on Live**) are the owner's alone.

## For an agent

`change.page` reads what the package shows and sets it. Its `history` view opens Saved entries in History. `things` are the cards,
each with the changes that make it, its values beside the game's and how its
picture stands. `change.revert` with a `value` is **Restore value**. `change.disc`
answers Levels, and `change.move` moves
([agent-api-workspace.md](../agent-api/agent-api-workspace.md#changes)).

## Limits

- A change that sets values of several things is one change: picking a card
  picks all of it.
- A sound that is given by its settings (`.sound.yaml`) shows them as lines.
