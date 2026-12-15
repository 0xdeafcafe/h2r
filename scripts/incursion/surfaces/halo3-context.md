# Halo 3 architectural evidence

The linked map pages identify each file and its setting. They supply context for the estimates in [normalize.jq](normalize.jq). The shader names come from Studio surveys. No reference establishes the faction of an individual shader or the area it covers.

A context match requires the surveyed map and the shader's own level folder to agree. The table names eligible structures. Except for the exact families listed below, the shader basename must include both a finish token (such as metal, panel or concrete) and a building component (such as wall, rail or catwalk). The normalizer excludes overlays, terrain, lights, machinery and props from these inferences. A folder called `metals` by itself supplies no finish evidence. Explicit faction tokens can identify borrowed architectural finishes. Unresolved rows contribute no training mass.

These rules describe what a survey can establish. An entry here does not imply that a map was converted, measured or had an eligible material. Check the [per-mode coverage and support reports](README.md#fit-six-separate-game-and-mode-profiles) for those results.

## Multiplayer

| File | Map and setting evidence | Eligible context |
|---|---|---|
| `armory` | [Rat’s Nest](https://www.halopedia.org/Rat%27s_Nest), a UNSC base at Crow’s Nest | Human concrete and metal structures |
| `bunkerworld` | [Standoff](https://www.halopedia.org/Standoff), the Kupiga Simu military site | Human bunkers, gates, silos and supports |
| `chill` | [Narrows](https://www.halopedia.org/Narrows), a Forerunner crossing on the Ark | Forerunner bridge and structural finishes |
| `chillout` | [Cold Storage](https://www.halopedia.org/Cold_Storage), a contaminated containment facility | Forerunner balcony, dark metal, panel and trim families only. Exclude Flood growth and glass |
| `construct` | [Construct](https://www.halopedia.org/Construct), part of the Cartographer complex | Forerunner structures |
| `cyberdyne` | [The Pit](https://www.halopedia.org/The_Pit), UNSC training grounds | Human facility surfaces |
| `deadlock` | [High Ground](https://www.halopedia.org/High_Ground), a coastal military installation | Human bunker and fortification surfaces |
| `descent` | [Assembly](https://www.halopedia.org/Assembly), a manufacturing platform in High Charity | Covenant blue and purple F/G panels only. Leave ambiguous battery and `d_for` families unresolved |
| `docks` | [Longshore](https://www.halopedia.org/Longshore), Mombasa’s waterfront industrial plant | Human quay, factory structures, grating and modular panels |
| `fortress` | [Citadel](https://www.halopedia.org/Citadel), a section of the tower seen in Epitaph | Forerunner halls and platforms |
| `ghosttown` | [Ghost Town](https://www.halopedia.org/Ghost_Town), an abandoned water treatment plant | Human industrial structures |
| `guardian` | [Guardian](https://www.halopedia.org/Guardian_%28map%29), structures above jungle on the Ark | Exact Forerunner metal and panel families only |
| `isolation` | [Isolation](https://www.halopedia.org/Isolation), a containment site with exposed Flood biomass | Forerunner structures only |
| `lockout` | [Blackout](https://www.halopedia.org/Blackout), a UNSC polar weather facility | Human walkways and platform components. Halo 2’s Lockout has a different setting |
| `midship` | [Heretic](https://www.halopedia.org/Heretic), inside the cruiser Pious Inquisitor | Covenant structural finishes and the local blue and purple `midship_panel_f` and `midship_panel_g` variants |
| `riverworld` | [Valhalla](https://www.halopedia.org/Valhalla), a valley containing Forerunner beacons | Only base, beacon and tower structures |
| `salvation` | [Epitaph](https://www.halopedia.org/Epitaph), a tower above an arid expanse | Forerunner structures |
| `sandbox` | [Sandbox](https://www.halopedia.org/Sandbox), ancient built forms among dunes | Forerunner structural surfaces only |
| `shrine` | [Sandtrap](https://www.halopedia.org/Sandtrap), ruins surrounded by dunes on the Ark | Forerunner structural surfaces only |
| `sidewinder` | [Avalanche](https://www.halopedia.org/Avalanche), an installation amid ice | Forerunner structures only |
| `snowbound` | [Snowbound](https://www.halopedia.org/Snowbound), Covenant construction above a Forerunner site | Explicit faction tokens only |
| `spacecamp` | [Orbital](https://www.halopedia.org/Orbital), the Quito space elevator terminus | Human station structures |
| `warehouse` | [Foundry](https://www.halopedia.org/Foundry), a Traxus storage facility | Human warehouse structures |
| `zanzibar` | [Last Resort](https://www.halopedia.org/Last_Resort), Zanzibar’s municipal power infrastructure | Human turbine buildings and walkways |

## Campaign

| File | Level and setting evidence | Eligible context |
|---|---|---|
| `010_jungle` | [Sierra 117](https://www.halopedia.org/Sierra_117), an East African river and hydroelectric dam | Human concrete walls, the local concrete spillway and its side, and the metal floodgate |
| `020_base` | [Crow’s Nest](https://www.halopedia.org/Crow%27s_Nest), a subterranean UNSC facility | Human base structures and local drain and grate fittings |
| `030_outskirts` | [Tsavo Highway](https://www.halopedia.org/Tsavo_Highway), Kenya | Human highway, bridge, tunnel and overpass structures plus the local base floor, cavern floor plate and tether girder |
| `040_voi` | [The Storm](https://www.halopedia.org/The_Storm), industrial Voi beside the exposed portal | Named human factory and warehouse structures, factory cladding and Voi industrial grating |
| `050_floodvoi` | [Floodgate](https://www.halopedia.org/Floodgate), a crashed Covenant cruiser at a Traxus facility | Named human industrial structures and three local Covenant panel variants. Leave infection and loose debris unresolved |
| `070_waste` | [The Ark](https://www.halopedia.org/The_Ark_%28level%29), a Forerunner facility and wall near the Cartographer | Exact local wall, column, walkway, panel and metal families only |
| `100_citadel` | [The Covenant](https://www.halopedia.org/The_Covenant_%28level%29), the Ark’s Citadel and shield towers | Local Forerunner tower, hall, lift and activation-room components |
| `110_hc` | [Cortana](https://www.halopedia.org/Cortana_%28level%29), High Charity under Flood control | Local Covenant F/G blue and purple panels and H blue panel. No inference from infection, machinery or untyped floors |
| `120_halo` | [Halo](https://www.halopedia.org/Halo_%28Halo_3_level%29), the unfinished ring and its Control Room ziggurat | Forerunner control-room structures and exact local beam and panel finishes |

## Special cases

On [Cortana](https://www.halopedia.org/Cortana_%28level%29), only the `metals/fs_panel_` blue and purple F/G finishes and blue H finish receive a local Covenant estimate. The F/G pairs correspond to Assembly and Heretic’s named panel families. Floodgate also has damaged counterparts for F and G purple and H blue. The light-purple variants remain unresolved because the classifier interprets `light` as illumination. All five accepted panels have ambiguous cover. Borrowing one of these paths in another mission confers no context label.

[Floodgate’s production notes](https://www.halopedia.org/Floodgate#Production_notes) trace the crashed ship and Cortana to the same Flood Ship geometry, citing Dan Miller and Vic DeLeon. This shared origin makes the missions related for evaluation. It does not establish that the released maps contain identical triangles. Floodgate uses intact `110_hc/shaders/metals/fs_panel_` finishes alongside local `fs_panel_f_purple_burned`, `fs_panel_g_purple_burnt` and `fs_panel_h_blue_burned`. Only these local damaged counterparts receive a Covenant context label. The three panels have no setting hint. `cov_blown_open_metal` keeps its explicit Covenant metal attribution and original name. [The classifier](train.go) treats “blown open” as damage and leaves its setting ambiguous.

The [Crow’s Nest base](https://www.halopedia.org/Crow%27s_Nest_%28location%29) supports the local `hb_drain_metal_2`, `hb_metal_grate_01` and `hb_metal_grate_trim_01` fittings. The bare `grate_a`, equipment and generic painted metal stay unresolved. [The Storm](https://www.halopedia.org/The_Storm) traverses the factory and its warehouse. Within Voi’s `metals/` folder the exact `voi_industrial_grating` and `metal_factory_outerpanel_` variants A–G and I include the E/G crud-corner and I no-stripe finishes. The trainer reads the separate `metal` token. The compound `outerpanel` neither sets the panel role nor supplies outdoor evidence.

[The Covenant](https://www.halopedia.org/The_Covenant_%28level%29) uses lifts in the tower and Citadel and reaches the Ark’s activation console. The local `panel_elevator`, `panel_floor_ele` and its corner variant, `panel_wall_control_floor_2` and the activation column, wall and floor panels indicate fixed architecture. The generator, generic tiles and mast variants stay unresolved. These fittings and the base and Voi families above give no direct open or covered evidence.

[Tsavo Highway](https://www.halopedia.org/Tsavo_Highway) begins in an underground vehicle bay, follows a tunnel through caves and passes the fallen New Mombasa orbital elevator. The local `hb_concrete_floor_smooth_out`, `out_metal_floorplate_cavern` and `out_tether_dark_girder_metal` identify finishes for those structures. Only `cavern` gives direct setting evidence. The `out` prefix occurs on both surface and underground shaders. Borrowed `020_base` paths, generic floor panels and untyped girder names stay unresolved. On [Sierra 117](https://www.halopedia.org/Sierra_117), occupation of the dam does not identify its builders. The human estimate is limited to the civil structures in the table. The explicitly named Forerunner hatch panels retain their own attribution.

Exact Cold Storage names cover `chillout_balcony_panel`, `chillout_metal_dark`, the generic dark, gradient, simple, thin and dark tech panels, and the A, B, shared dark and wall trims. Light colour variants are omitted because the finish classifier treats the word “light” as illumination. Assembly's four `d_panel_f` and `d_panel_g` colour variants are local architectural estimates. Longshore's industrial grating, modular and roll-up panel families and Rat’s Nest's vertical concrete have explicit matches in their own folders. Guardian and The Ark have [separate exact lists](README.md#fit-separate-games).

On `120_halo`, the [Control Room approach](https://www.halopedia.org/Halo_%28Halo_3_level%29#Transcript) identifies the pyramid. Its local `ziggaraut_base_metal`, `ziggaraut_base_metal_ext` and `ziggaraut_panel` name the structure and finish together. The two mission-specific `metalbeams` names count as metal. The local `halo_panel_trim`, `120_panel_deco_trim` and `russel/120_panel_` variants `elevatorb`, `trim`, `trim_blue` and `wall_horizontal` are architectural estimates. The location reference establishes the setting only. Generator, tapestry, generic flat metal, snow trim and untyped structures stay unresolved. Only `ext` in this list directly indicates an open setting.

Cross-map validation still shares visual themes and can share explicitly attributed shaders. Sparse context hints can make both settings depend on the same material rows. Check `direct_context_groups` alongside held-out error.
