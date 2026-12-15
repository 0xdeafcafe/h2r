# Predict cover one station ahead

Use the ordered JSONL produced by the [Studio tunnel sampler](../runs/README.md). Run from the checkout root with its scratch directory in `work`. The trainer runs offline and writes a single JSON report with the input SHA-256, fold scores, all-map weights and transition probabilities.

```sh
export GOCACHE="$TMPDIR/train-gocache"
go test scripts/incursion/space/sequence/main.go scripts/incursion/space/sequence/main_test.go
go run scripts/incursion/space/sequence/main.go < "$work/runs.jsonl" > "$work/sequence.json"
jq '.validation' "$work/sequence.json"
```

The trainer groups stations by map, BSP and run, sorts by integer step and rejects duplicate or missing steps. Each run needs at least three stations and validation needs at least two distinct maps. Each station requires left, right and ceiling distances in world units. Null means the ray missed.

Each consecutive triple supplies two training examples. For A, B, C the model sees A and B to predict C, then C and B to predict A. Each station contributes its shorter side distance, longer side distance and ceiling height. Replace misses with 16 and transform each distance to `2*log1p(min(d,16))/log1p(16)-1`. The seventh input is the middle station's cover bit. Cover means an overhead hit at or within 16 world units. The target uses only the next station's cover bit, two world units ahead. No identifiers, step numbers, run lengths, direction flags or labels enter the network.

The five hidden units use tanh and the output uses sigmoid. Each row of `weights.Hidden` and the vector `weights.Readout` end in a bias. Full-batch training minimizes binary cross entropy with L2 decay on non-bias weights. Each map has equal total weight, split evenly over its examples. Each fold fits both predictors from scratch on all remaining maps. The baseline uses the training probability of next cover for each current state, falling back to the training prior for an unseen state. The report averages Brier scores equally over held-out maps. Negative `brier_delta` favours the network. A separate fit on all maps supplies the exported weights.

## Sampling bias

The sampler seeks elongated passages with at least four consecutive covered stations. At each end the first uncovered station is a mouth and the second is open, when present. This design overrepresents sustained cover and boundary transitions. Even a label on a visible station can encode the future. The trainer ignores labels. Nearby runs, overlapping triples and reverse traversals are correlated. Interpret scores as generalization to similarly selected passages on held-out maps. They cannot establish typical map-wide cover rates, route choice or playability.
