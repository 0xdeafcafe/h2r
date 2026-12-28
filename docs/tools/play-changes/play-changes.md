# What was changed during play

Status: Built. The list of a real round is not seen running.
Code: `crates/tools/play-changes/src/lib.rs`, `crates/apps/studio/src/app/play_changes.rs` (ick's use of it), `crates/tools/scenario-core/src/edit/put_back.rs` (a step of the level put back). Tests: `cargo xtask test --lib -p play-changes`.

`play-changes` says which of a level's steps were made while a game ran, and
gives them as rows. What the rows do is in
[studio-flow.md](../../apps/studio/studio-flow.md#what-was-changed-during-play).

```text
 counter  1 2 3 | 4 5 6 | 7 8
                ^       ^
          round starts  ends      made during play: 4 5 6
```

- Every document of a level numbers its steps on one counter. `Rounds`
  remembers what it said as a round started and ended, so nothing has to
  mark a step as it is made.
- Another level has none of the rounds of the one before.
- `Rounds::keep` settles steps one by one. `Rounds::saved` settles all up to
  the save.
- `rows` makes one row of the steps that go together, with all of them that
  still stand, though the round started between two of them.
- A step that was put back is no row, nor is the step that put it back. Once
  Undo takes that one, the row is there again.
