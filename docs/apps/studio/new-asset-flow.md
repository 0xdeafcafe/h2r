# New asset: a vehicle, weapon or skybox, one step at a time

Status: Built in the desktop window, except the two parts under [What is joined later](#what-is-joined-later). Code: `crates/tools/asset-flow` (the document, its steps, its marks), `crates/apps/studio/src/app/asset_docs.rs` and `app/asset_docs/`, `src/ui/screens/asset/`, `src/ui/new_asset_dialog.rs`, `src/api/asset_flow.rs`. Tests: `asset-flow`, `app::asset_docs::tests`, `api::tests::asset_flow_tests`.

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

| State | Means |
|---|---|
| Done | it has what it needs |
| Missing | the game does not take it without this |
| Can wait | the game takes it, and it is plainer for it |
| Borrowed | one of the game's own does for it |

An asset that starts from one of the game's borrows that one's animations,
effects and sounds (`Asset::borrowed`), and each page names what lends them.

| Step | Ways |
|---|---|
| Concept | words, up to six pictures to go by, four tries at once, More like this, or a picture of your own. Then the model sheet: left, front, top and back, with its real size set by dragging a line of known length |
| Model | Import a mesh file, Build here from pieces, or AI. The parts with what each is, triangles against the most there may be, the sheet over or beside the model |
| Materials | what each is made of, a shader of the game, or a picture of your own |
| Physics and seats | marks on the model: wheels, lift, seats and ways in, muzzle, exhaust, lamps. The first ones are guessed from the parts (`asset_flow::guess`); drag one to move it |
| Damage | its health, and which parts come off at 75, 50, 25 and 0 percent |
| Effects, Sounds | what sets each off, one of the game's for it, and what is borrowed |
| Try it | what is left, and Put it in the level |

Lengths in the document are world units, with ahead +X, left +Y and up +Z. The
pages show metres (`UNITS_PER_METRE`).

## Pictures of the game stay here

Making pictures runs through the image source in use
(`App::asset_pictures`, `App::asset_sheet`). A reference drawn from your disc is
sent only by a press of Make in the window; the same call through the agent API
is refused (`asset_maker::references::access`). A picture made from one carries
`made_from_halo_picture` beside it.

## Agent API

Every action of the pages is a method ([list](agent-api/agent-api-media.md#new-asset-a-vehicle-weapon-or-skybox)).
`asset.new` with `kind` vehicle, weapon or skybox makes one; `asset.set` sets any field by
its path. `asset.pictures` and `asset.sheet` may cost money, so an assistant asks
the owner for them.

## What is joined later

`app/asset_docs/joins.rs` is the one place that calls the AI model builder and
the compiler that turns the document into the game's tags. While either is not
in the build, its button is off and says so, and `asset.try` is refused with the
same words.
