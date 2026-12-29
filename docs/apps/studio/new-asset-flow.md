# New asset: a vehicle, weapon or skybox, one step at a time

Code: `crates/tools/asset-flow`, `crates/tools/mesh-recipe`,
`crates/tools/asset-compile` and `crates/apps/studio/src/app/asset_docs/`.
Tests: `asset-flow`, `mesh-recipe`, `asset-compile` and
`headless::walks::asset_join::new_asset_offline_box_car`.

File > New > Asset makes one document for the whole thing, and its tab leads
from the first drawing to trying it in a level. [New picture](new-asset.md)
makes a picture alone.

```mermaid
flowchart LR
  N[New: kind, name, start, package] --> C[Concept] --> M[Model] --> T[Materials] --> P[Physics and seats]
  P --> D[Damage] --> E[Effects] --> S[Sounds] --> Y[Try it]
```

| Part of the tab | Shows |
|---|---|
| Left | the steps, each with its state and its parts |
| Middle | the step's page: the pictures, the model, or the model with its marks |
| Right | what is wrong with the button that mends it, the step's own fields, and Next |

A skybox has Concept, Materials, Effects and Try it.

## The document

It is saved in the open package as `assets/<name>/asset.yaml`
(`asset_flow::doc::Asset`), with its pictures and models in folders beside it.
Every change is one undo step with a name (`asset_flow::History`), and a file a
change brings in is never written over, so Undo finds the one before.
Saving lists the document in the package with the files its tags are built from
(`Asset::inputs`). The concept's pictures stay in the folder and are not listed.

Home's Continue lists an asset with the other documents. Opening one shows the
first step that is missing.

## The steps

`asset_flow::steps` gives each step its state from the document and from what
was measured of the model:

| State | Means | In the tree |
|---|---|---|
| Done | it has what it needs | a green tick |
| Missing | the game does not take it without this | **Missing** in gold. **Pick one** where pictures wait to be picked from, **Stuck to body** for a wheel or a turret that is not a part of its own, **2 to fix** for a model that is there with something wrong |
| Can wait | the game takes it, and it is plainer for it | **Can wait** |
| Borrowed | one of the game's own does for it | **From** and its name |

The step that is open says nothing of itself until it is done: its parts under
it do. The foot counts the steps that are needed and those that can wait.

An asset that starts from one of the game's borrows that one's animations,
effects and sounds (`Asset::borrowed`), and each page names what lends them.

| Step | Ways |
|---|---|
| Concept | Words, up to six pictures to go by, four tries at once, More like this or a picture of your own. Draw it here opens the asset's canvas in Picture. Save it there and use it as the concept. Set the scale of the four-view model sheet from a line of known length |
| Model | Import a mesh file, Build here from pieces, or build a recipe from the concept and scaled sheet. The tools over the model pick a part, turn the model a quarter and take loose pieces apart. Move and Size open the parts as pieces, with the one that is picked. Show triangles, switch projection, and place the sheet beside the model or in its corner |
| Materials | what each is made of, a shader of the game, or a picture of your own |
| Physics and seats | Copy another vehicle's marks or guess them from the parts. Switch to See through to inspect the marks inside the body. Drag a mark to move it. Steers sets the angle for the steering wheels and Spring sets the travel of every wheel. The drive donor supplies the tyre material |
| Damage | Set health, choose which parts come off at 75, 50, 25 and 0 percent, or import a mesh for a state |
| Effects, Sounds | Assign a tag or import a local effect description or sound for an event. The page shows borrowed tags and any slot the compiler cannot use |
| Try it | Preview damage states, see what is left, put the vehicle in the level and open the drive or damage trial |

The model stands on the blue grid of the other previews
(`pose_backdrop_gpu::over_canvas`). Orthographic and Build here draw the ground
as lines, a square apart, because that grid is seen in perspective.

What is wrong comes first at the right, under **Fix these**: each with why it
matters and its buttons, and **Fix both** when more than one can be mended with
a press. **Good** lists only what was measured: it stands on the ground, it has
no holes, a picture lies on each part, it has few enough triangles, and each
wheel is a part of its own.

Lengths in the document are world units, with ahead +X, left +Y and up +Z. The
pages show metres (`UNITS_PER_METRE`).

In the dialog that starts one, each kind's card has
[the game's own picture](component-kit.md#the-games-own-pictures).

## Pictures made from game references

Making pictures runs through the image source in use
(`App::asset_pictures`, `App::asset_sheet`). A reference drawn from your disc is
sent only by a press of Make in the window; the same call through the agent API
is refused (`asset_maker::references::access`). A picture made from one carries
`made_from_halo_picture` beside it. A press of **AI from the concept** in
the Model page authorises using that generated concept and sheet for a
recipe.

The points of a [join](whole-levels.md#join) and its picture go the same way,
with Make in the Join window alone.

The agent API refuses the same upload with `ai.disc_upload`. Local YAML
recipes build without a provider.

## Agent API

Every action of the pages is a method ([list](agent-api/agent-api-media.md#new-asset-a-vehicle-weapon-or-skybox)).
`asset.new` with `kind` vehicle, weapon or skybox makes one; `asset.set` sets any field by
its path. `asset.pictures` and `asset.sheet` may cost money, so an assistant asks
the owner for them.

## Put it in the level

Put it in the level compiles the vehicle into the level draft. The first
placement uses the ground under the level camera's target. The API also
accepts a position in world units. Putting the same vehicle in again
rebuilds it at its existing placement, keeping its transform and palette
slot.

Undo and Redo on the level take the whole placement or replacement as one
step. Save on the level keeps its placement and compiled inputs in the
package.

The compiler makes vehicle tags. A weapon or skybox can be authored and
saved, and its Put button explains why it is off.
