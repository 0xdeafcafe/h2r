# Eight-angle local cover

Run these commands from this directory. The trainer reads one JSON object per line on stdin and writes a single deterministic JSON profile on stdout.

```sh
GOCACHE="$TMPDIR/train-gocache" go test main.go main_test.go
GOCACHE="$TMPDIR/train-gocache" go run main.go < angles.jsonl > angular-cover.json
```

## Input

Each region contributes eight rows, one at each integer angle index 0 through 7 at 22.5° spacing. Measure opposing rays from the same point 0.6 world units above the floor, rotating the left direction consistently and keeping right opposite it. Use the same upward floor-to-ceiling distance on every row. Distances are in world units. JSON null denotes a miss.

```json
{"map":"example","bsp":0,"id":"floor-18","angle":0,"left":1.5,"right":null,"ceiling":8.4}
```

The key consists of the trimmed lowercase map, optional BSP and ID. Use consistent integer or string identifiers. The trainer rejects repeated angles, incomplete regions, inconsistent ceilings and invalid rays.

## Duplicate regions

Concatenate the eight left distances and eight right distances in angle order. Cap all lateral distances at 16, including misses. Round to the nearest quarter unit and take the lexicographically smallest of all 16 rotations in both directions. Append the rounded ceiling distance in quarter units, using 65 for a miss or a hit beyond 16. The trainer keeps the first region in sorted map, BSP and ID order for each global signature before splitting folds. It sorts identifiers by their JSON spelling.

This rule can merge distinct locations that happen to share the same quantized measurements. Check the per-map counts before and after deduplication. At least two maps must retain samples. Regions within a map can still be correlated.

## Prediction and comparison

The input uses unrounded capped lateral distances. Sort each opposing pair shortest first, sort the eight pairs lexicographically, and flatten them. Transform each distance d to `2 * log1p(d) / log1p(16) - 1`. Two long rays across from each other remain distinguishable from two adjacent long rays. The ordering between different axes is lost. No angle index, vertical ray or location identifier enters the model.

The binary target is an upward hit at or within 16 units. Each of six hidden units applies tanh to a weighted sum. The output applies sigmoid. Both weight arrays store each bias last. The training algorithm minimizes binary cross entropy by full-batch gradient descent with L2 decay on non-bias weights. The learning rate at step t is `initial_rate / (1 + t / epochs)`.

Each fold holds out a whole map. The two-ray baseline trains the same architecture with only the angle-zero pair. The pooled baseline predicts the training maps' mean hit rate. All predictors use exactly the same regions with equal weight per map and equal weight within each map. Brier scores average squared probability errors first within each held-out map and then across maps. Negative deltas favour the eight-angle model. The exported weights fit all retained maps after evaluation.

Local overhead collision is a limited proxy. These measurements establish neither accessibility nor a preference for a particular roof. Applying them to generated passages requires separate evaluation.

## Review labels

Run `jq -sc -f labels.jq angles.jsonl` to print one audit record per floor. An open ray travels at least six world units. A long axis has two opposing open rays with at least one perpendicular obstruction within three units. Among remaining profiles, broad means at least twelve open rays and enclosed sides means none. All others are mixed. These are review heuristics. A long axis may be a street or a ledge. The separate overhead label requires a hit within 16 units. Neither label enters the feature vector.
