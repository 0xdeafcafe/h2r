# Incursion reactivity audit

From the repository root, generate a fresh JSONL file using the ignored
[Studio audit](../../../crates/apps/studio-director/src/director/live/creative/policy/audit.rs)
and score it. Each seed supplies 96 places across four strategies, six
fixed synthetic profiles and four destinations. Set the output to a new
path for each run. Keep the confirmation seeds separate from development.

```sh
export INCURSION_AUDIT_OUT="$RUSH_KEEP/audit.jsonl"
export INCURSION_AUDIT_START=0 INCURSION_AUDIT_COUNT=64
scripts/agent-build cargo nextest run -p studio-director --run-ignored ignored-only -E 'test(audit_runs_slow)'
GO111MODULE=off go run ./scripts/incursion/reactivity < "$INCURSION_AUDIT_OUT" > "$RUSH_KEEP/audit.json"
GO111MODULE=off go test ./scripts/incursion/reactivity
```

The scorer rejects incomplete seed blocks, duplicates and fewer than
two seeds. Check the returned seed list against the requested range.
Each profile supplies the same signals at all four decisions. Each
strategy accumulates its own history of solved places.

| Arm | Proposal and selection |
| --- | --- |
| A | Fitted network with novelty ranking |
| B | Single network draw per attempt |
| C | Network with behavioural affinity in the novelty tie-break |
| D | Procedural supervisor with novelty ranking |

## Reading the numbers

- Per slot, profile and seed shares are marginal fractions of the total
  variation in each of seven normalized solved features. The remaining
  share describes their interaction. Constant features receive zero.
  The variance criterion requires at least four features at 25% profile
  share in **each** of slots 2–4.
- Layout bits are empirical mutual information between the profile and
  physical layout. The criterion requires 0.3 bits in each later slot.
  Sparse layouts inflate this estimate. Compare matched seed counts.
- Recovery uses squared Euclidean distance across the four concatenated
  seven-feature vectors. Each centroid excludes all examples of the
  held-out seed. Ties split credit equally. The threshold is 50% against
  chance of one in six. Later recovery excludes the first destination.
- A place counts once as affected if any attempt fails. A reserve follows
  four rejected attempts. Reliability allows 10% affected overall and a
  maximum profile rate at most twice the minimum, including a zero minimum.
- Distinct layouts count the exact slot-specific keys. A journey repeats
  if any later place matches a previous key. On the final comparison
  both keys omit the exit, following the Director's terminal projection.
- A vs D reports agreement of paired layout keys and mean absolute
  differences in solved features at matching seed, profile and slot.

These are proposed screening thresholds. High recoverability alone cannot
establish enjoyable adaptation, novel architecture or player preference.
Inspect both the repeat rate and layout diversity before interpreting it.

## Sensitivity check

To test a weaker response, set `INCURSION_AUDIT_LIGHT_ONLY=1` for the
ignored test and use another new output path. This writes just the C rows
with 30% of the usual affinity bonus. Use the same seeds and combine
those rows with A, B and D from the original run before scoring.

```sh
jq -c 'select(.arm != "C")' "$RUSH_KEEP/audit.jsonl" > "$RUSH_KEEP/combined.jsonl"
cat "$RUSH_KEEP/light.jsonl" >> "$RUSH_KEEP/combined.jsonl"
GO111MODULE=off go run ./scripts/incursion/reactivity < "$RUSH_KEEP/combined.jsonl"
```

Check how many different four-layout sequences each profile sees across
seeds. A journey can avoid repeating a layout within a single run while
offering almost the same sequence on repeated plays. The layout key
excludes continuous shape variation.

```sh
jq -s 'group_by([.arm,.profile]) | map({arm:.[0].arm,profile:.[0].profile,
  sequences:(group_by(.seed) | map(sort_by(.slot) | map(.layout)) | unique | length)})' "$RUSH_KEEP/audit.jsonl"
```
