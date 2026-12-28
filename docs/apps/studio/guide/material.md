# Material

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/material.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Say how a surface looks: its pictures, colours, shine and what moves on it. See it on a real model as you work. Your disc is never written to.

**To open it:** **File > New > New material**; a material in the **Library**.

## What is where

- **Graph**: Boxes joined by lines, for a material of your own. Each box is one step
- **Form**: The pictures, colours and numbers by name
- **Preview**: The material on a model, a ball or a flat sheet
- **Code**: What the game runs to draw a material from the disc

## Things people do first

1. **Start one**: Pick a starting point, such as metal, glass or water.
2. **Add a box**: Press `Shift+A` over the graph and search.
3. **Join two**: Drag from one dot to another. Dots that can join stay bright.
4. **See one step alone**: Right click a box and press **Show only this**.
5. **Change one from the disc**: Open it in **Form**, or press **Make it a graph**.

## What Cmd+S keeps

The material, in your package. For one from the disc, **Edits apply to** says who gets the change: one wall or thing, this map, or every map.

## What the game can't do

- A material holds at most 8 pictures.
- The game cannot draw a graph as it is. The preview is ick's own picture of it, so check in the game.

## What ick can't do yet

- Name every part of a material from the disc. The ones nobody knows are listed under **Not known**.
- Match everything when turning a disc material into a graph. It says what it can't.

## Read next

- [Picture](picture.md): paint what it uses
- [Model](model.md): put it on a part
- [Effect](effect.md): things that glow and burst
