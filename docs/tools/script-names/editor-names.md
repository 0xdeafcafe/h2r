# Level names in scripts

Status: Partly built. Package builds resolve the script literals supported by their level document.
Code: `crates/tools/script-names/src/lib.rs`, `crates/apps/studio/src/app/script_map_names.rs`.
Tests: `crates/tools/script-names/src/lib.rs`, `crates/formats/hs/src/ide/tests.rs`, `crates/formats/rules/src/ide/map_names_tests.rs`.
Switch: none.

The level script and game type script editors share a typed snapshot of the
open level. A result carries its spelling, semantic kind, description and
definition. The language supplies the permitted kind at the caret.

## How it works

The snapshot reads the edited placements, encounters, tag fields, string IDs
and text drafts. Its tag records also carry available paths from the disc and
packages. The app rebuilds it when the source revisions change. Both
language services share the prepared search data.

Search matches any part of the name, ignoring case. Names referenced near
the caret come first, followed by prefix and substring matches. The index
checks that the group is complete before treating an absent name as a problem.
Quick fixes replace the offending token with the closest name of the same kind.

## Interfaces

| Editor | Name lookup |
|---|---|
| Level script | A builtin argument or typed value supplies a HaloScript type. An animation argument uses the animation graph in its call. |
| Game type script | Label declarations, typed tag literals and builtins such as `level_squad` supply the kind. Local options and label references use the rules language's declarations. |

Ctrl+Space opens completions, Command+Period opens fixes, and F12 follows a
definition. `script.at` and `rules.at` expose the same world targets and
accept `jump: true`.

The Level outliner's rename command offers to update references when a squad
or trigger volume is renamed. The placement edit and the updates to compiled
level scripts and open drafts share the level's undo step. `names.set` answers
how many references would change when called with `preview: true`.

## Rules and limits

Plain game type message text can be written freely. Text keys and string IDs
are suggestions where the language takes text. A sound description includes
its length when its edited sound header is available.

A direct map compile can resolve typed names with known HaloScript values.
Package builds use the independent level-document resolver. A disc or package
tag without a datum in the open level can be opened from the completion
metadata and needs to be present in the level before HaloScript can compile it.

## Related

- [HaloScript](../../formats/hs/haloscript.md)
- [Rules editors](../../formats/rules/rules-editors.md)
