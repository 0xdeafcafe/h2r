package main

import (
	"strings"
	"testing"
)

func turretSamples(n int, turretZ, crateZ float64) []Obj {
	var out []Obj
	for i := 0; i < n; i++ {
		out = append(out, Obj{"tick": float64(i * 30),
			"turret": Obj{"pos": floats(1, 2, turretZ)},
			"crate":  Obj{"pos": floats(1, 2, crateZ)}})
	}
	return out
}

const goodLog = "x " + turretRan + " y"

func TestTurretVerdict(t *testing.T) {
	settled := []float64{1, 2, 5}
	if !turretVerdict(turretSamples(21, 5, 6.5), settled, goodLog, 0.02, 0.5) {
		t.Fatal("a resting crate on a resting turret passes")
	}
	cases := map[string]struct {
		s   []Obj
		log string
	}{
		"crate beside the turret": {turretSamples(21, 5, 4), goodLog},
		"turret sinks":            {turretSamples(21, 3, 6.5), goodLog},
		"no vehicle step in log":  {turretSamples(21, 5, 6.5), "nothing"},
		"structure gap":           {turretSamples(21, 5, 6.5), goodLog + turretNoStructure},
		"panic":                   {turretSamples(21, 5, 6.5), goodLog + "panicked at x"},
	}
	for name, c := range cases {
		if turretVerdict(c.s, settled, c.log, 0.02, 0.5) {
			t.Errorf("%s must fail", name)
		}
	}
}

func TestTurretVerdictMovingAndMissing(t *testing.T) {
	s := turretSamples(21, 5, 6.5)
	for i := 11; i < 21; i++ {
		s[i]["crate"] = Obj{"pos": floats(1, 2, 6.5+0.1*float64(i-10))}
	}
	if turretVerdict(s, []float64{1, 2, 5}, goodLog, 0.02, 100) {
		t.Fatal("a crate that keeps moving fails")
	}
	s = turretSamples(3, 5, 6.5)
	s[1]["turret"] = Obj{"error": "gone"}
	if turretVerdict(s, []float64{1, 2, 5}, goodLog, 0.02, 0.5) {
		t.Fatal("an object that left the world fails")
	}
}

func TestTurretFindTag(t *testing.T) {
	list := func(method string, p Obj) Obj {
		return Obj{"tags": Arr{Obj{"name": `halo1\a`}, Obj{"name": "x c gun turret"}}}
	}
	if got := turretFindTag(list, "vehi", func(n string) bool { return strings.Contains(n, "c gun turret") }); got != "x c gun turret" {
		t.Fatal(got)
	}
	bare := func(method string, p Obj) Obj { return Obj{"_": Arr{Obj{"name": "n"}}} }
	if got := turretFindTag(bare, "bloc", func(string) bool { return true }); got != "n" {
		t.Fatal(got)
	}
}
