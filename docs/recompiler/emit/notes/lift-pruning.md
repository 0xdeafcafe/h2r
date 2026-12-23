# Lift pruning measurements

Measurements for [leaving replaced guest code out of the lift](../lift-pruning.md).

## 2026-12-20 · 92d1864029

The retail Xbox executable on macOS, with boot's default features and
the window, playback and host plans. The image walk found 18,647 bodies
and matched 1,422 replacement entries. It omitted **4,145 bodies**
covering **1,207,188 guest code bytes**. Generated object size and build
time require separate measurements.

Window and Theater each replaced 1,361 entries through the hook plan.
The host shared 1,347 of those. The other 14 covered transparent draw
ordering, object record assembly and loading screens. The image walk
also included host audio replacements and filtered out unmatched entries.

| First reason the boot walk retained a body | Bodies |
|---|---:|
| Control transfer from a kept body | 7,465 |
| Root found by the analyser | 4,511 |
| Explicit root, including Rust calls and resumes | 1,331 |
| Address in code | 961 |
| Stored pointer | 234 |
| Total kept | 14,502 |

The walk cut XOnline, Bink and XNet. It kept WMA, D3D8, DirectSound
and XPP, with 16, 5, 9 and 8 inbound entries respectively.

### Standalone report

The same lists supplied to `h2 analyze` gave 5,252 omitted functions
and 1,599,863 guest code bytes. This report lacked the boot plan's
guest calls, resume sites and image-specific gap audit. Its extra
1,107 omissions need the full boot check before any change to the lift.

Of 1,423 listed candidates, the standalone report dropped 1,419 bodies.
Three bodies remained reachable by an address inside the function.
The fourth candidate, `CDirectSoundStream_AddRef` at `0x0037ab40`,
resolved to an interior address owned by `0x0037b184`.

| Replacement | Address held | Held by | Root on the reported path |
|---|---|---|---|
| `VEHICLE_UPDATE` | `0x000f0078` | `0x00402451` | stored `0x003f5240` |
| `UNIT_ANIM_SLOT_REQUEST` | `0x00110100` | `0x002d680c` | stored `0x002d2f2a` |
| `HS_NEW_MAP` | `0x00209140` | `0x0003a5c0` | gap scan `0x00036dee` |

### Reproduce

Use the retail `default.xbe` in `H2_XBE` with checkout content present,
including Git LFS files. The boot tests print the keep reasons and each profile's replacements. The
two exported lists feed the standalone report. Add the four `--why`
arguments for the paths above.

```sh
export H2_REPLACED_OUT="$TMPDIR/replaced.txt" H2_DECLARED_OUT="$TMPDIR/declared.txt"
NEXTEST_SUCCESS_OUTPUT=final scripts/agent-build cargo xtask test --disc -p boot -E 'test(the_replacing_features_are_replaced_in_every_profile) | test(the_retail_image_leaves_out_most_of_what_rust_replaces) | test(the_replaced_list_is_written_for_the_prune_report) | test(the_declared_list_is_written_for_the_prune_report)'
h2 analyze "$H2_XBE" --prune-report --replaced "$H2_REPLACED_OUT" --libraries --declared "$H2_DECLARED_OUT"
h2 analyze "$H2_XBE" --prune-report --replaced "$H2_REPLACED_OUT" --libraries --declared "$H2_DECLARED_OUT" --why 0x000efde0 --why 0x0010ff40 --why 0x002090a0 --why 0x0037ab40
```
