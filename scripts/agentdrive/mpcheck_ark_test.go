package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"regexp"
	"testing"
)

const mpaChapter = "070_chapter_installation"

// mpaNorm round-trips a value through JSON so fixtures hold what the
// agent API would decode.
func mpaNorm(v any) any {
	b, err := json.Marshal(v)
	if err != nil {
		panic(err)
	}
	var out any
	if err := json.Unmarshal(b, &out); err != nil {
		panic(err)
	}
	return out
}

// mpaGame accepts only player position changes. All game observations are
// fixtures.
type mpaGame struct {
	frame   string
	defect  string
	tick    int
	step    int
	log     []Obj
	saved   bool
	slot    any
	arrival bool
	squads  []Obj
}

func newMpaGame(t *testing.T, folder, defect string) *mpaGame {
	g := &mpaGame{frame: filepath.Join(folder, "frame.png"), defect: defect, tick: 220, step: -1}
	if err := os.WriteFile(g.frame, []byte("fixture"), 0o644); err != nil {
		t.Fatal(err)
	}
	for i, row := range mpaArkRows {
		g.squads = append(g.squads, Obj{"index": i, "name": row.name, "starts": row.starts, "actors": 0})
	}
	for i := 0; i < 2; i++ {
		g.event(fmt.Sprintf("cs_lz_pelican_%d_landing", i), 203, Arr{fmt.Sprintf("0x%x", i+100)}, 16, true)
	}
	return g
}

// event logs a call; result is nil, a bool (boolean) or an int (short).
func (g *mpaGame) event(script string, index int, args Arr, tick int, result ...any) {
	var out any
	if len(result) > 0 {
		if b, ok := result[0].(bool); ok {
			out = Obj{"type": "boolean", "value": b}
		} else {
			out = Obj{"type": "short", "value": result[0]}
		}
	}
	g.log = append(g.log, Obj{"seq": len(g.log), "tick": tick, "index": index, "args": args, "script": script, "result": out})
}

func (g *mpaGame) advance(ticks int) {
	g.tick += ticks
	switch {
	case g.step == -1 && g.tick >= 900 && !g.arrival:
		g.arrival = true
		for i := 0; i < 2; i++ {
			script := fmt.Sprintf("cs_lz_pelican_%d_landing", i)
			unit := fmt.Sprintf("0x%x", i+100)
			at := 600
			if g.defect == "early" {
				at = 100
			}
			at += i * 120
			g.event(script, 207, Arr{unit}, at, true)
			progress := 100
			if g.defect == "stalled" {
				progress = 0
			}
			g.event(script, 199, Arr{unit}, at, progress)
		}
		g.event(mpaChapter, 588, Arr{}, 823)
		g.event(mpaChapter, 751, Arr{"0"}, 823)
		g.slot = 0
	case g.step == 3 && g.saved && g.defect != "stale":
		g.slot = 1
	case g.step >= 0:
		volume := mpaArkGates[g.step].volume
		script := "b1_player_progression"
		if g.step == 0 || g.step == 2 || g.step == 3 || g.step == 4 {
			script = "lz_player_progression"
		}
		g.event(script, 33, Arr{fmt.Sprintf("0x%x", volume)}, g.tick-12, g.defect != "no_hit")
		if g.defect == "early_actor" && g.step == 1 {
			g.squads[1]["actors"] = 1
		}
		if g.defect == "early_place" && g.step == 1 {
			g.event("bowl_1", 290, Arr{"0x0"}, g.tick-1)
		}
		if g.step == 3 && !g.saved {
			g.saved = true
			g.event("bowl_1", 588, Arr{}, g.tick-10)
			actors := []int{5, 3, 2, 2, 2, 1, 0, 2}
			for n, index := range []int{0, 1, 2, 3, 4, 5, 7} {
				tick := g.tick - 10 + n
				if g.defect == "burst" {
					tick = g.tick - 10
				}
				g.event("bowl_1", 290, Arr{fmt.Sprintf("0x%x", index)}, tick)
				g.squads[index]["actors"] = actors[index]
			}
			if g.defect == "missing" {
				g.squads[1]["actors"] = g.squads[1]["actors"].(int) - 1
			}
		}
	}
}

