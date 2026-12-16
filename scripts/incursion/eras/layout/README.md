# Turning shelf study

This standalone Go tool proposes a section in metres with Z up. It writes one JSON document to stdout. It has no connection to live publication or the running game.

From the checkout root, provide one game, one occupant and a decimal seed.

```sh
go run scripts/incursion/eras/layout/main.go -dir "$RUSH_KEEP/corpus/eras" -game halo2 -occupant covenant -seed 42
```

The input directory contains `architecture.json` and the selected `concept-halo1.json`, `concept-halo2.json` or `concept-halo3.json`. Its parent contains Studio’s three model receipts, `ancient-brief.json`, `alien-brief.json` and `field-brief.json`. Their declared SHA-256 fields must match the study and the pins in `main.go`. This checks receipt identity only. Studio owns the canonical content hash.

The seed specifies approach, turn, height, supports and projection. The selected game's Forerunner terrain cell can adjust rise, overhang and approach setback only when at least two title groups mention the respective motif. Null evidence leaves the authored values alone. No broader cell supplies a fallback. The revised three profiles all abstain, so equal seeds give identical route coordinates across all three games. The `authored_section` differs by design. CE pairs a narrow blade with a deeper bridge end. Halo 2 carries one root through the slab beside three ascending tiers. Halo 3 spaces three modules around an open fourth bay. These are original sections derived from visual studies, with authored dimensions. Camp choice is explicit.

* `human` places a canvas fly and two cases in the lee. The apron remains clear.
* `covenant` places a curved receiving ramp under a bowed shell. The ramp rises to the top of a solid plinth. Its final cross-section meets the east edge of the plinth, giving a level westward landing.

Subtract the lift at rest from the lower floor before raising it. Part envelopes reserve space. The plinth fills its envelope. Interpolate the ramp and shell on their circular arcs. The proposal validates bounds and contact, without proving engine collision, visibility, navigation, squad placement or visual quality.

Run the fixture tests independently of any private inputs.

```sh
go test scripts/incursion/eras/layout/main.go scripts/incursion/eras/layout/main_test.go
```

Add `-args -samples "$RUSH_KEEP/corpus/eras"` to validate the private inputs and write paired examples for seeds 42 and 71 under `layouts/`.
