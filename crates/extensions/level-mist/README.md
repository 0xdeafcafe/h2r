# level-mist

The mists of a level's fog document (`content::fog_doc`) as the renderer draws them (`native_render::mist`), at an hour of the day. The game and an editor's picture draw one document alike because both go through it.

## Where it sits

`extensions`. Uses `content` and `native-render`. Used by `game-render`, by `level-view` and by `studio`, in the browser too: no game crate, no thread and no file.

## Layout

- `src/lib.rs`: `LevelMists`, which keeps what it gave last so that a plan that has not changed goes to the GPU once; `Shown`, what an editor gives its picture; `lamp_of`.

See [mist.md](../../../docs/engine/native-render/post/mist.md).
