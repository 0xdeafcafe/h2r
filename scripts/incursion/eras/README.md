# Incursion concept studies by game

[concept.go](concept.go) estimates how often a spatial feature is **mentioned in a study note**. CE, Halo 2 and Halo 3 have separate fits. No game borrows observations or a fallback rate from another. The inputs are text observations, with no raw artwork, meshes or game assets.

The [layout study](layout/) reads a selected game's concept profile alongside separate architecture data. The [Halo 2 navigation study](../space/composition/) learns changes in connected floor area from Studio surveys. Concept notes alone cannot establish scale, traversability or visual fidelity.

## Reproduce the study

Run from the checkout root so the relative encyclopedia paths resolve. Use Go and a private study archive. The repository alone lacks these inputs. Point `RUSH_KEEP` or `-keep` at the directory containing all three trees below.

| Required input | Contents |
|---|---|
| `source-study/{book1,book89,h2,h3}.tsv` | Header followed by tab-separated index, URL, status, topic and implication. The two book ranges are 1–88 and 89–177. The galleries have 42 and 67 rows. |
| `source-study/inventory-{h2,h3}.urls` | Ordered file-page URLs. Decoded filenames must match the gallery originals. |
| `creative/art-direction/review.tsv` | Header followed by mobile number, status, observation, implication and URL. Each book page joins to a second reading by number and URL. |
| `corpus/concept.jsonl` | Unique records with `id`, `source`, `text` and `faction`. Gallery records use IDs such as `h2-015` and the original source URL. Supplementary records reference local articles. |

The default output directory is `$RUSH_KEEP/corpus/eras`. To verify a replay without replacing existing profiles, use a fresh directory.

```sh
export GOCACHE="$TMPDIR/train-gocache"
go test scripts/incursion/eras/concept.go scripts/incursion/eras/concept_test.go
out=$(mktemp -d "$TMPDIR/incursion-eras.XXXXXXXX")
go run scripts/incursion/eras/concept.go -keep "$RUSH_KEEP" -out "$out"
```

The command prints a SHA-256 digest for each of five JSON files. Preserve the input archive and matching checkout revision to reproduce the digests.

## Read the evidence

- `concept-audit.json` records each inventory ID and supplementary observation. Read `use` for the decision. A retrieval row retains its exclusion reason from training. `in_corpus` only indicates whether the preliminary JSONL included the ID.
- `concept-unassigned.json` provides page, URL, scope and search tags. Four pages have both a credited training frame and separately indexed artwork. On mobile 85, only the Pillar of Autumn bridge screenshots enter CE. The High Charity drawings remain available for lookup.
- `concept-halo1.json`, `concept-halo2.json` and `concept-halo3.json` report overall and per-host, per-setting estimates. `host_occupant_counts` records presence separately. Marines landing on an unidentified platform do not establish its builder.

The gallery title or an explicit frame credit determines the game. Mobile numbers only identify pages. The trainer excludes ambiguous frames, editorial Look summaries, unrelated rules, service documents and external references. A gallery observation uses the selected descriptive sentence, leaving out the author's suggested design response. The host comes from the site reading. Setting uses the first matching category in water, interior, terrain, unknown order.

Each title group contributes one vote per cell, divided across its observations. A Beta(1,1) prior smooths the fractional mention counts. `mentions` counts rows and `mention_groups` counts distinct groups. Fewer than two mentioning groups yield null `mean` and `sd`. Overall rates are descriptive. A missing mention says nothing about whether an object existed. Posterior spread omits caption selection, correlated drafts and attribution errors.

Coverage is uneven. CE lacks a comparable design gallery. The six X40 beats share one vote. No camp motif has direct support in the selected readings, and no observation establishes both a Forerunner host and human or Covenant occupation.

## Supplementary observations

The current audit requires `study-01` through `study-06` and `x40-01` through `x40-06`. Their sources are [Forerunner architecture](../../../content/reference/encyclopedia/forerunner/forerunner-architecture.md) and [human expeditions](../../../content/reference/encyclopedia/human/human-expeditions.md). Use a repository-relative article path with an optional heading fragment. Copy the trimmed second table cell exactly into `text`. The first cell supplies the titled architecture evidence. X40 uses its sheet references in the third cell and the article's first-game attribution.

Adding arbitrary JSONL rows does not expand the fit. To extend it, add a reviewed observation with a unique ID, register it in `audit` and check its title, host, occupants and group in `addenda`. Keep related views in one group. X40 occupation depends on beat order, so review that rule before expanding the range. Leave ambiguous work in the retrieval index. Add tests for source matching and split isolation, then inspect the audit and group counts before using an updated profile.