func (g *mpaGame) call(method string, params Obj) Obj {
	p := mpaNorm(params)
	if params == nil {
		p = Obj{}
	}
	pm := p.(Obj)
	idx := g.step
	if idx < 0 {
		idx = len(mpaArkGates) - 1 // Python's GATES[-1]
	}
	var out any
	switch method {
	case "session.status":
		out = Obj{"at": Obj{"mode": "campaign", "phase": "gameplay", "map": "070_waste"}}
	case "edit.tags":
		out = Obj{"scenario": 1, "tags": Arr{Obj{"tag": 1, "name": `halo3\levels\solo\070_waste\070_waste`}}}
	case "session.wait":
		g.advance(intv(get(pm, "until", "ticks")))
		out = Obj{}
	case "sim.state.set":
		g.step++
		want := mpaNorm(Obj{"player": "player.0", "exact": true, "pos": mpaArkGates[g.step].pos[:]})
		if !reflect.DeepEqual(pm, want) {
			panic(fmt.Sprintf("unexpected sim.state.set %v", pm))
		}
		out = Obj{}
	case "sim.view":
		gate := mpaArkGates[idx]
		out = Obj{"player": Obj{"0": Obj{"unit": "abc", "health": 1, "physics": Obj{"airborne": false},
			"pos": []float64{gate.pos[0], gate.pos[1], gate.height}}}}
	case "collision.trace":
		if get(pm, "flags") != 1.0 || !reflect.DeepEqual(get(pm, "delta"), Arr{0.0, 0.0, -1.0}) {
			panic("unexpected collision.trace")
		}
		start := vec(get(pm, "start"))
		floor, found := 0.0, false
		for _, gate := range mpaArkGates {
			if gate.pos[0] == start[0] && gate.pos[1] == start[1] {
				floor, found = gate.height, true
				break
			}
		}
		if !found {
			panic("no gate for trace")
		}
		extra := 0.0
		if g.defect == "floor" {
			extra = 0.1
		}
		out = Obj{"hit_type": 1, "fraction": start[2] - floor + extra}
	case "hs.globals":
		lz, bowl := 0, 0
		if g.step >= 0 {
			lz, bowl = mpaArkGates[g.step].lz, mpaArkGates[g.step].bowl
		}
		if g.defect == "bypass" && g.step == 6 {
			bowl = 40
		}
		list := Arr{
			Obj{"name": "g_insertion_index", "value": Obj{"number": 1}},
			Obj{"name": "s_lz_progression", "value": Obj{"number": lz}},
			Obj{"name": "s_b1_progression", "value": Obj{"number": bowl}},
		}
		for i := 0; i < 2; i++ {
			list = append(list, Obj{"name": fmt.Sprintf("b_lz_pelican_%d_arrived", i),
				"value": Obj{"boolean": g.arrival && g.defect != "timeout"}})
		}
		out = Obj{"globals": list}
	case "hs.calls":
		skip := 0
		if g.defect == "lost" {
			skip = 1
		}
		out = Obj{"calls": g.log[intv(get(pm, "since"))+skip:], "next": len(g.log)}
	case "hs.faults":
		if g.defect == "fault" {
			out = Obj{"faults": Arr{"VM fault"}}
		} else {
			out = Obj{"faults": Arr{}}
		}
	case "campaign.checkpoint":
		out = Obj{"tick": g.tick, "slot": g.slot, "valid": Arr{g.slot != nil, g.slot == 1},
			"save_level": 0, "saving": false, "revert_requested": false}
	case "world.ai":
		actors := Arr{}
		for _, s := range g.squads {
			for i := 0; i < s["actors"].(int); i++ {
				unit := fmt.Sprintf("%d.%d", s["index"], i)
				if g.defect == "duplicate" {
					unit = "same"
				}
				actors = append(actors, Obj{"unit": unit, "squad": s["index"]})
			}
		}
		out = Obj{"globals": Obj{"on": true, "initialised": true}, "actors": actors}
	case "sim.ai.squads":
		out = Obj{"squads": g.squads}
	case "render.capture":
		out = Obj{"path": g.frame}
	default:
		panic(fmt.Sprintf("unexpected API method %s", method))
	}
	return mpaNorm(out).(Obj)
}

