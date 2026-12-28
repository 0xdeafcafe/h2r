# The editor's agent API: models and customisation

Status: Built. Code: `crates/apps/studio/src/api`, `crates/apps/studio-proto/src`. Tests: in-source unit tests.
Switch: `H2_STUDIO` (the socket path).

`model.*`, model poses, and the planned `model.colors`, `model.emblem` and `custom.*`. The index is [agent-api.md](agent-api.md).

## Models and customisation

`model.*` is where a content author (an agent building a weapon, an
object or a player model) sees and checks the content before handing it
back: the objects of a map and their models, the model drawn the ways
the game draws it, and the checks that find what would break in play.
`custom.*` and `model.colors`/`model.emblem` are planned: their stubs
answer `NOT_YET`.

### `model.*`

The provider (`api/models.rs`) reads one map, read-only, and keeps it
between calls:

- With no `map`, the map the scenario tool has open (followed when the
  scenario tool opens another).
- `map: "<name>"`: that map of the source (`source.maps` lists them),
  opened as the HUD tool opens one.
- `pogo: true`: that map with the Pogo Stick's kit added
  (`content_kit::inject::add_pogo`, which the `pogo` package's build equals,
  uncached). A map the kit cannot go into is `REFUSED` with
  `data.reason: "pogo_refused"` and the kit's reason. A map that already
  holds the kit (its `pogo_kit_v<n>` string) is read as it is. `pogo`
  left out keeps the open map's choice.

Every method takes `map?` and `pogo?`. `tag` is a `0x...` id,
`group:name`, a tag's name, a lone group with one object tag, or a
unique part of an object tag's name (`pogo_unsc`). A name that fits
several tags is `INVALID_PARAMS` with the candidates.

- `model.list {group?}`: the object tags of `group` (`bipd` by default;
  `weap`, `vehi`, ... or `all`) with each one's `hlmt`, render model,
  variant names, region count and, for a `weap`, how many first-person
  entries it has. With it: `pogo` (the kit's three `weap` tags, and what
  adding the kit cost when Studio added it) and `tag_memory` (`used`,
  `limit`, `free` bytes: the map header's `+0x1c` against
  `map::writer::max_metadata_size` for its cache type).
- `model.read {tag, variant?}`: the object's `hlmt` and its linked
  render, collision, physics and animation tags; the variant drawn (the
  object's `default_variant` unless `variant` names one) and every
  variant's name; the variant's regions with each permutation, its
  probability, whether it explicitly hides the region (`hidden`), whether
  the render model has it, and its `tag.set` path
  on the `hlmt` (`variants[v].regions[r].permutations[p].probability`);
  the node count; the render model's markers (`mode +0x58`, name and
  node); the object's change-colour count; and for a `weap` its
  `first_person` entries with their `model` and `animations` and paths.
- `model.attachments {tag, variant?}`: the object's parts that come and
  go, as `groups` of `{name, kind, options, current, parts}`, worked out
  from the `hlmt` alone (`app/attach.rs`):

  | `kind` | Is | From |
  |---|---|---|
  | `choice` | parts that replace each other: one option is on | child objects no variant has together (at one marker first, then across markers), with `none`; a region its variants draw with two or more permutations |
  | `switch` | parts that only come off: `on` or `off` | a child object on its own; a region a variant or a damage state hides, or one that breaks by itself |

  A region breaks by itself when its smallest damage section holds less
  of the health than the body's, the largest under 1 (the Warthog's hull
  0.5, a wheel 0.12, the windshield 0.05). A permutation a damage state
  names is that one's look, never an option. Switches whose names differ
  by the side alone are one (`lf_wheel` and the other three are `wheels`),
  and read `some` when their `parts` differ. The retail Warthog answers
  `turret` (`chaingun`, `gauss`, `none`), `bumper`, `hulls`, `wheels` and
  `windshield`; the Wraith `turret` (`mortar`, `mortar_mp`, `none`),
  `miniguns`, `cockpit` and `rudders`. An object only another map's variant attaches
  is not among a turret's options.
