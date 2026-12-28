# A package's journal: its history of changes

Status: built. A Save, an item save, a manifest edit, a map ground, a geometry save, a map fork, a scenery batch, a file that is brought in, a sound, music, mix or mouth that is saved, a package that an archive replaces, a move and a revert are each a change; "Rules and limits" lists the writes that are not.
Code: `crates/tools/workspace/src/journal.rs` (the format, `diff_patches`, `name_of`, `record`, `rename`, `plan_revert`), `crates/tools/workspace/src/journal/manifest.rs` (`diff_manifest`, `undo_manifest`), `crates/apps/studio/src/app/package_journal.rs` (the author, `App::change_*`, `App::move_changes`), `crates/apps/studio/src/app/patch_store.rs` (`App::patches_write_as`), `crates/apps/studio/src/app/package_doc/files.rs` (`journal_file`, `Wrote`), `crates/apps/studio/src/app/package_doc/manifest.rs` (`restore`), `crates/apps/studio/src/api/changes.rs` (`change.*`). Tests: `crates/tools/workspace/src/journal_tests.rs`, `crates/apps/studio/src/api/tests/changes_tests.rs`.
Switch: none.

A package is a group of changes to release. Each Save into a package
appends one change to `journal.yaml` in the package folder: an id, a name
Studio makes from what changed, a time, an author and rows that say, per
field, the disc's value, the value before and the value after. A change can
be renamed and reverted; a revert is a change of its own. The journal needs
no `git`. The rule that must hold: the journal never decides what a package
does. `patches.yaml` and the manifest do; the journal records how they got
there, and a revert writes them back through the same Save path.

## How it works

```
 Save (App::save_tags) ─▶ patches_write_as(pkg, list, note, extra)
                             │ put_patches: patches.yaml + what it lowers to
                             ▼
                          diff_patches(before, list) + extra rows
                             │
                             ▼
                          journal::record ─▶ <pkg>/journal.yaml   (c-0001, c-0002, …)
                                             <pkg>/journal.blobs/<sha256>  (file bytes)
 item save (put_source, put_item_file) ─▶ journal::file_row ─▶ record
 manifest edit, map ground, geometry   ─▶ diff_manifest + file rows ─▶ record
```

| Step | What happens | Where |
|---|---|---|
| Rows | The patch list before and after a write, compared by patch id: a line of a plain `set` patch that came, changed or went is a `field` row; a `block`, `raw`, `new` or `take` patch, a patch whose `on`, `maps` or `label` changed, and a labelled or off patch that went are one `patch` row holding the patch whole | `journal::diff_patches` |
| Files | A file an item save writes is a `file` row: its bytes before and after kept under `journal.blobs/` by SHA-256, and the manifest entry the save added or took out | `journal::file_row`, `package_doc::journal_file` |
| Manifest | `package.set` and `package.item.*`, the items a sound or music replacement adds, an AI ground, a geometry save, a map fork and a scenery batch compare the manifest before and after: a `[package]` or `[credit]` field is a `header` row, an `[[item]]` an `item` row, and each file the write wrote a `file` row, all in one change. An item under `patches/` that a patch lowers to has no row: the patch's says it | `journal::diff_manifest`, `package_doc::Wrote` |
| Name | One field: `battle_rifle · speed 2.5 → 4.0`; one tag: `battle_rifle · 3 fields`; several: `3 tags · 7 fields`; a file: `Added rules/slayer.rules`, `Saved …`, `Removed …`; a whole patch: `battle_rifle · turned off`, `battle_rifle · block added`; a manifest edit: `package · credit.release 1 → 2`, `rules/slayer.rules · item changed`; `lockout · geometry edits`, `<map> · AI ground` | `journal::name_of` |
| Author | `owner` for the window; a socket call is `agent`, a bound agent session `agent:<session>`, the assistant `chat`, the Director `director`. `Api::take` sets it for the call | `package_journal::{by, as_by}` |
| Id | `c-0001`, one past the largest; never given again in the package | `journal::next_id` |
| Rename | Any time; Save never asks for a name | `journal::rename` |
| Move | `App::move_changes` copies a tag's lines to another package, verified by its build receipt, then takes them out of the first. Each journal records its side: `Moved 2 rows from Local scratch` (`moved_from`) and `Moved 2 rows to reach-br` (`moved_to`) | `package_journal.rs` |
| Revert | Each row's `before` is written back: a field's value (or the line out, when the package did not hold it), a whole patch, a file's bytes with its manifest entry, a manifest field, an item at its place. The files and the manifest are written at once, or none of them. The new patch list goes through `patches_write_as`, so it lowers and is verified as a Save is, and is recorded as `Reverted "<name>"` with `reverts: <id>`. Reverting the revert is redo. Undo of a take or a track that was taken out of a sound does so with each change that made, the last first, and names them for the step (`App::changes_revert`) | `journal::plan_revert`, `App::change_revert`, `package_doc::restore` |

A change with no rows is not written: a Save that changes nothing leaves
the journal as it was.

[History](../../apps/studio/design/history.md) goes back further than one
change, or by one row of it. `journal::back` does that without the files:

| Part | Does |
|---|---|
| `State` | A package as its patches and its manifest |
| `State::holds(row)` | Whether the place the row wrote is as it was after it (`After`), as before it (`Before`), or neither (`Other`): it changed again since |
| `State::put_back(row)` | Writes the row's `before` into the state |
| `unwind(journal, state, which)` | The state with the changes `which` picks taken back, the newest first, and what could not go |
| `wrote_since(journal, change, row)` | The last change that wrote the same place later |
| `State::files_to_write` | The files that are different from the folder's, each with its `file` row |

