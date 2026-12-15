package main

import (
	"bytes"
	"math"
	"testing"
)

func TestSymmetricCappedFeaturesAndBaselineBoundaries(t *testing.T) {
	inf := math.Inf(1)
	for _, c := range []struct {
		d   float64
		bin int
	}{{0, 0}, {1, 1}, {2, 2}, {4, 3}, {8, 4}, {16, 4}, {16.01, 5}, {inf, 5}} {
		p := observe("map", c.d, inf, 16)
		if p != observe("map", inf, c.d, 16) || p.bin != c.bin || p.hit != 1 || p.x[1] != 1 {
			t.Fatal(p)
		}
		if p.x != observe("other", c.d, 16, inf).x {
			t.Fatal("map identity or ceiling leaked into inputs")
		}
	}
	if observe("m", 0, inf, inf).hit != 0 || observe("m", 0, 1, 16.01).hit != 0 {
		t.Fatal("classified distant ceiling as cover")
	}
}
func TestEqualMapWeightAndExclusion(t *testing.T) {
	a := observe("one", .5, 2, 1)
	b := observe("two", .5, 2, 22)
	c := observe("held", 4, 6, 1)
	m := train([]point{a, b, b, b, c}, "held")
	if math.Abs(m.prior-.5) > 1e-12 || math.Abs(m.baseline[0]-.5) > 1e-12 || m.baseline[3] != m.prior {
		t.Fatal("incorrect map weighting or empty-bin fallback")
	}
	if m != train([]point{a, b, b, b}, "") {
		t.Fatal("excluded point changed fit")
	}
}
func TestStrictRaysOptionalFaction(t *testing.T) {
	row := []byte(`{"map":"M","id":"a","left":1,"right":null,"ceiling":null}`)
	p, err := parse(row)
	if err != nil || len(p) != 1 || p[0] != observe("m", 1, math.Inf(1), math.Inf(1)) {
		t.Fatal(p, err)
	}
	for _, bad := range [][]byte{nil, bytes.Join([][]byte{row, row}, []byte("\n")), bytes.Replace(row, []byte(`"right":null,`), nil, 1), bytes.Replace(row, []byte(":1"), []byte(":-1"), 1)} {
		if _, err := parse(bad); err == nil {
			t.Fatalf("accepted %s", bad)
		}
	}
}
func TestHoldoutBrierAndReplay(t *testing.T) {
	rows := []point{observe("a", 1, 4, 0), observe("b", 1, 4, 17), observe("b", 1, 4, 20)}
	v := evaluate(rows, []string{"a", "b"})
	if v["clearance_only_brier"] != 1.0 || v["brier"].(float64) < .25 {
		t.Fatal(v)
	}
	data := []byte(`{"map":"a","left":1,"right":3,"ceiling":null}
{"map":"b","left":2,"right":3,"ceiling":1}`)
	a, err := profile(data)
	if err != nil {
		t.Fatal(err)
	}
	b, err := profile(data)
	if err != nil || !bytes.Equal(a, b) {
		t.Fatal("replay", err)
	}
}
