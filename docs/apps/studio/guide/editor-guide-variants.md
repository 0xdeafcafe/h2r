# Editor guide: game type scripts and playlists

Status: Built. The walkthroughs follow the controls in Studio.

Sections 5 and 6 of the editor guide: game type scripts and the matchmaking playlists. The index is [editor-guide.md](editor-guide.md).

## 5. Game type scripts

A game type is a script: its rules, options and settings are written in
the rules language, and the game runs the script on top of the engine.
Studio's workspace for it opens from **Game > Game types**
(**Rules script**), from **New** on the Start Page, or from a script item in the
Browser's **Game types** kind. A level only picks the mode its game
starts in: **Launch**'s game type, or the start mode in the Changes
pane's **Game** fold.

A game type script is a `.rules` file in the
[rules language](../../../formats/rules/rules-engine.md#the-language): the game type's
own rules, run by the game on top of the engine it rides. An open
script is a document tab in the bar, named for the file, with a `*` while
it has unsaved edits. The [Game types](../design/game-types.md) screen has
the text over the document, **Options** and **Check** at the right, and
**Problems**, **Scenarios** and **In the game** along the foot. That page has
every tool, key and state; this one is the way through them. Closing the tab
keeps the text for the next open.

- **New** starts a blank script, or one of the built-in game types or
  examples to change. **Open** reads a `.rules` file and brings its
  tab forward. Either one over a script with unsaved edits asks
  **Save**, **Discard** or **Cancel** first and keeps the script until
  the next one loads. **Save** writes to the edit target, and
  **Export > The script…** writes a standalone file. **Format**
  (**Shift+Alt+F**) lays the script out the standard way; it refuses a
  script that does not parse.
- The text is coloured as the language reads it (its semantic tokens),
  and every use of the name at the cursor is highlighted.
- **Completion as you type.** Typing a name, or a `.`, opens the list of
  what can go at the cursor, narrowed to what the word typed starts
  with, then what holds it, each in the language's order (what the
  place wants first). **Ctrl+Space** opens it with nothing typed.
  **Up** and **Down** pick, **Enter** or **Tab** (or a click) puts the
  pick in, **Escape** closes the list. A snippet goes in with its
  defaults written out and the first one selected, so typing replaces
  it. The list shows the pick's documentation under it.
- Hover a name for what it is, and a problem's text for the problem.
  The hover wraps at about 60 characters, with code in a monospace
  font. Inside a call, the status bar shows the call's
  parameters.