- `model.parts {tag}`: every drawn part of the object's render model (or
  of a `mode` named directly), each region's every permutation at its
  highest-detail section: `region`, `permutation`, `section`, `part`, the
  part's `kind` (4 is transparent), `indices`, `material`, the material's
  `shader` and `shader_name`, the shader's `template` (its `stem` path),
  `first_pass` (`alpha_blend`, `src`, `dst` of the first pass of LOD 0,
  blends by `D3DBLEND` name, or `null` when the material does not
  resolve, with `error`), and `preview`: `opaque` (model.render draws it
  solid), `transparent` (the geometry's own transparent part, left out) or
  `see_through` (a shader that blends its first pass or has a transparent
  template, left out). It names the part a preview draws as a slab
  (`preview::parts`, `ShaderFacts` in `native_view/preview.rs`).
- `model.collision_from_render {render, target?, materials?}`: replace
  a collision BSP with polygons made from the current mesh of a render
  section. Open both with `geometry.open` and pass their target ids
  (source `mode_section`, `cluster` or `instance_def`; destination
  `coll_bsp`, defaults to the active target). Choose meshes in the same
  coordinate space. The BSP keeps its existing node binding. Each entry
  in `materials` is the collision material index for the render material
  at that position. An omitted or empty array assigns every face
  collision material 0. The call answers `{target, verts, faces}` and
  creates one map undo step. An unopened target is `NO_DOCUMENT`.
  Unusable geometry, missing material mappings and compiler failures are
  `REFUSED` and leave the mesh unchanged. The edit saves with the map
  when Allow unverified geometry writes is on.
- `model.physics.shapes {tag}` reads a local `phmo` tag from the open
  map with unsaved edits applied. The result has `spheres`, `pills`,
  `boxes` and `polyhedra` arrays in tag block order. Entries give the
  editable fields for each shape. Polyhedra also report their vertices,
  plane equations and AABB centre and half extents.
- `model.physics.set {tag, kind, index, field, value, vertex?}` edits one
  shape in place. Use `sphere`, `pill`, `box` or `polyhedron` for
  `kind` and the zero-based array index. Fields are `radius` for
  primitives, `half_extents` for boxes, `bottom` and `top` for pills,
  `translation` and `rotation` for spheres and boxes, and `vertex` for
  polyhedra. `shift` (a vector) moves any of them and `grow` (a number)
  sizes any of them about its middle. Rotation takes three right-handed orthonormal rows. For a
  vertex, pass its zero-based `vertex` index and a position as `value`.
  The editor returns `REFUSED` for a shape under a MOPP or a vertex move
  that breaks the convex faces. A change saves with the map. Use
  `doc.undo` and `doc.redo` with `"doc": "tags"` to undo or redo it in
  one step. The result's `warning` flags stale rigid-body bounds and
  mass properties on a change and is null if the value matches.
- `model.grip_draft {tag, grip, scene?, variant?, character?, biped?,
  hands?, size?, out?}`: the VR grip tool's Draft. The weapon's model as
  `model.render {plain: true}` draws it (`scene` `first_person`, the default, or
  `third_person`), from a side camera and a top camera side by side in one
  PNG (`size` is each view's), with the `grip` document's marks over both:
  the barrel axis, the muzzle on the model, the hand box and its thumb,
  the trigger contact, an optional green support palm and purple shoulder contact, and a chip for each arm. `grip` is drawn as given, saved or
  not. The answer has `path`, `width`, `height`, `model_pixels` (pixels off
  the background before the marks), `pieces`, `cameras` and `notes`.
  `bench.stage {tool: "vr_grip"}` calls it for the open grip.
- `model.render {tag, view?, variant?, parts?, character?, biped?, pose?, hands?, hands_model?, lit?,
  plain?, backdrop?, light?, brightness?, seconds?, animation?, frame?, size?, camera?, out?}`: the model drawn offscreen to a PNG under
  the cache directory's `studio/model/`, never into a Git checkout
  (`REFUSED`). `NO_GPU` where there is no adapter.

  The picture uses the game's renderer without a running game.
  `backdrop` is `grid`, `plain` or `level` and is echoed in the reply.
  Omitting it uses Studio's saved backdrop, with Plain for first person.
  Grid has world-unit lines and a contact shadow. Level uses the open level
  and requires the game renderer.

  `light` takes any name from `view.object_light`, ignoring case. With a
  backdrop in the request and no light, the backdrop supplies the light.
  Grid and Plain use Studio. Level uses its own floor spot, or Daylight
  where it has no spot. With neither parameter, Studio's saved light
  choice applies to the picture's backdrop. `brightness` defaults to
  `"auto"` and also accepts 25 to 400 percent. Null uses Auto.
  An unavailable light name or an out-of-range value is `INVALID_PARAMS`.
  `brightness` echoes the requested mode or percentage. `brightness_used`
  gives the percentage applied to this object. Both and `light` are null
  for a plain fallback or an unlit picture. A picture's settings leave
  the window's settings in place.
  [Preview lighting](../level-lights.md#the-light-of-an-objects-picture)

  The first picture can wait up to 30 s each for the level's light and the
  object's pipelines, plus time to read the object. `left_out` names what
  the renderer leaves out. [Call progress](agent-api.md#a-call-that-takes-long)

  `seconds` (0 or more, default 0) is the time of what moves by itself in its
  materials, a glow or a sliding texture
  ([level-lights.md](../level-lights.md#what-moves-in-it)). The answer has the
  `seconds` drawn and `swing`, the longest period in seconds, or null when
  nothing moves: a glow is seen whole in pictures from 0 to `swing`. Both are
  null for the plain picture, which has no glow.

  Where that renderer refuses it, the picture is the quick preview
  (`scenario_edit::native_view::preview`, with the model's base maps)
  and `plain` says why. `plain: true` asks for the quick renderer, with
  either `backdrop: "grid"` or `backdrop: "plain"`.

  Both are of the open map with its unsaved edits: its tags, what is painted,
  and the shapes and the wraps of its models. A change to a model that a save
  refuses is in neither, and `notes` says why. A map asked for by `map` is
  drawn as it is on the disc.

  `view` is one of:
  - `ground` (the default): the object's world model with its chosen
    variant's attachments, or a standalone `mode`. The automatic camera
    centres the active projected outline. The stock energy sword shows the
    hilt in the offline ground view, with the absent blade in `notes`.
    `camera` takes `yaw` and `pitch` in degrees, `distance` and `target`.
    `parts` overrides groups from `model.attachments`
    (`{"turret": "gauss", "wheels": "off"}`). An omitted group keeps the
    variant's choice. `pieces` lists what the picture contains and an
    explicit `parts` request also returns `groups`.
  - `third_person`: on a player biped (the globals' player
    representation `character`, default 0, or `biped`), the weapon at the
    biped's right-hand marker (`unit right_hand_node`). `pose` is `rest`
    (the default: both unanimated) or `hold`: the biped at frame 0 of its
    graph's idle for the weapon, mode `combat`, the weapon's class
    (`weap +0x288`) and type (`weap +0x28c`), each exact and then `any`,
    as the game looks one up when a unit takes a weapon
    (`app/in_hands/hold.rs`), and the weapon at the posed marker. The notes
    name the action used. `check.sweep`'s `held-weapons` draws this over
    every weapon ([agent-api-sweep.md](agent-api-sweep.md)).
  - `first_person`: the `weap`'s first-person entry model for `character`
    (a player representation: a multiplayer game's Chief and Elite, 2 and
    3, draw entries 0 and 1 as the engine does in game mode 2; the
    campaign's 0 and 1 their own) and the
    globals' first-person hands for that representation (`hands: false` leaves
    them out), seen from the first-person camera: the eye at the
    first-person models' origin looking along +x, +z up, at the game's
    default 70 degrees across (`camera.fov`). Omit `animation` for the
    rest pose. Set it to the exact base clip name and `frame` to a
    zero-based frame number (default 0) to sample the weapon entry's
    graph (`app/in_hands/fp_pose.rs`). Studio composes the graph hierarchy,
    hand-to-weapon parent links included, then gives each weapon and hand
    node the world matrix of the first graph node with its name, as the
    engine binds them (`0x001dd4c0`). A missing model node, unavailable
    clip, out-of-range frame, or an ancestor of a drawn node that neither
    model nor clip gives rotation and translation refuses the render with
    `first_person_pose_fails`; an entry without a graph is
    `no_animation_graph`. `hands_model` accepts a `mode` tag to preview a
    replacement pair of hands (`hands_model_fails` when it does not load).
    Set `camera.yaw` or `camera.pitch` to orbit the assembled pose and
    inspect areas hidden from the player's eye. `camera.node` centres the
    orbit on a named joint at that frame. Use `camera.distance` to bring
    the joint into close-up.

    Each posed piece reports `deformation`: `nonfinite_vertices`, `edges`,
    and `edge_ratio_p99` and `edge_ratio_max`, the 99th percentile and
    maximum of posed/rest triangle edge length. An edge shared by two
    triangles counts twice; coincident rest endpoints have no ratio. A
    ratio far from 1 marks a node bound to the wrong graph row.

  A view that cannot be drawn is `REFUSED` with `data.reason` and no
  picture: `no_first_person` (the `weap` has no `first_person` entry,
  `data.path: "first_person"`), `first_person_no_model` (the entry's
  model is null), `first_person_model_fails`, `not_a_weapon`,
  `no_player_biped`, `biped_fails`, `hand_marker_missing`, `model_fails`;
  with `pose: "hold"`, also `not_a_weapon`, `no_animation_graph` (the
  biped's model names no graph), `no_animation_for_weapon_class` (no idle
  for the weapon's class and type, or the weapon names no class;
  `data.label` is the label asked for) and `pose_fails` (the clip does not
  pose the biped).

  When no bitmap name identifies a material's base map, the preview takes
  the diffuse texture bound at stage zero of the shader's first LOD, with
  its image index, skipping engine default bitmaps and palettised bump
  maps (`bound_base_map` in `native_view/preview.rs`). A material with no
  base map the preview decodes is drawn grey there (`untextured` in the piece).
  A part whose shader blends its surface over what is behind it (the first
  pass of its first LOD additive or alpha blended: a shield, a glow), or
  whose template is filed under `shaders\shader_templates\transparent\`
  (a plasma shield), is left out like the geometry's own transparent
  parts, rather than drawn solid; a model of only such parts draws them (`ShaderFacts::see_through` in
  `native_view/preview.rs`). The answer gives `covered`, how many
  pixels of the quick preview differ from its background, and `notes`; a first-person picture
  with nothing in view says so.
- `model.check {tag, variant?}`: the content's findings. A standalone
  `mode` checks geometry decoding, skin node indices (`skin_nodes`) and
  material base maps here and in
  `check.run {what: "models", target: "mode:<path>"}`. Each finding is
  `{code, severity, message, tag, path}`: `severity` is `error`,
  `warning` or `note`, `tag` the tag to edit as `group:name`, and `path`
  its `tag.set` path when one field is the fix (null otherwise). The
  answer also gives `counts`, `tag_memory`, `pogo` and `editable` (false
  when Studio added the kit: the kit's tags are fixed in
  `crates/tools/content-kit`, not with `tag.set`).

  Vehicle components can use the vehicle's model. Studio recognizes a
  component in `vehi.unit.weapons` or a `char.weapons` entry with the
  `fixed` class and `gun` animation name. An imported level may retain
  that AI profile without the vehicle.

  The component's own model and first-person links must all be null.
  A biped, item collection, scenario weapon palette, netgame equipment
  or multiplayer starting slot requires independent models. HUD links
  and barrel markers still get checked.

  Both the check and preview
  honor an existing region's [hidden permutation](../../../formats/tags/objects.md).
  Named choices still require a section.

  Canonical world and first-person render models also require at most
  `tags::model::NATIVE_OBJECT_REGION_LIMIT` regions (16), the capacity of
  the native object's permutation state. `native_region_limit` is an error
  even when the larger model is structurally valid and the inspector can
  render it. The model decoder and inspector retain their decoding budgets;
  world model node counts retain their dynamic pose storage.

  Models referenced by weapon `first_person` entries or player-representation
  hands require at most `tags::model::NATIVE_FIRST_PERSON_NODE_LIMIT` nodes
  (64), the capacity of the native first-person matrix and pose banks.
  The check follows root aliases and recognizes standalone models used in
  those roles. A 122-node world body remains valid; a 65-node first-person
  rig produces `native_first_person_node_limit` with `path: nodes`.

  Selected first-person animation graphs have the same limit: a 64-node model with a
  65-node `jmad` still overflows the pose banks and produces the error on
  the graph. Body/world animation graphs retain their dynamic node storage.

  | Code | Severity | Finding |
  |---|---|---|
  | `no_first_person` | error | the `weap` has no `first_person` entry (`path: first_person`): the first-person view has no weapon model |
  | `first_person_no_model` | error | `first_person[i].model` is null |
  | `first_person_model_fails` | error | the first-person `mode` does not load |
  | `first_person_no_animations` | warning | `first_person[i].animations` is null: the model is not posed |
  | `first_person_missing_character` | warning | fewer `first_person` entries than the globals' player characters draw (representations 2 and 3 draw entries 0 and 1) |
  | `unresolved_link` | error, warning | a reference names a tag the map does not have (the object's own references, the `hlmt`'s, `first_person`, `hud`) |
  | `wrong_group` | error | a first-person model that is not a `mode` |
  | `no_model`, `no_render_model` | error | the object names no `hlmt`, or the `hlmt` no `mode` |
  | `variant_missing` | error | the variant asked for, or the object's `default_variant`, is not in the `hlmt` |
  | `no_sections` | error, warning | a permutation the variant picks has no section in the render model (`path` on the `hlmt`), or a render-model region has none at all |
  | `node_count_mismatch` | error | the `hlmt` and its `mode` disagree on the node count |
  | `native_region_limit` | error | a standalone, world or first-person `mode` exceeds the native object's 16-region permutation state (`path: regions`); `check.run` prefixes the code with `model.` |
  | `native_first_person_node_limit` | error | a weapon first-person/player-hands `mode` or selected first-person `jmad` exceeds the 64-node first-person matrix/pose banks (`path: nodes`); world model poses use dynamic storage |
  | `missing_marker` | error, warning | a barrel's `optional_barrel_marker_name` the weapon's model lacks; a player unit's `right_hand_node` its model lacks |
  | `untextured` | warning | materials with no decodable base map |
  | `model_fails`, `render_model_unreadable`, `model_invalid`, `unreadable` | error | the model, its geometry or the tag does not read |
  | `tag_memory` | note, warning, error | the map's tag memory used and free (with the kit in it, when added); a warning under 64 KiB free, an error over the limit |

Edits to a model's tags (a variant's permutation pick, a region's
probability, a weapon's first-person entry) are `tag.set` and
`tag.block.add` on the map the Tags tool edits, so they share its undo
and save; each `path` above is that call's. The provider re-reads its
map when the scenario tool opens another; after a save, `model.list`
with the saved map's name reads the edit.

### Model poses

`anim.*` reads a `jmad` tag of the map the Tags tool shows, poses it
on the model that uses it (slice M1 of rich-editors.md) and
lists a clip's channels as keys. The Clip screen and the API share
the same editable documents in `app::anim`. See
[animation-editor.md](../animation-editor.md). `tag` takes
the same form as `sound.*`. Document IDs last for the Studio session,
and edits live in memory.

Graph blocks resolve across the map’s ordinary
metadata, including blocks shared between tags in a store-built level,
and with the tag's unsaved edits.

- `anim.list {tag}`: the graph's animations, each
  `{index, name, type (base|overlay|replacement|unknown), frames,
  codecs: [static, animated] (the engine's codec names, null where a
  stream is absent), aim_grid, error}` - `aim_grid` marks codec 8, whose
  "frames" are the cells of an aim grid, not points in time; `error`
  names why a damaged clip does not build (inline data is refused by
  name). With them: `nodes`, and `users`, the map's objects whose `hlmt`
  names the graph.
- `anim.pose {tag, animation, frame?, overlay?, model?, plain?, seconds?, size?, out?}`:
  one animation sampled at `frame` (a fractional frame blends the
  neighbours; the default 0; a frame past the end holds the last) and
  posed on the model. `animation` is its name or index. `overlay` is
  `{animation, weight}`: a second animation applied over the base at
  `weight` 0 to 1 with the engine's scaled-add rule
  (anim-sampling.md, "Evaluators"; 0 changes nothing, 1 is the plain
  add). `model` names which user to pose (by tag name or `0x...` id)
  when several use the graph; without it the only one is posed, and
  when none does, the answer still gives the animation's own channels
  with a note saying so. The reply: `nodes`, each
  `{index, name, parent, rotation [x,y,z,w], translation, scale, has
  {rotation, translation, scale}, world}` - the local transform that
  composes (the animation's channel where it has one, the render model
  node's default where it does not, which `has` says), and the posed
  world matrix, column-major `T·R·S` (null without a model). The
  composition is the engine's own: the graph's nodes and the render
  model's are the same list, and the merged locals compose up the model
  node tree (animation.md, "Composing a pose"; a node-count
  disagreement is refused by name). The model is also drawn offscreen
  as `model.render` draws it to a PNG (`out`, or the
  cache directory's `studio/anim/`; never into a Git checkout), with
  `width`, `height`, `covered`, `light`, `plain`, `left_out`, `seconds` and `swing` as
  `model.render` gives them; without a
  renderer the transforms still answer and a note names why.
- `anim.pose {doc, frame?, base?, overlay?, model?, plain?, seconds?, size?, out?}`:
  the same reply sampled from an editable document using its key
  interpolation. For an overlay document, `base` names or indexes a
  base animation in the same graph. Without `base` the overlay applies
  over rest. A base document accepts the `overlay` parameter described
  above. The Tags tool must show the document's map for posing.
- `anim.read {tag, animation, tolerance?, keys?}`: one decoded
  animation's source reduction. `nodes` has a row per node, `{index, name, parent,
  channels}`, with the channels the clip drives, each `{kind (rotation,
  translation or scale), moves, key_count, keys: [{frame, value}]}`. A
  rotation's value is a quaternion `[x, y, z, w]`, a translation's
  `[x, y, z]`, a scale's `[s]`. The keys are the clip's dense decoded
  frames reduced (`tags::anim_keys::reduce`): between two keys the value
  is linear (a rotation along the shorter arc, re-normalised, as
  `anim.pose` blends), before the first and after the last it holds, and
  every frame bakes back within `tolerance`. The default tolerance is a
  tenth of a degree of turn, a thousandth of a unit of translation and a
  thousandth of scale; `tolerance` is `{rotation_degrees?, translation?,
  scale?}`, none negative. A channel with one key does not change
  (`moves` false): the static stream's channels, and any that sit within
  tolerance of their first frame. `reduction` says what it cost:
  `{channels, dense_values, keys, max_error: {rotation_degrees,
  translation, scale}}`, the error measured at every frame against the
  decoded clip. `keys: false` lists the counts only. Also `animation`
  (the `anim.list` row), `frame_rate` (30), `frames`, `duration`
  (seconds), `tolerance`, `events {frame, sound, effect, decoded}` and
  `notes`. Events are counted, not decoded (`decoded` is false), and a
  note says so when there are any; so is a root movement
  (`frame_info_type` other than none). An aim grid (codec 8) is not a
  time series: its nodes list without channels and a note says so.
  `doc` identifies the same editable clip used by the window, seeded
  with the default tolerance even when this reply uses a custom
  tolerance. It is null when the source clip cannot open as a document,
  including aim grids.
- `anim.read {doc, keys?}` returns `{doc, name, status, frame_rate,
  layers, frames, duration, revision, nodes}` for the document's current
  keys, those under its layers (`layers` counts them).
  Each key includes `{frame, value, interp, tangent}`. A tangent has the
  channel's width and uses stored coordinates per frame (quaternion
  components for rotation). `status` is `{state, source_clip, edited,
  in_package, saved}`: `state` is `source` (a graph clip, unedited),
  `edited` (a graph clip with session edits), `new` (made in the
  session), `saved` or `edited_since_save`; `saved` is `{package,
  source, revision}` of the last `anim.save`, or null. Only `saved`
  means the package holds these keys
  ([animation-editor.md](../animation-editor.md#preview-or-saved)).
- `anim.nodes {doc, query?, filter?}` lists the skeleton depth first:
  `{doc, total, nodes}`, each `{index, name, label, parent, depth,
  children, keys: {rotation, translation, scale}, limit, matched}`;
  `limit` is how far the joint turns, or null. `query`
  words match the name in any case, or `#index`; `filter` is `all`,
  `keyed` (a key on any channel) or `moving` (a channel with two keys or
  more). A node that passes lists its ancestors with `matched: false`.
- `anim.key_pose {doc, frame, nodes?, channels?, model?}` keys the
  listed nodes' channels (default every node, all three channels) at
  `frame` with the value each shows there, as one undo step: a keyed
  channel its interpolated value, an unkeyed overlay channel identity,
  an unkeyed base channel the model's rest (`rest` names the model) or
  identity when no model uses the graph (`rest` null). Answers `{doc,
  frame, revision, keys, rest}`, `keys` the keys changed. A frame past
  the clip is `REFUSED`; an unknown node or channel `INVALID_PARAMS`.
- `anim.keys {doc, op, from, to?, by?, at?, nodes?, channels?}` edits
  the keys on frames `from..=to` (`to` defaults to `from`) of the listed
  tracks as one undo step: `delete`; `shift` by `by` frames (negative
  moves earlier); `copy` so the range starts at `at`. A moved or copied
  key replaces one on its frame. A key that would leave the clip, a
  backwards range, or `by`/`at` with the wrong `op` is `INVALID_PARAMS`
  and changes nothing. Answers `{doc, revision, changed}`.
- `anim.graph {tag, set?, clips?}`, `anim.graph.find {tag, set, state |
  overlay}`, `anim.graph.clip {tag, clip}` and `anim.graph.edit {tag,
  edits}` read and edit the graph itself: which clip plays in which state
  of a set (`combat:rifle:br`), the transitions between states and the
  events in each clip. They see the tag's unsaved edits, and a batch of
  edits is one undo step, all or none
  ([animation-documents.md](../../../tools/anim-edit/animation-documents.md#the-graph)).
- `clip.view {only_missing_overlays?}` reads or changes the **Only what is
  missing** filter in the **Also plays** pane. It answers the current
  `only_missing_overlays` setting and leaves the graph untouched.
- `anim.clip.edit {doc, edits, model?}` changes a whole document as one
  undo step, all or none: `insert`, `cut`, `trim`, `retime`, `warp`,
  `reverse`, `loop`, `mirror`, `foot_lock`, `reach`, `follow`, `limit`
  and `keep_limits`. Answers `{doc, revision,
  changed, frames, done, contacts, graph_edits, notes}`; `graph_edits`
  is for `anim.graph.edit`, and brings the clip's events along. An edit
  that is not one is `INVALID_PARAMS`, one that can't be done `REFUSED`
  ([animation-documents.md](../../../tools/anim-edit/animation-documents.md#clips)).
- `anim.clip.layers {doc, op?, ...}` lists the clips laid over a
  document, or changes them as one undo step: `add` (`from_doc` or
  `animation`, with `how`, `weight`, `at` and `nodes`), `set`, `remove`,
  `move` and `flatten`. A weight is a number or a curve. `anim.pose`, a
  build and `anim.save` play them. Answers `{doc, revision, changed,
  layers}`.
- `anim.mouth.shapes {tag, set?}` lists a character's mouth shapes
  (closed, open, round, teeth, wide): where each comes from, its bones
  and how far it opens the jaw. `set {shape, doc, frame?, bones?,
  model?}` keeps what a document shows as one, an overlay clip
  `mouth_<shape>` of the graph. `anim.mouth.auto {line, gain?,
  smoothing?, tolerance?}` hears the shapes in a line and answers keys,
  writing nothing. `anim.mouth.keys {line, mouth?, graph?}` reads or
  writes a line's keys. `anim.mouth.clip {tag, name, mouth, ticks?}`
  makes the overlay clip of a line on a character. A line is `tag` with
  `range?` and `permutation?`, `package` with `source` and
  `permutation?`, or, for `auto`, a `file`. A sound of the map keeps the
  jaw's curve alone
  ([animation-documents.md](../../../tools/anim-edit/animation-documents.md#the-mouth)).
- `rig.read {tag?, target?}` gives a render model's bones at rest, its
  markers with their unsaved edits, and how much of the section in edit
  mode (`mesh.open`) follows each bone. `rig.bind {bones?, sharpness?,
  influences?, on?}`, `rig.paint {bone, brush, centre | points, radius,
  strength?, falloff?, rest?, through?, on?, merge?}` and `rig.weights
  {on?, set?}` edit that section's weights, each one undo step of the
  map; `rig.weights` without `set` lists them by vertex. `rig.bind` and
  `rig.paint` answer `weighed`, how many vertices do not have the saved
  weights; `moved` counts those that stand elsewhere, which no weight does. `rig.markers
  {tag, edits}` edits the model's markers as one undo step of the tag.
  `rig.bones {tag, edits}` adds, renames, moves, links and removes bones,
  or gives a part another to follow, in every tag that has the skeleton,
  as one undo step; it answers `{tag, done, bones, models}`.
  Bones are names or numbers. A name that is not one is
  `INVALID_PARAMS`, an edit the model cannot hold `REFUSED`
  ([animation-documents.md](../../../tools/anim-edit/animation-documents.md#the-rig)).
- `anim.new {tag, name, frames}` creates an empty base clip on the
  graph's skeleton. The name must contain a non-space character.
  `frames` is an integer from 1 to 32767.
- `anim.duplicate {tag, animation, name}` creates a document from a
  decoded clip. `anim.duplicate {doc, name}` copies an open document's
  current keys. Both forms and `anim.new` return `{doc, name, frames,
  nodes, revision}` with a node count and a fresh revision of zero.
- `anim.key {doc, node, channel, frame, value?, interp?, remove?}`
  edits one key. `node` is an index or a unique exact node name.
  `channel` is `rotation`, `translation` or `scale`. A zero-based
  `frame` must fit the clip. Set `value` as above or supply just
  `interp` to change an existing key. `step`, `linear` and `smooth`
  govern the segment to the next key. A new key defaults to linear.
  `remove: true` takes neither `value` nor `interp`. The reply is
  `{doc, revision, changed, key}` with the current key or null.
- `anim.save {doc, package?, mode?, class?, weapon_type?, action?}`
  writes an `animation` item for the Tags tool's current map. It uses
  the edit target by default, and Unsorted (`scratch`) when no package
  is specified and the target is unset. A document opened from a source clip replaces that clip
  and keeps its action. New and duplicate documents require an
  `action`. Their mode, class and weapon type each default to `any`.
  The reply is `{doc, package, tag, map, source, item}`, with the
  package-relative `.anim.yaml` path and the zero-based manifest item
  index. Saving the same clip again updates its item and lock. The
  package builder checks the graph and writes its records and raw
  stream when the package builds. The game takes the rebuilt graph on
  map load.
- `clip.view {clip?, doc?, frame?, bones?, keys?, hands?, ...}` answers
  what the Clip screen shows and has picked, with its tracks, and shows
  and picks what it is given. `page` (`clip`, `graph`, `table`) brings the graph of
  the ways between states or the table of them. `clip.do {do, ...}` does there what a press
  does, on what is picked, as one step of Undo: `key`, `put`, `reach`,
  `unkey`, `clear`, `thin`, `mirror`, `copy`, `paste`, `between`, `shift`,
  `length`, `fewer`, `edit`, `moment`, `move_moment`, `remove_moment`,
  `repeats`, `name`, `plays`, `new`, `duplicate`, `from`, `bring`
  (`app::anim::bench::Act`). `clip.view` first: `clip.do` has no bones or
  frame of its own.
- `anim.check {doc, model?}` returns `{doc, found, size, nodes,
  feet_checked, feet_below_ground, loop_seam}`. `found` is what the Clip
  screen's Check says, the worst first: `{level, words, more, frame?,
  node?, fix?}`, where `fix` is a `clip.do`. `size` is the clip's bytes as
  Save writes them. Each `nodes` row has
  `{node, rotation_degrees, translation, scale}` and records the
  largest quantisation error across all baked frames for codecs 1
  and 3. `loop_seam` uses the same row shape for the difference in
  local transforms between the first and last frames. When a model
  and a named foot node are available, `feet_checked` is true and
  `feet_below_ground` lists `{node, frame, z}` for each foot below
  model-space `z = 0`. Overlay diagnostics use full weight over rest.
  `model` and the shown map follow the rules for posing.

- `anim.retarget {from, to, map?, name?, from_model?, to_model?,
  preview?}` copies open document `from` onto the skeleton of the jmad
  tag `to` in the shown map as a new document. Nodes pair by unique name;
  `map` is `[{source, target}]` with a `null` target to drop a node, and
  wins over names. `from_model` and `to_model` name the model whose rest
  skeleton applies when several use a graph. The reply is `{doc, name,
  nodes, unmatched_source, unmatched_target, dropped_channels, notes}`;
  `nodes` has `{source, source_name, target, target_name}` for every
  source node. With `preview: true`, `doc` is null and nothing opens. A
  node outside either skeleton or a node mapped twice is `REFUSED`; a
  malformed `map` is `INVALID_PARAMS`.
- `anim.import {file, to?, clip?, map?, name?, to_model?, preview?}`
  reads a local `.gltf` or `.glb` and places one animation on the graph
  `to` (default: the selected jmad) by the same rules and reply. `clip` is
  an animation name or index and is required when the file has several;
  the `INVALID_PARAMS` error then lists them in `data.clips`. An
  unreadable or unsupported file is `REFUSED`; skipped channels are in
  `notes`.

### The Model tab: setup, player and port

`model.setup.*`, `anim.play`, `anim.sample` and `anim.port` drive the
Tags tool's Model tab ([model-tab.md](../model-tab.md)) of an `hlmt`,
`mode`, `bipd`, `vehi` or `weap` tag. The window and these methods share
one state (`app::model_view::ModelView`): what one sets, the other shows.
Code: `api/anim/player.rs`.

| Method | Params | Reply |
|---|---|---|
| `model.setup.read` | `{tag}` | `{tag, hlmt, mode, graph, variant, default_variant, variants, regions, nodes}` |
| `model.setup.set` | `{tag}` and one of `variant`, `pick`, `show`, `reset`, `save`, `new`, `copy`, `keep`, `wear`, `dress`, `fit`, `usual`, `chance`, `delete`, `rename` | `{said, setup}` |
| `model.damage.read` | `{tag, variant?}` | `{tag, hlmt, parts, warnings, health, shields, sections, variant, words, notes}` |
| `model.damage.set` | `{tag, edits, variant?, every_look?}` | `{tag, hlmt, done, parts, warnings}` |
| `model.damage.hit` | `{tag}` and one of `damage`, `with` (with `part?` or `section?`, `times?`), `mend`, `left` | `{tag, damage, whole, parts, came}` |
| `model.look.own_health` | `{tag, look, place?}` | `{tag, hlmt, made, placed, on_level}` |
| `model.look.users` | `{tag, look}` | `{look, uses: [{name, how, times}]}` |
| `model.wrap.read` | `{tag, material?, picture?, at?, worn?}` | `{materials: [{material, shader, pictures: [{name, bitmap, image, repeats, starts}]}], lies: {material, picture, size, faces, pieces, stretch, check, at?}, worn?, two}` |
| `model.wrap.set` | `{tag, material?, picture?, faces?, whole?, corners?, op, by?, bitmap?, smaller?, paint?, room?}` | `{faces, said}` |
| `model.view` | `{tag, bench?, wrap?, each?, bends?, gap?, brighter?, shows?, piece?, selection?: {part?, damage_step?}, shape_tool?}` | `{tag, bench, benches, wrap, each, bends, gap, brighter, shows}` |

`model.view` sets the bend angle (`bends`, 1 to 180 degrees) and requested
spacing (`gap`, 0 to 40 dots) used by **Lay flat** and `model.wrap.set`'s
`flat` operation.
| `model.needs` | `{tag}` | `{blank, needs: [{what, has}], drives, off}` |
| `model.start` | `{tag, from, drives?}` | `{hlmt, copied}`. `drives: true` takes only how `from` drives, and `hlmt` is null where there is no model |
| `model.file.read` | `{file, up?, metres?, mass?, bones?}` | `{file, up, metres, size, triangles, parts, materials, bones, matched, changes, refused}` |
| `model.file.take` | `{tag, file, up?, metres?, mass?, bones?}` | `{hlmt, changes}` |
| `model.build.parts` | `{from}` | `{parts: [{name, triangles}], of_the_disc}` |
| `model.build` | `{tag, pieces: [{from, part?} or {outline, tall}, each with at?, turn?, size?]}` | `{hlmt, changes, of_the_disc}` |
| `model.bumps.read` | `{tag}` | `{coll, phmo, moves, skins, move_materials, skin_materials, bones, off, wrong}` |
| `model.bumps.make` | `{tag, faces?}` | `{skins, faces, kept}` |
| `anim.play` | `{tag, animation?, frame?, playing?, looping?, speed?, root_motion?, overlay?, list?, filter?}` | `{tag, animation, frame, frames, playing, looping, speed, root_motion, overlay, count, animations?, notes}` |
| `anim.sample` | `{tag, animation?, frame?, overlay?, variant?, picks?, shading?, bones?, markers?, fitted?, camera?, root_motion?, plain?, seconds?, size?, out?}` | `{tag, animation, frame, frames, shading, picks, triangles, fitted, png, width, height, covered, notes, light, plain, left_out, seconds, swing}` |
| `anim.port` | `{from, to, animations, map?, labels?, from_model?, to_model?, preview?, save?, package?, frame?, plain?, seconds?, size?, out?}` | `{from, to, nodes, unmatched_source, unmatched_target, clips, png, width, height, covered, notes, light, plain, left_out, seconds, swing}` |

- `model.damage.set`, `model.setup.set`: what a look shows changes in that
  look alone (`variant`, default the one shown), also where the disc has looks
  share it. `every_look: true` changes all of them.
- `model.wrap.read`: `check` is what the Wrap bench's Check says: `far`,
  faces whose pixels are over twice as wide or as narrow as usual;
  `nowhere`, faces with no room on the picture; `over`, pieces a little past
  its edge, `[{faces, pixels}]`; `around`, faces of pieces that go round the
  picture, which is no fault; `places`, how many places the pieces lie on.
  `worn: true` adds `worn: {models, level, own_off}`: who else wears the
  pictures that `model.wrap.set` paints for the material, by name, whether
  surfaces of the level do, and why the material can't be given its own.
  `corners`, some of the faces, adds `lies.corners`, where the
  three corners of each lie, in pixels. `two`, for a weapon with one model in
  the player's hands and one everybody else sees, is `{shows, other,
  same_picture, picture_off, other_faces, faces_off, match_off}`. It gives the view
  (`hands` or `held`, set by `model.view`), the other model, whether they
  wear a picture in the same way or why the comparison is unavailable,
  the face count of the other model’s
  default look or why that count is unavailable, and why the other
  cannot be matched. It is `null` for a thing with one model.
  Code: `api/model_wrap.rs`, `app/model_view/laid/pieces.rs`,
  `app/model_view/wearers.rs`.
- `model.wrap.set`: changes how the pictures of a material lie, as one step
  of Undo with what it paints: `doc.undo {"doc": "model"}` takes the last one
  back, whatever is in front. `faces` are `model.wrap.read`'s numbers, and `whole` takes every
  piece one of them is in. `corners`, `[[face, corner]]` with corners from 0
  to 2, moves, turns or sizes those points alone, and the faces of the piece
  that have them stretch after them. `op` is `move`, `turn`, `size`, `mirror`,
  `straighten`, `flat`, `own`, `pack`, `even`, `cut`, `join`, `pin`, `ahead`,
  `sides` or `round`, and `by` is
  in pixels, degrees or times. `pack` keeps the pieces at the size they are.
  With no room for that it is refused, and says how wide each would be, there
  and on a picture of the material's own: `picture` and then `pack` is what
  keeps them sharp, and `smaller: true` packs them where they are. `even` takes the pieces `faces` are of, or all
  of them with none, and makes them as sharp as usual, or `by` times that. `cut` and `join` take the sides from each of
  `corners` to the next corner of its face. `pin` keeps `corners` where they
  are, or frees them when all are pinned; no other `op` moves one that is, and
  those that take whole pieces refuse. `ahead`, `sides` and `round` lay `faces`
  out as they are seen: as one, each from the side it looks to, or as a label
  goes round a tin. `picture` takes only `material`: it gives the material a
  copy of each picture that lies on it once and that another material shows, on
  this model or elsewhere, as it is painted. It is refused while the material
  is on another model or on the level. The other of a weapon's two models is
  no such model: it shows the copy too. `match` takes only `tag`: the other of a weapon's two models is laid
  as the one that shows is, where that was moved since the level was opened,
  and the pictures stay. `wear` takes `material`, `picture` and `bitmap`: the
  material shows that bitmap where it shows `picture`, and so does all that
  has the material.
  Every picture of the material lies the same way. `paint` (default
  `true`) paints what the faces showed where they go, on every picture they
  share, in the same step, with `room` rings of pixels round it (0 to 16,
  default 2). `false` leaves the pictures. The result has the numbers of the
  faces after it, and `said` is what there is to know of the pictures: one
  that repeats is not painted, and pixels other faces show are left. The
  copies of the parts that are drawn from further away go along, and `said`
  names those that could not. Refused
  with the reason with no level open to edit, and for a picture that can't be
  painted. A shape in a file every level shares is saved as the level's own
  copy.
  Code: `api/model_wrap.rs`, `app/model_view/wrap_edit.rs`,
  `app/model_view/wrap_paint.rs`, `app/model_view/wrap_far.rs`,
  `app/model_view/wrap_own.rs`, `app/model_view/wrap_held.rs`.
- `model.view`: what the Model page is set up for. It brings `tag` to
  the front on that page, an object from its form too. A thing with nothing to
  draw yet answers `blank`, with the ways to start its model in front. `bench` is its tab
  (`looks`, `damage`, `shape`, `wrap`, `bumps`; `benches` lists the model's,
  and a render model by itself has `looks`, `shape` and `wrap`). `wrap` is
  what the model wears where the way its picture lies is looked at:
  `picture`, `squares` or `stretch`; said with no `bench` it brings the wrap
  bench. `brighter`, 1 to 4,
  is how much brighter the flat picture is shown, and `null` goes by the
  picture. It is never saved. `shows` is which of a weapon's two models the
  wrap bench is about, `hands` or `held`. Said with no `bench` it brings that
  bench. On the others it is `held`, for a thing with one model `null`.
  `piece` picks a piece on the wrap bench by its number there, from 1, of the
  material that shows. Said with no `bench` it brings that bench, and a number
  past the last is said on the page.
  `selection.part` picks a named model part or the whole model when null.
  `selection.damage_step` selects its `new`, `minor`, `medium`, `major` or
  `destroyed` Damage cell. `shape_tool` picks the Shape picture tool
  (`select`, `move`, `turn`, `size`, `raise`, `flatten`, `smooth`,
  `measure` or `take`). When `bench` is absent, a damage step brings the
  Damage bench and a shape tool brings the Shape bench.
  `tag` comes to the front. `mesh.open` brings
  the page to Shape on that mesh, open before or not.
  Code: `api/model_bench.rs`, `app/model_view/bench.rs`.
- `model.setup.read`: `variants` is `[{index, name, regions: [{region,
  permutations: [{name, probability, hidden}]}]}]`, read from the Tags tool's
  document, so unsaved edits show. `regions` is the render model's,
  each `{name, permutations, picked, visible, variant, overridden}`:
  `picked` is the user's pick, else the shown variant's likeliest
  available choice, else the first permutation. String ID zero and
  runtime permutation index −1 together give `hidden: true`. When that
  choice wins, `picked` is `null` and `visible` is false.
- `model.setup.set`: `variant` (an index, `null` for the default) shows
  a variant and drops the picks. `pick {region, permutation}` draws a
  permutation (`null` hides the region); `show {region, visible}` hides
  or shows it; `reset` drops the picks. These change the picture only.
  `save` (an index) writes the picked regions into that variant: the pick
  at probability 1, the region's other choices kept at 0 with their
  damage states. A region that is not picked is untouched, and with
  nothing picked nothing is written. `new` (a name) adds a variant that
  draws exactly the picture. `copy {index, name}` copies a variant with
  every choice, chance, damage state and child object, or is `REFUSED`
  with nothing changed. `keep` (a name) copies the variant shown and writes
  what the picture shows into the copy: the picks, and the versions its
  damage brought. `wear {index, region, permutation}` makes one permutation,
  or `null` for nothing, what the variant always draws for the region.
  `dress [{index, region, permutation}]` does that for several regions and
  variants as one step. `fit {index, marker, object}` puts a tag
  (`group:name`), or `null` for nothing, on a point of the variant. `usual`
  (an index) is the variant the object starts as; a `hlmt` alone has none and
  is `REFUSED`.
  `chance {index, region, permutation,
  probability}` sets one choice's probability (0 to 1) beside the others,
  listing it when it is not; `permutation: null` is the choice that draws
  nothing. `delete` (an index) removes a variant;
  `rename {index, name}` renames one. Each write is one undo step of the
  Tags tool (`doc.undo {doc: "tags"}`). Two changes in one call, or none,
  are `INVALID_PARAMS`; a browsed map, a taken name and a full block
  are `REFUSED`.
- `model.file.read` says what a `.glb`, `.gltf` or `.obj` would be as a
  model, and changes nothing. `size` is metres from front to back, side to
  side and up. `up` (`y` or `z`), `metres` (what one unit of the file is),
  `mass` and `bones` (a `hlmt` whose bones and clips it gets) take it another
  way. `matched` is how many of that model's bones the file has, and of how
  many. `refused` says why it can't be a model, and what it would be is then
  left out. `model.file.take` makes it the model of `tag`, an object a
  package adds, as one undo step
  ([structure-import.md](../structure-import.md#in-studio)). Code:
  `api/model_file.rs`.
- `model.build.parts` lists the parts of a model (`from`, an object or a
  `hlmt`) that draw something in its usual look. `model.build` puts pieces
  together and makes them the model of `tag`, an object a package adds, as one
  undo step. A piece is a `part` of the model `from` (all of it with no
  `part`), or an `outline` of corners `[x, y]` in order, pulled up `tall`. `at`
  moves it, `turn` turns it about its middle in degrees, `size` is times as big
  from its foot. All of it is world units with Z up. `of_the_disc` says a piece
  is the game's own shape, so the package can't be published. Code:
  `api/model_build.rs`.
- `mesh.op` on a part of a model made of a file (`model.file.take`,
  `model.build`) is saved by `Save` in that file. `mesh.save`, which writes a
  patch of the map, refuses it.
- `model.damage.read`: `parts` is the table: the whole (`part: null`),
  then each part as `{part, section, share, points, versions, states}`.
  `states` has `new`, `minor`, `medium`, `major` and `destroyed` where
  there is something to say: the version shown, what keeps playing and the
  `steps` that bring it, each `{section, path, left, when, does}`.
  `warnings` are `{part, states, words, fix: {name, edits}}`, the edits
  being `model.damage.set`'s. `sections` are the damage sections in order, each
  `{index, name, path, share, vitality, flags, stun_time, recharge_time,
  materials, responses}`. A response is `{index, path, left, damage,
  needs, region, state, does, delay, skip, words}`: it runs when `left`
  of the section is left (1 to 0), which takes `damage` points; `needs`
  names the single hit it asks for, if any. `variant` is the one shown,
  or `variant`'s: each region's `choices` as `{permutation, path,
  probability, share, states}`, `share` its percentage of the draws and
  `states` the permutation of each damage state. `words` is the health,
  the shields and one line a response. Every `path` is `tag.set`'s on the
  `hlmt`.
- `model.damage.set`: each edit has `do`, and a list is one undo step, every
  edit or none ([the model tab](../model-tab.md), "The table"):

  | `do` | Takes | Does |
  |---|---|---|
  | `step` | `part` (none: the whole), `state`, and any of `left`, `shows`, `plays`, `at`, `keeps_playing`, `keeps_at`, `hurts`, `hurts_at`, `waits`, `waits_plays`, `waits_at`, `skip`, `needs`, `hit_by`, `throws_out`, `breaks`, `breaks_group`, `breaks_off`, `kills`, `flags`, `section` | Makes or changes a step and the version it shows. `null` empties a name; `section: "whole"` is a step that comes when all the health is gone; `state: "new"` takes only `shows` |
  | `remove` | `part`, `state`, `section?` | Takes a step out |
  | `part` | `part`, `share` or `points`, `mends_after`, `all_back_in`, `hit_by` (materials) | A part's health |
  | `whole` | `health`, `shield`, `mends_after`, `all_back_in` | The whole's |
  | `order` | `part` | Its steps in order, the least damage first |
  | `even` | | Every part the same share |
  | `fill` | `part?` | A step for each version named for a state |
  | `seat` | `seat`, `takes` | How much of a hit reaches whoever sits there |
- `model.damage.hit`: hits the model in the picture and changes no tag. With
  nothing given it says how hurt the model is. `came` is what the last hit
  brought; `anim.sample` draws the model as it is.
- `anim.play`: the list is the model's graph's animations, then those of
  the graphs it inherits (`parent` and `inheritance`, nearest first, a
  name once), then the graph's session documents. `animation` is a
  name; `null` is the rest pose. `frame` is held inside the clip;
  `speed` is one of 0.25, 0.5, 1, 2, 4; `overlay` is `{animation,
  weight}` or `null`. Unset params keep their value. `list: true` adds
  `animations`, `[{name, graph, kind, frames, inherited, mode, class,
  label}]`, narrowed by `filter`. The window moves the head while
  `playing`; an agent reads frames with `anim.sample`.
- `anim.sample` draws the tab's picture to a PNG outside Git. Its
  params apply to this picture only; the shared state is put back.
  `shading` is `textured` (as `model.render` draws it, `plain` too; shaded,
  with a note, where there is no renderer), `shaded` or `wireframe`. `camera`
  is a preset: `three_quarter`, `front`, `back`, `left`, `right`, `top`.
  `picks` is `{region: permutation or null}`.
- `anim.port`: `from` and `to` are `jmad` tags, or models whose graph is
  used. Each clip in `animations` is retargeted onto `to`'s skeleton
  through `anim.retarget`'s rules (names, then `map`; rest-pose
  rotation deltas and bone lengths) and opened as a document. `labels`
  (`[{from, to}]`) renames clips. With `save`, each is written to
  `package` (default the edit target) as an animation item: a clip of a
  name the target has replaces it, a new one is placed by its name's
  `mode:class:type:action`. A target that inherits is `REFUSED` for
  `save`: the package builder writes no clip into one. `preview`
  answers the node table alone. `clips` is `[{source, name, doc,
  replaces, saved, item}]`; the first clip made is drawn on the target's
  model at `frame` (`png`).

### `model.colors` and `model.emblem` (planned)

`model.colors {player?, colors?}` and `model.emblem {player?, emblem?}`
read or set a player's four colour indices and emblem. These are not
tag edits: they are the profile's look bytes (`bots::guest::bot_look`
builds the eight bytes the game checks at `0x153750`: four colour
indices below 18, the model below 4, the emblem foreground below 0x40,
background below 0x20, and flags), so they edit a profile document
(`doc: "profile"`) with its own undo and a save into the user's save
storage under the data root, never the map. The bounds are `0x153750`'s,
refused with `INVALID_PARAMS` and the range. To establish first: where
the profile's look bytes live in a save (the variant store's save layout
covers game variants only), and which shader parameters take the change
colours (so a render matches the game).

### `custom.*`

Retail Halo 2 has no armour choice: a player's model is one of four and
its permutations are picked by the variant's probabilities. Armour
customisation is therefore an h2recomp extension, like the variant
extension block (`variants::ext`):

- `custom.list {biped?}`: for each region of the biped's player variant,
  the permutations a player may pick (from `model.read`), and which are
  locked and why.
- `custom.set {biped, region, permutation}`: pick one for the profile,
  stored in the profile's h2recomp extension (not the map, not the
  retail look bytes), one undo step in the `profile` document.

It needs the game side first: the runtime choosing a player's
permutation from the profile instead of by probability, and the network
carrying the choice. Until that lands the methods stay planned; the
editor side is small once the profile document exists.

### Vehicle compilation

`asset.compile {"asset":"fixture_vehicle"}` reads the named vehicle document
from the active package and compiles its GLB into the open level in one
undo step. The result lists the tags it makes, the slots and addresses it
borrows, and the static checks. A refusal names the field or mark and the
edit that mends it. See [Vehicle compiler](../../../tools/asset-compile/vehicle.md).

### Tests

`model.*` runs its examples in `every_method_in_methods_has_a_test` on
the Pogo kit's invented map with the kit in it (`content_kit::fixture`, no
game data). `api/models/tests.rs` checks the kit's weapons listed, a
look with its first-person block taken out found by `model.check` and
refused by a first-person render, the first-person view the kit copies
from the fixture pistol checked (its invented models do not load:
`first_person_model_fails`), a weapon held in its own model checked and
drawn (the picture only where there is a GPU), a render refused in a
Git checkout, and `pogo: true` refused by name on a map the kit cannot
go into. The planned methods need: colour and emblem bounds refused;
profile edits undone and redone as their document; and the window's
actions and the API's make identical profiles.

`anim.*` runs its examples on an invented two-bone map (a body box and
an arm box, their graph and the `bipd` that uses them, built with the
Halo 1 converter's writers in `api/anim/tests.rs`). That suite is the
slice's accepted test: posed at the last frame of the base clip, the
arm's transforms are the expected quarter turn and the body's are the
rest pose - the pose differs from the rest where the clip moves it and
nowhere else. It also checks the list (names, codecs, the user), the
overlay at weights 0 and 1 (0 changes nothing; 1 composes the base's
quarter about z with the overlay's about x), a frame past the end
holding the last, and the refusals: a tag that is not a `jmad`, an
animation that is not there, a model that does not use the graph, and a
graph nothing uses (the channels answer with a note).

`anim.read` runs on its own invented map (`api/anim/read_tests.rs`: the
Pogo kit's map with a two-bone graph in it, built with the Halo 1
converter's writers): a base clip of six frames whose arm turns 0, 45,
90, 90, 45, 0 degrees while it slides, and an overlay.

The slice's accepted test: the clip lists its channels (the body's three as one key
each, the arm's turn as four keys at frames 0, 2, 3 and 5, its slide as
two, its scale as one), and the keys played back by the stated rule sit
within the tolerance of `anim.pose` at every frame, at the default and
at a looser one. It also checks that a wide tolerance collapses a
channel to one key with the measured error, `keys: false`, an overlay's
single channel, and the refusals (a tag that is not a `jmad`, an
animation that is not there, a negative or unknown tolerance).

`tags::anim_keys`' own tests (`anim_keys_tests.rs`) cover the reduction:
keys within tolerance at every frame on a noisy clip, a flipped
quaternion sign, undriven channels, one frame, none. The timeline's
transport (scrub, play, step, loop, speed) is `app::anim::Transport`,
tested in `app/anim/transport.rs`. The same invented graph tests animation
documents, including gizmo/RPC equivalence and single-step drag undo.
`crates/tools/anim-edit/src/tests.rs` covers interpolation, history,
diagnostics and angle display. `app/anim/grab.rs` tests that plotting
the rotation leaves its stored quaternions unchanged.
`api/tests/anim_save_tests.rs` verifies source clip replacement,
map scoping, lock updates and key round-trips through `anim.save`.
`api/anim/transfer_tests.rs` covers `anim.retarget` and `anim.import`
on the invented graph and an invented glTF file.
`api/anim/graph_tests.rs` covers `anim.graph.*` on the same graph: the
sets, a lookup that falls back to `any`, a batch as one undo step, a bad
batch refused whole, and a state added with and without room.
`api/anim/mouth_tests.rs` covers a shape kept from a pose and a line's
clip; the lines themselves are in `api/lipsync/tests.rs` and
`api/tests/sound_edit_tests.rs`.
`api/geometry/rig_tests.rs` covers `rig.*` on the biped map: the read, a
bind and a stroke undone a step at a time, a section saved with a bone it
lacked, and markers edited by name.
`api/anim/rig_tests.rs` covers `anim.nodes` (the tree, a search keeping
the parent, the moving filter), `anim.key_pose` on the biped map (the
interpolated turn pinned, the unkeyed translation at the model's rest,
one undo step) and `anim.keys` (shift, copy, delete across tracks as one
step; every refusal leaving the revision alone). `anim_save_tests.rs`
checks `status` through new, saved, edited since save and saved again,
and a source clip's `source`.

`api/anim/player_tests.rs` runs the Model tab's methods on the same
two-bone map with a second permutation (`torso`, the body box alone) and
an `hlmt` variant (`tests::anim_map_with`). It checks the setup read; a
pick that drops the triangles from four to two and covers less of the
picture; save, rename and delete each undone in one step; new refused
for a taken name and adding a variant where the block may grow; the
player's list, held frame, speed and refusals; a sample whose picture
moves with the frame and leaves the shared state alone; and a port's
node table, its clip listed by the player, and save refused with no
edit target. `app/model_view.rs`, `app/model_view/raster.rs` and
`app/anim/player.rs` test the pick rule, the presets, the depth test,
the name-based node remap and the placement a name spells.