func mpaVerify(t *testing.T, defect, failure, caseName string) {
	t.Helper()
	folder := t.TempDir()
	game := newMpaGame(t, folder, defect)
	err := try(func() { arkBowl(game.call, caseName, folder) })
	if failure != "" {
		if err == nil {
			t.Fatalf("%s: expected failure matching %q, got none", defect, failure)
		}
		if !regexp.MustCompile(failure).MatchString(err.Error()) {
			t.Fatalf("%s: error %q does not match %q", defect, err, failure)
		}
	} else if err != nil {
		t.Fatalf("unexpected failure: %v", err)
	}
	raw, rerr := os.ReadFile(filepath.Join(folder, "halo1-ark-bowl.json"))
	if rerr != nil {
		t.Fatal(rerr)
	}
	var report Obj
	if err := json.Unmarshal(raw, &report); err != nil {
		t.Fatal(err)
	}
	if report["complete"] != (failure == "") {
		t.Fatalf("complete = %v for failure %q", report["complete"], failure)
	}
	if failure != "" {
		return
	}
	if game.slot != 1 {
		t.Fatalf("slot = %v, want 1", game.slot)
	}
	var labels []string
	for _, row := range asArr(report["samples"]) {
		label := str(get(row, "label"))
		if regexp.MustCompile(`^[0-9]+$`).MatchString(label) {
			labels = append(labels, label)
		}
	}
	want := []string{"136", "139", "137", "274", "275", "138", "140", "273", "215", "141"}
	if !reflect.DeepEqual(labels, want) {
		t.Fatalf("labels %v, want %v", labels, want)
	}
	pngs, _ := filepath.Glob(filepath.Join(folder, "halo1-ark-*.png"))
	if len(pngs) != 3 {
		t.Fatalf("%d frames, want 3: %v", len(pngs), pngs)
	}
}

func TestArkBowlNormalAndDelayedCheckpoint(t *testing.T) {
	mpaVerify(t, "", "", "halo1:halo3/070_waste")
}

func TestArkBowlAfterFloodgateKeepsTheArkSession(t *testing.T) {
	mpaVerify(t, "", "", "halo1:halo3/050_floodvoi")
}

func TestArkBowlIncompleteOrFalseProofNeverPasses(t *testing.T) {
	for _, c := range [][2]string{
		{"timeout", "arrival flags"}, {"stalled", "touchdown"}, {"early", "touchdown"},
		{"bypass", "controls"}, {"no_hit", "volume test"}, {"early_place", "before LZ"},
		{"early_actor", "live Bowl 1 actors"}, {"burst", "sequence"}, {"missing", "actors"}, {"duplicate", "repeated"},
		{"stale", "completed checkpoint"}, {"floor", "collision floor"},
		{"lost", "call history"}, {"fault", "script fault"},
	} {
		t.Run(c[0], func(t *testing.T) { mpaVerify(t, c[0], c[1], "halo1:halo3/070_waste") })
	}
}

func TestPathBPools(t *testing.T) {
	row := Obj{"actors": Obj{"sq_pb_jackal_03": 2, "sq_pb_jackal_12_heroic": 1}}
	if err := try(func() { checkPathBPools(row) }); err != nil {
		t.Fatal(err)
	}
	row = Obj{"actors": Obj{"sq_pb_jackal_03": 2, "sq_pb_jackal_12": 0}}
	if err := try(func() { checkPathBPools(row) }); err == nil {
		t.Fatal("pool 10-16 has no living Jackals")
	}
}
