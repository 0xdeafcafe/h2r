# The tag workspace: build timings

Evidence for [tag-workspace.md](../tag-workspace.md) ("Build speed").
Nothing here states what the code does today; the design page does.

## 2026-11-29: not yet measured

Commit: the one adding `workspace::cache` (W6). The cache was written
without a build or a run, so the three timings have no numbers yet. A run
fills the rows below as a new dated entry above this one, with the
commit and the machine.

| Project | Cold (no cache) | Warm, no change | One-tag change | Machine | Commit |
|---|---|---|---|---|---|
| `stage` (fresh, the stage kit) | | | | | |
| a retail multiplayer map, `onto` | | | | | |

Targets (**S**): the stage under 1 s, a retail multiplayer map after a
one-tag change under 3 s, a first build of one under 15 s.

**Method.** `h2 tags project build` times itself (`took_ms`) and reports
what the cache did (`cache`). Run each step three times and keep the
median; the tree and the data root are the user's, never in a checkout.

1. Cold. Remove the project's cache, then build:

   ```sh
   scripts/clean-build-dir "<data>/workspace/build/<project>"
   h2 tags project build <project> --json | jq '{took_ms, cache}'
   ```

   `cache.output_reused` is `false` and `cache.reused` is 0.
2. Warm, no change. Build again with nothing changed: `cache.output_reused`
   is `true`.
3. One-tag change. Set one field of one tag the closure reaches, then
   build:

   ```sh
   h2 tags edits set <project> 'jpt!:<path>' damage_lower_bound 2.0 --project <project>
   h2 tags project build <project> --json | jq '{took_ms, cache}'
   ```

   `cache.rebuilt` and `cache.laid_out` are 1 and `cache.changed` names
   the tag. Remove the edit
   line from `<data>/workspace/edits/<project>.yaml` afterwards.

The cache's own size is in `workspace.status`'s `sizes.projects`.

**Reproduce the cache's checks.** `cargo xtask test -p workspace cache`
runs `cache_tests` and
`project_tests::the_cache_rebuilds_one_entry_for_one_changed_tag_and_gives_the_same_bytes`
over invented trees (no disc).
