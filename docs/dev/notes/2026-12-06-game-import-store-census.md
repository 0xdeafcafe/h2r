# Game import: what the Halo 1 store holds today

Evidence for [game-import.md](../game-import.md). Read on 2026-12-06 from a
store other sessions had imported into (`/Volumes/Builds/scratch-h1import/data`,
store root `tags/`), at commit `f08215f96c`. No import was run for this note,
and an import was writing the store while it was read, so each count is a
snapshot.

## Keys, files and variants

`<store>/halo1/index` has one line per (key, inputs hash, converter version)
(`h1store::Store::index_text`). "Live" keeps, per key, the lines of the
highest converter version.

| Count | Value |
|---|---|
| level entries (`halo1/levels/*.toml`) | 20 |
| index lines | 122,980 (16 MB) |
| keys | 9,961 |
| live files | 34,688 (3.5 a key) |
| keys with 1 live file | 3,864 |
| keys with 2 live files | 4,899 |
| keys with 13 or more live files | 744 |
| memo lines | 6,654 |
| variants a level entry names | bloodgulch 1,410; beavercreek 1,374; a30 2,894 |

Live files and variant files by group, the largest:

| Group | Live files | Of which variants |
|---|---|---|
| `effe` | 7,044 | 6,613 |
| `snd!` | 5,177 | 2,283 |
| `bitm` | 3,143 | 1,526 |
| `prt3` | 2,584 | 0 |
| `shad` | 1,713 | 1,003 |
| `hlmt` | 1,467 | 105 |
| `mode` | 591 | 243 |
| `bipd` | 178 | 178 |

```sh
cd <store>
awk -F'\t' '{k=$1"\t"$2; if($6+0>m[k]) m[k]=$6+0; L[NR]=$0}
  END{for(i=1;i<=NR;i++){split(L[i],f,"\t"); k=f[1]"\t"f[2];
      if(f[6]+0==m[k]){t++; n[k]++}}
      print "live",t,"keys",length(m); for(k in n) h[n[k]]++;
      for(x in h) print x" files: "h[x]" keys"}' halo1/index
```

## Built images

`<data>/store/images` held 69 images: 160 MB of `.img` (2.3 MB each on
average), about 0.12 MB of `.extents` each, and a 250-byte `.entry`. Raw
resources are in `<store>/raw` by hash and are shared. 32 of the 69 were
images of one pair, (`bloodgulch`, `halo1`), each under another store
revision.

## What was not found

No import log with per-map times is in the directory. Per-map times are the
ones in [the reconversion note](../../tools/h1/notes/2026-12-06-import-reconversion.md):
2.8 to 3.2 s for a multiplayer map whose keys are all stored, and about 4 s
more for its menu picture. A first import of the whole disc and a build on
load are not timed anywhere.