- **Inside a string** where the script wants a `weapon`, `tag` or
  `sound` (a `set_loadout` argument, a `weapon` option's default), the
  list offers tag paths: the open map's weapons, object definitions and
  sounds, with the stock multiplayer weapons and vehicles when no map is
  open (`rules::ide::complete_with`, `TagCatalog`; `sync_tags` in
  `ui/screens/game_type/text.rs`). Typing `"` or `/` opens it, and a pick replaces
  the string's text up to the cursor.
- **Open in** **VS Code** and **Zed** save the script and open its
  file in that editor at the cursor's line; **Your editor** opens it
  in the first editor Studio finds. A script with no file goes to
  `scripts/<name>.rules` under the data root, named after the script
  (`slayer.rules`; `slayer-2.rules` when that name is in use). For
  **Your editor** Studio tries, in order: VS Code (`code`) or Zed
  (`zed`) when it has the rules extension, then `$VISUAL`, `$EDITOR`
  (skipping a terminal editor such as `vim`, which has no terminal to
  run in), VS Code, Zed, and on macOS `open -t` (`editor_launches_at`,
  `extension_installed`). A command that fails within three seconds
  hands over to the next. Studio then checks the file once a second.
  Each save there comes into Studio's text, and into the paired game
  while **Reload on save** is on; the status bar shows how the
  reload went. Studio's own edits go to the file
  ([Scripts in VS Code and Zed](#scripts-in-vs-code-and-zed)). If
  Studio's text has unsaved changes too, a band over the text asks:
  **Keep mine** or **Take the file's**
  (`crates/apps/studio/src/app/rules_edit.rs`, `prepare_external` and
  `poll_disk`).
- **VS Code and Zed** edit scripts as well as this screen does:
  highlighting, problems as you type, completion, hover, signature help,
  go to definition, references, rename, quick fixes, formatting and the
  outline, all from `h2 rules lsp`. `h2 rules editors install` puts the
  extension in VS Code and prints the steps for Zed;
  [rules-editors.md](../../../formats/rules/rules-editors.md) has the rest, and
  [Security and usability](../../../formats/rules/rules-engine.md#security-and-usability)
  has Helix and Neovim.
- The text is in the code font with line numbers beside it; a line with
  a problem has a dot in its severity's colour, and the cursor's line
  has a faint band. Long lines scroll sideways, and the view follows the
  cursor.
- **Hints and lenses.** After a line's text, faint, the editor reads out
  what the line does without changing it (`rules::ide::inlay_hints`,
  `code_lenses`; `rules_edit::line_notes`, `draw_notes` in
  `ui/kit/code.rs`):

  | Line | Note after it |
  |---|---|
  | The `rules` header | **Check** (opens the Check pane) and **Run in game** (as **Reload into the game**), as links |
  | A call to a `fn`, or to an API entry of two or more parameters | the parameter names in brackets, `(who, amount)`; an argument already called what its parameter is gets none |
  | A `settings { }` value | its row read out: `Respawn Time: 3 s`, a choice's name, `on` or `off` |
  | An `on` handler | `worst case 12 ops, 0.0% of the 100000 op tick budget`, while the script builds |

  The notes sit at the line's end rather than between its words, so the
  text stays where the cursor puts it.
- **Find a name** (**Cmd+Shift+O**) searches every name the script declares,
  with its members indented under it; **Up**, **Down** and **Enter**, or a
  click, go there (`app/rules_edit/outline.rs`). **Back** returns from a
  jump: a name, a problem, a definition.
- **Problems** lists every error and warning, errors first, one row
  each: what, where, and a fix the language offers. Each is underlined in
  the text, and clicking one puts the cursor on it and scrolls there. **F8**
  and **Shift+F8** go to the next and previous one.
  **Cmd+.** lists the fixes at the cursor.
- **Options** has a row for each option the script declares, and the time of
  day its matches start at. A change there rewrites that value in the text.
- **Scenarios** (**F9**) plays the script's scenarios on the fake game, with
  no disc and no running game, and says which passed. A miss goes to the line
  it came from. **Keep a match** makes one from a generated match.
- **Rename** (**F2**) renames the name at the cursor and every use of
  it; the language refuses a keyword or a name the script has already.
  **F12** or **Cmd+click** goes to where a name is declared.
- **Escape** never throws typing away: with the list open it closes the
  list, otherwise it leaves the text as it is.
- **Check** is the [workbench](../../../formats/rules/rules-engine.md#workbench)
  report: the worst tick and the size as bars against their limits, each
  handler's cost, the variables used against their limits, the
  capabilities the script asks for, what a map must have for it, the record
  settings its `settings` block names, the rows its `quick` line marks, and
  its SHA-256 to copy.
- **Export > The script…** writes the `.rules` file; **A game
  variant…** writes the script's own variant as a
  `.h2variant` file: the record of the script, its options at their
  defaults, and the script with its source
  (`variants::portable::from_script`, as `h2 variants from-script`
  does). The script has to build and fit its budget. A `.h2variant`
  you were given imports as a preset of its game type's `.rules` file
  with `h2 variants port`.

**New** opens a dialog: a search over the blank script, the built-in
game types and the examples, grouped, with the picked one's source
beside the list; **Create**, **Enter** or a double-click opens it.

**Reload into the game** (**Cmd+Enter**) compiles the script and sends it to
the paired game, or starts ick's own with it when none is paired. It is off
while the script does not build. With **Reload on save** on, **Save** (Cmd/Ctrl+S) also requests
a reload after writing the script. The game chooses how to reload in
([Reloading a running script](../../../formats/rules/rules-engine.md#reloading-a-running-script)):

- **In place** when the script keeps the running one's variables,
  options and labels (changed handlers and starting values are fine).
  The game carries on: scores, timers and every variable keep their
  values, and the next event runs the new code.
- **Restart** otherwise: the game starts again on the same map and
  variant with the new script, and **In the game** says why it could
  not go in place.

**How**, in the **In the game** pane, picks **Auto** (the
above), **In place** (refuse rather than restart) or **Restart**
(always). The result shows in the status bar and in that pane, with what the
game says of the script: whether it runs, its cost and the calls it refused. The
game refuses a reload in a Theater film, in a matchmade Live game, on a
guest's machine, and outside a multiplayer game; a Live custom game
reloads in place only.

### Scripts in VS Code and Zed

Both kinds of script Studio edits open in VS Code or Zed and stay in
step with Studio while they are open. Studio checks their files once a
frame, and between API calls when it runs without a window
(`App::poll_external` in `crates/apps/studio/src/app/external.rs`).
`h2 rules editors install` puts the extension, with both language
servers, in VS Code and prints the steps for Zed
([rules-editors.md](../../../formats/rules/rules-editors.md)).

Studio opens VS Code with `code -g <file>:<line>:<column>` and Zed with
`zed <file>:<line>:<column>`. It finds each command on `PATH`, in
Homebrew's `bin`, or inside the app in `/Applications` or
`~/Applications` (`editor_launches_at`, `bundled_programs` in
`crates/apps/studio/src/app/rules_edit.rs`).

**Game type scripts** (the Game types screen):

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
  ([rules-editors.md, "Commands that talk to Studio"](../../../formats/rules/rules-editors.md#commands-that-talk-to-studio)).

**Scenario scripts** (the Scripts tab, see
[rich-editors.md, "Scripts"](../rich-editors.md#scripts)):

- **Open in VS Code** or **Open in Zed** writes a working copy and opens
  it at the definition shown. The working copy holds every global and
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
- The map itself is not changed by a save. **Compile working copy** in
  the Scripts tab compiles the definitions the file changed or added
  into the map's scripts (one undo step, **Undo compile**); a new
  script, global or string, or more nodes than the map has free, grows a
  table, which needs **Edit > Allow growing full blocks**. A definition
  removed from the file stays in the map
  ([rich-editors.md, "Scripts"](../rich-editors.md#scripts)).
- When the map's scripts or names change in Studio, the context is
  written again, and so is the working copy while it holds no edits. A
  working copy with edits is left as it is, and the Scripts tab says it
  was made from an older map. Opening it again keeps your edits:
  `.h2hs-base.hsc` beside it records what Studio last wrote.
- In VS Code, **H2: Show Uses in Map** lists the definitions that use
  the name under the cursor, each a link to its place in the file, and
  **H2: Show in Studio** shows the definition in the Scripts tab. In Zed
  both are code actions.

Agents do the same through `rules.external`, `rules.run`,
`rules.reload` with a `path`, `script.external`, `script.working`,
`script.compile` and `script.undo` ([agent-api.md](../agent-api/agent-api.md)).

## 6. Playlists (hoppers)

Matchmaking playlists ("hoppers") live in one file,
`multiplayer_hopper.dat`, which the game downloads from a Live server
after signing in. The Playlists tool edits that file: the 16 playlists,
their titles and descriptions, and for each the list of map and game
variant pairs it picks from, with how often each comes up.

This only matters if you run a Live server (see
[live-admin.md](../../../live/live-server/admin/live-admin.md)). The game doesn't read the file
from your computer: you publish it to your server. So the tool is for
Live admins: sign in to Live as an admin account in **Tools >
Live account**, which then shows **Playlists**. Signed out, or signed in as an
account that isn't an admin, there is no such row and no
`Open editor: Playlists` in the command pane, `--hopper` opens nothing,
and agents get `not_admin` from every `playlist.*` call and from opening
the page.

### Open a file

Open the page with **Playlists** in the Live menu, and pick where they come
from: **On Live now**, **The built-in ones** (what a Live server serves before
anything is published), **A file** or **Blank**. A file is a
`multiplayer_hopper.dat`, either the raw one the console keeps or the
compressed download a Live server publishes; the editor saves it back in the
same form.

The 16 playlists stand at the left, with a warning on one that wouldn't save.
The page shows what the picked one plays, a map a row with its picture. The
**Playlist** pane at the right has the picked map and the playlist's words and
sizes, and the **Live** pane beside it compares them with what Live serves.

### Edit a playlist

1. Click the playlist on the left. On an unused one, pick what kind to make.
2. Press **Add a map** (N) and pick levels. The list stays open, so several
   can go in one after another. Each is played as the one before it.
3. Click a map to change its **Level** (L), its **Game type** (G) or its
   **Weight** (1 to 1000) in the pane. How often it is drawn is its weight
   divided by the playlist's total, shown beside it. Players don't vote.

   When there is a Forge map of that level (in a package that is on, saved in
   the game or fetched from Live), **Forge map** picks it. Publish it on Live
   first: the server refuses a playlist that names one it does not list.
4. Move a map with Alt+Up and Alt+Down, copy it with Cmd+D, or take it out
   with Delete. A playlist has between 1 and 100.
5. Set its **Title** (at most 15 bytes), its **Description** (127), its
   **Kind** and how many **Players** it takes.
6. Click **Save** (Cmd+S) to write a playlist item in your package. **Export**
   writes a file of its own.

If something isn't valid (an empty title, say), it's listed over the maps, and
saving is refused until it's fixed.

**Fill it from an old playlist** has lineups from Halo 2's Live years. Pick one
to see the games it would add, and which your disc or file can't provide.
**Fill it with 11 maps** replaces the open playlist's words, sizes and maps with
them. It needs your disc open.

### Give an entry another game variant

Pick the map and open its **Game type** (G). The list has these groups:

- **Matchmaking**: the variants of the default lineup, each the record of
  a script.
- **Firefight**: the Firefight sets.
- **Saved in the game**: variants from the game's save storage that run a
  script.
- **From files**: `.h2variant` files you loaded this session that run a script.
  Load one with **Add one from a file** under **Game types** in the pane.
  **Read them again** there finds what was saved since.

A playlist plays only game types that run a rules script, so the game's
built-in variants from your disc are not in the list. One the game would refuse
is greyed out; hover over it to see why. To give a map a script you are writing,
make its variant with **Export game variant...** in the script editor and load
the file, or call `playlist.entry_variant` with `script` (`open` for the script
in the editor, or a starter's name).

### Publish it

In the **Live** pane, press **Compare**: it says what would change for
everyone, playlist by playlist. **Publish** then serves them, and **Put the last
ones back** undoes it. From a saved file, on your Live server's machine:

```sh
h2 live hopper import <file>
```

Players get the new playlists the next time they sign in.
