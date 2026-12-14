package main

import "testing"

func TestRayHit(t *testing.T) {
	r := contactRays["a30"][0]
	hit := func(z float64, typ float64, m string) Obj {
		return Obj{"at": Obj{"map": m}, "hit_type": typ, "position": Arr{31.48, -102.57, z}}
	}
	if !rayHitOK("a30", r, hit(59.712, 3, "a30")) {
		t.Fatal("a hit within 0.003 passes")
	}
	if rayHitOK("a30", r, hit(59.72, 3, "a30")) || rayHitOK("a30", r, hit(59.712, 2, "a30")) ||
		rayHitOK("a30", r, hit(59.712, 3, "a50")) || rayHitOK("a30", r, Obj{"at": Obj{"map": "a30"}}) {
		t.Fatal("wrong distance, hit type, map or no position must fail")
	}
}

func TestMarines(t *testing.T) {
	o := func(team float64, player any, pos ...float64) any {
		return Obj{"unit": Obj{"team": team, "player": player}, "position": floats(pos...), "vitality": Obj{"depleted": true}}
	}
	sample := Obj{"objects": Arr{o(2, nil, 31, -102, 58), o(2, 0.0, 31, -102, 58), o(1, nil, 31, -102, 58), o(2, nil, 60, 0, 0)}}
	if got := marinesBeside(sample); len(got) != 1 {
		t.Fatalf("want one marine, got %d", len(got))
	}
}

func TestLandingHeld(t *testing.T) {
	at := func(act float64, phase string, tick float64) Obj {
		return Obj{"at": Obj{"activation": act, "phase": phase, "tick": tick}}
	}
	if !landingHeld(at(1, "gameplay", 10), at(1, "gameplay", 250)) {
		t.Fatal("held")
	}
	if landingHeld(at(1, "gameplay", 10), at(2, "gameplay", 250)) ||
		landingHeld(at(1, "gameplay", 10), at(1, "loading", 250)) ||
		landingHeld(at(1, "gameplay", 10), at(1, "gameplay", 249)) {
		t.Fatal("a new activation, another phase or too few ticks must fail")
	}
}
