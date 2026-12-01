# Play process memory and CPU: measurements

Evidence for [../app.md](../app.md) ("Hidden window") and
[../app-overlays.md](../app-overlays.md) ("Watermark"). Newest first.

## 2026-12-01: where a windowed game's memory and CPU go

Base `3371e10ef2`. Nothing here was run for this entry: it reads the
evidence the machine already held, on the development Mac (Apple
Silicon, shared and loaded). Absolute numbers are contended; re-measure
on the lab laptop before acting on a frame time.

### Memory

Source: the memory flight recorder of a windowed `h2 play` (pid 13299,
244 rows, 40 min: Lockout, then the main menu) under
`<data>/logs/mem/reports/`, and the watchdog report of pid 87631
(`mem-87631-*-2.json`, `footprint` output). Tags are live Rust heap
bytes per `mem_watch::scope`; categories overlap, so never add tags and
GPU bytes together.

| Lockout, settled (row 30) | MiB |
|---|---:|
| Process footprint | 2,569-2,662 |
| Rust heap, all tags | 1,657-1,777 |
| `native.objects.load` | 706 |
| `unscoped` | 420-538 |
| `native.light_models.load` | 322 |
| `assets.map_rewrite` | 81 |
| `assets.bitmap` | 53 |
| `native.lights.load`, `world.load`, `layers.load`, other | about 75 |
| Metal allocated (`metal.current_allocated_bytes`) | 800 |

| Lockout census (row 30) | Count |
|---|---:|
| `native.object_programs` | 32,169 |
| `wgpu.bind_group_count` | 20,965 |
| `wgpu.buffer_count` | 20,471 |
| `native.light_model_entries` | 121 (2.7 MiB each) |
| `native.decoded_image_bytes` | 130 MiB (CPU copies, all scopes) |
| `native.object_geometry_buffer_bytes` | 65 MiB |

| Main menu, same process after the match | MiB |
|---|---:|
| Footprint | 2,114-2,703 |
| Rust heap | 876-900 (`unscoped` 448-472, `objects.load` 153) |
| Metal | 496-508 |

- At boot, before any map: Rust heap 225 MiB tagged, footprint 94 MiB
  (mostly untouched allocations).
- A headless `h2 sim run` (pid 48585, Ascension, fast tier): footprint
  177 MiB (72 untagged, 52 Malloc Small, 45 Malloc Large) plus 675 MiB
  clean mapped disc. The sim side is small; the windowed game's
  2 GiB is the native renderer's loads and Metal.
- pid 87631 (`h2 play`, campaign, 4.3 GiB, growing 1 GiB/min at 3.5 min):
  Malloc Small 2,741 MiB dirty with 1,897 MiB reclaimable, 811 MiB
  graphics, 658 MiB Malloc Large; `native.object_programs` 16,732 and
  `native.decoded_image_bytes` 440 MiB.
- The largest owner, `native.objects.load`, is 22 KiB of live heap per
  object program on Lockout; the loader builds one program per model,
  material and pass for every object definition in the tag index, each
  with its own texture bind group. Which allocations make up the 22 KiB
  needs `H2_MEM_SAMPLE` stacks (below).

### CPU

Source: two `sample <pid> 3` reports of windowed games in the session's
keep folder (`sample-cairo9.txt`, pid 76983, 01b_spacestation, window
hidden; `sample-outskirts.txt`, pid 26309, 03a, window visible), split
per thread by self time with waits removed.

| Thread | Cairo, hidden | Outskirts, shown |
|---|---:|---:|
| `guest` | 97% | 92% |
| main (winit) | 71% | 8% |
| `render` | 6% | 3% |
| `dsound-output`, CoreAudio IO, others | under 5% each | under 7% each |

- Hidden window: 601 of 3,009 main-thread samples in `request_redraw`
  from `about_to_wait` (the debug menu, watermark and display-grid asks,
  238 + 191 + 172) and 858 in the event-loop waker timer, with only 208
  in `Shell::redraw`, which returned at once on wgpu's `Occluded`. Fixed
  by `RedrawGate` (`shell.rs`).
- Outskirts' game thread: 2,421 of 3,036 samples under `sim_bridge`,
  1,111 in `ObjectTable::import` from `sim_ai_entries::run_entry` and 575
  in `resync_in_place` from callouts. Both builds predate `ca85d61f0d`
  and `a93a8d2685` (2026-11-30), which keep the table between entries and
  read only written slots; not re-measured since.
- The play window's overlay read `gfx 0` and `draws 0` under the native
  renderer: those were D3D-era phases and counters nothing records now.
  Fixed: the panel shows `game` and `shown` (`ShownSpread`).

### Reproduce

```sh
h2 mem postmortem --pid <pid>        # or read the recorder rows: tags, probes, gpu
sample <pid> 3 -file /tmp/s.txt      # per thread; idle = __psynch_cvwait, semaphore waits, mach_msg receive
H2_MEM_SAMPLE=1M h2 play disc/halo2.iso --tier fast --level lockout
h2 agent host.memory.heap '{"top":40}'   # stacks inside native.objects.load, native.light_models.load, unscoped
```
