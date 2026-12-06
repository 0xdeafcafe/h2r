# Halo 1: not adopted

Evidence for the design pages under [docs/tools/h1](../README.md). Experiments and
designs that were built and removed, one row each, so that the next lane
does not build them again.

| What it was | Why it went | Removed by |
|---|---|---|
| The health meter as a copy of the shield meter's own bitmap raised 10 pixels (`h1objects::health_hud`, converter v33) | A second shield bar over the first, hiding the shield emblem; the sword-battery strip above the shield bar replaced it ([health.md](../../../extensions/h1-runtime/health.md), "The health meter in the HUD") | `db72d0610` (converter v37) |
| A `phmo` built from a scenery object's Halo 1 collision (`h1objects`, converter versions 85 to 91) | The engine never gives scenery a Havok body (`0x001c35f0` returns unless the object type is in mask `0x1883`), so the built `phmo` was inert and the boulders were walked through ([rebuild.md](../objects/rebuild.md), "Scenery from definitions"; [notes/rebuild.md](rebuild.md)); each placement's collision is merged into the level's instead (`h1convert::scenery_collision`) | `31156269f` |
| One copy of each scenery piece's tree shared by every level leaf it reaches (`h1convert::scenery_collision`, `f1fb8b182`) | The level's collision BSP became a graph; Halo 2's sphere walk (`0x001ddea0`) walks it once per path, and Halo PC's wooded levels (Danger Canyon, Timberland, Ice Fields, Death Island) spent the game thread's transfer budget in the volume query ([multiplayer.md](multiplayer.md), "2026-12-06"); each level leaf gets a copy cut to its cell instead | level converter 10 |
