# Effect

<!-- Written by `cargo xtask studio-docs` from `crates/apps/studio/assets/guide/effect.md`. Do not edit it here. -->

[ick](../README.md) · [Every feature](../README.md#every-feature)

Change what bursts, sparks, smokes and flashes: particles, decals, flares and lights over time. A decal is a mark left on a surface. Your disc is never written to.

**To open it:** an effect in the **Library**; `Cmd+K` and type its name.

## What is where

- **The picture**: The effect playing
- **Timeline**: A bar for each part, showing when it starts and how long it lasts
- **Fired from**: A thing of the level for it to come out of, or nothing
- **Show**: Marks over the picture that help you see it
- **Behind it**: A dark or light background
- **Form**: Every setting by name
- **The right pane**: What is picked: how many, how long, size and colour

## Things people do first

1. **Play it**: Press `Space`. `Home` goes back to the start.
2. **Move a part**: Drag its bar. Drag its end to make it last longer.
3. **Add something**: Drag a particle, light or sound from the **Library** onto the timeline.
4. **Shape a value**: Click it to open its curve, and press `K` to add a point.
5. **Try one part alone**: Right click its bar and press **Play only this**.

## What Cmd+S keeps

The effect and what you changed in it, in your package.

## What the game can't do

- It plays the stages of an effect one after another, not all at once.

## What ick can't do yet

- Show where particles go exactly as the game will. The game cannot be asked to play an effect for the picture.
- Light the particles with the level's lights.
- Draw more than 4,000 particles at once in the picture.

## Read next

- [Material](material.md): what a particle looks like
- [Sound](sound.md): the noise it makes
- [Playing and trying](playing.md): see it in the game
