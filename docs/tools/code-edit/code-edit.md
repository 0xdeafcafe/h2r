# The source editor

Status: Built. HaloScript definition rename needs a level-wide edit.
Code: `crates/tools/code-edit/src/lib.rs` and `crates/apps/studio/src/ui/kit/code/editor/mod.rs` (`Editor::show`).
Tests: `crates/tools/code-edit/src/tests.rs`.
Switch: none.

Studio's level script and game type pages share a source editor. The page's draft
owns the source. Its editor keeps the line index, cursor and selection history,
folds and scroll position across frames and tab changes.

## How it works

The buffer accepts UTF-8 byte ranges and groups consecutive typing until
the cursor moves or typing pauses. A paste, replacement or line command is
one undo step across all cursors. Folds and mark anchors follow the source
through edits. A fold keeps its header visible and keeps the hidden source
in the editor.

An edit owned by the level rename is stepped through World Undo and Redo.
The source buffer keeps its surrounding typing history.

`Editor::show` paints the viewport from visible source rows and diagnostic
bands. The document's language adapter supplies token kinds, folds,
completions, signatures, hover help and navigation. The Edit menu
routes its history and clipboard actions to the source with the keyboard.

## Interfaces

| Source | Language service |
|---|---|
| Level script | `hs::ide` and the open level's name index |
| Game type | `rules::ide`, the same name index and the Rules editor's checks and fixes |
| Agent | [Script and game type methods](../../apps/studio/agent-api/agent-api-methods-scripts.md) |

| Action | Key or gesture |
|---|---|
| Find and replace | Cmd/Ctrl+F, or Cmd/Ctrl+H to open the replacement field |
| Add the next occurrence | Cmd/Ctrl+D |
| Select words, lines and a column | Double click, triple click, Option/Alt drag |
| Fold and expand | The gutter arrow, or Cmd+Option+[ /] on Mac and Ctrl+Shift+[ /] on Windows |
| Completion and definition | Ctrl+Space, F12 or Cmd/Ctrl+click on a name |
| Block indent and comment | Tab, Shift+Tab, Cmd/Ctrl+/ |
| Move, duplicate and delete lines | Option/Alt+Up or Down, Shift+Option/Alt+Down, Cmd/Ctrl+Shift+K |

## Rules and limits

A level script pane edits a single definition. The HaloScript IDE has
rename support for a complete source file. Renaming a level definition
through this pane requires changes to the script table and other callers.
The game type page can rename declarations and uses within its source.

## Related

[Level scripts](../../apps/studio/design/scripts.md) and
[Game types](../../apps/studio/design/game-types.md).
