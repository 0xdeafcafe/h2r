# Halo 1 objects: tests

The tests of the object conversion, from [objects.md](objects.md).

## Tests

```sh
cargo xtask test -p h1-objects                   # synthetic: templates, coll, tree install
H1_ISO=<halo1 iso> H2_DISC=disc/halo2.iso cargo xtask test --disc -p h1-objects
```

`H2_MAPS=` limits the Halo 2 maps, `H1_LEVELS=` the Halo 1 levels (default
a10 and b40). Disc tests live in `crates/games/h1-objects/tests/`.

| Test (file) | Checks |
|---|---|
| `retail_static_scenery_carries_bsp_physics` (`collision_disc.rs`) | the slot rule, each slot's code keying `0..surfaces` and its box holding the BSP, on every object of every H2 map; prints the `hlmt` region bytes seen |
| `campaign_collision_converts_and_answers_as_halo1` (`collision_disc.rs`) | every level `coll` converted with BSP physics, built, read back, validated; per BSP, 64 rays and 64 points through its box (a quarter wider) answer the same from the H2 tree as from H1's, and every surface within a centimetre of a ray's entry is a key the slot's code emits; a crate's level walk through its middle stops |
| `level_objects_select_collision_with_bsp_physics` (`collision_disc.rs`, `H1_LEVEL=`, default a10) | the level's objects through the converter on 05a: slots on scenery `coll`s, region 0 of every `hlmt` with a `coll` selects a collision region; prints the bytes the slots add |
| `bloodgulch_sandbox_converts_and_reads_back` (`disc.rs`) | the twelve proof-set tags (52 H2 tags) installed over donor slots in Coagulation, built and read back: every object decodes through `tags::object::Context::resolve_object` with its `hlmt` -> `mode` (all), `coll` (all with an H1 collision model), `jmad` and `phmo` (cyborg, warthog, ghost); every `coll` passes `Collision::validate`; all 136 reference word pairs name a tag of that group |
| `every_pctl_part_becomes_particle_systems` (`particles_disc.rs`) | 201 `pctl` parts become 402 systems, one per lasting state, on that state's `prt3`, at the part's location, with the type's count, the state's lifespan and size |
| `every_effect_particle_becomes_a_particle_system` | 42,266 effect particles whose `part` converts are systems of their event on the converted `prt3`: location, count (rate x 30 x event duration), H1's speed (`AXIS_SPEED` for a still particle that is not screen facing), cone, size, relative direction and offset, the life H1 shows it (`particle_life`), and a `pmov` carrying the `part`'s `pphy` at `H1PartPhysics::radius` at birth, its end radius in a third curve when the radius animation moves it (not yet run with the movement check) |
| `every_particle_converts` | 2,301 `part`s read back and write the same; blend stem, flag 0x200 for a `part` that dies at rest, bitmap as parameter and compiled bitmap, H1 sequences and converted effects |
| `retail_particle_shaders_compile_from_their_stems` | the compiled shader rule on 533 retail particles |
| `every_contrail_converts` | 191 `cont`s convert, read back with H1's spans at H2's offsets and the bitmap converted; every rebuilt projectile and vehicle whose attachments name a contrail (236) names the converted one |
