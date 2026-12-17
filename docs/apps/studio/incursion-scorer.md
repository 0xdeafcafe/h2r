# Incursion offline environment scorer

Status: Built. Studio ranks solved destinations offline. The [neural traversal policy](incursion-neural.md) generates proposals independently of this scorer.
Code: [`neural::train`](../../../crates/apps/studio-director/src/director/live/place/neural.rs) and [`Model`](../../../crates/apps/studio-director/src/director/live/place/neural/network.rs).
Tests: [Scorer tests](../../../crates/apps/studio-director/src/director/live/place/neural/tests.rs) and `incursion_sweep_exports_a_replayable_environment_model` in `crates/apps/studio/src/api/director.rs`.
Switch: none.

| [`director.incursion`](director.md#incursion-api) on the owner socket | Result |
|---|---|
| `{"action":"check","all":true}` | Check joins and capacity, fit the model and return `sweep` and `neural`. |
| `{"action":"check"}` | Inspect the fallback destination without fitting. |
| `{"action":"geometry","index":1}` | Inspect one destination in slots 1–4. Supply `design` and `model` to replay a ranked row. |

## Preferences and features

The [compiled preferences](../../../content/incursion/environment-preferences.json)
encode design judgements. The [ledger](../../../content/incursion/environment-preferences.md)
explains the evidence and limits of each choice. Training uses geometry alone,
without source images, text embeddings or player traces.

To replace the defaults for one full check, supply 1–32 objects with exactly
these fields. Each `id` must be unique and contain 1–64 ASCII letters, digits,
dots, underscores or dashes. Targets lie in [0, 1] and weights in (0, 10].

```json
{"action":"check","all":true,"preferences":[{"id":"fork-study","feature":"fork_span","target":0.75,"weight":1.0}]}
```

Features follow the table order. Studio scales each range linearly to [0, 1]
and clamps the result. The network masks axes absent from the preferences.

| Feature | Range | Measurement from the solved place |
|---|---|---|
| `fork_span` | 0–48 wu | Peak lateral gap between corresponding road samples up to the yard |
| `road_bend` | 0–48 wu | Sum of absolute lateral steps on the primary approach to the yard |
| `deck_offset` | 0–48 wu | Lateral distance from yard to deck |
| `walk_stretch` | 1–4 | Front walk length divided by straight 3D distance between its endpoints |
| `rim_relief` | 0–96 wu | Height range across both terrain rims, sampled every 4 wu at y = ±80 within 64 wu along x of the yard |
| `rim_asymmetry` | 0–48 wu | Mean absolute difference between opposite samples on those rims |
| `overhead` | 0–1 | Fraction of primary road samples past the yard whose upward ray meets a solid above 1.6 wu, excluding the gate |

The fixed 96 wu ceiling lets the scorer distinguish relief above 48 wu.
The default target of 0.375 represents 36 wu. Doubling the weight to 1.6
preserves the relative gradient per wu before clamping (`1.6 / 96 = 0.8 / 48`).

## Reading the ranking

| Field under `neural` | Meaning |
|---|---|
| `preferences`, `seed`, `epochs` | Effective preferences, fixed seed for initial weights and shuffling, and 64 training passes with pairwise logistic loss. |
| `ranking` | All 192 rows grouped by ascending slot `index`, then descending neural `score`. Sweep order breaks ties. Each row also gives `design`, `features`, `teacher` and `held_out`. |
| `metrics.slots` | For each `index`, `winner_teacher` scores the network's first choice and `best_teacher` is the highest teacher score in the slot. `winner_regret = best_teacher − winner_teacher`. Zero means the choice matches a teacher optimum. |

The teacher score is the weighted mean of `1 − abs(feature − target)`.
For pair comparisons Studio keeps the first copy of each seven-feature vector
per slot and split. For example, both exit styles produce the same terminal
court and count once in that split.

| Field under `neural.metrics` | What it counts or compares |
|---|---|
| `train_candidates`, `held_out_candidates`, `held_out_kind` | 128 freight and shore rows for training, 64 landing rows held out, including mirrored and terminal variants. |
| `train_unique`, `held_out_unique`, `overlap` | Distinct vectors in each split and vectors shared by both in the same slot. Shared vectors count in both splits. These totals also appear per slot in `slots`. |
| `initial_train`, `train` | Training pairs before and after fitting. Only these pairs update the weights. |
| `held_out` | Pairs of landing destinations, evaluated after fitting. |
| `cross` | Each pair compares a landing destination with freight or shore after fitting. |

Pairs stay within a slot and exclude teacher differences of at most 0.000001.
Training and holdout each require a comparable pair. Each evaluation reports
`pairs`, `correct`, `ties`, strict `accuracy` (ties earn zero) and mean
`log_loss`. With no cross-family pairs, `cross.accuracy` and `cross.log_loss` are null.

## Replay a score

Pass a ranking row's `index` and `design` with the full `neural.model` object
as `model` to `geometry`. Compare `neural.features` and `neural.score` with the
row on the same build. Without a model, destination geometry and the short
check return `neural.features`, `neural.normalization` and a null `neural.score`.

The `incursion-environment-tanh-v1` model carries feature order and ranges in
`normalization`, an `active` mask and float32 coefficients. Centre each active
feature with `2x − 1`, zero the others, compute `tanh(hidden × x + bias)` for
eight units and take the dot product with `output`. Studio keeps no model
between calls and writes no files.

## Not verified

The families share a construction kit. Agreement measures recovery of the
design judgements. Visibility, route novelty and player enjoyment need
independent checks.
