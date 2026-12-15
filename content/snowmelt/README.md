# Snowmelt

A four-on-four alpine arena. The high bridge, midstream disc and lakeside ford connect the two cisterns. The cleft above the falls marks the high route from either side. The ring marks the lake from the wash.

## Studio source

`Snowmelt.obj` uses Z up and Halo world units (3.048 m). Keep the MTL and PNGs beside it. The foliage cards and team bands refer to four Coagulation shaders by name. Studio resolves them and the sky from the local disc. The water and terrain shadows are static. The exclamation mark on a material excludes it from collision, and the percent sign makes it two-sided.

`studio.jsonl` lists the Studio API calls in order for a **new** map. Resolve the first call's `file` relative to this folder as an absolute path. Check that the import opened a new Snowmelt package before applying the placement calls. Stop on any refusal. The template supplies team ownership and game types. Each side has four starts inside and four alternates outside. The vehicle slot is removed for infantry play.

To update just the geometry on a saved Snowmelt, use `structure.import` with `map` set to `snowmelt`, `placements` set to `keep` and the same file, up axis, scale, texture limit and bake setting. Leave out the new-map parameters and placement calls.
