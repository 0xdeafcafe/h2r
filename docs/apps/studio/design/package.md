# Package

Status: Built. What a package changes in the game, before and after, what it
is made of, its words, and the way it gets to a game, to a file and to Xbox
Live.
Code: `crates/apps/studio/src/ui/screens/package/` (`Package`; `beside.rs`, the pane beside a document; `share.rs`, the Sharing pane; `browser.rs`, the levels the browser built), `crates/apps/studio/src/ui/screens/changes/` (`Changes`; `cards.rs`, `compare.rs`, `rows.rs`, `levels.rs`), `crates/apps/studio/src/app/past/holds.rs` (`Holds`, `App::value_out`), `crates/apps/studio/src/app/changes_view.rs` (`ChangesPage`), `crates/apps/studio/src/app/package_doc/document.rs` (`receipt`), `crates/apps/studio/src/app/package_doc/manifest.rs` (`picture`), `crates/apps/studio/src/app/package_share.rs` (`check`, `recipe_of`), `crates/apps/studio/src/app/live_account/shapes.rs` (`shares`, `rewords`), `crates/apps/studio/src/app/live_account/send.rs` (`publish`, `list`), `crates/apps/studio/src/api/packages.rs`.
Tests: `crates/apps/studio/src/ui/screens/package/tests.rs`, `crates/apps/studio/src/headless/package_page_shots.rs` (a picture of every state), `crates/apps/studio/src/app/past/holds.rs`, `crates/apps/studio/src/app/package_share_tests.rs`, `crates/apps/studio/src/api/tests/packages_tests.rs`.
Switch: none.

```text
 Packages             What it changes | Levels | Files       Its history    Find in the package
                      Line | Side by side | Blink          On the model | Texture      Selected change
 Yours, in load order +----------------------+----------------------+                   Values
                      | Halo 2               | Package              |                   Levels
 With the game        |                      |                      |                   Actions
                      +----------------------+----------------------+
                      Subject                      Move to   Take out
                      Changes in <package>
                      All | Levels | Textures | Scripts       As pictures | As a list
                      [Picture] [Picture] [Picture] [Picture]
```

## What it changes

What is different from Halo 2 with the package on. A card for each thing, with
its picture as the package makes it. The dock below the comparison shows
the package name in its heading. Filter it by kind. The figures count subjects
in the current search. Kinds include levels,
skies, objects, models, textures, menus and HUD, sounds, scripts, words,
values, other files. Two changes of one tag are one card. The corner of a card
says how its changes stand when the game doesn't get them all.

Pick a card and **Before and after** has it large, as Halo 2 has it and as the
package makes it: a line to drag across, side by side, or blink. A sound is two
waves to play. A script is its lines. It is the same picture that
[History](history.md) shows of an entry. Its values stand underneath, each with
**Restore value**, which makes that one value the game's own again. That is a new
entry of History, so it can be undone too. A value whose change also adds or
takes away an element of a list goes only with its whole change, and says so.

Before is the game with nothing of this package, whatever was saved on the way.
A file the package brings, such as a script, has no before.
The selected change shows where it applies, which levels lack a tag or
skip a value, and where coverage is unknown. Levels covers the whole package.

| Gesture, key | Does |
|---|---|
| Click, the arrows | Shows it before and after and opens its **Selected change** details |
| Shift, Command and click | Picks up to it; picks it as well |
| Double-click, Return | Opens it where it is edited: the tag on that field, on a level that has it, or the item's own page |
| T | Switch between the model and the texture when both are available |
| B | Cycle between line, side by side and blink |
| G, L | Cycle through kinds, switch between pictures and a list |
| M, **Move to**, drag to a writable package | Puts what is picked in another package, or in a new one, as a save would (`App::move_rows`). What can't move stays, and the Log says why |
| O, **Turn off** | The package keeps it and the game does without. A file has no switch of its own: the package's is its switch |
| Delete, **Take out** | Out of the package. Its files stay, and History puts it back |
| Command+A, Escape | Every one shown; none |
| Left, Right in Before and after | Moves the line |
| 1, 2, 3, 4, 5 | What it changes, its history, Levels, Files, Sharing |

**As pictures** and **As a list**, at the end of the bar, choose how the
changes are shown. **As a list** has a row for each value in place of the cards: the game's, the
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
(`App::unsaved_rows`). A press goes to it. Hover or focus the row to see
the save action at its end. Group counts share one right edge. An eye
beside a group turns its changes off or on. At narrow widths the table
leaves out detail columns and keeps their contents in the row tooltip.

**Changes** at the foot of the window lists these unsaved edits from every
page. It also lists saved changes that the running game takes on a reload.
The tab counts both groups. A waiting row opens its package. In a browser
the tab counts the unsaved edits.

A picture is drawn once its card is in sight, one at a time, by a Studio with
no window, and kept on disk ([history.md](history.md)). It needs the player's
own disc, and a model needs an open level that has it. Until then a card has
the icon of its sort, and **Before and after** says what is missing. A weapon
has a picture on its card and none before and after: its values show nothing
that can be seen.

**On the model** uses the open level twice. The left load order excludes
the selected package. The right includes it. Both render the same model
with the same camera, rest pose and lighting through the model preview.
Studio checks the base colour image at a drawn material slot on each side.
If either side cannot resolve it, **Texture** shows the available flat
pictures and explains why. A new picture has no original.

A drop shows the destination before any changes move. Return moves the
selection, M picks another destination and Escape cancels. Each package
records its part of the move in History. Items that could not move stay
in the source package and the Log explains why.

## Levels

