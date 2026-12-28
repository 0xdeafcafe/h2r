# Short film documents

Status: Built. The document and evaluator supply scene and mixer inputs to Studio.
Code: `crates/tools/short-film/src/lib.rs`. Tests: `crates/tools/short-film/src/tests.rs`.
Switch: none.

| Input | Evaluation | Result |
|---|---|---|
| Film, timeline seconds, picture pixels | `evaluate` | Stage, people, props, lights, camera, lettering and fades |
| Film and export window | `sound_plan` | Audio sources, start and stop times, source offsets and music ducking |
| Film and command | `History::apply` | One undo step on a valid edit |
| Film or file text | `Film::save` or `Film::open` | A checked versioned document |

## How it works

| Part | Time and place |
|---|---|
| Stage | People, props, lights and cameras share stage coordinates with Z up. Facing turns from +X towards +Y. A level backdrop sets which place in the level sits under the stage. |
| Actions | A walk starts at the last mark and reaches its next mark at the set speed. The person stays at that mark afterwards. Overlapping actions in the same channel take the latest start. |
| Face | Mouth curves use the Lips editor's word alignment and shape analysis. A person can nod along with speech and blink. The renderer applies the face and targets to the rig. |
| Camera | The last cut at or before the frame takes effect. Suggested shots fit the cast in the requested aspect. Follow uses the person's current position. Manual motion and shake use cinematic camera conventions. |
| Lettering and fades | The subtitle switch can be set for a film or line. The frame carries active words independently of subtitling. Explicit fades interpolate between two opacities. A transition through black peaks at its cut. |

The export window, shots, actions and cues use timeline seconds. Word and
mouth times use seconds from their line's start. An authored span includes
its start and leaves its end to the next span.

## Interfaces

| Entry point | Contract |
|---|---|
| `starting_film` | New cast entries, placed in stage space. One person walks to a mark while the others wait, or the whole cast dances using their chosen clips. |
| `dance_to_music` | Add selected local music and time each dancer's cycle to its beat using the Sound editor's tempo. The beat and each cast member's cycle length come from the selected assets. |
| `suggested_shots` | Eight candidates at a time. Each keeps its framing rule when lens, focus, shake or movement are edited. |
| `cut_for_me` | A camera per line in the export window, aimed at the speaker. Consecutive lines use alternating framings. |
| `snap_to_word` | The nearest word's start within the given time tolerance. A tie picks the earlier start. |
| `Line::time_speech` | Aligns words and fills the mouth curves from a local waveform. |
| `SoundPlan::gain_at` | Linear gain at an export-relative time, with an attack and release around audible dialogue for the music bus. |

`Animation::Clip` names a graph and animation. `Animation::Mocap` names a
local take the renderer resolves with the mocap solver and animation editor
clip conversion. The frame supplies seconds into the animation. Media stays
in local content, with personal audio recordings embedded as interleaved
signed PCM.

## Rules and limits

| Rule | Behaviour |
|---|---|
| File | The outer JSON object holds the version and film. Unknown versions are refused before film data is loaded. |
| References | Item IDs are unique across the document. Deleting a person or prop removes references to that item. |
| History | A batch validates as one edit. An invalid edit has no effect on the film or undo history. |
| Cuts | Two cuts cannot start together. Auto-cut reports lines that need distinct cut times. |
| Mixer | Events are clipped to the export window with the corresponding source offset. Embedded non-looping recordings stop when samples run out. |

## Not verified

Live Studio preview, rig posing and MP4 playback require the Studio scene
adapter and video builder.

## Related

- [Cinematic timeline](../cine-edit/cinematic-timeline.md)
- [Lips editor](../../apps/studio/lips.md)
- [Markerless capture](../mocap/markerless-capture.md)
