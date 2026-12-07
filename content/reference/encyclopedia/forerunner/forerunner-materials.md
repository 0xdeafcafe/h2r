---
title: "Forerunner materials"
faction: forerunner
kind: material
summary: "Metal, stone and light-bearing glass: how Forerunner surfaces read."
see_also: [forerunner-architecture, forerunner-lighting, forerunner-glyphs, sentinels]
cards: []
sources:
  - {title: "Halo: Combat Evolved (Xbox)", author: "Bungie", date: "2001-11-15", url: ""}
  - {title: "Halo 2 (Xbox)", author: "Bungie", date: "2004-11-09", url: ""}
  - {title: "Halo 3 (Xbox 360), incl. in-game terminals", author: "Bungie", date: "2007-09-25", url: ""}
  - {title: "The Art of Halo: Creating a Virtual World", author: "Eric S. Trautmann", date: "2004-11-09", url: "https://www.goodreads.com/book/show/136183.The_Art_of_Halo"}
  - {title: "Making Halo 3 Shine", author: "Martin McEachern, Computer Graphics World", date: "2007-12", url: "https://www.cgw.com/Publications/CGW/2007/Volume-30-Issue-12-Dec-2007-/Making-Halo-3-Shine.aspx"}
---

# Forerunner materials

Forerunner surfaces are quiet. Where Covenant plating is glossy and violet, and human steel is scuffed and printed with labels, Forerunner material reads as one dense, uniformly toned substance with a few special exceptions.

## The base material

The structural surface is a pale silver-grey metal, sometimes with a faint blue or lavender cast, and in the later games with a warm gold-bronze variant. It has no seams the eye can find. When there is a joint it is a cut groove, not a weld. In the engine it works best as a mid-reflective surface with soft specular, a lightly blurred environment reflection, and a very fine, low-contrast normal map.

## Secondary surfaces

| Surface | Use | Feel |
|---|---|---|
| Grey stone | Terraces, plinths, ruins | Matte, pitted, slightly warm |
| Gold inlay | Borders, arches, door frames | Satin, never mirror |
| Dark glass | Panels, monitor lenses | Deep, glossy, nearly black |
| Light panels | Strips, glyphs, emitters | Emissive, cool-toned |
| Grown stone and soil | Gardens, vaults (see [[forerunner-terrain]]) | Rough, greenish |

## How the surface carries light

Forerunner materials are designed to be lit from below and from within. Grooves hold light; slabs catch it on their chamfers. Under direct sunlight (the Ark) the same material turns warm and chalky; in a ring interior it turns blue-grey. This is a big part of why the sites feel like one culture across very different places. See [[forerunner-lighting]].

## Texture notes

- Resolution: broad tiles with a very fine grain; a coarser macro variation breaks up repetition across large planes.
- Normal detail: shallow. Deep relief belongs in the geometry, not the map.
- Specular: low contrast, with fresnel lift at grazing angles; this is the cue that reads as ancient metal.
- Emissive: only for the light elements, never whole panels.

## Look

- Base metal: #8E96A3 (mid), #5C6573 (shadow), #C9CED6 (highlight). Roughness about 0.45-0.6.
- Warm variant: #A99A7C, #756A55, #D6C7A0. Use it for the Ark and for accents on the second ring.
- Gold inlay: #D9A441, roughness about 0.35.
- Dark glass: #12161C with strong fresnel.
- Light emission: #52D6F4 (cyan), #FFB84D (sentinel amber, see [[sentinels]]).
- Wear: dust is lighter and warmer than the base; stains are cooler and darker. Add drips beneath openings, not random noise.
- Avoid: chrome, rust, bolt heads, scratches in a military pattern, any lettering other than glyphs.