A long journal is read from its end. `journal::pages` cuts the text into its
changes at the lines that begin one, and reads only those that are asked
for:

| Part | Does |
|---|---|
| `Pages::open(dir)` | Finds where each change begins, and reads none |
| `Pages::older(most, known)` | The next `most` changes back. One whose text `known` has is not read again |
| `last_id(dir)` | The id of the newest change |

`record` puts its change after the text of the others, and `rename` writes
one change's text again. A journal that somebody laid out in another way is
read and written whole.

## The format

```yaml
format: 1
changes:
- id: c-0001
  name: battle_rifle · 2 fields
  at: 2026-12-16T14:02:00Z          # UTC
  by: owner                         # owner | agent | agent:<session> | chat | director
  rows:
  - kind: field
    patch: p-0001
    key: 'weap:objects\weapons\rifle\battle_rifle\battle_rifle'
    field: barrels[0].rounds_per_second.upper
    maps: all                       # the patch's scope, to make it again
    disc: 8.0                       # the line's `from`, when it names one
    before: 10.0                    # absent: the package did not hold the line
    after: 12.0                     # absent: the line was taken out; null: the field is nothing
  - kind: patch
    patch: p-0002
    key: 'weap:…'
    op: replace                     # add | replace | remove
    before: {id: p-0002, tag: …, on: true, …}
    after: {id: p-0002, tag: …, on: false, …}
- id: c-0002
  name: Reverted "battle_rifle · 2 fields"
  reverts: c-0001
  at: …
  by: agent:6f1c…
  rows:
  - kind: file
    file: rules/slayer.rules
    op: replace
    item: {kind: rules, source: rules/slayer.rules}   # only when added or taken out
    before: 3b1f…                   # SHA-256 under journal.blobs/
    after: 9ac2…
    size_before: 812
    size_after: 840
  - kind: header
    field: credit.release           # or a [package] field: name, requires, …
    before: '1'                     # absent: the manifest did not have it
    after: '2'
  - kind: item
    op: replace                     # add | replace | remove
    at: 3                           # its place among the items
    before: {kind: sound, source: sounds/br.wav, maps: all}
    after: {kind: sound, source: sounds/br.wav, maps: [lockout]}
```

| Field | Meaning |
|---|---|
| `format` | `1`. A journal of another format is refused by what it says (`change.*` answers the error); it is never rewritten |
| `moved_from`, `moved_to` | The other package of a move |
| `reverts` | The change a revert undid |

A package with no `journal.yaml` reads as having no history: `change.list`
answers none. `journal.yaml` and `journal.blobs/` are not files the manifest
names, so a `.h2pkg` (`workspace::h2pkg`), the folder **Export…**
(`package_doc::export`) and a Live upload leave them out: history stays on
the machine that made it.

## Interfaces

| Method | Does |
|---|---|
| `change.list {package?, by?, tag?}` | the changes newest first, without rows |
| `change.read {id, package?}` | one change with its rows |
| `change.rename {id, name, package?}` | a new name |
| `change.revert {id, package?}` | the revert, answered as the new change. With `value` in place of `id`, one value of a patch is the game's own again |
| `change.rows`, `change.move` | a package's rows, and moving some to another package |
| `change.page` | what the package page and Saved entries in History show: what it changes (`things`), its saves (`entries`) and the save that is open (`entry`) |
| `tag.save` | gains `change: {package, id, name}` |

`package` defaults to the package new changes join (the edit target, else
`scratch`). The params and results are in
[agent-api-workspace.md](../../apps/studio/agent-api/agent-api-workspace.md#changes).
In Studio, `package_journal::last_change` names the change the last write
recorded.

## Rules and limits

- A revert is refused, with the change to revert first, when a later change
  wrote a place it wrote: the same field of the same patch, the same patch,
  the same file, the same manifest field or the same item. A field row and
  a patch row of the same patch overlap, and so do an item row and the
  file row that added or took out that item. A step of Undo
  (`App::changes_revert`) passes over a later change that was reverted since
  (`journal::standing`): it left the place as it was.
- A revert is refused when a place no longer holds what the change left: a
  write outside the journal changed it.
- A revert is whole or refused; it never reverts some rows.
- A patch made again by a revert goes back before the first patch with a
  larger id, where it applied before.
- An item row is the manifest's entry alone. Taking an item out leaves its
  file in the folder, and reverting that puts the entry back.
- A new package and an imported one start with no history. An archive that
  takes the place of a package is one change of that package's journal: its
  files, its patches and its manifest
  (`app/package_doc/archive.rs`, `replace_with`). What a package may not hold,
  such as a bake, is not in it and stays.
- A file that is brought in and a new tag are written by
  `app/into_package.rs`, `app/assets/creation.rs` and `api/slot_art.rs`, and
  recorded by `package_journal::Added`.
- A sound or music that is replaced, a mix, a mouth and the words of a line
  are written by `into_package::Puts`, which keeps what each file took the
  place of. Its files, its items and the patches that play them are one
  change (`App::patches_edit_with`). Replaced again, the patch stays the same
  one, and the change is of its files. The settings of a package's own sound
  are recorded by `app/sound_edit.rs`.
- The files a move copies in record no row. A revert over a place such a
  write changed is refused as a write outside the journal.
- `journal.blobs/` is never pruned.
- A journal that does not read or write fails the write's answer (`<pkg> was written, but its journal was not: …`) after the package was written.

## Related

- [tag-workspace.md](tag-workspace.md), "Patches" and "Packages": the patch list the journal records.
