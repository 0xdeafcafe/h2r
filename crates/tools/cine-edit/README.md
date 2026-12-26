# cine-edit

The cinematic document, `cinematics/<map>/<script>.cine.yaml`, and its
timeline: tracks of clips for the camera, actors, dialogue, sound, lights,
effects, titles, fades, the time of day and script calls.

- `Cinematic` is the document. One with shots and titles alone keeps that
  form. `Cinematic::to_timeline` gives either form as tracks.
- `Player::at(t)` is everything at a time, from the document and `t` alone.
- No files, devices, clocks or threads, so the browser editor runs it too.

[docs/tools/cine-edit/cinematic-timeline.md](../../../docs/tools/cine-edit/cinematic-timeline.md)
has the timeline, and what the game can't play of it yet.
[docs/apps/studio/cinematics.md](../../../docs/apps/studio/cinematics.md)
has the document of shots, under "Package cinematics".
