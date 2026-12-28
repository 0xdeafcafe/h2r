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
| 0xidise writes the code | Where its output is not good enough, improve 0xidise or write a program that builds its input tables. Nobody ports functions by hand. |
| Methods on structs | Every function is a method on the struct it works on. No loose functions, no calls by address, no registers in signatures. |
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

Each leaf is one crate. A struct and its methods are one file in the crate
that owns the struct. A package is named after its leaf; where two leaves
share a name the package is `<domain>-<leaf>` (`objects-vehicle`,
`physics-vehicle`). Folder paths never carry a prefix.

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
