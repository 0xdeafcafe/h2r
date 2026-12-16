# Connected navigation composition

Train on one game's station JSONL in one mode at a time. Run from this directory. Use `-game halo1`, `-game halo2` or `-game halo3` together with `-mode sp` for single player or `-mode mp` for multiplayer. Each station must declare both values exactly. Mixed inputs fail the run. Use the same flags for inference with that model.

```sh
go test main.go main_test.go
go run main.go -game halo2 -mode sp < halo2-sp.jsonl > halo2-sp.json
go run main.go -game halo2 -mode sp -predict halo2-sp.json < pair.jsonl
```

```json
{"game":"halo2","mode":"sp","map":"05a_deltaapproach","bsp":0,"run":"example","step":2,"area":31.125,"degree":2,"rise":0.186}
```

Keep the two Studio navigation sources separate. [Native sectors](../connections/main.go) use `"source":"nav.pathfinding"`. Omission means native for compatibility. [Bot walk portals](../botpaths/main.go) require `"source":"nav.bots"`. An empty, null, unknown or mixed source fails. Each mode-bound profile and prediction records the exact source. Inference requires a matching profile and pair. Refit a mode-bound profile if it lacks an explicit navigation source.

The trainer refuses missing measurements, nonpositive area, repeated or skipped steps and runs shorter than three stations. Use the canonical map stem for every BSP and variant of the same map. Audit shared floors and source identity before converting to scalar measurements. Station numbers alone cannot authenticate a tag or detect duplicated polygons.

Omit both flags to replay the original Halo 2 [connections](../connections/main.go) corpus. This format requires `"game":"halo2"` with no mode tag and native navigation only. Its folds and output omit the explicit-mode extensions. Commands below without game or mode flags use this format.

## From three stations to one supervised example

Within each map, BSP and run, sort by step. For each interior station, train one forward and one reverse example. At station B on the path A → B → C, the network receives A and B's connected footprint area and adjacent polygon count, plus the signed rise A → B. The forward run stores that rise at B. For C → B → A, use C and B and negate the rise stored at C. The first station's rise never enters inference.

Scale each area in square world units with `tanh(log2(area)/5)`, each degree with `min(degree,8)/4 - 1` and rise in world units with `tanh(rise)`. The five inputs preserve the order previous area, previous degree, current area, current degree, incoming rise. No map identity, future measurements, pinch labels or branch annotations enter the network.

The target compares next area with current area. Ratios above 1.35 mean opening. Ratios below 1/1.35 mean compression. Both thresholds belong to steady. Class order is opening, steady, compression. The six hidden units use tanh and the three outputs use softmax. Each row of weights carries its bias last.

## Evaluation

Refit from scratch for each whole-map holdout. Halo 2 campaign folds use
the [surface trainer's mission families](../../surfaces/README.md). With
`-mode sp`, hold out each of the 01, 03, 04, 05, 06, 07 and 08 mission
pairs together. The introduction belongs to the 07 family if it supplies
walks. Omitting both flags preserves the legacy 01, 05 and 07 pairs only.
Halo 1 single player groups a10/d40, a50/d20 and b40/c40. Halo 3 single
player groups 040_voi/050_floodvoi/110_hc for the shared Voi setting
and ship sequence lineage described in the surface trainer's guide.

For campaign split selection, remove an optional `game/<game>/sp/` path and matching title prefix such as `halo3_` before matching the map stem. Aliases retain their own per-map scores. Multiplayer uses whole map names without campaign grouping. This requires at least two independent groups. Within training, give each map equal mass and divide that mass equally among its directed windows. Both frequency baselines use those same rows and weights.

The pooled predictor uses unconditional training class frequencies. The area predictor conditions them on the current footprint, with lower-inclusive cuts at 4, 8, 16, 24, 32, 40 and 48 square world units. Empty bins use the pooled predictor. Multiclass Brier sums squared error across the three probabilities, averages across a map's directed windows and finally averages across maps. Negative deltas favour the network. The exported model and frequency tables fit all maps.

Explicit cohorts include `validation.decisions` for each map and across maps. Each rule scores both `network` and `area` using the same held-out rows.

- `ordinary` selects the largest probability.
- `balanced` selects the largest ratio of probability to that class's training frequency, skipping classes absent from training. Ties use class order. Only validation uses these rules. Training, inference and Brier retain the original probabilities.

Precision, recall and F1 follow the class order. Undefined scores count as zero. Macro F1 averages the three F1 values. Summary metrics average each map's scores equally. The `actual_by_predicted` matrices instead sum raw counts, with actual classes as rows and predictions as columns.

Nearby windows and reverse traversals are correlated. Local footprint and graph degree depend on how walkable ground was sampled and divided into polygons. An area change alone cannot identify a room, a good route or a player's intent.

## Architecture comparison

The default model learns residual logits. Multiply equal-map training weights by the number of directed training windows. Add one observation per class to each current-area bin, normalize within the bin and store natural logs in `weights.BaseLogits`. Empty bins yield a uniform prior. Add the bin's three fixed logits to the learned readout before softmax. Each fold computes its own base from training rows alone. The unsmoothed area and pooled predictors remain independent comparisons.

Run `go run main.go -plain < connected.jsonl > plain.json` for the original five-input network with zero base logits, identical folds, seed and optimizer.

## Score a measured pair offline

Pass exactly two station lines in travel order, previous then current. Both must come from one map, BSP and run. The step numbers must differ by one. Descending steps automatically use reverse rise. Use the same 5 world unit spacing and radius 4 footprint as the extractor. The result gives probabilities for opening, steady and compression over the next 5 world units and records the model file digest. Both architectures use the same command.

```sh
go run main.go -predict composition.json < pair.jsonl
```

The exported model includes every training map. For an independent check, remove the entire held-out group before fitting. With enough other maps in the corpus, the following scores the first pair of a held-out Delta run. Check the subsequent measurement separately.

```sh
jq -c 'select(.map!="05a_deltaapproach" and .map!="05b_deltatowers")' connected.jsonl | go run main.go > without-delta.json
jq -c 'select(.map=="05a_deltaapproach" and .run=="05a_deltaapproach-0-73" and .step<2)' connected.jsonl | go run main.go -predict without-delta.json
```

The area measurement saturates when the local disc fills. Wide courtyards, broad tunnels and paths beside cliffs can then look identical to this predictor. No ceiling height, sightline, obstacle beyond the disc or player preference enters inference. Use these scores to study short-range floor changes only.
