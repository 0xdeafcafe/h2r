# air-view: a bench for the clouds and the mist

Status: Built.
Code: `crates/engine/native-render/src/bin/air-view.rs` (`run`).
Switch: none.

`air-view run.json` runs the GPU passes a JSON file lists on a headless
device, reads their WGSL from disk at each run, writes the pictures the file
asks for and prints each pass's GPU time (least and median). A shader is
worked on with no build. The file's form is in the source's first comment.

## Reading the times

On Apple's GPUs a pass's clock starts while an earlier pass still draws, so
the clocks of a frame overlap. A cheap pass after a dear one that it reads
shows about the dear one's time.

- Never add the passes up. The `every frame` line does, and is an upper bound.
- Time the dearest pass by its own line.
- Time the rest with the dear pass marked `"once": true`, which draws it on
  the first frame alone. Their sum is then near their cost.
- A pass that costs the same with its shader cut to a constant is showing the
  wait, not its work.
- Compare least with least from runs one after the other. The window's other
  work shares the GPU.

`gfx::timing` stamps the game's passes the same way
([the measurements](../notes/2026-12-27-pass-clocks-overlap.md)).
