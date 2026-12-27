# Scripts in VS Code and Zed

Status: Built.
Code: `crates/apps/studio/src/app/external.rs` (the files, each way), `crates/apps/studio/src/app/rules_edit.rs` (`editor_launches_at`, `bundled_programs`), `crates/apps/studio/src/ui/screens/game_type/files.rs` (**Open in**).
Switch: none.

| Script | Opened from | Its file, under the data root |
|---|---|---|
| A game type's | **Open in** on the Game types screen | Its own `.rules` file. One with no file yet goes to `scripts/<name>.rules` |
| A level's | **Open in** on **Level > Scripts** | A working copy, `scripts/<map>/<map>.hsc`, with `h2hs.json` beside it |

Both stay in step with Studio while they are open. Studio checks their files
once a frame, and between API calls when it runs without a window
(`App::poll_external`).
`h2 rules editors install` puts the extension, with both language
servers, in VS Code and prints the steps for Zed
([rules-editors.md](../../formats/rules/rules-editors.md)).

Studio opens VS Code with `code -g <file>:<line>:<column>` and Zed with
`zed <file>:<line>:<column>`. It finds each command on `PATH`, in
Homebrew's `bin`, or inside the app in `/Applications` or
`~/Applications` (`editor_launches_at`, `bundled_programs` in
`crates/apps/studio/src/app/rules_edit.rs`).

**Your editor** takes the first of these that starts; one that fails within
three seconds hands over to the next:

| Order | Editor |
|---|---|
| 1 | VS Code or Zed, when it has the rules extension (`extension_installed`) |
| 2 | `$VISUAL`, then `$EDITOR`, but not one that needs a terminal, such as `vim` |
| 3 | VS Code, then Zed |
| 4 | On macOS, `open -t` |

## Game type scripts

- **Open in > VS Code** or **Zed** opens the script's file at the
  cursor's line. Each save there comes back into Studio, and into the
  paired game while **Reload on save** is ticked.
- Edits made in Studio go to the file once typing has paused for a
  second, while **Open in > Write changes here to its file** is ticked, as it is by
  default (`RulesEditor::sync_out`). They are not reloaded into the game
  until you save or press **Reload into the game**. Nothing is written while the file
  and Studio's text disagree; the **Keep mine** / **Take the file's** band
  settles that first.
- In VS Code, **H2: Reload Script in Game** (in the editor's right-click
  menu and the command palette) saves the file and has Studio reload it
  into the paired game, then shows how it went in.
  **H2: Run Scenario Test...** runs the script over a scenario file on
  the fake game, as `h2 rules run` does, and shows the printout. In Zed
  both are code actions (**Cmd+.**). Both need Studio running
  ([rules-editors.md, "Commands that talk to Studio"](../../formats/rules/rules-editors.md#commands-that-talk-to-studio)).

## Level scripts

The Scripts tab is in [rich-editors.md, "Scripts"](rich-editors.md#scripts).

- **Open in** **VS Code** or **Zed** writes a working copy and opens it at
  the definition shown. The working copy holds every global and
  script of the open map, as the Scripts tab decompiles them, in
  `scripts/<map>/<map>.hsc` under the data root.
- Beside it, `h2hs.json` holds what `h2 hs lsp` checks the file against:
  - the executable's types, script kinds and builtins, named as the
    Scripts tab names them, with the documentation listing's text when
    one is loaded;
  - the game globals the scripts name;
  - the scenario's object names, trigger volumes and the other names the
    scripts spell.

  Both files are made from your own map and executable and stay in the
  data root.
- With the extension, the file has problems as you type, such as:
  - an unknown builtin, type or script kind;
  - the wrong number of arguments;
  - an object name or trigger volume the scenario does not have.

  It also has completion of builtins and the scenario's names, hover
  with each builtin's parameters and documentation, signature help, go
  to definition and references, rename, the outline, folding and
  formatting.
- Each save comes back to the Scripts tab, which shows which definitions
  differ from the map's (edited, added, removed) and how many errors the
  file has.
- The map itself is not changed by a save. **Save to the level** in
  the Scripts tab's **Working copy** pane compiles the definitions the
  file changed or added into the map's scripts (one undo step); a new
  script, global or string, or more nodes than the map has free, grows a
  table, which needs **Edit > Allow growing full blocks**. A definition
  removed from the file stays in the map
  ([rich-editors.md, "Scripts"](rich-editors.md#scripts)).
- When the map's scripts or names change in Studio, the context is
  written again, and so is the working copy while it holds no edits. A
  working copy with edits is left as it is, and the Scripts tab says it
  was made from an older map. Opening it again keeps your edits:
  `.h2hs-base.hsc` beside it records what Studio last wrote.
- In VS Code, **H2: Show Uses in Map** lists the definitions that use
  the name under the cursor, each a link to its place in the file, and
  **H2: Show in Studio** shows the definition in the Scripts tab. In Zed
  both are code actions.

## Agent API

Agents do the same through `rules.external`, `rules.run`,
`rules.reload` with a `path`, `script.external`, `script.working`,
`script.compile` and `script.undo` ([agent-api.md](agent-api/agent-api.md)).
