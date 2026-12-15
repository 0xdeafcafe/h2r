package main

import (
	"fmt"
	"math"
	"testing"
)

func TestClearanceAndCoverBoundaries(t *testing.T) {
	for _, tc := range []struct {
		left, right, ceiling string
		bin, hit             int
	}{
		{"0.99", "2", "16", 0, 1},
		{"1", "null", "16.0001", 1, 0},
		{"3", "2", "null", 2, 0},
		{"null", "4", "15.999", 3, 1},
		{"8", "17", "30", 4, 0},
		{"null", "16", "16", 4, 1},
		{"16.0001", "20", "17", 5, 0},
		{"null", "null", "null", 5, 0},
	} {
		data := fmt.Sprintf(`{"map":"midship","faction":"covenant","left":%s,"right":%s,"ceiling":%s}`, tc.left, tc.right, tc.ceiling)
		points, _, _ := observations([]byte(data))
		if got := points[0]; got.bin != tc.bin || got.hit != tc.hit {
			t.Errorf("%s gave %+v, want bin %d hit %d", data, got, tc.bin, tc.hit)
		}
	}
}

func TestWholeMapHoldout(t *testing.T) {
	points := []point{{"a", 0, 2, 1}, {"a", 0, 2, 1}, {"b", 2, 3, 0}, {"c", 1, 2, 1}, {"c", 1, 4, 0}}
	held := train(points, "c")
	if held != train(points[:3], "") {
		t.Fatal("excluded map changed fitted weights or baselines")
	}
	if held.Prior != .5 || held.ByBin[2] != 1 || held.ByBin[4] != held.Prior {
		t.Fatalf("incorrect map weighting or missing-bin fallback: %v %v", held.Prior, held.ByBin)
	}
	if score(points[:2], []string{"a"}) != nil {
		t.Fatal("one map cannot validate")
	}
	metrics := score(points, []string{"a", "b", "c"}).(dict)
	fold := metrics["folds"].(map[string]any)["c"].(dict)
	if fold["unseen_faction_rows"] != 2 || fold["prior_brier"] != .25 || fold["clearance_only_brier"] != .125 {
		t.Fatalf("holdout fold: %v", fold)
	}
}

func TestProbabilities(t *testing.T) {
	model := train([]point{{"a", 0, 1, 1}, {"b", 1, 2, 0}, {"c", 2, 4, 1}}, "")
	for f := range names {
		_, joint := model.Weights.predict(f)
		total := 0.
		for _, pair := range joint {
			p := conditional(pair)
			if !(pair[0] > 0 && pair[1] > 0 && p >= 0 && p <= 1) {
				t.Fatalf("%v is not a valid probability pair", pair)
			}
			total += pair[0] + pair[1]
		}
		if math.Abs(total-1) > 1e-12 {
			t.Fatalf("joint probability mass %.17g", total)
		}
	}
}
