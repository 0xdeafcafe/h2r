# join-pieces

What goes between two things that stand in a level, with no UI and no network: what a rough area on each side is joined to, the frame laid from one to the other, the question a model is asked, its answer read and checked, and the solid, textured faces it makes.

## Where it sits

`tools` domain. Depends on `building-kit` for faces and materials and `mesh-edit` for vectors. It reads no file, starts no thread and sends nothing: the caller hands in the faces of both sides and asks the model itself. It builds for wasm32.

## Layout

- `src/area.rs`: `Skin`, one side's faces, and `Area`, the rough part of it a person drew over.
- `src/lip.rs`: `Lip`, what that area is joined to: an open edge, a rim, a wall or the ground.
- `src/open.rs`: the open edges and rims of a skin.
- `src/frame.rs`: `Frame`, laid from edge to edge.
- `src/materials.rs`: `Materials`, the names a model may use, and each one's texel scale.
- `src/ask.rs`: `Join`, the question and its data.
- `src/answer.rs`: `Answer`, its schema, and reading one.
- `src/solid.rs`: `Solid`, a closed convex piece, and cutting one.
- `src/build.rs`: `Made`, an answer as faces, with what is left at each end.
- `src/walk.rs`: whether a person can walk across.

## Tests

`cargo xtask test -p join-pieces`. All on invented faces and invented answers: no disc, no account.

## Docs

- [apps/studio/whole-levels.md](../../../docs/apps/studio/whole-levels.md)
