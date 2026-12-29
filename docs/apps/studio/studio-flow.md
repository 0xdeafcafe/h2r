# Studio's flow: one way from any asset to its editors and to what it touches

Status: Partly built. Voices are documents (slices FL0 and FL5, built): the command pane lists every character and the announcer, a voice opens as a document, the [Voice screen](design/voice.md), and a sound that is speech starts a new line there. The link table and `asset.links` (slice FL1) are built. The document header (slice FL2) is built: the trail across documents, the origin, Links and Open with, and an asset identity for scripts, variants, playlists and package HUDs. The command pane searches the same rows the Browser lists (slice FL3): every tag of the tree, the set's packages and their items, with no map open. Package items (FL4) open the editors of what they build. The Browser lists **Game types** and **Playlists**, and scripts and variants opened from items have `item:` tab ids. One check (slice FL6) is built: the header's **Check** counts the document's findings in Problems, `check.run {asset}` and `problems.list {asset}` answer one asset's rows, the open script's diagnostics are Problems rows that open their line, and the HUD and screen editors draw their findings with Problems' line function. One undo (slice FL8) is built: every editor's Undo and Redo buttons run `Action::UndoDoc` on their document, and the mouth curve, Modeling, Textures and Animation steps are steps of their tab. One save (FL7) uses the edit target for variants, scripts, playlists, animation clips and spoken lines. One preview (slice FL9) is built: the header and Preview menu share the target switch and **In game**, which runs `game.preview {doc?}` and brings the Game panel forward. A variant boots the own game with the open record, and a script reloads into the own game, starting it if needed. The package document (FL10) opens from the Browser or the command pane and runs package commands. New from this (FL11) creates and opens a package source tab from the Browser or the header. The Browser also imports WAV sounds and adds YAML models with their atlases, and takes a WAV, a PNG or a model YAML dropped on the window. Its **Where used** and **Show edits** views (FL13) list the link table's rows, **Open as Tag data** (FL15) shows a tag in the field panel, and bitmap rows draw thumbnails (FL16). Forge map variants are documents and the Forge palette is a Browser kind (FL14); a variant saves as a `map-variant` item of the edit target (FL18). Forge mode edits the open scenario as a variant (FL19). The remaining slices describe the design.
Code: `crates/apps/studio/src/app/links.rs` (`links`, `role_of`), `api/assets.rs` (`links`), `app/commands.rs` (`palette`, `palette_assets`), `app/voices.rs` (`open_voice`, `voice_status`, `voice_asset_list`, `sound_new_line`, `sound_lines`), `app/voice_batch.rs` (`axis_columns`), `app/assets.rs` (`AssetId::Voice`, `AssetId::Forge`), `app/assets/{browse,forge,thumbs,drop}.rs`, `app/forge_variants.rs`, `ui/forge_variant.rs`, `ui/browser.rs`, `api/forge_variants.rs`, `ui/palette.rs`, `ui/sound.rs` (**Make a new line**), `ui/screens/voice/`, `api/shell.rs` (`shell.open {asset}`), `api/ui_screens.rs` (`ui.palette`); `app/shell.rs` (`Stack`, `undo_redo_doc`, `doc_can`), `crates/tools/tag-document/src/tag_doc.rs` (`next_step`), `app/sound_mouth.rs`, `app/textures.rs`, `app/anim/document.rs`, `ui/modeling.rs`, `ui/textures.rs`, `ui/anim/edit.rs`, `ui/scripts.rs`, `crates/tools/anim-edit/src/lib.rs` (`AnimDoc::share_steps`). Tests: `api/tests/links_tests.rs`, `app/tests.rs` (`go_to_anything_finds_every_voice_and_every_editor`, `go_to_anything_finds_a_tag_a_package_an_item_and_a_command_with_no_map_open`, `go_to_anything_opens_a_tree_tag_by_opening_its_map_first`, `a_sound_starts_one_line_row_that_targets_it`); `api/voice_clone/tests.rs` (`the_voices_kind_lists_every_character_with_its_dataset_state`, `a_voice_with_no_dataset_opens_on_setup_and_a_built_one_on_lines`, `a_line_said_from_a_sounds_pane_is_a_row_whose_target_is_that_sound`), `ui/sound.rs` (`a_voice_in_front_leaves_the_sound_editor_undrawn`), `api/tests/links_tests.rs` (`a_voice_lists_the_dialogue_sounds_its_rules_pick`); `app/shell_tests.rs` (`a_mouth_redraw_and_a_field_edit_undo_in_the_order_made`, `a_sound_and_the_map_keep_two_stacks`, `every_undo_button_runs_undo_doc`), `api/tests/bitmaps_tests.rs` (`a_bitmaps_tab_undoes_its_own_steps_and_the_map_keeps_its_own`), `api/anim/read_tests.rs` (`a_graphs_tab_undoes_its_documents_steps_in_the_order_made`), `app/script_edit_tests.rs` (`the_tools_compile_action_reports_in_the_tab_and_undoes`); `api/tests/forge_tests.rs`, `api/tests/import_tests.rs` (`a_dropped_source_file_becomes_the_item_of_its_kind`), `app/assets/thumbs.rs`, `app/assets/drop.rs`.
Switch: none.

Studio's editors were built one at a time, and each brought its own way
in, its own save, its own check and its own undo
([the survey](notes/2026-11-24-studio-flow-survey.md)). This page is the
one model they share. It sits on the shell of
[studio-redesign.md](studio-redesign.md) (the Browser, document tabs, the
inspector, Problems) and adds what that page leaves open: how a person
gets from one asset to the next. The rule that must hold: **every editor
is reached from the asset it works on, and every asset names what it uses
and what uses it.** No editor is reachable only from a menu.

Studio stays native Rust on Dear ImGui, with the theme of
`crates/apps/studio/src/theme.rs` and the layout of studio-redesign's
"The shell". Nothing here adds a new kind of chrome: the model is one
header strip, one menu and rows in panels that exist.

## How it works

### Everything is an asset

An asset is anything a person makes or changes. Each has an id, a kind, a
row in the Browser and a document tab.

| Asset | Id | Opens as |
|---|---|---|
| a tag | `tag:<group>:<path>` (`app::assets::AssetId::Tag`) | the editor its group gets (`app::kinds::KINDS`) |
| a package | `package:<id>` | the package document |
| a package item (a `.rules` script, a variant, a playlist, a screen, a HUD, a sound file, a model, an edits file) | `item:<package>:<n>` | the editor of what the item builds: the script editor, the variant's settings, the playlist table, the screen or HUD canvas, the sound editor, the model view, the tag the edits touch |
| a voice (a character's clone, the announcer's voice) | `voice:<character>` | the voice document ("Voices and the announcer") |
| a Forge map variant | the id of its `map-variant` item, `item:<package>:<n>`; `forge:<map>:<file>` (`AssetId::Forge`) for one saved in the game and in no package | the Forge variant document ("Forge variants and items") |
| a map | its scenario tag | the map editor |

A package item is the same document as the tag it builds. A `sound` item
and the `snd!` it builds are one tab; the header says which package the
tab writes to. A `rules`, `variant`, `sound` and `edits` item opens
(with the other tag-building items), as a tab of its `item:` id; a
`playlist` item's fragment, a wave set, and the screens' and HUDs'
items open their package, where they are listed, and the log names the
file and why it has no editor of its own (`App::open_item_package`).

### One way in

There are four ways to an asset, and all four run `Action::OpenAsset`, so
they leave the same tab in front:

