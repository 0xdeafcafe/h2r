# The port spec

Status: Design. The owner approved the folder tree on 2026-12-28.
Code: none yet.
Switch: none.

This is the one plan for moving the game code that still runs from the
original image into Rust. Other port plans are superseded by this page.

## The job

The functions that the game still runs from the original image are converted
to Rust by 0xidise. The count and the list come from `h2 graph discover`
([graph.md](../apps/cli/graph.md)); that list is the target, not every
function in the executable.

| Rule | Meaning |
|---|---|
| 0xidise writes the code, a model finishes its drafts | 0xidise writes every function it can prove equal and writes the rest as drafts. A model finishes a draft into the shape below. A finished function is accepted only when it compiles and equals the original in the replay with every branch covered. The owner allowed this for a trial of 20 functions; its numbers (accepted, time and cost per function) decide whether it goes on. Where the same finishing work recurs, improve 0xidise or write a program that builds its input tables. |
| Methods on structs | Every function is a method on the struct it works on. No loose functions, no calls by address, no registers in signatures. |
| Early return, real types | A function tests what ends it first and returns; the main code is never wrapped in one big `if`. A value only tested for zero is a `bool`; a value with a few fixed meanings is an enum. |
| Names come from the data | Symbols, the zword export and the knowledge file name things. Where they have no name, a model may propose one. Every proposed name is a row in `K/names-proposed.tsv` (type, field or item, name, who proposed it), so it is reviewed or replaced in one place. No `unknown_N`, offsets or register names in finished code. |
| State in owned structs | Named fields and enums. No offsets in names, no padding fields, no raw memory in the written types. |
| Renderer and simulation apart | They never share a crate. The renderer reads what the simulation hands it. |
| Context passed down | A method gets what it needs as arguments. No globals. |
| Read the output | After every converter or table change, a person or agent reads generated structs and methods and judges them before any count is reported. |

## The layout

`simulation/` and `renderer/` at the top, domain folders inside them, crates
inside the domain folders. No name repeats its parent: `simulation/ai`, never
`simulation/sim-ai`.

```
crates/
  simulation/
    ai/         actor  perception  behaviour  navigation  dialogue  squad
    network/    session  replication  message  transport  matchmaking  online
    objects/    object  unit  biped  vehicle  weapon  item  device  projectile
    game/       rule  scenario  state  profile
    players/    player  aim
    effects/    effect  particle  decal
    physics/    shape  collision  constraint
    animation/  script/  sound/
  renderer/
    pipeline/   pass  visibility  camera
    surface/    material  texture  lighting
    interface/  screen  menu  widget  text  hud
```

Each leaf is one crate. Generated code defines no macros. A struct and its methods are one file in the crate
that owns the struct. A package is named after its leaf; where two leaves
share a name the package is `<domain>-<leaf>` (`objects-vehicle`,
`physics-vehicle`). Folder paths never carry a prefix.

## The data that exists

Everything known about the original program is on disk, outside the
repository, under `~/.config/rush/keep/h2recomp-b5afe71a/` (`S` below;
the port's own folder is `K = S/89b057d8`). It is private and never goes
into a public repository. Use it. Do not derive it again and do not ask
the owner for it.

| What | Where |
|---|---|
| The graph: every function, call, memory access, global and type in one store, with queries (`why`, `order`, `frontier`, `declare`, `split`, `untyped`, `stats`, `diff`) | `K/graph/` |
| Function names (18,461) | `S/c2c1a8f8/symbols/retail/functions.tsv` |
| zword export: names, comments, argument names and where each is passed, globals | `S/c2c1a8f8/symbols/retail/annotations.csv` |
| Knowledge file: structs, fields, arguments, owners, libraries, labels | `S/c2c1a8f8/symbols/retail/h2-knowledge.json` |
| Data labels, data symbols, virtual tables | `S/c2c1a8f8/symbols/labels.tsv`, `K/data-symbols.tsv`, `K/vtables.tsv` |
| Ghidra decompiled C | `S/a70543fe/oxidise-ghidra-local.txt` |
| C signatures (18,407) | `K/sig-full.tsv` |
| The functions still original, and the game code among them | `K/left.txt`, `K/game.txt` |
| The place of every function in the layout, and the library of each library function | `K/place/layout2.tsv`, `K/place/libraries.tsv` |
| Type tables the converter reads | `K/tables19`, `K/tables20` |
| The programs that build the tables | `K/gameparams`, `K/gameglobals2`, `K/gamemethods`, `K/gamefields`, `K/gametypes`, `K/platformext`, `K/place` |
| Library functions declared at the boundary | `K/platformext/out/externals-entry.toml` |
| The saved read of the game and the plain form of one function | `OXIDISE_LIFT_CACHE=K/whole7/cache`, `oxidise clean IMAGE --plain 0xADDR` |
| Work notes | `K/WORK.md` |

## How work is done

| Step | What happens |
|---|---|
| Convert | 0xidise runs over a crate's functions. Only the converter runs; nothing is compiled. |
| Sanity check | The generated files are parsed and format-checked. |
| Read | Generated structs and methods are read and judged. |
| Compile and replay | Once, at the end, over everything: each crate compiled alone and each function replayed against the original on made-up inputs, every branch covered. |

Long commands run in the background. Worktrees for writing code hold no build
directories.

## The score

Functions of the target list that are clean and equal to the original in the
replay. A count from the whole executable is not the score.
