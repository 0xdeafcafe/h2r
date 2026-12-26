# cine-edit

The cinematic document, `cinematics/<map>/<script>.cine.yaml`, and its
timeline: tracks of clips for the camera, actors, dialogue, sound, lights,
effects, titles, fades, the time of day and script calls.

- `Cinematic` is the document. One with shots and titles alone keeps that
  form. `Cinematic::to_timeline` gives either form as tracks.
- `Player::at(t)` is everything at a time, from the document and `t` alone.
- No files, devices, clocks or threads, so the browser editor runs it too.

[docs/apps/studio/cinematics.md](../../../docs/apps/studio/cinematics.md)
has the format, under "Package cinematics" and "The cinematic timeline".
