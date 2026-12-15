# 2026-12-15 E10 tag payload evidence

Supports [Campaign Evolved tags](../tags.md).

## 2026-12-15 · E10 scenario and structure BSPs

Repository baseline `5e6a1d763a`. Source data came from
`Meteorite/Content/Paks/pakchunk510-Windows.{utoc,ucas}`. The asset names
came from `h2 evolved list`, and `h2 evolved extract` extracted the
scenario and eleven BSP payloads by `.ubulk` package name.

A scratch walker followed the
embedded section lengths, resolved fields and types through their indexed
tables, then verified that each child-chunk walk ended at the declared
boundary. The [external class registry](https://github.com/camden-smallwood/definitions/tree/main/haloce_evolved)
provided the expected class versions and inline struct sizes.

| Sample | Payload bytes | `tadb` offset | Root inline bytes |
|---|---:|---:|---:|
| E10 scenario | 3,933,076 | `0x1237d` | 1,780 |
| BSP 9 Lift Room | 10,950,353 | `0xa96f` | 776 |

For an offset spot check, extract the scenario and BSP 9 siblings and
run `xxd -s 0x1237d -l 64` and `xxd -s 0xa96f -l 64` on them,
respectively. Both contain a root `lbgt` with count one. The scenario
root's first `tsgt` follows its inline bytes at `0x12a91`.

The `structure bsps` chunk contains eleven 96-byte records followed by
eleven `tsgt` chunks. The first element's `tsgt` at `0x12f58`
contains four `frgt` chunks, two empty and two holding the BSP and its
lighting reference.

The scenario's `*rts` body is 37,361 bytes and BSP 9's is 21,191
bytes. Their `x+zs` headers start at `0x92ad` and `0x5383`
respectively. The first two offsets in the scenario's `x+zs` body
point to the first two scenario type names in `*rts`.

The scenario's 123 option-list rows span all 668 offsets. BSP 9's 53
rows span all 317 offsets. The first list in each resolves to six
scenario types and two BSP flag labels respectively.

Each scenario BSP reference matches one extracted BSP asset by the last
path component, ignoring ASCII case and the asset suffix. The reference
order is 4, 8, 6, 11, 1, 7, 2, 9, 3, 5, 10.

The scenario's type byte is zero, which selects the first enum member,
solo. All 32 player start
positions fall inside at least one of the eleven scenario BSP bounds
boxes. The scenario has 5 zone sets, 162 trigger volumes and 878 object
names. Its ten `adgt` chunks hold 343,849 bytes in total.

Each BSP has one cluster, thirteen seam identifiers and three empty
pageable resource chunks. The instance counts in BSP order 1 through 11
are 1,852, 83, 1,768, 92, 468, 106, 332, 938, 378, 128 and 84. Several
instance positions extend outside their BSP's root world bounds.

The decoder's install test uses the same container and the two external
class definitions. Run it from the repository with both paths set.

```sh
EVOLVED_PAKS=/path/to/Meteorite/Content/Paks EVOLVED_DEFINITIONS=/path/to/haloce_evolved CARGO_INCREMENTAL=0 scripts/agent-build cargo xtask test -p evolved-tags
```
