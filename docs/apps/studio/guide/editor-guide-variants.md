# Editor guide: game type scripts and playlists

Status: Built. The walkthroughs follow the controls in Studio.

Sections 5 and 6 of the editor guide: game type scripts and the matchmaking playlists. The index is [editor-guide.md](editor-guide.md).

## 5. Game type scripts

A game type is a script: its rules, options and settings are written in
the rules language, and the game runs the script on top of the engine.
Studio's workspace for it opens from the bar's **Game types** menu
(**Rules script**), from **Game Types** on Home, or from a script item in the
Browser's **Game types** kind. A level only picks the mode its game
starts in: **Launch**'s game type, or the start mode in the Jobs
drawer's **Game** fold.

A game type script is a `.rules` file in the
[rules language](../../../formats/rules/rules-engine.md#the-language): the game type's
own rules, run by the game on top of the engine it rides. An open
script is a document tab in the bar, named for the file, with a `*` while
it has unsaved edits; the editor fills the workspace
(`crates/apps/studio/src/ui/game_script.rs`, over
`crates/apps/studio/src/app/rules_edit.rs`). Closing the tab keeps the
text for the next open.

- **New** starts a blank script, or one of the built-in game types or
  examples to change. **Open** reads a `.rules` file and brings its
  tab forward. Either one over a script with unsaved edits asks
  **Save**, **Discard** or **Cancel** first and keeps the script until
  the next one loads. The header's **Save** writes to the edit target, and
  **Export script...** writes a standalone file. **Format**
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
  font. Inside a call, the line under the text shows the call's
  parameters.
- **Inside a string** where the script wants a `weapon`, `tag` or
  `sound` (a `set_loadout` argument, a `weapon` option's default), the
  list offers tag paths: the open map's weapons, object definitions and
  sounds, with the stock multiplayer weapons and vehicles when no map is
  open (`rules::ide::complete_with`, `TagCatalog`; `sync_tags` in
  `ui/game_script.rs`). Typing `"` or `/` opens it, and a pick replaces
  the string's text up to the cursor.
- **Open in ▾** **VS Code** and **Zed** save the script and open its
  file in that editor at the cursor's line; **Default editor** opens it
  in the first editor Studio finds. A script with no file goes to
  `scripts/<name>.rules` under the data root, named after the script
  (`slayer.rules`; `slayer-2.rules` when that name is in use). For
  **Open in editor** Studio tries, in order: VS Code (`code`) or Zed
  (`zed`) when it has the rules extension, then `$VISUAL`, `$EDITOR`
  (skipping a terminal editor such as `vim`, which has no terminal to
  run in), VS Code, Zed, and on macOS `open -t` (`editor_launches_at`,
  `extension_installed`). A command that fails within three seconds
  hands over to the next. Studio then checks the file once a second.
  Each save there comes into Studio's text, and into the paired game
  while **Reload on save** is on; the status row shows how the
  reload went. Studio's own edits go to the file
  ([Scripts in VS Code and Zed](#scripts-in-vs-code-and-zed)). If
  Studio's text has unsaved changes too, a row under the toolbar asks:
  **Keep mine** or **Take the file's**
  (`crates/apps/studio/src/app/rules_edit.rs`, `prepare_external` and
  `poll_disk`).
- **VS Code and Zed** edit scripts as well as this window does:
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
  `ui/game_script.rs`):

  | Line | Note after it |
  |---|---|
  | The `rules` header | **Check** (opens the Check pane) and **Run in game** (as **Reload in game**), as links |
  | A call to a `fn`, or to an API entry of two or more parameters | the parameter names in brackets, `(who, amount)`; an argument already called what its parameter is gets none |
  | A `settings { }` value | its row read out: `Respawn Time: 3 s`, a choice's name, `on` or `off` |
  | An `on` handler | `worst case 12 ops, 0.0% of the 100000 op tick budget`, while the script builds |

  The notes sit at the line's end rather than between its words, so the
  text stays where the cursor puts it.
- Under the text, a segmented control switches the pane: **Issues** (the
  script's own problems; the drawer's **Problems** is the workspace's),
  **Check** and, when the script names settings or Quick Options,
  **Settings**. With no problems the Issues pane folds to its tabs and
  the code takes the room; the status row's **No problems** says it once.
  The status row shows the cursor's line and column, the problem count
  (a press goes to the next problem), the names the cursor is inside,
  and the call's parameters while typing (else the last reload). The
  source is in 13 pt mono (`theme::EDITOR_CODE_SIZE`), the size of the
  toolbar over it.
- The line under the toolbar names the script, says whether it is a
  draft, and where it goes: the file **Save** writes and the game
  **Reload** goes to.
- **Symbols** (**Cmd+Shift+O**) searches every name the script declares,
  with its members indented under it; **Up**, **Down** and **Enter**, or a
  click, go there (`app/rules_edit/outline.rs`). **Back** returns from a
  jump: a symbol, a problem, a definition.
- **Issues** lists every error and warning, errors first, one row
  each: where, what, and each fix the language offers as a button (under
  the message in a narrow window). Each is underlined in the text, and
  clicking one puts the cursor on it and scrolls there. **F8** and
  **Shift+F8** go to the next and previous one.
  **Cmd+.** lists the fixes at the cursor.
- **Rename** (**F2**) renames the name at the cursor and every use of
  it; the language refuses a keyword or a name the script has already.
  **F12** or **Cmd+click** goes to where a name is declared.
- **Escape** never throws typing away: with the list open it closes the
  list, otherwise it leaves the text as it is.
- **Check** is the [workbench](../../../formats/rules/rules-engine.md#workbench)
  report: the worst tick and the size as bars against their limits, each
  handler's cost, the variables used against their limits, the
  capabilities the script asks for, and its SHA-256 with **Copy**.
  **Settings** lists the record settings the script's `settings` block
  names with their values, and the rows its `quick` line marks, in
  order, each tagged as a setting or an option.
- **Export ▾ > Script file…** writes the `.rules` file; **Game
  variant…** writes the script's own variant as a
  `.h2variant` file: the record of the script, its options at their
  defaults, and the script with its source
  (`variants::portable::from_script`, as `h2 variants from-script`
  does). The script has to build and fit its budget. A `.h2variant`
  you were given imports as a preset of its game type's `.rules` file
  with `h2 variants port`.

The toolbar groups the file (**New…**, **Open…**, **Save**), the text
(**Symbols…**, **Back**, **Format**, **Rename**) and where it goes
(**Export ▾**, **Open in ▾**). A narrow window keeps **Format**,
**Rename**, the exports and the outside editors under **More ▾**, and
moves the game controls to a second line.
**New…** opens a dialog: a search over the blank script, the built-in
game types and the examples, grouped, with the picked one's source
beside the list; **Create**, **Enter** or a double-click opens it.

At the right, **Reload in game** compiles the script and queues a
reload into Studio's own game; it is off while the script does not
build. With **Reload on save** on, **Save** (Cmd/Ctrl+S) also requests
a reload after writing the script. The game chooses how to reload in
([Reloading a running script](../../../formats/rules/rules-engine.md#reloading-a-running-script)):

- **In place** when the script keeps the running one's variables,
  options and labels (changed handlers and starting values are fine).
  The game carries on: scores, timers and every variable keep their
  values, and the next event runs the new code.
- **Restart** otherwise: the game starts again on the same map and
  variant with the new script, and the editor's row says why it could
  not go in place.

The segmented control before **Reload in game** picks **Auto** (the
above), **In place** (refuse rather than restart) or **Restart**
(always). The result shows in the status row and in the Game panel. The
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

**Game type scripts** (the Game type script window):

- **Open in VS Code** or **Open in Zed** opens the script's file at the
  cursor's line. Each save there comes back into Studio, and into the
  paired game while **Reload on save** is ticked.
- Edits made in Studio go to the file once typing has paused for a
  second, while **Write edits to the file** is ticked, as it is by
  default (`RulesEditor::sync_out`). They are not reloaded into the game
  until you save or press **Reload**. Nothing is written while the file
  and Studio's text disagree; the **Keep mine** / **Take the file's** row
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
Live admins: sign in to Live as an admin account in the bar's **Live**
menu, and the menu shows **Playlists...**. Signed out, or signed in as an
account that isn't an admin, there is no such row and no
`Open editor: Playlists` in the command bar, `--hopper` opens nothing,
and agents get `not_admin` from every `playlist.*` call and from opening
the page.

### Open a file

Open the tool with **Live > Playlists...**, then **Open...** above the
list and pick
a `multiplayer_hopper.dat`. Both forms work: the raw file the console
keeps, and the compressed download a Live server publishes. The editor
saves it back in the same form. With no file at hand, click **New** for
an empty one, or **Default lineup** for the playlists a Live server
serves before anything is published.

![The Playlists tool with the default lineup's Team Slayer playlist: the 16 playlists on the left, its entries in the middle, presets and variant sources on the right](../../../images/editor/hopper-playlist.jpg)

- **Playlists** (left): **New**, **Default lineup**, **Open...**,
  the file's path (hover it for how the file is stored), then the 16
  playlists. Hover over one for its type and number of entries; one that
  wouldn't save has a warning mark.

  ![The Playlists panel: New, Default lineup, Open..., Save, Save as..., not saved yet (download envelope), then playlists 1 Rumble Pit, 2 Team Slayer (selected), 3 Team Skirmish and on to 16 (untitled)](../../../images/editor/hopper-list.png)
  
  *The default lineup's 16 playlists, Team Slayer selected.*
- **Entries** (middle): the playlist's **Title** (at most 15 bytes, shown beside it)
  and **Description** (at most 127), then one row per entry: its **Map**,
  its **Game variant**, its **Weight** and the
  resulting **Chance**, then buttons to move it up or down, duplicate it
  and remove it. **Add an entry** adds a copy of the last.

  ![The Entries panel for Playlist 2, Team Slayer: eight entries from Lockout to Zanzibar, each Team Slayer - Slayer - teams, with Weight, Chance and the row buttons](../../../images/editor/hopper-entries.png)
  
  *Team Slayer's entries: map, game variant, weight and chance.*
- **Inspector** (right): **Start from a preset**, **Variants for the
  entries** (more variants to pick from, below) and **Advanced: raw
  fields** (every raw number of the playlist and its entries; leave these
  alone unless you know what they mean).

  ![The Inspector with Advanced: raw fields open: the playlist's name, type, status and other numbers, then a table of each entry's raw values](../../../images/editor/hopper-raw.png)
  
  ***Advanced: raw fields**, opened.*

Map names come from your disc. Without a disc, maps show as numbers
(`map id 3`) and presets can't fill a playlist: the Inspector says so under
the preset list, with **Open a disc or scenario...**.

### Edit a playlist

1. Click the playlist on the left.
2. Change its **Title** and **Description**.
3. For each entry, pick the **Map** from its list, and set its **Weight**
   (1 to 1000). An entry's chance of coming up is its weight divided by
   the playlist's total, shown under **Chance**.

   ![The second entry's Map list open over the table: Ascension, Beaver Creek, Burial Mounds, Coagulation, Colossus, Ivory Tower, Foundation, Headlong](../../../images/editor/hopper-map-picker.png)
   
   *An entry's **Map** list, open.*
   When there is a Forge map variant of that map (in a package that is on,
   saved in the game or fetched from Live), a second list under the map
   picks it, or **No map variant** for the map as it is. Publish the
   variant on Live first: the server refuses a playlist that names one it
   does not list.
4. Reorder entries with the arrows, copy one, or remove one. A playlist
   has between 1 and 100 entries.
5. Click **Save** (Cmd+S) in the document header to write a playlist
   item. Use the command bar's **Export playlist file...** for a standalone
   copy.

If something isn't valid (an empty title, say), it's listed in red under
the entries, and saving is refused until it's fixed.

![The Entries panel with the Title box emptied, and in red under the table: Playlist 2: the playlist needs a title](../../../images/editor/hopper-error.png)

*An empty title, reported under the entries.*

**Start from a preset** offers lineups from Halo 2's Live years. Pick one
in **Choose a historical playlist...**: the inspector lists the games it
would add, marking those your disc or file can't provide as unavailable.
Click **Fill playlist N with M entries** to replace the open playlist's
entries with them.

![A preset resolved against the disc: the Rumble Pit lineup with the games it would add](../../../images/editor/hopper-preset.jpg)

*A preset picked for playlist 1.*

![The Inspector with the Rumble Pit (launch) - 2004 launch preset: its description, the games it adds such as Slayer on Lockout and Oddball on Midship, two marked unavailable, and the Fill playlist 1 with 11 entries button](../../../images/editor/hopper-preset-panel.png)

*Close up: the preset's games, two of them unavailable, and the **Fill playlist 1 with 11 entries** button.*

### Give an entry another game variant

Click the entry's **Game variant**. The list has these groups:

- **Matchmaking**: the variants of the default lineup, each the record of
  a script.
- **Firefight**: the Firefight sets.
- **Saved**: variants from the game's save storage that run a script.
  Use **Refresh saved** to update this list.
- **Files**: `.h2variant` files you loaded this session that run a script:
  type a path under **Variants for the entries** and click **Load**, or
  click **Browse...**.

A hopper plays only variants that run a rules script, so the game's
built-in variants from your disc are not in the list. Pick one, and the
entry shows it with `(picked)` after it. A variant the game would refuse
is greyed out; hover over it to see why. To give an entry a script you
are writing, make its variant with **Export game variant...** in the
script editor and load the file, or call `playlist.entry_variant` with
`script` (`open` for the script in the editor, or a starter's name).

### Publish it

Save the file, then on your Live server's machine run:

```sh
h2 live hopper import <file>
```

Players get the new playlists the next time they sign in.
