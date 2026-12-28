# ick's screens

Status: Planned. The list of every screen, pane and dialog, and where each
part of `crates/apps/studio/src/ui` goes.
Code: `crates/apps/studio/src/app/shell/view.rs` (`Page`, `LinkPage`), `crates/apps/studio/src/app/shell.rs` (`Doc`), `crates/apps/studio/src/app/dock.rs` (`Panel`), `crates/apps/studio/src/app/dialogs.rs` (`DIALOGS`).
Switch: none.

| Read | For |
|---|---|
| [The shell](shell.md) | The frame every screen stands in |
| [The World](world.md) | The World and its tools |
| [Tags](tags.md) | The form, its search and its bytes |
| [Home](start.md), [Material](material.md), [Effect](effect.md), [Picture](picture.md) | One screen each |
| [Model](model.md), [Rig](rig.md), [Animation](animation.md), [Cinematic](cinematic.md) | Things, their bones and how they move |
| [Colour](colour.md) | One colour, a gradient, or many colours at once |
| [Level textures](level-textures.md) | A level's pictures as a sheet, recoloured together as its own copies |
| [Wrap](wrap.md) | How a picture lies on a model, from either side |
| [Games](games.md) | Every disc and folder, its levels, and converting them |
| [The guide](guide.md) | Getting started, a page for each editor, and the outline of them all |
| [Sound](sound.md) | One sound: its tracks, its changes and where it goes |
| [Voice](voice.md) | One voice: its lines, new ones for it, and what it needs first |
| [Game types](game-types.md) | A game type's script, its options, its scenarios and the game that plays it |
| [HUD and menus](hud-ui.md) | What is drawn flat over the game: its pieces, their values and the state |
| [Captures](captures.md) | The films, screenshots and clips that were made, a film on its timeline |
| [Profiler](profiler.md), [VR](vr.md) | How long the running game's frames take, and what a headset gets of them |
| [Running game](running-game.md) | What is alive in the running game, its passes, its session and its memory |
| [Package](package.md) | What a package changes in the game, before and after, the levels it reaches, what it is made of, its words, and sharing it |
| [Playlists](playlists.md) | What Xbox Live's playlists play, how many play them, and serving them |
| [Component kit](../component-kit.md) | The parts, their sizes and what they do |

## The rule

One frame, one kind of tab. A thing you open is a document in a tab. What
helps you work on it is a pane beside it. What stops you to ask is a dialog.

```text
 menu
 toolbar                                            Saves to [package]
+----------+---------------------------------------+-----------------+
| left     | document tabs                         | right           |
|  Level   |  options of the tool in hand   view   |  Properties     |
|  Library | +--+--------------------------------+ |  or the tool    |
|  Package | |to|                                | |  in hand        |
|          | |ol|  the document                  | |  Preview        |
|          | |s |                                | |  Changes, uses  |
|          | +--+--------------------------------+ |                 |
|          |  bottom: Problems, Output, Review,    |                 |
|          |  Console, Timeline                    |                 |
+----------+---------------------------------------+-----------------+
 status
```

- 24 pages, 18 dock panels, 13 document kinds and a rail of icons become 25
  documents, 17 panes and 9 dialogs.
- A pane never changes sides by itself. The left finds, the right describes,
  the bottom reports or runs along time.
- A value shows in one place. What a tool needs at every stroke is in the
  options bar, the rest is in the right pane, never in both.

## Documents

Each has its own tab. **Views** are the switch at the right of its bar.

