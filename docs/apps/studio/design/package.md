# Package

Status: Built. What is in a package as pictures, its words, and the way it
gets to a game, to a file and to Xbox Live.
Code: `crates/apps/studio/src/ui/screens/package/` (`Package`; `beside.rs`, the pane beside a document; `browser.rs`, the browser's Sharing pane), `crates/apps/studio/src/app/package_doc/document.rs` (`receipt`), `crates/apps/studio/src/app/package_doc/manifest.rs` (`picture`), `crates/apps/studio/src/app/package_share.rs` (`check`, `recipe_of`), `crates/apps/studio/src/app/live_account/send.rs` (`publish`, `list`), `crates/apps/studio/src/api/packages.rs`.
Tests: `crates/apps/studio/src/ui/screens/package/tests.rs`, `crates/apps/studio/src/app/package_share_tests.rs`, `crates/apps/studio/src/api/tests/packages_tests.rs`.
Switch: none.

```text
 [Save] [Work on it] [On] | [Send to a game v] [Share] [Export v] | [More v]            [Find in the package]
+--------------------------------------------------------------------+  +-About--Sharing: 1 to put right-+
| v Levels                                                         2 |  | +-----------------------------+ |
| +----------+ +----------+                                          |  | |      (its picture)          | |
| | (picture)| | (picture)|                                          |  | +-----------------------------+ |
| | Castle   | | Ivory    |                                          |  | i Built from your disc. It      |
| | Forge map| | Baked li.|                                          |  |   stays on this Mac             |
| +----------+ +----------+                                          |  | v Words                         |
| v Sounds                                                         1 |  |   Name         Harbour          |
| +----------+                                                       |  |   Description  ...              |
| |  (icon)  |                                                       |  | v Who made it                   |
| | Door open|                                                       |  | v Changes                    14 |
| +----------+                                                       |  |   14 changes, all saved         |
+--------------------------------------------------------------------+  |   [Show them]                   |
 Renamed Mine to Harbour. Package ID stays mine.                         +-- 9 files, 3.3 MB --- ~/.../mine
```

## What is in it

A card an item, by what it is: levels, models and animation, pictures and
materials, sounds, tags, menus and HUD, game types, other. The picture is the
item's own file, or the level it is for. Everything else has the icon of its
kind.

| Gesture | Does |
|---|---|
| Rest on a card | Its kind, its levels, its path and the first values it changes |
| Click, Return | Opens it where it is edited, in the open level when it is for that one |
| Right click | Open, Take out |
| Delete | Takes it out. Its file stays in the folder |

What stops it from building stands above the cards, each with its reason.

## Beside a document

**Package** is the third tab at the left, after Level and Library: what is in
the package saves go to, as a tree, in the groups of the page. A press on an
item opens it where it is edited, and one on the package opens its page.
**Changes** goes to its [Changes page](changes.md).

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
| Changes | How many, how many are not saved, and the way to its [Changes page](changes.md) |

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

## States

| State | The page |
|---|---|
| Nothing in it | Says that what is saved while working on it goes here |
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
