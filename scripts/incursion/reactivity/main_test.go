package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"math"
	"testing"
)

func fixture(t *testing.T) (data, []uint32, []byte) {
	t.Helper()
	var b bytes.Buffer
	enc := json.NewEncoder(&b)
	for _, a := range arms {
		for s := 1; s >= 0; s-- {
			for i, p := range profiles {
				for slot := 1; slot <= 4; slot++ {
					v := float64(i) / 5
					layout := fmt.Sprintf("%s-%d", p, slot)
					err := enc.Encode(dict{"arm": a, "seed": s, "profile": p, "slot": slot, "layout": layout, "projection": layout, "attempt": 0, "reserve": false, "rejections": []string{}, "features": vector{v, v, v, v, float64(s), 0, 0}})
					if err != nil {
						t.Fatal(err)
					}
				}
			}
		}
	}
	rows, seeds, err := read(bytes.NewReader(b.Bytes()))
	if err != nil {
		t.Fatal(err)
	}
	return rows, seeds, b.Bytes()
}
func near(t *testing.T, x, want float64) {
	t.Helper()
	if math.Abs(x-want) > 1e-10 {
		t.Fatalf("got %g want %g", x, want)
	}
}
func TestBalanced(t *testing.T) {
	rows, seeds, _ := fixture(t)
	if seeds[0] != 0 || len(seeds) != 2 {
		t.Fatal(seeds)
	}
	report := report(rows, seeds)
	a := report["arms"].(dict)["A"].(dict)
	near(t, a["recovery"].(float64), 1)
	near(t, a["repeat_journey_rate"].(float64), 0)
	if a["distinct_layouts"] != 24 {
		t.Fatal(a)
	}
	for criterion, pass := range a["passes"].(dict) {
		if pass != true {
			t.Error(criterion)
		}
	}
	m := a["slots"].([]dict)[1]
	near(t, m["layout_bits"].(float64), math.Log2(6))
	near(t, m["profile_share"].(vector)[0], 1)
	near(t, m["seed_share"].(vector)[4], 1)
	near(t, m["profile_share"].(vector)[5], 0)
	near(t, report["A_vs_D"].(dict)["layout_agreement"].(float64), 1)
}
func TestHeldSeedAndTies(t *testing.T) {
	rows, seeds, _ := fixture(t)
	// Rotate labels by one on the second seed. Only a leaking classifier
	// can match these profiles by their own features.
	for i, p := range profiles {
		for slot := 1; slot <= 4; slot++ {
			k := key{"A", 1, p, slot}
			rows[k] = rows[key{"A", 0, profiles[(i+1)%6], slot}]
		}
	}
	near(t, recovery(rows, seeds, "A", 1), 0)
	for k, r := range rows {
		r.Features = make([]float64, 7)
		r.Layout = "flat"
		rows[k] = r
	}
	near(t, recovery(rows, seeds, "A", 1), 1./6)
	m, v, l := slotMetrics(rows, seeds, "A", 1)
	if v || l {
		t.Fatal(m)
	}
	near(t, m["layout_bits"].(float64), 0)
}
func TestProjectedRepeatsAndRetries(t *testing.T) {
	rows, seeds, _ := fixture(t)
	k := key{"A", 0, "neutral", 1}
	r := rows[k]
	r.Projection = rows[key{"A", 0, "neutral", 4}].Layout
	r.Attempt = 4
	r.Reserve = true
	rows[k] = r
	_, rate := variety(rows, seeds, "A")
	near(t, rate, 1./12)
	m, ok := failures(rows, seeds, "A")
	if ok || m["affected"] != 1 || m["reserves"] != 1 || m["rejections"] != 4 {
		t.Fatal(m)
	}
}
func TestRefuseIncompleteOrInvalid(t *testing.T) {
	_, _, raw := fixture(t)
	first := bytes.IndexByte(raw, '\n') + 1
	for _, b := range [][]byte{raw[first:], append(raw, raw[:first]...), bytes.Replace(raw, []byte(`"attempt":0`), []byte(`"attempt":4`), 1), bytes.Replace(raw, []byte(`"features":[0`), []byte(`"features":[null`), 1)} {
		if _, _, err := read(bytes.NewReader(b)); err == nil {
			t.Fatal("accepted invalid data")
		}
	}
}