Each level has a folding row. The open level starts unfolded. Its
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
that (Option+Up, Option+Down). Hover or focus a package to see its eye.
A crossed eye stays visible while the package is off. Fixed packages
have no switch. Saves go to the one marked **Saves go here**. **New** makes a package. **Import** reads a `.h2pkg`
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
It is read on a thread when a package is written, and what it had stands until
then.

On a package's own page the same tab is the list of packages, titled
**Packages**: yours in load order and those that come with the game.

## The tools

| Tool | Does | Off when |
|---|---|---|
| Save | Saves every open edit into the package being worked on | Everything is saved |
| Work on it | What is saved from here on goes in it | It comes with the game |
| On, Off | Whether the game and the World have it | It comes with the game |
| Send to a game | Builds it on a level and plays it, in Studio's own game or the paired one. Its own levels are first in the list | It is off, or no disc is open |
| Sharing | Opens the listing and its checks. It sends nothing | It comes with the game |
| Export | One `.h2pkg` file, or its folder | It comes with the game, it is Unsorted or it holds geometry from the disc |
| More | Checks it, builds every level it changes | |

## About

| Part | Holds |
|---|---|
| Picture | A PNG or JPEG of at most 512 KB, or what the World's view shows. Kept in the package as `picture.png` or `picture.jpg`. Its menu also leads to the [open level's own picture](level-picture.md) |
| Marks | Built from your disc, comes with the game, what you save goes in it, off and why |
| Words | Name, description and the ID that never changes. An empty description takes one row and grows into a multiline editor when you type |
| Who made it | Makers, release, day, page, notes |
| Changes | Counts of all and unsaved changes. **Its history** opens [History](history.md) for the package |
| Show its folder | Opens the local package's folder on the desktop |
| Saved entries | Each save with its author, time, levels and changed rows, in [History](history.md#saved-entries) |
| Keep in Git | Repository controls for a local package that is safe to share ([Keep a package in Git](../project-history.md#keep-a-package-in-git)) |

While a change is picked, **Selected change** shows what it sets, its levels,
the levels that skip it, the packages that set the same field and the
available actions. **About** remains available beside **Selected change** or
**Sharing**. Escape clears the change selection.

Leaving a field keeps the edit. Return keeps a single-line field or adds a
line break to Description and Notes. Escape restores the original text.

### AI notes

On desktop the right pane has an **AI notes** tab for editable packages.
Each note folds under its author. Edit or remove a note there, or add one
under **On this computer**. Leaving a field keeps it, Escape cancels and
U undoes the last note edit on that package. Undo also restores the author.
Notes stay local and never go into the package or its listing.

## Sharing

The listing shows the picture, title, description and credit together.
Title edits the package name and leaves its ID alone. Drop a PNG or JPEG up to
512 KB on the picture or open its menu. Changing the listing sends nothing.
Everyone on Live can see and install it. **Share on Live** sends in one press.

The Sharing pane groups stops above notes and lists the levels from the same
check as Levels. A stop disables sending. The shelf below the listing opens as
pictures when the package is ready and as a table when sharing is blocked.
Switch between them to see the same selection of kinds. The table shows each
file's own findings, keyed by source and manifest index even when filtered or
sorted. A red error mark identifies a blocked file. Right-click a file to open it
or take it out.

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
| None of it | Not on Live | **Share on Live** sends its files, then the document |
| The same contents, words and picture | On Live as it is here, and since when | **Share on Live** sends nothing |
| The same contents with another title, description or picture | Its description is newer here, naming each part that is | **Update on Live** sends those, and the picture's file when it is a new one |
| The same contents with another credit | Its credit is newer here | **Share on Live** is off: Live keeps the credit it was shared with |
| Only other contents | How many older ones, and the last one's day | **Share on Live** sends its files, then the document |

A `PackageId` leaves out the title, description, picture and credit, so Studio
compares those with Live's own copy (`GET /v1/packages/{id}`). **Update on
Live** (`PUT /v1/packages/{id}/words`) leaves its id, its day and what is in it
as they are. The pane then says what went, and that Live has it as it is here.
A credit is what the publisher signed for at the share, and an admin can
correct it. It goes along with the next change to what is in the package.

A package marked as holding disc geometry, or containing a file with that
mark, stays local. Studio refuses publication, upload and export. Moving a
marked item carries the mark to the destination. Studio has no recipe to send
in place of this geometry.

## In a browser

The same page, over the packages in the page's own files
([web-editor.md](../../studio-web/web-editor.md#packages)). An item of a level
opens in the World while its level is open, and the page says which level to
open while it is not.

| Part | In a browser |
|---|---|
| Send to a game | Off: a page can't start a game |
| Build every level | Builds a level at a time out of the visitor's disc ([web-editor.md](../../studio-web/web-editor.md#a-package-built)), and opens Sharing. Off with no disc open |
| Sharing | The same check, and **Share on Live** as the account the site has signed in ([web-editor.md](../../studio-web/web-editor.md#live)). During a build it shows progress and **Stop**. Afterwards each level has **Download** or its reason for refusal. |
| Export | One `.h2pkg`, as a download. One built from the disc is refused, so it never leaves the page |
| Picture | A PNG or JPEG. The view and the level's own picture are off |
| A level's card | Has the icon of its kind: the page does not read the main menu's pictures |
| What it changes | The cards, the list, the values and a script's lines. The texture comparison uses the open level and its available pictures |
| Keep in Git | Available in the desktop app |

## States

| State | The page |
|---|---|
| Nothing in it | Says that what is saved while working on it goes here |
| It is read for the first time | The pane and each view say so in one quiet line. The bar works |
| What is wrong with it is looked for | The page is there, the last findings stand, and the status line says **Checking the package** |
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
