# Model

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/model.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Change one thing of the game: its parts, its looks, what damage does to it, its shape and what it bumps into. Bring in a model of your own. Your disc is never written to.

**To open it:** a model, vehicle, weapon or character in the **Library**; `Cmd+K` and type its name.

## What is where

- **The picture**: The thing itself, with the picked part outlined
- **Looks**: Which version of each part is worn, and what is fitted
- **Damage**: How much each part holds, and what happens as it wears down
- **Shape**: The points, edges and faces of its parts
- **Wrap**: How its picture lies on it
- **Bumps**: What other things and shots hit, and how much it weighs
- **Model**: At the left: parts, points, materials and bones
- **Properties**: What is picked

## Things people do first

1. **Make a look**: Press **New from this**, type a name and press `Enter`.
2. **Change a part**: Press a cell and pick a version. Pick **None** to leave it off.
3. **Set damage**: Press `2` and pick a part.
4. **Hide a part**: Pick it and press `H`.
5. **Lay the picture on it**: **Wrap** shows the model beside its flat picture. Pick a piece on either and move, turn or straighten it.
6. **Make it heavier**: In **Bumps**, change its weight and where it balances. **Make from the shape** makes what shots and people hit again.
7. **Bring one in**: Make a thing of your own, press **Bring in a model** and choose a `.glb`, `.gltf` or `.obj` file.

## What Cmd+S keeps

The looks, damage, shape and bumps you changed, in your package.

## What the game can't do

- One of the level's own things cannot be given a copy of its own model. A change reaches everything that shares it.
- There is only room for so many looks. The buttons turn off and say why.

## What ick can't do yet

- Make a model from words.

## Read next

- [New asset](asset.md): make one of your own, step by step
- [Rig and animation](rig.md): its bones and clips
- [Material](material.md): what it is made of
- [Picture](picture.md): paint it
