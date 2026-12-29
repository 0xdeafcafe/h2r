# The Model tab: model setup, animation player and porting

Status: Partly built. The player samples with the tags sampler, not the engine's; the player does not use the clips' movement data; frame shots wait on a build.
Code: `crates/apps/studio/src/app/model_view.rs` (`ModelView`, `App::model_setup`, `App::model_view_pose`, `App::model_setup_edit`), `app/model_view/raster.rs` (Shaded and Wireframe), `app/anim/player.rs` (`Chain`), `app/anim/port.rs` (`App::anim_port`), `ui/screens/model/` (the screen, [model.md](design/model.md)), `api/anim/player.rs` (the methods), `crates/tools/scenario-edit/src/native_view/preview.rs` (`Pickable`). Tests: `api/anim/player_tests.rs`, and the unit tests in `app/model_view.rs`, `app/model_view/raster.rs`, `app/anim/player.rs` and `app/anim/port.rs`.
Switch: none.

An `hlmt` or `mode` tag opens on the Model screen, and a `bipd`, `vehi` or
`weap` tag has it in its view menu. It draws the tag's model with one
permutation a region, edits the `hlmt`'s variants, plays the model's
animations on it, and ports clips onto it from another graph. The window
and the agent API (`model.setup.*`, `anim.play`, `anim.sample`,
`anim.port`) share one state, so what one sets the other shows. Every
write goes through the Tags tool's document as an ordinary edit with
undo, or through a package as an animation item.

| Pane | File | Shows |
|---|---|---|
| Model | `tree.rs` | parts, what the look carries, points, materials, bones, and the tags it bumps, falls and plays by |
| Looks | `looks.rs` | the variants by part |
| Damage | `damage.rs` | each part's steps, on the model as it is worn down |
| Shape | `shape/mod.rs` | the render model's sections, of the open level |
| Clips | `clips.rs` | the player |
| Bring clips | `port.rs` | porting |
| Properties | `side.rs` | what is picked |

## How it works

### Reading the model

| Tag | Render model | `hlmt` | Graph |
|---|---|---|---|
| `hlmt` | its `render_model` | itself | its `animation` |
| `mode` | itself | the first `hlmt` that draws it | that `hlmt`'s |
| `bipd`, `vehi`, `weap` | its `hlmt`'s | `obje.model` | its `hlmt`'s |

`App::model_view_source` reads the render model once a map
(`preview::Pickable`: its geometry, regions, nodes and decoded base
maps) and its markers. A changed pick builds a new piece from the same
read: a region shown hidden has its permutations' sections blanked for
the build and put back after.

### Unsaved geometry

A section open in edit mode ([model-editor.md](model-editor.md)) is drawn
from its mesh, so an edit, undo or redo shows before any save, topology
changes included. `App::model_section_meshes` lists the model's open
meshes, `app::modeling::section_edit` turns each edited one into a
`preview::SectionEdit`, and `Pickable::set_edits` lays them over the
map's sections for the next build.

