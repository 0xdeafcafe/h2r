# Mist: fog as a volume the light falls into

Status: Partial. The frame graph draws the mist of a map made here from its fog document.
Code: `crates/engine/native-render/src/mist.rs` (`Level`, `Volume`, `shine`, `Mists::apply`), `mist.wgsl` (`cs_shade`, `cs_light`, `cs_gather`, `fs_mist`), `frame_graph.rs` (`Walk::mist`); `crates/extensions/game-render/src/level_mist.rs`; `crates/extensions/level-mist/src/lib.rs` (`LevelMists`, `Shown`).
Switch: none.

Under Evolve a level's mist is a volume in front of the camera, lit by the
sun or moon, the level's lamps and the sky. Retail draws the game's own fog
and none of this, whatever is in force (`mist::drawn_with`).

```text
 sun's cascades ─▶ cs_shade ─▶ cs_light ─▶ cs_gather ─▶ fs_mist ─▶ the scene
                   sun share    light and    front to     at each pixel's
                   + history    thickness    back         depth
```

| Part | What |
|---|---|
| Cells | a grid over the view, 160 by 90 by 64 as sized for 2560 by 1440, or 107 by 60 by 48 with the Graphics row Clouds at Fast (`Mists::fast`). Depths follow `MIST_CURVE`: with a reach of 300 units the first cell is 0.25 deep and the last about 20 |
| A mist | `mist::Volume`: thickness `thick * plan * min(1, (ceiling - z) / soft)` between its floor and ceiling, over its ground where it carries one |
| Keeps others out | a mist with `keeps_out` thins the others where it lies and gives no light: clear air inside a room |
| Towards the light | `towards` is how much brighter a mist is looking to the sun, 0 the same all round, 0.9 at most |
| Patches | the clouds' shape volume thins a mist and never thickens it. The patches blow; the plan stands still |
| The clouds over it | a cell takes the clouds' shadow at its own place (`clouds_share`, [clouds.md](clouds.md#the-shadow)), so the gaps between them are rays in the mist |
| Shafts | a cell's share of the sun, jittered along the ray and blended with last frame's. Only this has a history, so a moving lamp leaves no trail |
| Its light | the hour's sun or moon and sky, as the clouds take them (`Light::noted`). On a level with a sky document whose clock stands, that sky's lamp and its light from above and below ([clouds.md](clouds.md#a-sky-of-the-levels-own)), so mist under a moon is as dim as the moon, unless it takes more of the light (`Body::takes`) or glows. The lamp's colour goes half way to white (`own_light::in_mist`): the mist's own colour has some of its sky's hue already |
| Colour | the curve of all that hangs in the air, `1 - e^(-0.9x)`, over the scene's display values. By day under a sky of the level's own the sun's and the sky's light on it takes the curve that sky is drawn by, so mist at noon is as pale as it was made ([weather.md](weather.md#how-bright-it-is)). Lamps, a mist's glow and lightning keep the first |
| Place in the frame | after the clouds and before the view's transparents, one set of cells for each game view |

## From the fog document

```text
 a map's own fog.toml ─┐
                       ├─► content Volumes::at(hour) ─► LevelMists::at ─► mist::set ─► the frame graph
 a package's .fog.toml ┘

 Studio's Fog tool ─► level_mist::Shown ─► LevelMists::shown ─► mist::set for one frame of the level's picture
                                                             └─► Mists::apply over the browser's
```

| Part | How |
|---|---|
| Which document | the map's own package's (`Package::fog`), else the one a package that is on has for the map (`level_mist::install_packaged`) |
| When | the document is read once a map load (`level_mist::ensure`); its mists are put in force again when the clock's hour or the level's light set changes (`level_mist::frame`). With no clock it is noon |
| Lamps | the level's baked lights (`ClusterSet::lights`), which shine all round |
| The plane of the same mist | a build writes the whole level's mist as a plane of fog too (`fog_doc::MIST_TAG`). While the volume stands in for it (`stands_in`) the planar layer draws nothing, and the screen's fog (`0x00025d50`) lays the sky tag's own air with the plane taken out of the view's fog block (`native_fog_quad_glue/air.rs`), from over the mist and from down in it alike. That air leaves the sky as it is. Under Retail both draw as ever. A map made here has no other plane. A disc map can have one of its own, and it goes too |
| A plan | keeps its memory while the document's is the same, so it goes to the GPU once |

The browser host hands its packages' documents over (`web-runtime/src/content.rs`,
`mount`). The native boot does not yet, so there a disc map draws no mist volume.
It holds the packages: in `crates/apps/boot/src/packages.rs`, `at_boot`,
after `install_packaged(&workspace::map_variants(&set.loaded))` and before
`set.loaded` is moved, under the `gpu` feature:

```rust
game::level_mist::install_packaged(set.loaded.iter().flat_map(|l| {
    let fogs = l.package.manifest.items.iter().filter(|i| i.kind == content::package::Kind::Fog);
    fogs.filter_map(move |i| l.files.get(i.source.as_deref()?))
}));
```

## The game's own lights

Muzzle flashes, blasts, the torch, headlights, plasma bolts and glowing things
light the mist as they light the level.

```text
 a game view is made ─► its drawn lights and its glow lights ─► level_mist::shine ─► mist::shine
                                                                  by frame and view       │
 the frame is drawn, maybe later and more than once ─► Mists::apply takes that view's ◄───┘
```

| Part | How |
|---|---|
| Which | the lights the view's ranking drew and the host's own (`FrameScene::lights_of`), and those the renderer makes (`native_glow_lights`). A level's lamp that is not baked is one of them, and is left out of the document's lamps so it does not count twice |
| Shape | a sphere, or a cone round a projected light's wider side. Its pattern does not show in the mist |
| Headlights | go as far as their beams do, and are brighter than their tags say by the root of what the beams are (`native_lights_glue::drawn_over_tag`): a beam is raised for a road it meets at a graze, and mist is lit the same from any side |
| How it falls | from 2.5 times its colour at the lamp, by the square of the distance outside a core of a fifth of its reach, to nothing at the reach, and by the mist it came through: `e^(-0.5 x thickness x distance)`, half of what a view through it loses (`lamp_left`, `LAMP_NEAR`, `LAMP_CORE`, `LAMP_LOST`). A beam is bright at its lamp and dies along its way |
| Ceiling | all the lamps at a place come to at most one and a half times a white light, `L / (1 + brightest / 1.5)`, with their hue kept (`lamps_held`, `LAMP_MOST`). Headlights at the eye do not white out a dark level |
| In dark mist | a mist's colour is how it looks in its level's light, dark under a moon. A lamp shows in it as in mist half as bright as white, at most five times its colour, and with half of the lamp's own colour (`LAMP_PALE`, `LAMP_GAIN`, `LAMP_WHITE`). The level's baked lamps do the same |
| Which sixteen | the ones that matter most at the eye, of the level's and the game's together (`Lamp::weight`) |
| Between two ticks | they stand where the frame had them, as the light they throw on walls does |

## Rules and limits

- At most 33 mists: the whole level's and 32 placed. The 16 lamps that matter
  most at the eye light them.
- `mist::set` is the whole process's. The game holds its level there.
  `LevelPicture::draw` puts an editor's there for one frame and takes it out
  again, behind a lock, so the two are not in one process. A picture that is no
  frame of the graph's calls `Mists::apply` (`level_picture::mist::MistLayer`).
- A plan is sent again only when its `Arc` changes.
- Glass and particles draw after the mist and are not dimmed by it.
- Mist past the volume's reach is not drawn.
- Lamps have no shadows in the mist, so a light behind a wall shines in the mist
  before it.
- The air by distance is the sky tag's two ramps and is not lit here.

## Related

[clouds.md](clouds.md), [the research](../notes/2026-12-07-research-volumetric-lighting.md).
