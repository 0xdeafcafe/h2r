# Level survey evidence

Evidence for [containers.md](../containers.md) and the conversion sizing.
Nothing here states what the code does; the design page does.

## 2026-12-15

Method: `h2 campaign-evolved list` over every container of the owner's install
(`/Volumes/Builds/setup-1-extracted/Meteorite/Content/Paks/`), the
`CAMPAIGN_EVOLVED_PAKS` test tier of `campaign-evolved-map` (every chunk of `pakchunk115`
and `pakchunk340` decompresses to its recorded size), and byte reads of
extracted packages. Reproduce: `h2 campaign-evolved list <Paks>` and `h2 campaign-evolved
list <Paks>/pakchunk115-Windows.utoc`; `CAMPAIGN_EVOLVED_PAKS=<Paks> cargo xtask
test -p campaign-evolved-map`.

### The containers

| Container | Files | Export chunks | Bulk chunks | Other | Uncompressed | Ucas |
|---|---|---|---|---|---|---|
| `global` | 0 | 0 | 0 | 1 | 3 MiB | 3 MiB |
| `pakchunk0-Windows` (shared pool) | 114,330 | 87,226 | 27,102 | 8,472 | 62.7 GiB | 38.4 GB |
| `115` | 750 | 709 | 40 | 18 | 1.3 GiB | 335 MB |
| `130` | 1,106 | 992 | 113 | 82 | 2.6 GiB | 1.1 GB |
| `150` | 1,277 | 1,205 | 71 | 53 | 3.8 GiB | 1.6 GB |
| `230` | 1,518 | 1,452 | 65 | 205 | 2.0 GiB | 874 MB |
| `240` | 3,730 | 3,627 | 102 | 164 | 7.9 GiB | 2.7 GB |
| `310` | 2,662 | 2,522 | 139 | 68 | 2.9 GiB | 1.3 GB |
| `320` | 903 | 825 | 77 | 14 | 1.7 GiB | 577 MB |
| `340` (C40 cinematic) | 2 | 2 | 0 | 1 | 57 KiB | 10 KB |
| `345` | 1,424 | 1,353 | 70 | 144 | 4.1 GiB | 1.5 GB |
| `420` | 1,095 | 999 | 95 | 42 | 3.2 GiB | 1.4 GB |
| `440` | 1,583 | 1,481 | 101 | 72 | 3.7 GiB | 1.6 GB |
| `510` | 238 | 200 | 37 | 16 | 948 MiB | 250 MB |
| `520` | 999 | 927 | 71 | 115 | 7.0 GiB | 2.5 GB |
| `530` | 474 | 405 | 68 | 6 | 1.0 GiB | 379 MB |

Level totals: 17,759 files, about 41 GiB uncompressed over the 13 level
containers, plus the cinematic's 2 files. The chunk-type byte of a
level's "other"
chunks: 1 container header, and UE's shader slots (type 8 once, type 9
sixteen times in `115`). The shared pool mounts at `../../../` (the
engine root); the level containers at `../../../Meteorite/Content/`;
the cinematic at its own `Levels/Halo1/Solo/C40/Cinematic/` folder.

### A level's tree (`115`, Halo CE's A15)

| Subtree | Files | What |
|---|---|---|
| `Levels/Halo1/Solo/A15/` | 719 | the UE world: 554 World Partition `.umap` tiles, `.uasset` objects, 40 `.ubulk` |
| `Tags/Levels/Halo1/Solo/A15/_Generated_/` | 30 | the Halo tags: `a15-scenario` (scnr, 17 KB + 2.7 MB bulk), six `BSP_*-scenario_structure_bsp` (sbsp, 1 to 23 MB bulk each: A, A soft ceiling export, B1, B2, C, Cryo, Spacefight), `*-scenario_structure_lighting_info` (stli), `A15-structure_seams` (stse), `BSP_A_soft_ceiling_export-structure_design` (sddt) |
| `ShaderArchive-Meteorite_Chunk115-...` | 1 | the level's compiled shaders |

### The tag namespace

The game's whole content namespace is Halo tags as UE assets: the
scenario package's import table names its references as
`/Game/Tags/<path>/<name>-<tag class>`, with the class suffixes of the
game's own tag registry (`biped`, `weapon`, `vehicle`, `crate`,
`scenery`, `device_machine`, `device_terminal`, `effect`,
`damage_effect`, `sound`, `sound_looping`, `character`, `cinematic`,
`squad_template`, `encounter_remix`, `ai_mission_dialogue`,
`game_performance_throttle`, `model`, `model_animation_graph`,
`collision_model`, `physics_model`, `skeleton_model`,
`text_value_pair_definition`, `chud_*`...).

The shared pool (`pakchunk0`) holds them centrally: 23,994 files under
`Tags/` (about 12,000 uasset/ubulk pairs), next to the UE assets they
reference (`Audio` 21,947, `Env` 21,152, `WwiseAudio` 18,758, `FX`
7,687, `Megascans` 2,682, `Characters` 2,632, `vehicles` 2,229). The
largest tag classes: `sound` 5,895, `effect` 884, `skeleton_model` 460,
`model` 451, `collision_model` 424, `physics_model` 421,
`text_value_pair_definition` 371, `squad_template` 343, `crate` 292,
`chud_animation_definition` 180, `damage_effect` 178,
`model_animation_graph` 176, `sound_looping` 163.

Audio also ships as Wwise `.wem` in the thirteen `pakchunk<N>.pak`
(310 to 370 MB each); the per-level `.pak` files are 339-byte stubs.

### What a package looks like inside

`a15-scenario.uasset` (extracted, 17,073 bytes) is a UE5 Zen package:
summary, name map, import table (the `/Game/Tags/...` paths above),
exports. The tag payload follows the game's own serialization
(`HaloSimulation_tag_release.dll`'s registry, dumped as the community's
`camden-smallwood/definitions` `haloce_evolved` tree); reading it is the
conversion lane's first task, not this reader's.
