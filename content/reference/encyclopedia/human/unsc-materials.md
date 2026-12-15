---
title: UNSC materials and surface finish
faction: human
kind: material
summary: "Choose surfaces by what the site can supply, what crews can replace and where people touch them."
see_also: [unsc-architecture, unsc-signage, unsc-weapons, unsc-vehicles, unsc-ships, unsc-lighting, human-expeditions]
cards: []
sources:
  - {title: "Halo Editing Kit, General Level Design Information", author: "Halo Editing Kit", date: "", url: "https://nikon.bungie.org/misc/hek_tutorial/references/general/general_ld_info.html"}
  - {title: "The Halo Effect (shader pipeline with Shi Kai Wang)", author: "Martin McEachern, Computer Graphics World", date: "2005-01", url: "https://www.cgw.com/Publications/CGW/2005/Volume-28-Issue-1-Jan-2005-/The-Halo-Effect.aspx"}
  - {title: "Halo 2 and Halo 3 in-game assets", author: "Bungie", date: "2004-2007", url: ""}
  - {title: "The Art of Halo, mobile 90", author: "Eric S. Trautmann", date: "2004", url: "https://online.anyflip.com/fdzxs/esbz/files/mobile/90.webp"}
  - {title: "The Art of Halo, mobile 104", author: "Eric S. Trautmann", date: "2004", url: "https://online.anyflip.com/fdzxs/esbz/files/mobile/104.webp"}
  - {title: "The Art of Halo, mobile 107", author: "Eric S. Trautmann", date: "2004", url: "https://online.anyflip.com/fdzxs/esbz/files/mobile/107.webp"}
  - {title: "The Art of Halo, mobile 108", author: "Eric S. Trautmann", date: "2004", url: "https://online.anyflip.com/fdzxs/esbz/files/mobile/108.webp"}
  - {title: "The Art of Halo, mobile 135", author: "Eric S. Trautmann", date: "2004", url: "https://online.anyflip.com/fdzxs/esbz/files/mobile/135.webp"}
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

## What wears first

The Halo Editing Kit's multiplayer guidance pairs familiar near-future military equipment with olive greens, dark metals and browns. Use it for issued kit. The fabric, fastenings and field repairs below are Incursion choices. A civic building takes its finish from local construction and use.

In *The Art of Halo*, mobile 104 shows tan civic blocks and mobile 107 shows stained plaster. On [[earth-2552|Earth]], follow water down a wall from a leaking sill. Let years of queues polish one side of a stone step. A newly occupied hall still carries its old traffic pattern.

The green-grey ship passage on mobile 90 and the khaki plating and warning paint on mobile 108 belong to serviced spaces. Leave access around a removable cover. An older frame carries chips where the cover comes off. A replacement plate has unworn paint and a slightly different sheen.

For [[human-expeditions|ring expeditions]], mobile 135 gives a vehicle colour reference. Matte olive drab #5B5F45 on field canvas is an Incursion choice. A rolled tent travels through a narrow cut. A rigid wall needs transport and a place to set it down. Show opaque folds pulling towards reinforced ties and sky through the separate mesh roof. A patch follows a torn seam. Dust belongs on the hem that touched this ground.

## Surface behaviour

- Normal-mapped detail does bolts, seams and rivets; large forms stay simple.
- Specular is broad and low on paint, tight and bright on bare metal.
- Emissive is limited to lamps and screens.

## Look

- Let years of queues polish civic steps. Chip ship paint at removable covers.
- On a ring, pull olive canvas taut at ties. Show sky through shade mesh.
- Show old scuffs on case grips and fresh mud at the flap.