| | |
|---|---|
| Rebuilt when | the picks change, or a section of this model changes geometry (selecting and level geometry edits don't count) |
| Kept | the decoded base maps, and the camera's framing while only geometry changes |
| Told | "Showing unsaved geometry edits" on the picture and in `anim.sample`'s notes |
| Cannot draw | a section over 65,536 vertices or 65,535 triangle indices keeps the saved geometry, with the reason as a note |
| Not laid over | a map browsed in the Tags tool that is not the open one |

The picture draws the model's detail level as picked, so an edit to a
lower level of detail's section does not show in it.

### Picks

A region draws, in order:

1. the permutation the user picked (or nothing, when hidden);
2. the shown variant's likeliest available choice, including an explicit hide;
3. its first, as the game draws a region its variant leaves out.

The shown variant is the one chosen, else the object's
`default_variant`, else 0. Variants are read from the Tags tool's
document (`read_tag`), so an unsaved edit shows at once. A permutation
with string ID zero and `runtime_model_permutation_index` of −1 hides
that region. This keeps the default Elite's optional armour off.

Show previews the first permutation of a hidden region. Reset restores
the variant. Save leaves hidden regions unchanged.

### Writing variants

| Command | Writes (one undo step each) |
|---|---|
| Save | the regions picked over the variant, and no other. The pick gets probability 1 and the region's other choices 0, their damage states kept. A region with one choice has it replaced; a pick the variant does not list among several is added; a variant region and its `region_map` entry are added where the variant lacks them |
| Copy | the whole variant under a new name: every choice, chance, damage state and child object (`tag_structure`'s deep copy). Refused, with nothing changed, where the copy has no room |
| Keep (`model.setup.set {keep}`) | a copy of the variant shown under a new name, with what the picture shows written into it: the picks, and the versions its damage brought |
| Wear (`model.setup.set {wear}`) | one permutation, or none, as what a variant always draws for a region; its other choices stay at no chance |
| Dress (`model.setup.set {dress}`) | Wear for several regions and variants at once; what shows it already is left alone |
| Fit (`model.setup.set {fit}`) | an entry of the variant's `objects`: a tag on a point of the model, or none there. Another variant that fits the same tag gives its `child_marker` |
| Usual (`model.setup.set {usual}`) | the object's `default_variant`. A `hlmt` alone has none and is refused |
| Chance (`model.setup.set {chance}`) | one permutation's probability among a region's choices, listing it when it is not; the last choice with a chance cannot lose it |
| New | a variant that draws exactly the picture: a blank `region_map` (all -1) and the name; then every region's pick, a second step |
| Delete | removes the variant element. Every object of the map that names it in `default_variant` starts as the first one left. `model.look.users` (`app/model_view/users.rs`) lists what else names it: placements, squads, collections, characters and colours, which keep the name |
| Rename | the variant's `name` string ID, and the `default_variant` of every object that names it. What else names it keeps the old name |

Writes use `tag_api::set_field` and `tag_api::block` through
`App::tag_step`. A browsed map is refused. A choice is written with its
place in the `hlmt`'s region (`runtime_model_permutation_index`), which
the game draws by; -1 with no name draws nothing.

A model's lists are full on a retail map, so a copy, and a choice added to a
variant that is itself new, need **Edit > Allow growing full blocks**.

### Damage

`model.damage.read` (`app/model_damage.rs`) says what damage does to the
model, from the document's own bytes, with each part's `tag.set` path:

| Part | From | Says |
|---|---|---|
| Health, shields | `new_damage_info` | the most of each, the pause after a hit, the time to come back |
| Sections | `damage_sections` | a section's share of the health and the materials that hit it |
| Responses | `instant_responses` | what is left of the section when each runs, the damage that takes, and what it does: a region's new state, effects, a seat emptied, the object killed |
| Looks | the variant's `regions` | each choice's share of the draws, and the permutation of each damage state |

A section holds `maximum_vitality × vitality_percentage`. A response runs
when what is left is down to `damage_threshold` (1 untouched, 0 nothing),
so `0.25` on a section of 200 is 150 damage
(`sim_objects::damage::section::amount`). The notes name a state a section
puts a region in that the variant has no look for.

#### The table

`parts` is the same damage by part and state (`app/model_damage/plan.rs`).
The tag keeps it another way round: sections get hit, their responses put a
part in a state, and the look says which version the part shows there.

| Table | Tag |
|---|---|
| The whole | the section nothing hits that has `takes_full_damage_when_object_dies` or `..._destroyed` |
| A part's health | the section most of its steps are in, the whole's aside; with none, the one of its name |
| A step | a response whose `region` is the part; its own section's first |
| What the whole does by itself | its section's responses with no region, under Destroyed |
| A version | the look's `states` entry of that state with no property flag (a flagged one is a fast wheel's blur) |

`warnings` are what it marks, each with the edits that put it right: a worse
step that comes sooner, a step with no version, a part with no health, and
versions named for a state that no step shows.

`model.damage.set` (`app/model_damage/edit.rs`) edits it in the same words as
one undo step. A step makes what it needs:

| Made | As |
|---|---|
| `new_damage_info` | health 100 |
| the part's section | a fifth of the health, the pause and the time to mend of the others, hit by the materials that carry the part's name |
| the whole's section | `main`, all of the health, `takes_full_damage_when_object_dies` |
| the response | in its place by what is left; `runtime_region_index` beside the name, which is what the game reads |
| the look's version | the one named for the state (`major`, `lamp_major`), unless one is given |

It refuses more than 16 steps in a section, the bits the game keeps, and a
step that waits past the eighth, the three bits it keeps the waiting one in.

#### Hitting it

`model.damage.hit` hits the model in the picture (`app/model_damage/hit.rs`).
The tag does not change.

- What is kept is the blows. They are played again on the damage as it is, so
  a step moved to another place shows at once on a part that is hurt.
- The arithmetic is `sim_objects::damage::section`'s. What a hit has over its
  next step is lost, so one hit brings one step, and any at the same place. A
  part only gets worse. `needs`, `skip` and the flags about special deaths
  count.
- `with` a weapon is its first barrel's projectile, its landing and its going
  off added; what a material or the distance takes off is not counted.
- `left` wears every part down evenly. `mend` makes a part new and gives the
  whole back what its hits took.
- `model.setup.set {keep}` keeps what the picture shows as a look.

### A look with its own health

The health and the damage are in the `hlmt` alone, so its looks share them.
`App::own_health` (`app/model_view/own_health.rs`, `model.look.own_health`)
makes a look a thing of its own, in one step of Undo:

| Copy | Of | Then |
|---|---|---|
| `hlmt` `<path>_<look>` | the model | |
| the object `<path>_<look>` | the object in front | `model` names the copied `hlmt`, `default_variant` the look |

- A copy is in the tag document (`TagDoc::copy_tag`,
  `crates/tools/tag-document/src/tag_doc/copies.rs`), its lists and data laid past the metadata, so
  every read and edit works on it as on a tag of the map. It has the edits of
  the tag it is of, saved or not.
- A save writes a `new` patch for each, first in the package's list, then the
  copy's own lines. Opening the map makes the copies again
  (`edit_target::open_copy`).
- A play copy gets each whole, as lines over an empty tag
  (`edit_lines::whole`), when the level places one.
- The map file never holds a copy, so a tag of the map can't name one
  (`TagDoc::naming_refusal`): the level places it, or another copy names it.
- `App::wear_own_health` gives the level's placements in the look the copy's
  palette entry. It is a step of the level's Undo.

### Playing

`player::Chain::read` walks the graph's `parent` and `inheritance`
references breadth first (at most 8 graphs). The list is the graph's
animations, then each inherited graph's not already listed (nearest
wins), then the graph's session documents (`anim_docs`). The Clips pane
groups them by mode and class (`Entry::groups`) and searches by name. A
press shows a clip and a double click plays it; an overlay's **Lay it over**
plays it on top of the one in the picture.

