---
title: UNSC materials and surface finish
faction: human
kind: material
summary: The paints, metals, plastics and wear states that make human gear read as industrial, in Halo 2 style.
see_also: [unsc-architecture, unsc-signage, unsc-weapons, unsc-vehicles, unsc-ships, unsc-lighting]
cards: []
sources:
  - {title: "The Halo Effect (shader pipeline with Shi Kai Wang)", author: "Martin McEachern, Computer Graphics World", date: "2005-01", url: "https://www.cgw.com/Publications/CGW/2005/Volume-28-Issue-1-Jan-2005-/The-Halo-Effect.aspx"}
  - {title: "Halo 2 and Halo 3 in-game assets", author: "Bungie", date: "2004-2007", url: ""}
---
# UNSC materials and surface finish

Human gear uses *ordinary materials in uncommon quantities*. The Bungie-era look is a small set of finishes, applied repeatedly; the CGW interview with Shi Kai Wang says the shaders were templates (opaque, transparent, illuminated) with normal maps and environment reflections, so a few clear material types do most of the work.

## The set

| Material | Where | Reads as |
|---|---|---|
| Painted steel | Hulls, vehicles, doors | Flat colour with slight sheen; paint chips show bare grey metal. |
| Bare steel and aluminium | Pipes, handrails, tools | Cool grey with brighter edge highlights. |
| Concrete and stucco | Buildings and floors | Matte, pale, stained. |
| Rubber and black plastic | Grips, cables, seals | Dark, slightly glossy. |
| Glass | Windows, visors, screens | Blue-green tint, bright reflections. |
| Canvas and fabric | Marine uniforms, tarps | Olive or khaki with a visible weave. |
| Safety paint | Hazard stripes, stencils | Yellow and black, white, red. |

## Surface behaviour

- Normal-mapped detail does bolts, seams and rivets; large forms stay simple.
- Specular is broad and low on paint, tight and bright on bare metal.
- Emissive is limited to lamps and screens.

## Look

**Original suggestions**, based on the games' finishes.

- **Palette**: olive drab #5B5F45, tan #A89B7A, gunmetal #3A3F44, steel #6B737A, bone white #D8D4C6, warning yellow #E0B31C, signal red #B3262B, hazard black #1A1B1D.
- **Gloss**: paint is satin (roughness about 0.5), bare metal about 0.3, rubber about 0.7.
- **Wear**: chipping at edges and corners, rust streaks below fasteners, soot near exhausts, handprints around hatches, faded stencils.
- **Layering**: base paint, then stencils, then dirt, then edge wear, in that order.
- **Avoid**: chrome, pure black, mirror gloss, neon trim and any iridescence, which belong to the [[covenant-overview|Covenant]] or [[forerunner-overview|Forerunner]] looks.

See [[unsc-signage]] for the markings placed on these finishes and [[unsc-architecture]] for where they are used.
