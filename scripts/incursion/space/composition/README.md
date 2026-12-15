# Halo 2 connected navigation composition

Train on the station JSONL produced by [connections](../connections/main.go) from Studio's Halo 2 native navigation surveys. Run from this directory.

```sh
GOCACHE="$TMPDIR/train-gocache" go test main.go main_test.go
GOCACHE="$TMPDIR/train-gocache" go run main.go < connected.jsonl > composition.json
```

Every station requires an explicit `"game":"halo2"` tag. The trainer refuses missing or different identities, nonpositive area, missing measurements, repeated or skipped steps and runs shorter than three stations. Keep unrelated games out of the survey itself. A tag alone cannot authenticate its source.

```json
{"game":"halo2","map":"05a_deltaapproach","bsp":0,"run":"example","step":2,"area":31.125,"degree":2,"rise":0.186}
```

## From three stations to one supervised example

Within each map, BSP and run, sort by step. For each interior station, train one forward and one reverse example. At station B on the path A → B → C, the network receives A and B's connected footprint area and adjacent polygon count, plus the signed rise A → B. The forward run stores that rise at B. For C → B → A, use C and B and negate the rise stored at C. The first station's rise never enters inference.

Scale each area in square world units with `tanh(log2(area)/5)`, each degree with `min(degree,8)/4 - 1` and rise in world units with `tanh(rise)`. The five inputs preserve the order previous area, previous degree, current area, current degree, incoming rise. No map identity, future measurements, pinch labels or branch annotations enter the network.

The target compares next area with current area. Ratios above 1.35 mean opening. Ratios below 1/1.35 mean compression. Both thresholds belong to steady. Class order is opening, steady, compression. The six hidden units use tanh and the three outputs use softmax. Each row of weights carries its bias last.

## Evaluation

Refit from scratch for each whole-map holdout. Hold out 05a_deltaapproach with 05b_deltatowers, and 01a_tutorial with 01b_spacestation, because these pairs share geometry. Also hold out 07a_highcharity with 07b_forerunnership as a conservative location split. This requires at least two independent groups. Within training, give each map equal mass and divide that mass equally among its directed windows. Both frequency baselines use those same rows and weights.

The pooled predictor uses unconditional training class frequencies. The area predictor conditions them on the current footprint, with lower-inclusive cuts at 4, 8, 16, 24, 32, 40 and 48 square world units. Empty bins use the pooled predictor. Multiclass Brier sums squared error across the three probabilities, averages across a map's directed windows and finally averages across maps. Negative deltas favour the network. The exported model and frequency tables fit all maps.

Nearby windows and reverse traversals are correlated. Local footprint and graph degree depend on how walkable ground was sampled and divided into polygons. An area change alone cannot identify a room, a good route or a player's intent.

## Architecture comparison

The default model learns residual logits. Multiply equal-map training weights by the number of directed training windows. Add one observation per class to each current-area bin, normalize within the bin and store natural logs in `weights.BaseLogits`. Empty bins yield a uniform prior. Add the bin's three fixed logits to the learned readout before softmax. Each fold computes its own base from training rows alone. The unsmoothed area and pooled predictors remain independent comparisons.

Run `go run main.go -plain < connected.jsonl > plain.json` for the original five-input network with zero base logits, identical folds, seed and optimizer.

## Score a measured pair offline

Pass exactly two station lines in travel order, previous then current. Both must come from one Halo 2 map, BSP and run. The step numbers must differ by one. Descending steps automatically use reverse rise. Use the same 5 world unit spacing and radius 4 footprint as the extractor. The result gives probabilities for opening, steady and compression over the next 5 world units and records the model file digest. Both architectures use the same command.

```sh
go run main.go -predict composition.json < pair.jsonl
```

The exported model includes every training map. For an independent check, remove the entire held-out group before fitting. With enough other maps in the corpus, the following scores the first pair of a held-out Delta run. Check the subsequent measurement separately.

```sh
jq -c 'select(.map!="05a_deltaapproach" and .map!="05b_deltatowers")' connected.jsonl | go run main.go > without-delta.json
jq -c 'select(.map=="05a_deltaapproach" and .run=="05a_deltaapproach-0-73" and .step<2)' connected.jsonl | go run main.go -predict without-delta.json
```

The area measurement saturates when the local disc fills. Wide courtyards, broad tunnels and paths beside cliffs can then look identical to this predictor. No ceiling height, sightline, obstacle beyond the disc or player preference enters inference. Use these scores to study short-range floor changes only.
