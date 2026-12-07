---
title: "Covenant materials"
faction: covenant
kind: material
summary: "Lacquered alloys, glossy ceramic-like shells and plasma-lit seams; plus the rougher, darker metals of Brute work."
see_also: [covenant-architecture, covenant-lighting, covenant-plasma-and-energy, covenant-weapons, covenant-vehicles, jiralhanae, forerunner-architecture]
cards: []
sources:
  - {title: "The Art of Halo: Creating a Virtual World", author: "Eric S. Trautmann (Bungie, Del Rey)", date: "2004-11-09", url: "https://www.goodreads.com/book/show/136183.The_Art_of_Halo"}
  - {title: "The Halo Effect", author: "Martin McEachern, Computer Graphics World", date: "2005-01", url: "https://www.cgw.com/Publications/CGW/2005/Volume-28-Issue-1-Jan-2005-/The-Halo-Effect.aspx"}
  - {title: "Halo 3 Lead 3D Artist interview", author: "Brad Gallaway (GameCritics) with Shi Kai Wang", date: "2007-06-28", url: "https://gamecritics.com/brad-gallaway/interview-with-halo-3-lead-3d-artist-shi-kai-wang/"}
---

# Covenant materials

Covenant things are made of a small set of materials that read instantly as "not human". Halo 2's art leaned on normal maps and a template shader system (opaque, transparent, illuminated, with environment reflections), and the Covenant look uses it: smooth, glossy surfaces with fine engraved detail held in the normal map rather than modelled geometry.

## The set

| Material | Where | Read |
|---|---|---|
| Lacquered alloy | Elite armour, ship hulls, weapons | Clean, mid-high gloss, tinted violet or blue; the signature surface |
| Pale pearl ceramic | Prophet thrones, shrines, ceremonial gear | Cream or silver-white, slightly translucent, soft specular |
| Dark iron | Brute weapons and armour, Brute ships | Rough, matte-to-satin, pitted, oxidised orange at edges |
| Organic fibre | Grunt gear, harnesses, Jackal wraps | Woven, dyed, low gloss |
| Plasma glass | Energy channels, weapon coils, canopies | Emissive core, glassy shell, bright rim |
| Forerunner stone-metal | Ancient shells reused by the Covenant | Cool grey, faintly metallic, geometric engraving (see [[forerunner-architecture]]) |

## Surface detail

Fine parallel grooves, long and tapered, running with the form. Round rivets and screws are not used; joins are shown as a thin dark gap or a lit seam. The detail frequency is low: a few big shapes, then very fine surface lines, with little in between. That mid-scale absence is what keeps the shapes clean.

## Wear and tint

Covenant kit is clean. Wear shows as scratches in the lacquer, edge scuffing and plasma scorch rather than dirt. Rank is expressed by tint, not weathering (see [[covenant-castes-and-ranks]]). Brute equipment alone is allowed to be crude: hammered, rusty, with visible weld lines.

## Light interaction

Gloss gives long, stretched highlights following the curves. Emissive seams bleed a soft glow onto neighbouring surfaces. Translucent parts (shield bubbles, canopies) use a fresnel rim, bright at the edge and clear at the centre (see [[covenant-plasma-and-energy]]).

## Look

- **Base colours:** violet alloy #5b4a86 (mid), #2d2147 (dark); silver #c9ccd6; pearl #e8e4f0; Brute iron #3b3532 with rust #a8502a; Grunt harness dull teal #3f6a6a or ochre #9b7a3c.
- **Gloss:** lacquered alloy roughness about 0.25; pearl 0.35; iron 0.7; fibre 0.9.
- **Metalness:** alloy 0.8; iron 0.6; ceramic 0.0; fibre 0.0.
- **Emissive:** plasma blue #4fb7ff, cyan #7fe0ff, magenta #d04cff, green #6bff9a for Elite tags and some energy; confined to narrow lines and cores.
- **Normal detail:** long parallel micro-grooves; avoid noise, grunge and photographic dirt.
- **Avoid:** brushed-steel human metals, diamond-plate, rubber, canvas, camo, olive paint, stencils.
