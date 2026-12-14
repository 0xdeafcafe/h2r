# jma

JMA, the Halo animation source text: the version, frame count and rate,
the nodes and every frame's node transforms (`parse`, `Jma`). The
`camera_track` module turns one node's frames into `trak` control points
(an offset from the camera marker and a pitch each) and checks a track:
the point count, the pitch order and unit quaternions.

## Where it sits

The `formats` domain, a leaf with no dependencies. Studio's camera track
editor reads JMA files through it (`camera_track.import`).

## Docs

- [Camera tracks](../../../docs/apps/studio/camera-tracks.md)
