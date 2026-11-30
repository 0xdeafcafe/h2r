# `h2 port plumb`

Status: Built. The rules and the registration rows are tested on inline sources and a synthetic graph; the tool has not run over a real cluster (see "Not verified").
Code: `crates/apps/cli/src/port/` (`rewrite.rs` the rules, `layout.rs` the `layout!` reader, `mod.rs` the inputs and report). Tests: `crates/apps/cli/src/port/tests.rs`.
Switch: none.

The static rewrite tool of hybrid porting. It turns a draft port's plumbing into the one form each kind has, so agents spend their tokens on logic. The design, rules and input formats are in [translated-tier.md](../engine/translated-tier.md) "The rewrite tool".

| Command | Does |
|---|---|
| `h2 port plumb <cluster id>` | rewrites every `.rs` of the cluster's `module` in place, writes `ports/registration/c<id>.rs`, prints the report |
| `... --check` | changes nothing, prints what is pending, exits 1 when a rewrite is pending |
| `... --json` | the report as JSON: `pending` and one row per site (`rule`, `file`, `line`, `status`, `note`) |
| `... --db F`, `--ports DIR` | another graph database, another `ports/` folder |

| Rule | Rewrites | Leaves, with the reason |
|---|---|---|
| 1 | `h.call(.., GuestCall::new(A)..)` of a port member into `name(h, args..).await` in `Sig` order; the registration row for each member lifted code enters | `no point at 0x..`, `Sig has ecx, call sets none`, `call sets edx, Sig lacks it`, `Sig has stack arg N, call passes M` |
| 2 | the target into `points::NAME.base` (or `addr::NAME` from `names.toml`, added to the `addr` block), the label into `"NAME"`; a local constant no call uses is deleted | `no point at 0x.., and no name in names.toml`, `no addr block to hold NAME`, a target that is not a literal, local constant or point |
| 3 | `base.wrapping_add(N)` and `base + N` in `read_*`/`write_*` into `View::KONST.at(base)` | `raw access: p has no known view`, `no field at Unit+0x3dc size 1` |

The rewrite is by text span and repeats until a pass finds nothing, so a second run changes nothing. Each pass applies the outermost of overlapping edits.

## Not verified

- It has not run over a real cluster: there is no `ports/clusters.toml` yet, and `h2 graph clusters` needs the disc image.
- Registration rows name `reg.implement_async` as written in [translated-tier.md](../engine/translated-tier.md); the first port decides whether that is the call the boot plan wants.
- Only calls written as `x.call(label, GuestCall::new(..)...)` with register setters and one `.args(vec![..])` are recognised.
