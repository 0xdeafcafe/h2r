# Concept study

Run the study with the same local `concept.jsonl` used for the [surface experiment](../surfaces/README.md). Each record needs a stable source URL, an identifier, a faction or `unknown`, and an original review note. Keep the notes private. The study never opens an image.

```sh
cd scripts/incursion/concepts
go test train.go train_test.go
go run train.go -in "$RUSH_KEEP/corpus/concept.jsonl" -out "$RUSH_KEEP/corpus/motifs.json"
```

The trainer uses distinct notes from the book and the two design archives. It excludes later interpretations from the encyclopedia. It predicts whether a note mentions a span, framing, verticality, circulation or an opening. A missing term means the reviewer did not record that term. It says nothing about whether the structure exists in the picture.

Inspect `pooled_out_of_fold` and each source fold against the corresponding training-only frequencies. Lower Brier scores mean more accurate probabilities of mentions. The final fit is for offline study. The runtime Director does not read it.