`App::model_view_pose`, each frame the head moves:

1. samples the clip at the head with `tags::anim_sample`
   (`AnimationClip::sample`), remapping a parent graph's nodes onto the
   model's by index when the skeletons match, else by name;
2. lays a base clip over the model's defaults, or adds an overlay clip
   to the rest pose at weight 1 (the engine's scaled-add rule);
3. adds the chosen overlay at its weight;
4. with **Travel** off, holds each root node at its rest
   translation;
5. composes the nodes up the render model's tree (`posed_nodes`).

The transport is `app::anim::Transport` at 30 Hz: play, pause, stop
(frame 0), step, loop, speeds 0.25 to 4, and the scrub bar.

### Drawing

| View | Drawn by |
|---|---|
| Textured | the game's renderer (`object_picture::ObjectPicture::model`), in the light picked ([level-lights.md](level-lights.md#the-light-of-an-objects-picture)); `preview::render_posed` until that has drawn and where that refuses it. `model.render` and `anim.sample` are drawn the same way, off the window |
| Shaded | `raster::surface`: the skinned triangles, grey, lit from the eye, depth tested |
| Wireframe | `raster::surface` with `wire`: the triangles' edges |
| Bones, Markers | each node to its parent, the markers as dots: draw-list lines in the window, drawn into the PNG by `anim.sample`. The markers are the tag's as it is edited (`App::model_marks`): one that was added is there before the level is saved |

What the look carries is drawn with it (`model_view::fitted`): each object at
its marker, by its own marker, in its default look, with what it carries
itself. **Show**, **Fitted** leaves it out, and so does damage whose step
breaks it off. It is read once from the map's file (`attach::hung`), so an
unsaved edit of the carried object does not show.

The preview frames the vertices used by visible, skinned faces and their
fitted objects (`model_view::framing`). The fit leaves about 12% of the
limiting dimension free, with the bottom labels reserved separately.
Vehicles and characters open in three-quarter view, weapons nearly
side-on and flat meshes face the camera. A resize or a different look
refits while the camera is automatic. A drag or zoom holds the camera.
**F** frames the whole model again and **Shift+F** frames the selected
part or fitting. The view menu also has front, back, left, right and top.

**Backdrop** picks Grid, Plain or Level. Grid and Plain also work for the
Shaded, Wireframe and Wrap diagnostic pictures. Level uses the textured
object stage.

### Porting

The **Bring clips** pane keeps what is being brought for each tag of the open
map and the graph it plays from.

It picks a source graph and its clips, and
`App::anim_port` runs each:

1. `anim_open` the source clip (the Clip screen's document, with
   its session edits);
2. `anim_retarget` it onto the model's graph: nodes pair by name, the
   pairs changed by hand win; rest-pose rotation deltas and bone length
   ratios are applied (`anim_edit::retarget`);
3. with **Bring and keep**, `anim_save` into the edit target: a name
   the target has replaces that clip, a new name is placed by its
   `mode:class:type:action` (`placement_of`).

**See the match** answers the bones alone. **Bring them** makes documents and
plays the first on the model. In a browser neither builds the game: Save puts
them in the package saves go to. One picked clip can take a new name (the
label rename).

## Interfaces

| Caller | Calls |
|---|---|
| `ui/screens/model/` | `App::model_setup`, `model_setup_edit`, `model_damage_edit`, `model_view_pose`, `model_view_animations`, `model_clip_frames`, `anim_port` (the `TAG_VIEWS` row is a placeholder) |
| `ui/screens/tag/preview.rs` | `fields::model_view::look` and `turn`: the picture of the Preview pane |
| `api/anim/player.rs` | `App::model_setup`, `model_setup_edit`, `model_view_animations`, `model_view_pose`, `model_graph`, `anim_port`; `model_view::picture` for the PNG |
| `app/anim/port.rs` | `anim_info`, `anim_open`, `anim_retarget`, `anim_save`, `anim_doc_replaces` |

The methods: [agent-api-models.md](agent-api/agent-api-models.md#the-model-tab-setup-player-and-port).

## Rules and limits

- **Sampler.** The engine's sampler (`sim-anim`) runs on the guest's
  codec function tables and floating-point state, which Studio does not
  have, so the player uses the tags sampler, the one `anim.pose` uses.
- **Root motion.** The player does not use the clips' movement data
  (`frame_info`), which `tags::anim_move` decodes for the Clip screen: on,
  a root moves only as its own channels move it; off, it is held at rest.
- **Growth.** New adds a variant element; when the block is full it
  needs Edit > Allow growing full blocks, and so do the new element's own
  regions. With it off, New says its picks are not written.
- **Inherited targets.** The package builder writes no clip into a graph
  that inherits, so Bring and keep refuses one; Bring them makes documents.
- **Two animations at once** is the overlay at a weight; two base clips
  do not blend.

## Not verified

- Masterchief (`objects\characters\masterchief\masterchief`) on a disc
  map: its looks, a clip mid-play, and a match of bones.
  These need a build and a window.
- Textured under a playing clip at the window's frame rate on a large
  model.

## Related

- [rich-editors.md](rich-editors.md): the tag-view seam.
- [agent-api-models.md](agent-api/agent-api-models.md): `anim.*` and `model.*`.
- [model-editor.md](model-editor.md): editing a render model's mesh.
