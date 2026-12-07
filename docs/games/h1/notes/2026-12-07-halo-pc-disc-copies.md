# Halo PC levels and the disc's copies: evidence

Evidence for [../asset-store.md](../asset-store.md), "What a Halo PC level reads".

## 2026-12-07: Gephyrophobia's grenades read stale main files

Commit: the branch's parent `00317089c5`.
Method: read only. The store at `/Volumes/Builds/scratch-h1import/data/tags`
(disc and Halo PC imported, converter `17.20.20644`): its `halo1/index` and
`halo1/levels/*.toml`, and the tag files beside each key. The source tags
were compared word for word between `disc/h1pc/gephyrophobia.map` and the
disc's `bloodgulch.map` (read from `disc/halo1.iso`).

| Finding | Value |
|---|---|
| Plasma and frag grenade `proj`, `jpt!` (explosion, shock wave, attached), detonation `effe` events and parts, 33 material responses | the same words on both maps; only `obje +0x28` (`mod2` on PC, `mode` on Xbox) and the explosion `effe` flags (`0x4` PC, `0x2` Xbox; not read by the converter) differ |
| `jpt!:halo1\weapons\plasma grenade\explosion` index lines | main file (`-`) from converters 1 to 19 (a10, a50, bloodgulch up to 17); converter 20 only as a10's and a50's variants `5982f2ddd49a` and `8d1cd4b05a67` |
| Blood Gulch and Sidewinder entries | name `5982f2ddd49a` (reused from a10, no line of their own) |
| Gephyrophobia and Danger Canyon entries | name nothing: the main file |
| main `explosion.jpt!` header | format byte `0x00` (Halo 2's) and a `0xc8`-byte root; the variant `0x01` (Halo 1's) and `0xe8` |
| frag grenade `explosion.jpt!` | the same: the main file has no Halo 1 marker, Blood Gulch reads `1990a30a0abb` |
| keys Gephyrophobia reads from the main file where all 13 disc multiplayer levels name one variant | 1261 (bitmaps, grenade damage and lights, the cyborg's) |

The old `Store::disc_copy` took the latest index line of a disc level of the
same kind; Blood Gulch's latest line for the key was converter 17's main
file, so Gephyrophobia read it.

Reproduce: `python3` over the two files, comparing each key a Halo PC entry
names against the variants the disc multiplayer entries name.