| Document | Opens for | Views | Takes in |
|---|---|---|---|
| Home | Every launch, ⌘1 | | Where you were, the ways in, what needs you, what can be made, the disc on a first run |
| Level | A level, a map variant, a sketch | | World, Block-out, Plan, Path, Geometry, Environment, Lighting, Clouds, Encounters, Events, Forge |
| Tag | Any tag with no editor of its own | Form, Bytes | Tag page, Bytes lens, source item |
| Model | `hlmt`, `mode`, `coll`, `phmo` | Look, Damage, Mesh, UV, Physics | Model tab, Modeling, UV, physics shapes |
| Material | `shad` and our own shaders | Graph, Form | Shader editor, material look |
| Effect | `effe`, `PRTM`, `cont`, `deca`, `lens` | Timeline, Form | Effect editor |
| Picture | `bitm`, a new picture, a package's own | Paint, Wrap, Make, Form | Bitmaps, Pixels, New picture, image editor |
| Rig | A character's or a weapon's bones | Bones, Weights, Pose, Grip | Pose, skeleton, VR grip |
| Animation graph | `jmad` | Graph, List | Animation's graph |
| Clip | One animation | Timeline, Check | |
| [Camera track](../camera-tracks.md#the-editor) | A package's `trak` | | Camera track |
| Cinematic | A cinematic | Timeline, Curves | Cinematics page, drafts, theatre recordings |
| Sound | `snd!`, `lsnd` | Wave, Loops, Lips | Sound editor, music, lip sync |
| Voice | A character's voice | Lines, Set up | Voice document, new line |
| Script | A level's scripts | Script, Events | Scripts tab |
| Game type | A `.rules` file, a skull set, a campaign, Firefight, Siege | Rules, Presets, Map setup | Game type script, Presets, Game content, Game setup, Skulls, Campaigns |
| Screen | A HUD, a menu, a font | Draw, Try | HUD, UI Screens, Fonts |
| [Cursors and buttons](controls.md) | A package’s pointer pictures and controller sets | Screen, Headset, Buttons | Cursor sets, Button sets, Properties |
| [Text](strings.md) | The words of a level, a string table | Strings, Map labels | Strings, map notes |
| Package | A package | What it changes, Levels, What it is made of | Package |
| [History](history.md) | Everything that was done | | |
| [Make](../asset-makers.md#the-make-page) | A picture to be like, or a script that makes one or a sound | Like another, From code | Asset makers |
| Playlists | The playlists, Live's or a file's | | Playlists |
| [Bots and training](training.md) | A clanker's training, the open level's matches | Training, Playtest, Superbounce | Playtest, Simulations, Director, Incursion |
| VR | The headset and the weapons in it | Picture, Hold, Frames | VR workspace, VR bench |
| [Devices](devices.md) | A phone, an Apple TV, a Quest or an Xbox | | Devices, signing |
| [Profiler](profiler.md) | The running game's frames | Frames, Drawing, Memory | Performance |
| [Running game](running-game.md) | The running game | Objects, Rendering | Session, Rendering, Objects, render passes |
| Pictures | Pictures and films | Library, Develop, Film | Films and screenshots |
| Games | A disc, a folder or `.map` files | Games, Take out | Games, Campaign Evolved scan |
| [Extract](../extract.md) | The tags of a map, written as files | Picked, Written | Extract |
| Settings | ⌘, | | Shortcuts, accounts, Codex, updates, write rules |

Two more open as tabs and are not screens of their own. **Reading** shows
Help, what's new and the encyclopedia's articles. **Component kit** is under
Tools for whoever builds ick.

## Panes

| Pane | Side | Holds | Takes in |
|---|---|---|---|
| Level | Left | The open level as a tree | Outliner, level tools' lists |
| Library | Left | Pieces and tags of every level | Tag Explorer, Map tags, Repository tree, palettes, Art bible cards |
| Package | Left | What the package in hand holds, and every change not in it yet | Package chip's list, Patches, Game sync |
| Properties | Right | What is selected; the tool in hand | Inspector, tool panels, Lighting, Environment, Encounters forms |
| Preview | Right | The tag in the running game | Tag preview, preview session, aside |
| Changes, Used by, Uses, History | Right | About the open tag | Tag's Changes, Links, checkpoints |
| Problems | Bottom | Every check and build error | Problems, `anim.check`, map checks |
| Output | Bottom | Jobs and what they print | Jobs, activity, logs |
| Edits for the game | Below Running game | Waiting and sent edits, game settings | Send, reload, respawn, resolve conflicts |
| Console | Bottom | A shell, and the game's own console | Terminal |
| Assistant | Right | Your own Claude or Codex | Ask Agent, Ask AI |
| Timeline | Bottom | Tracks of what is open | Cinematic, clip, effect and sound timelines |
| Events | Bottom | When this, do that | Level events |
| Pieces that fit | Bottom | The pieces that close the picked edge, with the Building tool | |

## Dialogs and popups

| Dialog | Asks | Takes in |
|---|---|---|
| New | What to make, its name, its package | New level, New tag, New picture, New cinematic, New voice |
| Open | Which level, package or disc | Scenarios picker, Open package, file dialogs |
| Close with changes | Save, don't save, cancel | Pending edits, saved tabs |
| Play set-up | Game type, bots, loadout, where | Play setup, launch options, quick options |
| Bring in | What to do with a dropped mesh, picture or sound | Mesh question, replace structure |
| Publish | Who can see it, what it holds | Publish, playlist table question |
| Pair | Which device, its code | Pair over lab, Game link |
| Sign in | Live or Codex | Live account, Codex |
| About | Nothing | About |

| Popup | Opens from |
|---|---|
| Command pane | ⌘K |
| Tag picker | A tag field, Swap for |
| Colour, name, choice pickers | Their fields |
| Hover card | Anything with a picture |
| Bake light | Lighting's **Bake the level** |

## Gone

| Part | Why, and where its use goes |
|---|---|
| Maps, Modes, Assets, Devices and Live menus of the global bar | They repeat the menus. New, Open and the command pane do it |
| The World, Scripts and Cinematics tabs | They are documents like the rest |
| The rail of icons at the right | The tool strip at the document's left edge |
| The chain row | Back and Forward on the toolbar, the path in the document's bar |
| The footer's drawer buttons | The panes' own tabs |
| Benches as a second centre | Panes on the right |
| Ribbons, page heads, cards, stat tiles | Sections and rows |
| Bands under a tag's head | The status bar, Problems and Changes |
| The World's separate More, View, Camera and Options menus | The options bar, and one **Show** menu |
| The tool palettes floating in the World | The right pane |
| The separate Game window | Drag the Level tab out of the window |

## Where each file goes

Paths are below `crates/apps/studio/src/ui/`. A name with `/*` is the folder
and the file of the same name.

| To | From |
|---|---|
| Shell | `frame.rs`, `frame/docking.rs`, `frame/footer.rs`, `bar.rs`, `layout.rs`, `interact.rs`, `document_tabs/*`, `chain_row.rs`, `native_menu/*`, `menu_commands.rs`, `content_rows.rs`, `toast.rs`, `message.rs`, `states.rs`, `package_bar.rs`, `preview_switch.rs`, `rebuild.rs`, `update` rows of `workspace.rs` |
| Kit | `kit/*`, `controls/*`, `text` styles in `theme.rs` |
| Home | built: `screens/home/*` |
| Command pane | `palette.rs`, `palette/*` |
| Level: select, place, path | `toolbar.rs`, `tool_options.rs`, `viewport_menus.rs`, `layers.rs`, `inspect.rs`, `place_tools.rs`, `forge_palette.rs`, `forge_thumbnails.rs`, `forge_variant.rs`, `outliner/*`, `frame/level_panel.rs`, `level_editors.rs` |
| Level: ground, block-out, plan | built: `screens/world/blockout/*`; `blockout.rs` |
| Level: sky, light | built: `screens/world/sky/*`, `screens/world/light/*`; `sky.rs`, `light_dialog.rs` |
| Level: geometry, buildings | built: `screens/world/geometry/*`; `areas.rs`, `bsp_summary.rs` |
| Level: squads, events, creatures | built: `screens/world/squads/*`, `screens/world/events/*`, `screens/world/creatures/*` |
| Level: playing | `game_view/*`, `game_window.rs`, `play.rs`, `play/level.rs`, `play/loading.rs`, `play/possession.rs`, `play/recovery.rs`, `play/toasts.rs` |
| Play set-up, Pair | `play_setup.rs`, `play/launch_options.rs`, `play/lab.rs` |
| Tag | `tags/*`, `frame/tag_header.rs`, `frame/tag_tabs.rs`, `frame/tag_actions.rs`, `source_view.rs`, `bring.rs`, `disc.rs` |
| Library | `library/*`, `tag_explorer.rs`, `tag_tree.rs`, `tag_preview.rs` |
| Model | `level_assets.rs`, `modeling/*`, `uv.rs` |
| Picture | `textures.rs`, `pixels.rs`, `image_gen/*`, `new_asset/*`, `asset_maker.rs` |
| Rig | `pose/*`, `vr_grip.rs` |
| Animation graph, Clip | `screens/clip/` |
| Camera track | built: `screens/camera_track/` |
| Cinematic | `screens/cinematic/`, `cinematic_drafts.rs` |
| Sound | `screens/sound/`, `screens/lips/`, `sound.rs`, `music.rs`, `dialog_sync.rs` |
| Voice | `screens/voice/` |
| Script | built: `screens/script/` |
| Game type | built: `screens/game_type/*`, with `rules_slot.rs` for the web editor's trial |
| Game content | built: `screens/game_content/` |
| Skulls, Campaigns | built: `screens/setup/` |
| Screen | built: `screens/hud/`, `screens/fonts/` |
| Cursors and buttons | built: `screens/controls/` |
| Menus and HUD | built: `screens/menus/`, `screens/ui_flow/` |
| Text | built: `screens/strings/` |
| Package | `screens/package/`, including `screens/package/repository/` |
| History | `screens/history/` and saved entries in `screens/changes/saves.rs` |
| Playlists | `screens/playlists/`, `playlist_table.rs` |
| Bots and training | `training/`; the Director is still `console/director.rs` |
| Devices | `screens/devices/` |
| VR | `screens/vr/`, `play/vr_bench.rs`, `play/vr_editor.rs`, `play/vr_inspector.rs`, `play/vr_perf.rs`, `play/vr_scene.rs` |
| Profiler | `screens/profiler/` |
| Running game | `screens/running/`; the Bench window is `bench.rs`, `engine.rs` and `render_passes.rs` |
| Pictures | `screens/captures/` |
| Games | `screens/games/`, `campaign_evolved.rs`, `campaign_evolved_scan.rs` |
| Extract | `screens/extract/` |
| Settings | `tool_pages.rs` |
| Reading, Art bible | `reference/*` |
| Problems, Output, Review, Console | `problems.rs`, `console/*`, `review.rs`, `concepts.rs`, `look.rs` |
| Dialogs | `new_map_dialog.rs`, `new_tag.rs`, `pending_edits.rs`, `mesh_ask.rs`, `file_dialog.rs`, `about.rs` |

The material and effect editors are in `crates/apps/studio/src/fields/`
(`shader.rs`, `fx/*`, `curve.rs`, `colour.rs`, `model_view.rs`). They become
the Material, Effect and Model documents.
