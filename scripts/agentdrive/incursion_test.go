package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func incGoodTrace(seed float64) []Obj {
	rows := []Obj{{"kind": "run"}, {"kind": "canyon", "epoch": 3.0}}
	for i := 1.0; i <= 4; i++ {
		rows = append(rows, Obj{"kind": "reveal", "index": i}, Obj{"kind": "crew_activated", "index": i},
			Obj{"kind": "crew_retired", "index": i})
	}
	return append(rows,
		Obj{"kind": "extraction", "index": 4.0, "why": "court", "at": floats(1, 2, 3)},
		Obj{"kind": "summary", "summary": Obj{"seed": seed, "merit": 900.0}},
		Obj{"kind": "end", "state": "completed"})
}

func incAll(v float64) (map[int]float64, map[int]int) {
	moved, shots := map[int]float64{}, map[int]int{}
	for i := 0; i <= 4; i++ {
		moved[i], shots[i] = v, 4
	}
	return moved, shots
}

func incFailed(checks Arr) []string {
	var out []string
	for _, c := range checks {
		if opt(c, "ok") != true {
			out = append(out, strOr(opt(c, "name"))+": "+strOr(opt(c, "detail")))
		}
	}
	return out
}

func TestIncursionAWholeRunPassesEveryCheck(t *testing.T) {
	moved, shots := incAll(3)
	if bad := incFailed(incEvaluate(incGoodTrace(42), 42, moved, shots)); len(bad) > 0 {
		t.Fatalf("unexpected failures %v", bad)
	}
}

func TestIncursionEachMissingGuaranteeFailsItsOwnCheck(t *testing.T) {
	moved, shots := incAll(3)
	drop := func(kind string, index float64) []Obj {
		var out []Obj
		for _, r := range incGoodTrace(42) {
			if r["kind"] == kind && (index == 0 || r["index"] == index) {
				continue
			}
			out = append(out, r)
		}
		return out
	}
	cases := map[string][]Obj{
		"destinations_published": drop("reveal", 3),
		"encounters_started":     drop("crew_activated", 4),
		"encounters_stopped":     drop("crew_retired", 4),
		"extraction_offered":     drop("extraction", 0),
		"summary_with_seed":      incGoodTrace(41),
		"director_kept_running": append(drop("end", 0), Obj{"kind": "end", "state": "failed",
			"error": "destination 3: 3 fallbacks all failed"}),
	}
	for name, rows := range cases {
		bad := incFailed(incEvaluate(rows, 42, moved, shots))
		if len(bad) != 1 || !strings.HasPrefix(bad[0], name+":") {
			t.Errorf("%s: failures %v", name, bad)
		}
	}
	still, _ := incAll(0.4)
	if bad := incFailed(incEvaluate(incGoodTrace(42), 42, still, shots)); len(bad) != 1 ||
		!strings.HasPrefix(bad[0], "squads_moved_on_live_ground") {
		t.Errorf("still crews: %v", bad)
	}
	_, few := incAll(3)
	few[2] = 3
	if bad := incFailed(incEvaluate(incGoodTrace(42), 42, moved, few)); len(bad) != 1 ||
		!strings.HasPrefix(bad[0], "four_views_per_place") {
		t.Errorf("missing capture: %v", bad)
	}
}

func TestIncursionTraceTailKeepsAPartialLineForTheNextPoll(t *testing.T) {
	path := filepath.Join(t.TempDir(), "incursion.jsonl")
	if err := os.WriteFile(path, []byte("{\"kind\":\"run\"}\n{\"kind\":\"can"), 0o644); err != nil {
		t.Fatal(err)
	}
	tr := &incTrace{path: path}
	tr.poll()
	if len(tr.rows) != 1 {
		t.Fatalf("rows %v", tr.rows)
	}
	f, _ := os.OpenFile(path, os.O_APPEND|os.O_WRONLY, 0)
	f.WriteString("yon\",\"epoch\":7}\n")
	f.Close()
	tr.poll()
	if len(tr.rows) != 2 || tr.rows[1]["kind"] != "canyon" {
		t.Fatalf("rows %v", tr.rows)
	}
}

func TestIncursionTheTraceLineNamesTheRunDirectory(t *testing.T) {
	line := "play: neural Incursion with native crews, responsive ranking, seed 7, forcing {\"island\":true}, trace /Users/x/Library/Application Support/h2/director/incursion/play-1-2"
	m := incTraceLine.FindStringSubmatch(line)
	if m == nil || m[1] != "/Users/x/Library/Application Support/h2/director/incursion/play-1-2" {
		t.Fatalf("match %v", m)
	}
}

func TestIncursionFlagsNeedASeedAndAPairedAttach(t *testing.T) {
	for _, bad := range [][]string{{}, {"--seed", "-1"}, {"--seed", "1", "--socket", "s"}, {"--seed", "1", "x"}} {
		if _, err := incParse("incursion-run", bad, false); err == nil {
			t.Errorf("%v parsed", bad)
		}
	}
	o, err := incParse("incursion-run", []string{"--seed", "4294967295", "--force", "island,causeway"}, false)
	if err != nil || o.seed != 4294967295 || o.force != "island,causeway" {
		t.Fatalf("%+v %v", o, err)
	}
	if _, err := incParse("incursion-suite", []string{"--seed", "1"}, true); err == nil {
		t.Error("the suite took a seed")
	}
}

// A slow game gets its limit in game seconds, not wall seconds.
func TestIncWindowCountsGameTime(t *testing.T) {
	ticks := 0.0
	r := &incRun{call: func(method string, _ Obj) Obj {
		return Obj{"at": Obj{"ticks": ticks}}
	}}
	w := r.window(1)
	w.wall = w.wall.Add(-2 * time.Second) // two wall seconds gone
	ticks = 15                            // half a game second
	if r.over(w) {
		t.Fatal("over after half a game second")
	}
	ticks = 30
	if !r.over(w) {
		t.Fatal("not over after a game second")
	}
	w.wall = w.wall.Add(-10 * time.Second) // the game stopped ticking
	ticks = 0
	if !r.over(w) {
		t.Fatal("no wall cap")
	}
	if r.over(window{wall: time.Now(), secs: 5}) {
		t.Fatal("a wall window closed early")
	}
}
