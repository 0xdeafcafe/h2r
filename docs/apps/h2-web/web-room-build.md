# Rebuilding the site's Xbox room

Status: Built.
Code: `web/scripts/halo2/room-build.mjs` (the one command), `room.py`, `room_kit.py`, `room_art.py`, `room_cover.py`, `room_look.py`, `room-pack.mjs`, `xbox_placeholder.py`, `xbox_import.py`, `room-shots.mjs`. Tests: none; the stills are its check.
Switch: none.

How the room in [web-room.md](web-room.md) is modelled, baked, packed and
photographed in Blender, and how a rebuild keeps the owner's pictures.

## The one command

Blender 4.5 and bun. One command runs every step below, in order, with the
intermediates in `DIR` (the system's temporary folder if not given):

```sh
cd web && bun run room -- --dir DIR
```

`room-build.mjs` finds Blender at `--blender`, `$BLENDER` or
`/Applications/Blender.app`. It builds the console's stand-in unless
`--xbox FILE.glb` names a model, leaves `public/halo2/room/xbox.glb` as it is,
and skips the stills, saying so, if `room-shots.mjs` cannot run.
`--no-stills` skips them, `--samples` sets the bake's samples, and
`--cover PICTURE` is `bun run room:cover`. `--xbox` takes a model as
`xbox_import.py` or `xbox_placeholder.py` writes it: Blender cannot read the
packed `public/halo2/room/xbox.glb` (meshopt and KTX2).

Without `--cover` or `--poster`, the build bakes the committed
`public/halo2/room/cover.webp` and `public/halo2/room/poster.webp`, copied into `DIR`
first, and after the pack writes those two files back byte for byte, so a
rebuild keeps the owner's pictures and never re-encodes them. Only when a
file is missing does the drawn cover or poster stand in. A new `--poster`
picture is baked but not kept: put it at `public/halo2/room/poster.webp` so the
next rebuild has it.

The steps by hand. The intermediates are large; keep `DIR` outside the
repository.

```sh
blender -b --python web/scripts/halo2/xbox_placeholder.py -- --out DIR
blender -b --python web/scripts/halo2/room.py -- --out DIR --xbox DIR/xbox.glb --bake --samples 96
bun web/scripts/halo2/room-pack.mjs --room DIR --xbox DIR/xbox.glb
blender -b --python web/scripts/halo2/room.py -- --out DIR --xbox DIR/xbox.glb \
    --stills --screen-nodisc picture-nodisc.png --screen-disc picture-disc.png
```

- One `--bake` run bakes every atlas, the wall art's with them, and exports
  the click targets. The UV packing differs between runs, so the layers and
  the mesh of one run go together.
- `--look title,menu` writes quick frames for tuning the lights.
- The stills' screen pictures come from the page: `room-shots.mjs` writes
  `picture-<phase>.png`.
- `room.py` takes no picture by default: without `--cover` and `--poster`
  it bakes `room_cover.py`'s drawn cover and its own poster, and the pack
  copies the bake's `cover.webp` beside the room. Run by hand, give the
  same `--cover` and `--poster` to both `room.py` runs.
- A bake at 96 samples and its pack take four to seven minutes on an
  M-series Mac, and the four stills about three more.
- The stills go to `docs/images/web-room/`, the pack to `web/public/halo2/room/`.
  `.gitattributes` keeps both in Git LFS.

## Related

- [web-room.md](web-room.md): the room the rebuild makes
