# The lens fit in the view end: counts and frames of equal height

Evidence for [high-resolution-widescreen.md](../post/high-resolution-widescreen.md), "The lens fit", and [high-resolution.md](../post/high-resolution.md), "Widescreen projection".

## 2026-12-09: the fit's counts and same-height frames on Coagulation

Master `f1e664e8db` holds the unread fit; `f053b974a8` the fitted view end. Apple M1 Max (10 cores, Metal), clang tier, release binaries, muted, the machine at a load average of 37 to 92 from other builds.

Reproduce:

```sh
h2-editor --serve --socket "$RUSH_KEEP/lens/studio.sock" \
  --map "$HOME/Library/Application Support/h2recomp/data/cache/pogo/coagulation.map" &
G=~/Library/Caches/h2recomp/editor-<studio-pid>-1.sock
h2 agent --socket "$G" --timeout 185 session.wait '{"until":{"phase":"gameplay"},"timeout_ms":175000}'
h2 agent --socket "$G" render.scene '{}'        # counters.scene_guest_lens_fit_*
for shape in 2108x1186 2304x1186 2560x1186; do
  h2 agent --socket "$G" host.window.resize "{\"width\":${shape%x*},\"height\":${shape#*x}}"
  sleep 6
  h2 agent --socket "$G" render.capture '{}'    # the path in the reply
done
```

The socket stays under `$RUSH_KEEP`: a session's temporary folder is swept of files nothing holds open, and a listening socket is one. Two frames of one height compare by the mean absolute difference of their pixels per channel (0 to 255), twice: the wider frame's centre against the narrower one, and the narrower one stretched to the wider shape. The lower reading names the picture.

| Frames, one held view | More at the sides | Stretched | Two unrelated halves |
|---|---:|---:|---:|
| master, 960x720 against 1280x720 | 13.40 | 1.42 | 24.21 |
| fitted, 2108x1186 against 2304x1186 | 0.60 | 11.42 | 18.36 |
| fitted, 2304x1186 against 2560x1186 | 0.60 | 12.32 | 19.35 |
| fitted, 2108x1186 against 2560x1186 | 0.61 | 13.90 | 23.81 |
| fitted, `h2 play` at the spawn, 2108x1186 against 2304x1186 | 3.10 | 12.24 | 22.20 |
| fitted, `h2 play`, the same shape twice | 2.43 | 2.43 | 0 |
| fitted, Studio's World pane, 1499x812 against 1779x812 | 1.40 | 13.41 | 23.31 |

The editor's game is held at tick 0, so its frames differ by resampling alone; `h2 play` runs between its captures, and its last two rows give the noise of that. Studio's panes come from `shell.capture {"size":[1920,1000]}` and `[2200,1000]` at scale 1, each picture cropped from 100 px down to its time bar.

| Count | master | fitted |
|---|---:|---:|
| `scene_guest_lens_fit_applied`, editor's game, at frame 1,608 | 0 | 3,360 at frame 1,686 |
| `scene_guest_lens_fit_applied`, `h2 play`, player's view | 0 at frame 409 | 458 at frame 233 |
| the view's clusters, objects and rows | 29, 25, 33 | 29, 25, 33 |

Two fits land per frame: the view's active camera and its displayed copy. The held game's resident size is 1.99 GB before and after 50 seconds of frames.

At a load average of 65 to 72 the editor's game loaded in 160 s once and four times ran past `map_load`'s 180 s limit, where the guest thread stops by name. `h2 play` at 960x720, a shape narrower than the Widescreen lens, fills its frame with the sky: no row of its top third is black, and the motion sensor and the crosshair are round.
