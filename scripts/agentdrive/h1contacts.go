package main

import (
	"fmt"
	"math"
	"os"
)

// h1-opening-contacts: check the CE landing sites through the same game
// socket as h1-boot-sweep.sh (docs/games/h1-runtime/parity.md).
//
//	h2-agentdrive h1-opening-contacts H2BIN SOCKET LEVEL    (LEVEL: a30 or a50)
//
// Exit 0 when every landing site checks out, 1 otherwise.

type contactRay struct {
	start, delta [3]float64
	expected     float64
}

// World-space intersections of the original collision surfaces. Check the
// roof and side of the a30 hull, then four different a50 rocks. A plain
// terrain hit beneath a prop is a miss even if the trace reports a surface.
var contactRays = map[string][]contactRay{
	"a30": {
		{[3]float64{31.48, -102.57, 64}, [3]float64{0, 0, -7}, 59.71209},
		{[3]float64{31.33, -101.57, 64}, [3]float64{0, 0, -7}, 59.53921},
		{[3]float64{31.63, -103.57, 64}, [3]float64{0, 0, -7}, 59.75933},
		{[3]float64{32.52, -102.57, 59.4}, [3]float64{-1.5, 0, 0}, 32.20230},
		{[3]float64{32.52, -103.57, 59.4}, [3]float64{-1.5, 0, 0}, 32.25947},
		{[3]float64{32.52, -101.57, 59.4}, [3]float64{-1.5, 0, 0}, 31.90064},
	},
	"a50": {
		{[3]float64{28.299, -26.690, 94}, [3]float64{0, 0, -10}, 88.70098},
		{[3]float64{34.959, -21.18, 94}, [3]float64{0, 0, -10}, 89.51396},
		{[3]float64{33, -28.604, 88.5}, [3]float64{6, 0, 0}, 35.85657},
		{[3]float64{8.335, -29.5, 87.52}, [3]float64{0, 5.5, 0}, -27.35145},
	},
}

// rayHitOK reports whether a collision.trace reply is the expected
// instance hit at `expected` along the ray's axis.
func rayHitOK(stem string, r contactRay, hit Obj) bool {
	axis := 0
	for i, d := range r.delta {
		if d != 0 {
			axis = i
			break
		}
	}
	point, ok := opt(hit, "position").(Arr)
	if opt(hit, "at", "map") != stem || !isNum(opt(hit, "hit_type")) || num(opt(hit, "hit_type")) != 3 ||
		!ok || len(point) == 0 || len(point) <= axis {
		return false
	}
	return math.Abs(num(point[axis])-r.expected) <= 0.003
}

// marinesBeside are the dead Marines the a30 opening places by the wreck:
// team 2, no player, within 5 units of the first ray's origin.
func marinesBeside(sample Obj) (marines []Obj) {
	for _, o := range asArr(get(sample, "objects")) {
		obj := asObj(o)
		if num(get(obj, "unit", "team")) == 2 && get(obj, "unit", "player") == nil &&
			dist(vec(get(obj, "position")), []float64{31.48, -102.57, 58.65}) < 5 {
			marines = append(marines, obj)
		}
	}
	return
}

// checkContacts runs the checks for one level. It prints one line per
// failure and returns whether all passed.
func checkContacts(stem string, call Call) bool {
	passed := true
	for _, r := range contactRays[stem] {
		// Terrain and structure instances, excluding water and object proxies.
		hit := call("collision.trace", Obj{"start": floats(r.start[:]...), "delta": floats(r.delta[:]...), "flags": 5.0})
		if !rayHitOK(stem, r, hit) {
			axis := 0
			for i, d := range r.delta {
				if d != 0 {
					axis = i
					break
				}
			}
			fmt.Printf("Expected instance at axis %d = %v from %v, got %s\n", axis, r.expected, r.start, repr(hit))
			passed = false
		}
	}
	if stem == "a30" {
		sample := call("sim.objects", Obj{"kinds": Arr{"bipd"}})
		// The three automatic placements by the wreck are independent
		// of the extra bodies created later by setup_dead.
		marines := marinesBeside(sample)
		dead := true
		for _, m := range marines {
			if !truthy(get(m, "vitality", "depleted")) {
				dead = false
			}
		}
		if opt(sample, "at", "map") != stem || len(marines) < 3 || !dead {
			fmt.Println("Expected dead Marines beside the wreck", repr(marines))
			passed = false
		}
	}
	return passed
}

func runH1OpeningContacts(args []string) int {
	if len(args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: h1-opening-contacts H2BIN SOCKET LEVEL")
		return 2
	}
	h2, socket, level := args[0], args[1], args[2]
	if _, ok := contactRays[level]; !ok {
		fmt.Fprintf(os.Stderr, "h1-opening-contacts: no landing rays for %q (a30 or a50)\n", level)
		return 2
	}
	call := agentCaller(h2, socket, 60, nil)
	ok := false
	if err := try(func() { ok = checkContacts(level, call) }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	if ok {
		return 0
	}
	return 1
}

// h1-boot-landing: the check h1-boot-sweep.sh runs after a campaign level's
// landing (it replaced an inline script): the player was not interrupted by a
// checkpoint rewind.
//
//	h2-agentdrive h1-boot-landing WAIT.json LANDING.json
//
// Exit 0 when both replies are the same activation, the second in
// gameplay and at least 240 ticks after the first.
func landingHeld(before, after Obj) bool {
	b, a := get(before, "at"), get(after, "at")
	return opt(b, "activation") == opt(a, "activation") && opt(a, "phase") == "gameplay" &&
		isNum(opt(a, "tick")) && isNum(opt(b, "tick")) && num(opt(a, "tick")) >= num(opt(b, "tick"))+240
}

func runH1BootLanding(args []string) int {
	if len(args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: h1-boot-landing WAIT.json LANDING.json")
		return 2
	}
	var replies [2]Obj
	for i, path := range args {
		b, err := os.ReadFile(path)
		if err != nil {
			fmt.Fprintln(os.Stderr, err)
			return 1
		}
		replies[i] = decodeReply("h1-boot-landing", string(b))
	}
	if err := try(func() {
		if !landingHeld(replies[0], replies[1]) {
			fail("landing not held")
		}
	}); err != nil {
		return 1
	}
	return 0
}