1. **The Browser** lists every asset. Its Kind picker
   (`app::assets::KINDS`) has **Game types** (scripts and variants) and
   **Playlists** beside the tag kinds, and an item row of the Packages
   root opens on a double-click as a tag row does: in the editor of what
   the item builds (`app::assets::open_item`).
2. **The command pane** (Cmd/Ctrl+K, `command.list` and `command.run`) searches
   mounted tags, extracted assets and commands. Tag queries accept
   [names, paths and initials](command-pane.md#matching), `group:` for a tag class and `in:` for a level.
3. **A link** on another asset ("Links").
4. **A Problems row** (`App::open_problem`).

Package item rows open their editors from the Browser. The command pane
also lists commands such as `Open editor: Playlists` (a Live admin's alone). The HUD and the UI screens are benches, opened from a link (`nhdt`, `wgit`, `hud:`, `screen:`). Voice documents open from
the Browser's **Voices** kind, the command pane or **Open with** on a
dialogue sound.

The floating Sound and Animation windows become the
centre of their document or a pane of it, as studio-redesign's "What goes
away" says. A tab's editor is always in the centre.

### The document header

The Bench's header is the strip over every editor ([frame.md](frame.md),
"The window"): type and name, reach and origin, the edit strip and the
lenses. **Undo**, **Redo** and **Check** are Edit's; **Save** is File's
(Cmd+S).

Back and forward are Alt+Left and Alt+Right and the mouse's side buttons
(the history of `app/navigation.rs`: the tag history keeps the selection
inside tags, and `DocTrail` keeps the documents of every kind brought to
the front, so Back from a tag returns to the variant that led to it). A
script, a variant and a playlist file are the `item:` of the package
that carries them (`App::doc_asset`), and a HUD opened from a package is
that package. The chain row is the breadcrumb.

### Package one changed field

1. Open a placement’s source tag or open a tag from the Browser. Change a named field in its tag document. Without an edit target the change stays in the open map.
2. Choose **Package field...**, select the changed field and review its value. Choose **Every map that uses this tag** or **Selected maps**.
3. Pick a local package or enter a new package name and choose **Add patch**. Each field has its own scope inside the package. When a project or edit target already records the change, **Copy field to package...** saves an independent copy with the selected scope.
4. The package opens with the saved tag, field, value and map scope. **Build** checks its changes against the chosen map. **Play** starts Studio’s game with the built map. With an external game paired, it loads the level using that game’s matching package set. The **Enabled** control toggles the package. **Export...** writes the package sources and lock for transfer.

The window and `package.patch.add` read the same changed fields from
`app/edit_lines.rs`. A patch identifies its tag by group and path. A
selected map receives the change only when it contains that tag.

Undo in the open document affects the draft. To update a saved patch,
package the field again with the same destination and map selection.

### Links

`app/links.rs` answers one question for any asset: what it uses, what
uses it, and which editors open it. `asset.links {asset}` is the same
answer over the API, and the Edit menu's **Links** and **Open with** and
the inspector's **Where used** section draw it.

The Browser lists the same rows in place of its list
(`app/assets/browse.rs`, `ui/browser.rs`):

| View | From | Rows | API |
|---|---|---|---|
| **Where used** | a row's menu, Edit's **Links** menu | the asset's `used_by` | `asset.where_used {asset}` |
| **Show edits** | the same menus, on a tag or a package | each item with a patch on the tag in load order, or the package's own edits; `via` is the item's lines | `asset.edits {asset}` |

A view's heading names its asset and **Clear** (`Action::ClearBrowse`)
brings the list back. A row opens as any Browser row does.

```
{ "asset": "tag:weap:objects\\weapons\\...\\pogo_unsc",
  "uses":    [{ "asset", "role", "via" }],
  "used_by": [{ "asset", "role", "via" }],
  "editors": [{ "id", "label", "why_not" }] }
```

`role` is the plain word the menu groups by (Model, Animations, Sounds,
HUD, Projectile, Script, Voice, Package); `via` is the field path or the
manifest key the link was read from.

| From | Lists | Read from |
|---|---|---|
| any tag | **uses**: the tags it references, grouped by role | the tag's file in the tree; `via` is `node <n> +<offset>`; the role is the kind of the target (`app::links::role_of`) |
| any tag | **used by**: the tags that reference it | a scan of every tag file of the tree |
| any tag | **used by**: the packages that edit or add it (`via` is `edits` or `adds`) | the edit lines and items of the set (`app::assets::overlay`) |
| a `variant` item | **uses**: the `rules` item of its script | the files' stem up to the first `.`, the key the script registry gives both |
| a `rules` item | **used by**: the `variant` items of its script | the same key |
| a dialogue sound | **uses**: the voice that says it (`voice:<character>`) | the character whose rules pick its path (`voice::dataset::CHARACTERS`) |
| an `edits`, `tag`, `bitmap`, `sound` or `model` item | **uses**: the tags it edits or adds; **used by**: its package | the item's source and tag |
| a package | **uses**: its items and the packages it `requires`; **used by**: the packages that require it | the manifest |
| a tag Forge places | **used by**: the map variants that place it (role `Forge variant`, `via` is `<n> placed in <name>`) | every saved variant's added entries (`app::forge_variants::users`) |
| a Forge map variant | **uses**: the tags it places | the variant's document (`app::forge_variants::uses`) |
| a voice | **used by**: the dialogue sounds its rules pick; **uses**: the sounds its done lines replace (`via` is `line <n>`) | `voice::dataset::CHARACTERS`' rules over the tree's `snd!` tags; the batch (`App::asset_links`) |

Not built yet: a variant `.h2variant` record's script prefix, and the bitmaps and strings
of a screen or HUD. A file that does not decode is named in `problems`
and the rest of the answer stands.

**Used by** is the same table read backwards, from a scan of the tree's
tags and of the set's manifests. A link menu lists at most 20 rows per role and ends with
**Show all in the Browser**, which sets the Browser's search to the
query that lists them.

**Open with** lists the editors of the front asset: its kind's own
editor, **Tag data** (the field panel, which every tag has), and the
editors of other kinds that work on it. For a dialogue sound that is
**Voices**; for a variant, **Script**; for a weapon, **Model** and
**HUD**. An editor that cannot open says why in the row (`why_not`), so
the menu also answers "why is there no editor for this".

Following a link pushes the navigation history, so Back returns to the
weapon from its model with the weapon's selection as it was.

### Shared patterns

Each of the four is one control in the header, one keyboard shortcut and
one API method, whatever the kind.

| | Control | Does | Replaces |
|---|---|---|---|
| **Preview** | **In game** (Cmd/Ctrl+Enter) in the header; the kind's own picture is the centre of the document | `game.preview {doc?}` for the front document (`app/preview_switch.rs`); a variant or a script previews by starting or reloading Studio's own game with it (`game.start`, `rules.reload`), and the Game panel comes forward with the result | the Preview menu as the only control; the script editor's **Reload**; choosing the variant in the game's menus |
| **Check** | **Check** in the header, with the count of this asset's findings | `check.run` narrowed to the asset, and the kind's own check (`ui.check`, `hud.check`, `package.check`, the script's analysis); the findings go to Problems, and the editor shows Problems' rows for this asset, drawn by the same row function | the HUD's and the screens' **Checks** lists and the script editor's **Check** section as private lists |
| **Apply** | an edit applies to the document at once. **Save** (Cmd/Ctrl+S) writes the document to the edit target ("into: pogo"), and only there | `app::edit_target`; a variant, a script, a playlist and a Forge map variant save as `variant`, `rules`, `playlist` and `map-variant` items of the target; a voice line saves as a `sound` item | the variant and playlist editors’ file saves, the animation package picker and the voice editors’ separate save controls |
| **Undo** | Cmd/Ctrl+Z, and **Undo**, **Redo** in the header, on the front document's stack (`Action::UndoDoc`, `App::doc_can`) | every editor's steps are steps of its document | the private **Undo** buttons of Modeling, Textures, Animation, the mouth curve and the script's compile |

A tag's steps are kept in more than one place, and that is what one undo
of it reads: the tag document numbers every step of the open map's tags as
it is made (`TagDoc::next_step`), and the editor of a tag's kind that
works outside its bytes numbers its own on the same counter: a sound's
mouth curve, a bitmap's pixels and shape, an animation graph's documents
(`AnimDoc::share_steps`), and the scenario's placement edits
(`Session::share_steps`). `App::doc_can` and `undo_redo_doc`
(`app/shell.rs`) compare the numbers: Undo takes the newest step not
undone, wherever it is, and Redo the oldest undone step that no newer step
has made wrong; it stays gone once that newer step is undone too
(`App::doc_forget_undone`). The map's own step is the newest of its placements' and
its tags' edits, by the same rule (`app/map_undo.rs`). The map's scripts are the map document's while the
Scripts surface shows them, so a compile is its step; a target in edit
mode takes the map's undo, as [modeling.md](../../tools/mesh-edit/modeling.md) says. The
header's **Undo** and **Redo** and the editors' own buttons all run
`Action::UndoDoc` and `Action::RedoDoc` on their document, as Cmd+Z and Shift+Cmd+Z do: no editor has an undo that its
document's does not take.

**One owner for the front edit.** Cmd/Ctrl+Z, Edit's **Undo** and
**Redo** (and the command pane's text for them), `doc.undo` and `doc.redo`
without a `doc`, and the unsaved-changes prompt all ask `App::edit_owner`
(`app/edit_owner.rs`), so they cannot disagree. The owner of a direction is
the first with a step of: the document in front (a tag tab; a camera
track's tab, whose step is its editor's; the bitmap on the Textures
canvas), Water, the ground, the Sky tool, then the active tool's stack (the
plan draft, block-out document, edit-mode target or the map's timeline). With
Ground or Paint in hand the ground's steps and the map's are one timeline, in the
order they were made (`App::ground_in_turn`, **Test**
`plants_laid_and_taken_off_after_a_hill_go_back_before_it`). A
change of the level's own sky made with another tool in hand, as
`skybox.arrange` does, goes before the ground's and the map's steps while it is
newer than they are (`App::sky_next`, **Test**
`undo_with_the_ground_in_hand_takes_a_later_change_of_the_sky_first`). So does
a recolour of the level's pictures made with the ground, the geometry or the
sky in hand (`App::recolour_next`, **Test**
`a_recolour_is_undone_with_the_geometry_in_hand`). The
Cinematics page in front is the cinematic's history alone
(`EditOwner::Cinematic`, [cinematics.md](cinematics.md#undo)),
never the session behind it. The game type page's Presets lens in front is
its own stack, whatever tool is behind: each preset change is a step of
the script's text, the menu and Cmd+Z take one, and with none they are
off. The Skulls and
Campaigns pages are their own histories (`Doc::Skulls`, `Doc::Campaigns`,
`app/game_setup/steps.rs`): every change to the set or the campaign is a
step, and a name or a dial changed in one go is one. The Strings page is what is typed there and not saved, or the
labels on the map while they are shown (`EditOwner::Strings`,
[strings.md](design/strings.md#what-is-typed)). In Forge mode the open
variant is the owner. A document drawn over the Engine bench (those two, Game
variants, the game type page, Game content) is its own stack, never the
Playlists tool's behind it. A document page in front that holds unsaved
edits it has no step for (a script's text, whose undo is the text's own)
takes none from behind either, and the text names it ("Nothing to undo
in Skulls"): the focused page's newest edit always comes first. When none has
a step and some editor is dirty, the stacks the
map's unsaved mark counts (the scenario session, tags, bitmaps, scripts)
and the other dirty tools follow. Undo is enabled exactly when an owner
exists, and both Edit menus (the window's and the native one) title the
item with the step it takes ("Undo Turn on Iron", `MenuItem::title`), and
with whose it is when its editor is behind the page ("Undo Set position in
example"). A step taken from an
editor behind the one in front brings that editor forward (its tab, else
the tool) and the status line says "Undid in example", so Redo then runs
from the owner in front (`App::edit_run`). With no step to take,
the text says "Nothing to undo" and, while any editor is dirty, names
those editors and that Discard drops their changes (`App::dirty_names`).
The prompt for one tool lists the others with unsaved changes ("Also
unsaved: ..."), since Discard drops that tool only and asks again.

**Every step has a name.** `App::edit_steps` (`app/step_names.rs`) is the
owner's steps by name, the next one first: what the menus say, and the list
held behind the toolbar's **Undo** and **Redo**. A pick in the list takes that
step and every one before it (`Action::Steps`), and stops at one that is
refused.

| The stack | Where a name comes from |
|---|---|
| The map's timeline, a tag's document | The label each step was made with, all of its stacks in one order by the steps' numbers |
| Water, Ground, a font, a sound, a clip, block-out, a HUD, a screen, the VR page, Strings | The name the step was made with |
| Skulls, Campaigns, the game type page, playlists, a material, a camera track, a map variant, a package's HUD file | What differs between the document before the step and after it |

A new stack gives its names one of those two ways and is a branch of
`App::owner_steps`.

### The question about unsaved changes

What the person does in the window waits on the question
(`app/unsaved_ask.rs`); a call never raises it: it is refused with `UNSAVED`
instead ([agent-api.md](agent-api/agent-api.md#unsaved-changes)).

| When | The question |
|---|---|
| Save, Discard or Cancel is picked | is answered |
| The level it asks about is closed another way, or another level opens | goes away: there is nothing left to answer |
| It is about quitting or restarting | stays until it is answered |

### Unsaved edits at every exit

Quit, Restart, another map, another source, **Close** on the scenario,
Open and another font on the Fonts page all ask one list (`app/pending_edits.rs`, drawn by
`ui/pending_edits.rs`) of what they would drop:

| Row | Exit (Quit, Restart) | Map change, Close, Open | Save all and the row's Save | Discard | Review opens |
|---|---|---|---|---|---|
| A dirty tool (the map, bitmaps, a playlist file, the HUD, our screens) | every tool | the map and its bitmaps; closing the Playlists tab asks about the playlist file alone, by name (`Playlists · saturday.dat`), as closing that tab | the tool's save; one that needs Export map, a package or Save as says so | closes the tool's document | the tool's tab |
| String drafts, one row a map, language and package | all | the open map's | `strings.draft.save` for the group; a group that saves in part stays with its new count, the first string that failed and why (`0x08000002: …`) | drops the group | Strings on that language, while its map is open and its package is the write target |
| The Firefight and Siege layouts (`Firefight layout · map`), one row a map and mode | yes | the open map's | `firefight.save` or `siege.save` to the edit target; with no target, or a layout the save refuses, the row says why and the map stays open | the tool starts afresh on the next map | World on that tool, while the map is open |
| The time of day (`Time of day · map`: it differs from the saved doc) | yes | yes | Save environment | Revert | the World's Sky tool, on Sun |
| A cloud or world draft (`Clouds · map · package`, `World · map · package`): an edit kept over its `content/sky` source while the open map holds no `clds` or `wrld` tag (`EnvState::cloud_draft`, `world_source_draft`), apart from the time of day | yes | yes | writes its source (`clouds::save`, `world_tag::save`); the time of day's save leaves it | the source's layer or world back, one undo step (`discard_draft`) | the World's Sky tool, on Clouds or What it stands on |
| The open font (`Font · name`) | yes | no; another font asks about it alone ([fonts.md](fonts.md)) | written to its output file; with none the row says so | goes with the exit or the other font | Fonts, on that font |
| The rules script (`Rules script · title`), its rules and presets | yes | no (it outlives the map); closing the game type page asks about it in one row | the file, rules and presets together, as the game type page saves it | put back as last opened or saved, the typed numbers dropped | the game type page on its Rules lens, while the same file is open |
| A skull set, a campaign, by name (`Skull set · Winter tour`) | yes | no | as their tab saves | goes with the exit | the tab |
| An animation | yes | no | in its own editor: the row says so | goes with the exit | the graph's tag with that clip picked, while its map is open |
| A picture with unsaved layers (`Picture · bitm:path`), one row a bitmap | yes | no | as its page saves it, into the write target (`App::pixels_save_draft`) | goes with the exit | its page, while the open map holds the bitmap; else the row says to open its map or Save |
| A cutscene draft (`Cinematic draft · name · map (did not compile: why)`), a shot edit whose recompile failed (`App::cinematic_draft_rows`) | yes | the open map's | in no list: the map's scripts do not hold it; the row says so (`PendingEdit::saved_by`) | dropped (`App::cinematic_drop_draft`) | the Cinematics page on that cutscene, while its map is open |
| A package cinematic (`Cinematic · title · map (package source, unsaved)`): it differs from what the edit target holds (`App::cinematic_authored_unsaved`) | yes | the open map's | written to the edit target as package source (`App::cinematic_save`); with no target the row says so | the package's put back, a new one dropped (`App::cinematic_authored_revert`) | the Cinematics page on it, while its map is open |
| A Forge variant, a pose, a shader override (`Shader override · tag · pass N`, one row a pass), a HaloScript draft (`HaloScript draft name (map)`, by its map and name) | yes | no | in its own editor: the row's Review tooltip says where (`PendingEdit::saved_by`); a shader override is pushed to the paired game, not saved | goes with the exit | the Forge or pose tab; the shader tag's page, while the open map holds that tag; the Scripts tool with that script or global selected, while its map is open (`App::reveal_script_draft`); otherwise the row says which map to open |

Each row has **Review**, and a row the list can save has **Save**. Review
cancels the action and opens the row's draft where it is edited: each row
keeps the page that edits it (`App::open_page`'s key) and which draft it
is (`pending_edits::Draft`, the string group, the layout's map and mode).
When the draft cannot be shown there (its map is not open, another font
or script took its place) the list stays, the action still waits, and the
row says why. A row's **Save** saves it alone; once nothing is left the
action goes on. **Save all** saves what it can and is offered while any
row can save here; a row whose save fails keeps its reason under it (the
save's own first error, `pending_edits::save_failure`: "Playlist 1: the
playlist needs a title", never a pointer to the log) and the action
waits, so Studio stays open (and a map change keeps the map open). What
the list's saves already wrote stays at its top, a receipt a row with
where it went (`PendingList::saved`: "Saved Skull set · Winter tour:
saved skulls/winter-tour.skulls.toml in mine"), since Cancel does not
take a written file back; once the action goes on the receipts go to the
Log. A row that saves into a package with none chosen (the playlist file,
a skull set, a campaign) saves to Unsorted (`scratch`, `App::save_package`);
nothing asks. **Discard** runs only while the list is still what was shown; a
new edit asks again. One dirty tool alone keeps that tool's own question,
which offers Save, Export map or Save as; a UI screen or the bitmaps
alone, whose question has no save, get the list and its row **Save**
(`App::pending_list_for`). The map's question on an edit target names
the edits a package cannot hold (placements first) and offers **Export
map...** in place of Save. `App::perform` (the agent API's actions) refuses
the same rows beyond the tools unless the call discards.

**Revert** puts the document back to the edit target's saved state and
is one undo step. **Export...** (a `.map`, a `.h2variant`, a WAV, a PNG)
is the one way a file leaves the edit target, and is in the File menu
for every kind that has one.

A kind with no picture of its own says so in the centre and offers **In
game**. A control that cannot run is drawn disabled with its reason on
hover.

### What was changed during play

The one Changes tab has a group, **Changed during play**, of what was done to
the open level while a game ran (`ui/shell/window_panes/changes.rs`,
`app/play_changes.rs`). With nothing in it there is no group. The level's
other unsaved edits are then under **Other changes**.

| Control | What it does |
|---|---|
| Keep, Keep all | the change leaves the group and is an unsaved edit like any other |
| Put back, Put all back | the thing is as it was before the change, in the level, and the game is sent that like any edit |

- Saving the level keeps all of them. A second round adds to the group.
- A drag or a typed run is one row, as it is one step of Undo.
- A placement or a tag is put back by a step of its own, though other things were
  changed after it. Undo brings the change again.
- Other documents (ground, geometry, scripts and so on) go back by Undo, so
  theirs has to be the newest step. Redo brings the change again.
- Put back is off when a later change is on top of this one, and its tooltip
  says which.
- Put all back is one press. What could not go back stays in the group, with
  why.

Which steps are of play is worked out by
[play-changes](../../tools/play-changes/play-changes.md). Agents have the group
as [`change.during_play`](agent-api/agent-api-workspace.md#what-was-changed-during-play).

### Voices and the announcer

Voices are assets, and a new line starts from a voice or from a sound.

- **A voice is a document.** The command pane lists each
  character of `voice::dataset::CHARACTERS` and the announcer's Fish
  Audio voice (`app::voice_cast::command_names`, `voice:<id>` rows).
  Opening one (`App::open_voice`) gives the
  [Voice screen](design/voice.md), `Doc::Voice`: its **Lines**, with a new
  one over them, and its **Set up**. A voice with no dataset opens on Set up,
  one that has one on Lines, and the voice becomes the batch's default. The
  document is one tab: opening another voice shows it there. Its
  **Links** list the dialogue sounds its rules pick and the sounds its
  lines replace (`App::asset_links`).
- **A dialogue sound starts a line.** Under the waveform and the mouth,
  **Make a new line** (`App::new_line_beside`) starts a draft beside the sound,
  in the voice that says it, and shows it on the Voice screen; a draft that was
  started there and not kept is shown again. **Keep** makes the take a `sound`
  item of the edit target. A batch row whose target is the sound
  (`App::sound_new_line`, `voice.say_batch`'s `tag`) is saved with it.
- **The announcer's own clips** (`content/announcer/`, the medal lines) are
  `sound` items of the package that ships them, so they are rows under
  Sounds and open in the same document.
- **The announcer's voice** (`voice:announcer`) opens the same screen:
  its Set up says whether the Fish Audio key is there.

### Forge variants and items

Two Browser kinds, read with `forge_doc`, the set's `map-variant` items
(`workspace::map_variants`) and the variant store
(`forge::files::variants`; [forge-map-variants.md](../../extensions/forge/forge-map-variants.md),
"A map variant in a package").
Code: `app/forge_variants.rs`, `app/assets/forge.rs`, `ui/forge_variant.rs`,
`api/forge_variants.rs`.

| Kind | Rows | Opens as |
|---|---|---|
| **Forge variants** | the `map-variant` items of the packages that are on, then every variant of `<data>/map-variants/<map>/`, saved in the game and fetched from Live, each with its map and how many things it holds | `Doc::Forge`: a searchable list of variant placements and the selected placement's fields. A fetched one lists and does not open |
| **Forge items** | every tag of the tree in a group Forge places, the tags the packages that are on add in those groups, and the kit's block-out set; the last two are marked **custom** | the tag's own editor; **Where used** lists the variants that place it |

A thing is an entry the variant adds (`added:<op>`) or an entry of the
base map it edits or removes (`base:<block>:<index>`). Its fields are the
fields the variant writes for it.

The Forge document identifies the map, variant, source and save state.
Studio and the in-game palette use the same object and block-out names
from `forge::palette`. Placement search matches the row, target and full
tag path. The selected placement remains visible when the query changes.

The Forge tab shares the World picture and keeps its own pane positions.
The left pane shows the searchable palette, including favourites,
recent pieces, weapons, vehicles, scenery, block-out pieces, prefabs, spawns
and goals, followed by the budget. Choose a piece and click a surface, or
drag it to the picture.
Both routes use the same grid and budget. A connected game can report its
object pool. Without that reading only the known limits appear.

The right pane has the picture tools, selection, searchable Objects tree,
Variant check and folded Live upload. Position and rotation edit the
selected placement. Turn left and Turn right use the angle step in the
toolbar. Scenery, crates and machines have seven game-type checks with at
least one tick. Spawners use their own fields. The placement rows and the
level picture share the same variant target even when deleting an entry
changes the display indices. Use the row menu to restore a changed level
entry.

The toolbar switches between Level and Forge variant. Its grid and angle
controls share the World gizmo settings. Drop moves a selected placement to
the level surface beneath it. Duplicate copies the fields and properties
of one placement added by the variant, and Delete removes the selected
placement. **Start in Forge** opens the paired game on this variant. Links,
Nav and AI are game tools. Volumes, Emitters, Shape and Paint have no
editable variant records.

| Step | Action | API |
|---|---|---|
| Edit a field | `Forge(ForgeAction::Set)`: the write that gives the field its value takes the new one, of the same type, and the document must still pass `forge_doc::validate` | `forge.variant.set` |
| Undo, redo | `UndoDoc(Doc::Forge)`, `RedoDoc(Doc::Forge)`: one step per field edit | `doc.undo`, `doc.redo` |
| Save | `Forge(ForgeAction::Save)`, the **Variant** group's **Save** and Cmd/Ctrl+S: a `map-variant` item of the edit target (`App::save_forge_item`) | `forge.variant.save {package?}` |

| Opened from | Save writes | The document is then |
|---|---|---|
| an item of the edit target | that item's source | the same item |
| an item of another package | a new item of the target, `map-variants/<map>/<name>.h2mapvariant` | the new item |
| a file saved in the game (`forge:<map>:<file>`) | a new item of the target; the file stays as it is. **Save** is offered with no edit made | the new item |

With no edit target the variant saves to Unsorted (`scratch`) and the API
answers `package: "scratch"`. Studio writes no file under `<data>/map-variants/`: the
game lists a package's variants with the ones saved in it. A variant is
an item row of its package in the Packages root, under the **Forge
variants** kind, and the command pane finds it as it finds any item. A
variant with unsaved edits does not close, and another does not open
over it.

Studio has one Live account, in the bar's **Live** menu: it shows the
signed-in gamertag with **Sign out**, or the gamertag and sign-in code
boxes with **Sign in**. The window holds only the upload: **Preview**
renders the World camera's view as the variant's picture (a PNG of at most
512 KB), and **Upload to Live** puts the variant, without the session's
kit, with that picture in the signed-in account's list on Live. Signed
out, the window says **Sign in to Live**, a button that opens the bar's
menu. The key the sign-in makes is kept in the Keychain
([agent-api.md, "Live account"](agent-api/agent-api.md#live-account)).

Not built yet: a field the variant does not already write, an entry's
properties, and the game's saved files in the command pane.

### Forge mode

A mode of the World for the open scenario: the scenario is edited as a Forge
map variant, with only what a variant can hold. **Level > Forge** turns it on for the open level and brings the variant forward
(`Action::OpenForge`; the command pane's `menu:forge`), as does the switch in the
viewport strip's More list, the variant toolbar's **Forge variant** choice and
`forge.mode {on}`. The level picture sits between the palette and the
variant inspector. The inspector holds the selected placement, the
searchable list of edits, the file actions and Live upload. The palette
starts with a search and the category counts. The chosen category has a list
and grid view, with a model preview for a picked piece when Studio can draw
it. The variant's budget follows the pieces. The palette's title menu holds
All, Natural, Refresh palette, Save selection as prefab and palette read
details.

**Open variant...** is a searchable dialog of the variants of every map,
grouped by map (`forge.variant.list`, `forge.variant.picker`). The selected
thing's fields are typed controls: a switch, a number, a row of numbers, a
text box for a text. Opening another variant clears the old preview. Forge
stays on and shows the new variant if it belongs to the open level.
Turning the mode off closes the tab when the variant has
no edits. Code: `app/forge_mode.rs`, `ui/forge_variant.rs`, `ui/toolbar.rs`,
`api/forge_variants.rs`.

| | In Forge mode |
|---|---|
| Offered | the palette's items, spawns and goals placed; the map's own placements moved and turned with the gizmo; the fields and properties the variant writes; the budget readout |
| Not offered | BSP and geometry, block-out, lighting, tag fields, scripts, AI and encounters, trigger volumes, scale, and adding or deleting the map's own placements. Each tool is disabled with a one-line reason (its hover; `forge.budget` lists them), each action and API call is refused with `Forge mode: <reason>` |
| Edits go to | the map variant document (`Doc::Forge`, "Forge variants and items"): the open variant of this map, else a new one named `Forge <map>` over the map file's hash |
| Undo, Redo, Save | act on the variant: `Action::Undo` and `Redo` run `UndoDoc(Doc::Forge)` and `RedoDoc(Doc::Forge)`, `Action::Save` runs `Forge(ForgeAction::Save)` (the `map-variant` item of the edit target, FL18) |
| Export | `ForgeAction::Export(path)`, the **Variant** group's **Export**, `forge.export {path}`: the variant file, written after `check_variant` and read back with `forge_doc` |
| Off | restores the scenario, its selection and its Undo and Redo history; the variant's tab stays open only if it has unsaved edits |

The mode refuses to start with Block-out on, with no scenario open, or
while another map's variant has unsaved edits.

**The gizmo.** Select a placement in the World, the map's own or one the
variant added, and drag it with Move (G) or Rotate (R). The placement moves on
screen as it does outside the mode; the finished drag is one entry op of the
variant, a move or a turn of `base:<block>:<index>` or of `added:<op>`
(`ForgeAction::Move`, `ForgeAction::Rotate`). A base entry's print comes from
the map's own data (`forge_build::base_print` over the base file and the
scenario's source rows, `App::base_print`), so no running game is needed.

**The variant in the World.** The variant's added entries are placements of
the open scenario's own lists, added with `Session::add_entry_with` as each
is placed and when the mode starts, so the World draws, picks and moves them
through the same placement list (`Session::markers`) as the map's. They and
the gizmo's drags are a display of the variant over the map: each is one undo
step of the scenario's session, taken back with the variant's Undo, given back
with its Redo and taken back when the mode ends, so the scenario is never
changed. An entry whose tag the map's palette lacks, or whose block has no
room, stays in the variant and is not drawn; the log says so.

When the mode starts (or a saved variant opens) its ops are replayed in the order they were
made as the same display steps (`forge_show_op`): the entries it added, the
moves and turns of the map's own entries and of added ones, and its deletes
(`Session::remove_entry`), so the World shows the variant as it is. A base
entry is found by its map index (`forge_session_index`) through a record of
each list's order (`ForgeMode.slots`) that follows the list's swap-remove: a
delete moves the block's last entry into the slot.

A `Reset` of an entry the
display moved or turned writes the map file's values back
(`Scenario::shipped`); of one the display deleted, appends the map file's
bytes of it again, at the end of the list. Each is one display step. Undo,
Redo and turning the mode off take back and give back the replayed steps as
they do the others. `ForgeAction::Reset` makes the op; a variant file may
also hold one.

**The budget.** The readout lists each block the engine limits with what is
left, from `forge::budget_of`, the function the game's `Session::budget_for`
is, over the open map's own block counts. A placement into a full block is
refused with the game's sentence. The object pool is the running game's: with
a game in Forge paired (`game.start {forge: true}`), `forge.capacity` is read
after each `forge.things` and every 2 s while the game runs (the Play poll,
`pool_due`; the pool is forgotten when the game stops), and the pool binds the object blocks as it does in
the game (`pool_slots`: the free slots plus the objects the variant makes).
With no game the readout says the pool is unknown and only the blocks' counts
bind.

**Properties.** The Forge panel shows an entry's properties as chips and
switches, for the focused thing and for the placement selected in the World
(`ForgeAction::SetProperty`, one `EntryOp::Property`, `forge_doc` checks the
block): an item spawner's team (1 to 8), spare clips (0 to 10) and whether it
is placed at a round's start; a starting point's weight (Low, High); an
object's game types.

**Spawns and goals.** The palette's **spawns** and **goals** categories add a
player spawn and a goal of each kind as entries of the variant
(`ForgeAction::PlaceMarker`, `forge_variants::MARKERS`): flag spawn and
return, bomb spawn and return, oddball spawn, territory and hill corner, each
a netgame flag with its type, and the spawn a starting point.

### The package document

Double-click a package in the Packages root, choose it in Go to
anything, or follow a package link to open its document. The document
shows the manifest, credit, lock and items. An item opens through the same
`item:` route as its Browser row. Local packages can be renamed and set as
the edit target.

[Package](design/package.md) is its page: what it changes in the game, thing
by thing, before and after, the levels it reaches, what it is made of, its
picture and words, its marks, **Send to a game**, **Share** and **Export**.

**New package...** in the Packages root or the toolbar's **Saves to** list creates
a local package, makes it the edit target and opens it. The first row becomes the name field. It takes the keyboard and Return
creates the package. Studio checks the ID as the name is typed (`edit_target::new_package`), and a taken one is named before
anything closes. **Add to package**
in the shared header adds a manifest item for a source already in the
selected local package. A tag header supplies its tag path to the form.

### The three journeys in this model

**Design.** These journeys include the FL10 and FL11 controls. How to
use what Studio has is in its [guide](README.md#the-guide).

**A new weapon.** Browser > Objects > a weapon > **New from this...**
makes the copy in the edit target (`asset.copy`), or in Unsorted
(`scratch`) when there is none; nothing asks. The copy opens in a source tab marked **new in** its
package. Open a map that contains the built tag to edit its fields. **Links** lists its model, animations,
sounds, HUD and projectile by role; each opens its own editor, and Back
returns. **Check** counts the weapon's findings and those of what it
uses. **In game** holds it in Studio's own game. **Save** writes every
changed document to the target. The package document builds and
publishes it.

**An announcer line in a cloned voice.** Browser > Sounds > the line.
**Make a new line**; type the text or **Write me some**; **Say it**; play the
takes; **Keep** one; **In game**. A voice that cannot speak says why under the
line, and **Set up** beside it shows what it needs.

**A game type.** Browser > Game types > **New script...** opens the
script editor as a document of the edit target. **Open with > Variant**
makes or opens a variant of it. **In game** starts Studio's own game on
the variant and brings the Game panel forward; a save reloads it.
**Save** makes both items of the package. The package document's
**Check**, **Build**, **Play** and **Publish...** finish it.

The Browser's **...** menu has **Import sound...**, which opens the WAV
on a track in the Sound document, and **Add model...**,
which takes a primitive model
YAML and the atlas PNG it names beside it, and opens the authored mesh in an orbiting Model stage with shaded and
wireframe views. Both ask for the destination tag path and use the edit
target. The package source tabs show authored inputs before a map
contains the built tags.

## Interfaces

- `asset.copy`, `import.sound` and `import.model` open the new document,
  using the edit target when `package` is omitted.
- `asset.links {asset}` (built): the link table above, in
  `crates/apps/studio/src/api/assets.rs`; it also answers `problems`,
  the files it could not read.
- `asset.where_used {asset}` and `asset.edits {asset}` set the Browser's
  link view and answer its rows.
- `forge.variant.list`, `forge.variant.read`, `forge.variant.set`,
  `forge.variant.save` and `forge.items` are the Forge kinds
  ("Forge variants and items"); `shell.open` and `asset.links` take a
  `map-variant` item's id as they take any item's.
- `shell.open {asset, tab: "data"}` is **Open as Tag data**: the tag's tab
  shows the field panel in place of its group's editor
  (`Action::OpenFields`, `App::as_fields`); a plain open brings the editor
  back.
- `asset.thumb {asset, out?}` writes the picture a Browser row draws: a
  package's PNG bitmap item, or a bitmap tag of the open map.
- `asset.drop {file, package?}` is a source file dropped on the window:
  a WAV, a PNG or a model YAML becomes the item of its kind in the
  package (`Action::DropFile`, `app/assets/drop.rs`).
- `asset.list` lists package items by the kind of what they build,
  including **Game types** and **Playlists**. The **Voices** kind lists
  a `voice:<id>` row for each character and the announcer, with `state`,
  `minutes`, `pending_asr` and `tuned`.
- `shell.open {asset}` takes `item:`, `voice:`, `tag:` and `package:` ids and
  opens the same tab as the Browser. The package document uses tab id
  `package`.
- `check.run` and `problems.list` take `asset` and answer that asset's rows
  (`App::asset_problems`).
- `game.preview {doc?}` (built) runs **In game** on the front or named tab. The paired kinds use the same plan as the explicit `game.preview {what, ...}` form.
- `ui.palette` lists every asset `asset.list` does, and every command.
- `App::open_voice` (`Action::OpenAsset` on `voice:<id>`), `App::sound_new_line`
  and `App::sound_lines` (built) are the ways in; there is no Voices window action.

The window has no action the API lacks; each slice's test drives it
through the method.

## Slices

Paths are under `crates/apps/studio/src/`. Tests use invented data and run
headless. S denotes under 800 lines including tests and M under 2,500.

| # | Slice | Size | Needs | Files | Accepted when |
|---|---|---|---|---|---|
| FL0 (built) | **Ways to Voices**: the editors and Voices in the command pane; a line for a sound | S | nothing | `app/commands.rs`, `app/voices.rs`, `app.rs`, `ui/sound.rs` | `go_to_anything_finds_every_voice_and_every_editor`; `a_sound_starts_one_line_row_that_targets_it` |
| FL1 (built) | **The link table**: `app/links.rs`, `asset.links`; tag references by role, packages of a tag, variant and script, sound and voice, package and items | M | nothing | `app/links.rs` (new), `api/assets.rs`, `api/tests/links_tests.rs` (new) | on an invented map and package: a weapon lists its model under Model and its sound under Sounds; the model lists the weapon under Used by; a variant lists its script and the script the variant; a tag an edit line touches lists the package; a sound under an invented character's path lists that voice |
| FL2 (built) | **The document header**: the strip on every surface, with the trail, the origin, the edit target, **Links** and **Open with** drawn from FL1 | M | FL1 | `ui/doc_header.rs` (new), `ui.rs`, `ui/tags.rs`, `ui/screens/playlists/`, `ui/ui_screens.rs`, `ui/hud.rs`, `ui/textures.rs`, `headless.rs` | each kind's document draws the header at 1000 by 420 with no stray child window; the header's text for an invented weapon names its package and its roles; following a link and going Back returns the first tab with its selection |
| FL3 (built) | **Command pane search**: the rows of `asset.list` for every root, packages and items, and every menu command | S | nothing | `app/commands.rs`, `ui/palette.rs`, `api/ui_screens.rs`, `app/tests.rs` | with no map open, a query finds a tag of an invented tree, a package, an item and a command, each under its kind; running each opens its document |
| FL4 (built) | **Items open**: item rows open the editor of what they build; the **Game types** and **Playlists** kinds; script and variant tabs with `item:` ids | M | FL2 | `app/assets.rs`, `ui/browser.rs`, `app/shell.rs`, `app/rules_edit.rs`, `ui.rs`, `api/shell.rs` | a double-click on an invented package's `rules`, `variant`, `sound` and `edits` items opens the script editor, the variant's settings, the sound editor and the edited tag; `shell.open {asset: "item:..."}` leaves the same tabs |
| FL5 (built) | **Voices as documents**: `Doc::Voice`, the **Voices** kind, the [Voice screen](design/voice.md) (Lines, Set up), a new line from a sound | M | FL2, FL4 | `ui/screens/voice/`, `ui/sound.rs`, `app/shell.rs`, `app/assets.rs`, `app/voice_batch.rs`, `api/voice_clone.rs` | with the fake sidecar: the Voices kind lists every character with its dataset state; a line said for an invented sound is a row whose target is that sound; a voice with no dataset opens on Set up |
| FL6 (built) | **One check**: `check.run {asset}`, **Check** in the header with the count, the editors' lists drawn from Problems | M | FL2 | `app/problems.rs`, `ui/problems.rs`, `api/checks.rs`, `ui/hud.rs`, `ui/ui_screens.rs`, `ui/screens/game_type/problems.rs` | a finding on an invented HUD shows once, in Problems and in the HUD document, with the same text; the header's count for an asset equals `problems.list` filtered to it; a script error is a Problems row that opens its line |
| FL7 (built) | **One save**: variants, scripts, playlists, animation clips and spoken lines save as items of the edit target through the header and Cmd/Ctrl+S | M | FL4 | `app/doc_save.rs`, `app/edit_target.rs`, `app/package_doc.rs`, `app/voice_batch.rs`, `ui/doc_header.rs`, `ui/screens/clip/` | with a target set, saving an invented variant, script, playlist, animation and voice line each adds or updates one item of the target and writes nothing outside `<data>/packages/`; with none, each goes to Unsorted (`scratch`) and nothing asks |
| FL8 (built) | **One undo**: the editors' own Undo buttons run `Action::UndoDoc` on the front document; the mouth curve, Modeling, Textures and Animation steps are steps of their tab | S | nothing | `app/shell.rs` (`Stack`, `undo_redo_doc`, `doc_can`), `crates/tools/tag-document/src/tag_doc.rs` (`next_step`), `app/sound_mouth.rs`, `app/textures.rs`, `app/anim/document.rs`, `ui/sound.rs`, `ui/modeling.rs`, `ui/textures.rs`, `ui/screens/clip/`, `ui/scripts.rs`, `crates/tools/anim-edit` (`AnimDoc::share_steps`) | a mouth redraw and a field edit on one invented sound undo in the order made with Cmd+Z; two documents keep two stacks; no `ui/` module holds an undo button that is not `UndoDoc` |
| FL9 (built) | **One preview**: **In game** in the header and menu, sent to the one session, with the Game panel showing the result | M | FL2 | `ui/preview_switch.rs`, `app/preview_switch.rs`, `api/preview.rs`, `play.rs`, `ui/screens/game_type/game.rs` | the button and API queue the same unsaved variant record, and the launch uses it; the fake own game receives `rules.reload` for the open script; session kinds use the plans from `game.preview {doc}` |
| FL10 (built) | **The package document**: the manifest, the items, **Check**, **Build**, **Play**, **Publish...**, **Export...**, **Set as edit target**, **New package...**, and **Add to package** from any header | M | FL4 (built) | `ui/screens/package/`, `app/package_doc.rs`, `ui/browser.rs`, `ui.rs` | local actions show their `package.*` replies; a new package made in the window is the edit target and is listed by `package.list`; Live publishing depends on PK14 |
| FL11 (built) | **New from this**: **New from this...** on a Browser row and in the header (the window form of `asset.copy`), **Import sound...** (`import.sound`) and **Add model...** (`import.model`), each opening the new document | M | FL10 | `ui/browser.rs`, `ui/doc_header.rs`, `app/assets.rs`, `api/import.rs` | a weapon copied from an invented one opens as a tab marked **new in** the target and holds no bytes of its source; an imported WAV opens in the sound editor |
| FL12 (built) | **The guide by task**: [the guide](README.md#the-guide) and [editor.md](editor.md) describe the header, links and the four patterns, with the three journeys as walkthroughs | S | FL5 to FL10 | `docs/apps/studio/README.md`, `docs/apps/studio/editor.md`, `headless.rs` (the screenshots list) | `cargo xtask docs-check docs/editor` is clean; the screenshots regenerate from documents |
| FL13 (built) | **Where used and Show edits**: the Browser's link views over FL1's table | S | FL1 | `app/assets/browse.rs` (new), `ui/browser.rs`, `ui/doc_header.rs`, `api/assets.rs` | on an invented map and package, `asset.where_used` on a model lists the weapon, and `asset.edits` on an edited tag lists the item and its lines; the Browser draws the same rows and **Clear** brings the list back |
| FL14 (built) | **Forge variants and items**: the two kinds, `Doc::Forge`, field edits with undo, the variants that place an item | M | FL13 | `app/forge_variants.rs` (new), `app/assets/forge.rs` (new), `ui/forge_variant.rs` (new), `api/forge_variants.rs` (new), `app/links.rs`, `app/shell.rs` | an invented variant lists, opens, takes a field edit that undoes, and saves a file `forge_doc` reads back with the new value; a package's added weapon and the block-out set list as custom; a placed tag's **Where used** names the variant |
| FL15 (built) | **Open as Tag data**: a tag's tab in the field panel | S | nothing | `app.rs` (`OpenFields`, `as_fields`), `app/assets.rs`, `ui/browser.rs`, `ui/doc_header.rs`, `api/shell.rs` | `shell.open {asset, tab: "data"}` on an invented sound leaves its tab on the field panel with `fields: true` in `shell.tabs`; a plain open brings the sound editor back |
| FL16 (built) | **Thumbnails**: bitmap rows draw their picture; `asset.thumb` for a bitmap tag of the open map | S | nothing | `app/assets/thumbs.rs` (new), `ui/browser.rs`, `ui/map_list.rs`, `api/assets.rs` | `asset.thumb` on an invented map's bitmap writes a PNG 64 pixels on its longer side; a bitmap no open map holds answers `not-yet` |
| FL17 (built) | **Drop a source file**: a WAV, a PNG or a model YAML dropped on the window becomes an item of the package the Browser shows | S | FL11 | `app/assets/drop.rs` (new), `main.rs`, `ui/browser.rs`, `api/assets.rs` | `asset.drop` on an invented WAV and PNG adds a `sound` and a `bitmap` item that check clean; a map file is `INVALID_PARAMS` |
| FL18 (built) | **Map variants as items**: the `map-variant` item kind, its builder and check, the game's store reading the set's items, and the Forge variant document saving to the edit target | M | FL14, FL7 | `crates/formats/content/src/package/manifest.rs`, `crates/tools/workspace/src/map_variants.rs` (new), `crates/extensions/forge/src/files.rs`, `crates/apps/boot/src/packages.rs`, `app/forge_variants.rs`, `app/links.rs`, `app/assets.rs`, `api/forge_variants.rs` | an invented variant item checks clean, lists and loads through the store beside a saved one, and is not renamed or deleted; in Studio it opens from its item row, saves to the same item, and a variant saved in the game saves as a new item while its file stays |
| FL19 (built) | **Forge mode**: the open scenario edited as a map variant, with the rest of the editor off | M | FL14, FL18 | `app/forge_mode.rs` (new), `app/forge_variants.rs`, `ui/toolbar.rs`, `ui/forge_variant.rs`, `api/forge_variants.rs` | with the mode on, a scenario edit is refused with its reason, a placement lands in the variant and not the scenario, Save writes the `map-variant` item and Export a file `forge_doc` validates |

## Rules and limits

- An editor with no asset row is not added. A new editor names its asset
  kind, its Browser row and its links in the slice that builds it.
- A link is read, never stored: the tables come from tag references,
  manifests and the batch each time, so a link cannot go stale.
- One save destination. A file written outside the edit target is an
  **Export**.
- The header is one function. An editor does not draw its own Save,
  Check, Undo or Preview control.
- Link menus are capped at 20 rows per role; the Browser holds the rest.
- Voice datasets and weights are never assets of a package
  ([voice-cloning.md](voice-cloning.md), "Rules and limits"): a voice's
  row is local to the machine, and only its lines save.
- No disc bytes cross a link: **New from this** writes a `like:` tag, as
  `asset.copy` does.

## Evidence

- The entry points, the saves, the checks and the undo buttons of the
  window before this design: **Code**, listed with their files in
  [the survey](notes/2026-11-24-studio-flow-survey.md).
- The command pane lists the editors and every voice, and running a
  voice's entry opens its document: **Test**
  `go_to_anything_finds_every_voice_and_every_editor`.
- With no map open, one query finds a tag of an invented tree, a
  package, an item and a command, each under its kind. The package entry
  opens its document through `OpenAsset`, and the authored tag item
  opens as a source tab: **Test**
  `go_to_anything_finds_a_tag_a_package_an_item_and_a_command_with_no_map_open`.
- New package selects the edit target and opens a tab. The window's
  Check answers the same reply as `package.check`: **Test**
  `the_new_package_command_opens_a_tab_and_sets_the_target`.
- Export includes the manifest, lock and named sources and refuses an
  existing destination: **Test**
  `package_export_writes_only_the_manifest_lock_and_named_sources`.
- An item row's double-click opens the editor of what the item builds -
  the script editor on the `rules` item, the variant's settings on the
  `variant`, the sound editor on the `snd!` the `sound` item builds, the
  edited tag on the `edits` item - each a tab of its `item:` id, and a
  variant opened another way answers no item: **Test**
  `an_items_double_click_opens_the_editor_of_what_it_builds`,
  `a_variant_opened_another_way_answers_no_item`.
- `shell.open {asset}` leaves the tabs the window's double-click leaves,
  and the tab answers `shell.focus` by the item's id: **Test**
  `shell_open_of_an_item_leaves_the_windows_tabs`.
- A tag of the tree opens by opening the map that holds it first:
  **Test** `go_to_anything_opens_a_tree_tag_by_opening_its_map_first`.
- `App::sound_new_line` makes one row per sound, targeting it: **Test**
  `a_sound_starts_one_line_row_that_targets_it`.
- With the fake sidecar the Voices kind lists every character with its
  dataset state, a voice with no dataset opens on Set up and a built one
  on Lines, and a line said for an invented sound is a row whose target
  is that sound: **Test**
  `the_voices_kind_lists_every_character_with_its_dataset_state`,
  `a_voice_with_no_dataset_opens_on_setup_and_a_built_one_on_lines`,
  `a_line_said_from_a_sounds_pane_is_a_row_whose_target_is_that_sound`.
- The header: **Code**, `ui/doc_header.rs`, `app/navigation.rs` (`DocTrail`), `app/links.rs` (`App::doc_asset`, `item_id`, `item_label`).
- One undo: a field edit and a mouth redraw on one invented sound undo in
  the order made, with Cmd+Z and with the editor's Undo, and redo back in
  order; a sound and the map keep two stacks; no window module holds an
  Undo button that is not `UndoDoc`: **Test**
  `a_mouth_redraw_and_a_field_edit_undo_in_the_order_made`,
  `a_sound_and_the_map_keep_two_stacks`, `every_undo_button_runs_undo_doc`.
- A bitmap's tab takes its own paint steps and leaves the map's, with the
  window's Undo and with Cmd+Z in the tool; a graph's tab undoes its
  documents' keys in the order made across the documents; the Scripts
  surface's Undo, the button's and the shortcut's, takes a compile: **Test**
  `a_bitmaps_tab_undoes_its_own_steps_and_the_map_keeps_its_own`,
  `a_graphs_tab_undoes_its_documents_steps_in_the_order_made`,
  `the_tools_compile_action_reports_in_the_tab_and_undoes`.
- Package saves use the shared picker and retain one item per document or
  clip: **Test** `variant_rules_and_playlist_save_only_in_the_chosen_package`,
  `anim_save_updates_the_same_map_scoped_item_and_round_trips_keys`,
  `a_done_voice_line_saves_and_updates_only_its_package_item`.
- The header, the link roles and the four patterns: **Design**.

- A copied weapon opens with a package badge and a source containing
  only its `like:` reference. A WAV and a primitive model open their
  source views: **Test** `new_from_this_resumes_after_choosing_the_edit_target`,
  `import_copies_the_wav_in_and_the_item_checks_clean`,
  `import_model_adds_its_atlas_and_opens_the_model_source`.

## Not verified

- That Modeling's steps and the map's placements should undo in the order
  made: a target in edit mode takes the map's undo
  ([modeling.md](../../tools/mesh-edit/modeling.md)), and the scenario and geometry sessions
  number their steps each on its own.
- That an undo gives a curve back as it was on both of two permutations
  that share a descriptor: the last drawing wins for both, and the undo
  gives back the one it replaced only where it was drawn.

- Whether a role per reference is right from the target's kind alone: a
  weapon's first-person and third-person models are both Model.
- How long `asset.links`' reverse scan of manifests takes on the full
  set.
- The full variant boot and script reload against a running game.

## Related

- [studio-redesign.md](studio-redesign.md): the shell, the Browser,
  packages and the edit target this page moves through.
- [live-editors.md](live-editors.md): the kind registry and the preview
  targets.
- [announcer.md](announcer.md), [voice-cloning.md](voice-cloning.md): the
  line pipeline and the clone.
- [game-view.md](game-view.md): the Game panel and Studio's own game.
- [agent-api.md](agent-api/agent-api.md): the methods named here.
- [notes/2026-11-24-studio-flow-survey.md](notes/2026-11-24-studio-flow-survey.md):
  the journeys as they are in the window.
