# air-view: a bench for the clouds and the mist

Status: Not built. The source is written and has not been compiled.
Code: `crates/engine/native-render/src/bin/air-view.rs` (`run`).
Switch: none.

`air-view run.json` runs the GPU passes a JSON file lists on a headless
device, reads their WGSL from disk at each run, writes the pictures the file
asks for and prints each pass's GPU time (least and median). A shader is
worked on with no build. The file's form is in the source's first comment.
