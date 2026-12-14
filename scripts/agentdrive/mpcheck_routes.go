package main

import (
	"fmt"
	"math"
	"sort"
	"strconv"
	"strings"
)

// The Sierra, Workertown, Crow's Nest and Warehouse route probes of the
// Halo 3 campaign check (port of scripts/h3-mp-check.py, lines 641-1370).
// Python names map to camelCase; `captures` is a directory path; an
// optional-RPC-timeout call passes "rpc_timeout" in its params (the caller
// consumes that key and does not send it to the game).

func mprSandbox(caseName string) string { return strings.SplitN(caseName, ":", 2)[0] }

func mprAppend(o Obj, key string, v any) { o[key] = append(asArr(o[key]), v) }

func mprSetDefault(o Obj, key string) Obj {
	if m, ok := o[key].(Obj); ok {
		return m
	}
	m := Obj{}
	o[key] = m
	return m
}

func mprEq(a, b any) bool { return repr(a) == repr(b) }

// mprNum is `x == v` for a value that may be None.
func mprNum(x any, v float64) bool { return isNum(x) && num(x) == v }

// mprBsp is `(bsp["active"], bsp["loaded"]) == (a, l)`.
func mprBsp(b any, a, l float64) bool {
	return mprNum(get(b, "active"), a) && mprNum(get(b, "loaded"), l)
}

func mprHealth(p any) float64 {
	h := opt(p, "health")
	if h == nil {
		return 0
	}
	return num(h)
}

// mprDead is `not player or player.get("health", 0) <= 0`.
func mprDead(p any) bool { return !truthy(p) || mprHealth(p) <= 0 }

func mprList(x any) Arr {
	if x == nil {
		return Arr{}
	}
	return asArr(x)
}

func mprCalls(call Call, builtin string) Arr {
	return asArr(get(call("hs.calls", Obj{"builtin": builtin}), "calls"))
}

func mprByScript(list Arr, script string) Arr {
	out := Arr{}
	for _, c := range list {
		if mprEq(opt(c, "script"), script) && opt(c, "script") != nil {
			out = append(out, c)
		}
	}
	return out
}

func mprRPC(call Call, method string, params Obj) Obj {
	p := Obj{"rpc_timeout": 5}
	for k, v := range params {
		p[k] = v
	}
	return call(method, p)
}

func mprTimeout(err error) bool { return strings.Contains(err.Error(), "timed out after") }

func mprSaveEvidence(path string, evidence Obj) { writeJSON(path, evidence, true) }

func mprCheckpointBusy(row Obj) bool {
	cp := get(row, "checkpoint")
	return truthy(get(cp, "saving")) || truthy(get(cp, "save_level"))
}

func mprAnyWritten(start Obj, rows Arr) bool {
	for _, r := range rows {
		if checkpointWritten(start, asObj(r)) {
			return true
		}
	}
	return false
}

// mprSeqCount is len({c["seq"] for r in samples for c in r["saves"]}).
func mprSeqCount(samples Arr) int {
	seen := map[string]bool{}
	for _, r := range samples {
		for _, c := range asArr(get(r, "saves")) {
			seen[repr(get(c, "seq"))] = true
		}
	}
	return len(seen)
}

// mprRouteIndexes is [v["index"] for v in route["route"] if v["trigger"] == name].
func mprRouteIndexes(route Obj, name string) []float64 {
	out := []float64{}
	for _, v := range asArr(get(route, "route")) {
		if mprEq(get(v, "trigger"), name) {
			out = append(out, num(get(v, "index")))
		}
	}
	return out
}

func mprSingleIndex(route Obj, name string, index float64) bool {
	got := mprRouteIndexes(route, name)
	return len(got) == 1 && got[0] == index
}

// mprSwitches is the route's switches whose predicate holds.
func mprSwitches(route Obj, pred func(Obj) bool) []Obj {
	out := []Obj{}
	for _, s := range mprList(opt(route, "switches")) {
		if pred(asObj(s)) {
			out = append(out, asObj(s))
		}
	}
	return out
}

func mprFromTo(s Obj, from, to float64) bool {
	return mprNum(get(s, "from"), from) && mprNum(get(s, "to"), to)
}

// sierraGates is the Sierra route's gate list: trigger, objective global
// ("" for none) and the value it must reach.
type sierraGate struct {
	trigger  string
	control  string
	expected int
}

func sierraGates(revert bool) []sierraGate {
	var gates []sierraGate
	for n := 1; n <= 11; n++ {
		gates = append(gates, sierraGate{fmt.Sprintf("tv_cc_%02d", n), "g_cc_obj_control", n})
	}
	if revert {
		// After the restore, reaching gate 02 a second time checks that
		// the restored objective thread can still advance.
		gates = append(gates[:2], append([]sierraGate{gates[1]}, gates[2:]...)...)
	}
	gates = append(gates, sierraGate{"tv_enc_jungle_walk", "", 0})
	for n := 1; n <= 8; n++ {
		name := fmt.Sprintf("tv_jw_%02d", n)
		if n == 6 {
			name = "tv_jw_06a"
		}
		gates = append(gates, sierraGate{name, "g_jw_obj_control", n})
	}
	return gates
}

// mprObjective is row["objectives"].get(control, -1).
func mprObjective(row Obj, control string) float64 {
	v, ok := get(row, "objectives").(Obj)[control]
	if !ok || v == nil {
		return -1
	}
	return num(v)
}

func mprIsClose(a, b, absTol float64) bool {
	return math.Abs(a-b) <= math.Max(1e-9*math.Max(math.Abs(a), math.Abs(b)), absTol)
}

// mprDoorOperandsBad is the door command check: two operands, the first a
// real object, the second the wanted position.
func mprDoorOperandsBad(c Obj, value float64) (bool, any) {
	args := mprList(opt(c, "args"))
	if len(args) != 2 {
		return true, args
	}
	first := "none"
	switch v := args[0].(type) {
	case string:
		first = strings.ToLower(v)
	case nil:
	default:
		first = repr(v)
	}
	if first == "none" || first == "0xffffffff" || first == "-1" {
		return true, args
	}
	var f float64
	if s, ok := args[1].(string); ok {
		p, err := strconv.ParseFloat(strings.TrimSpace(s), 64)
		if err != nil {
			fail("ValueError: could not convert string to float: %q", s)
		}
		f = p
	} else {
		f = num(args[1])
	}
	return !mprIsClose(f, value, 1e-5), args
}

func mprSortedSeqs(m map[int64]Obj) []int64 {
	keys := make([]int64, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Slice(keys, func(i, j int) bool { return keys[i] < keys[j] })
	return keys
}

// mprCheckDoorTail checks the last five lock-door operands.
func mprCheckDoorTail(doors map[int64]Obj, values [5]float64, what string) {
	keys := mprSortedSeqs(doors)
	if len(keys) > 5 {
		keys = keys[len(keys)-5:]
	}
	for i, seq := range keys {
		if i >= len(values) {
			break
		}
		if bad, args := mprDoorOperandsBad(doors[seq], values[i]); bad {
			fail("%s %d has invalid operands %s", what, seq, repr(args))
		}
	}
}

// mprFloodshipInternal is the sorted (volume, from, to, clusters) of the
// switches between the two Floodship sections, as a string.
func mprFloodshipInternal(switches Arr) string {
	type entry struct {
		volume, from, to float64
		clusters         any
	}
	var es []entry
	for _, s := range switches {
		f := num(get(s, "from"))
		if f == 6 || f == 7 {
			es = append(es, entry{num(get(s, "volume")), f, num(get(s, "to")), opt(s, "clusters")})
		}
	}
	sort.Slice(es, func(i, j int) bool {
		if es[i].volume != es[j].volume {
			return es[i].volume < es[j].volume
		}
		if es[i].from != es[j].from {
			return es[i].from < es[j].from
		}
		return es[i].to < es[j].to
	})
	parts := []string{}
	for _, e := range es {
		parts = append(parts, fmt.Sprintf("(%v, %v, %v, %s)", e.volume, e.from, e.to, repr(e.clusters)))
	}
	return "[" + strings.Join(parts, ", ") + "]"
}

const mprFloodshipExpected = "[(121, 7, 6, [0,3]), (122, 6, 7, [3,5])]"

// mprAttackDispatch is Hangar A's check_dispatch for one sample's attack
// calls; the sample's own linked flag was compared with the first one.
func mprAttackDispatch(calls Obj, minimum int) {
	attack := "020_04_covenant_phantom_attack"
	place := asArr(get(calls, "ai_place"))
	ground := mprByScript(place, "020_04_hangar_a")
	pilots := mprByScript(place, attack)
	commands := mprByScript(asArr(get(calls, "cs_run_command_script")), attack)
	if len(ground) != 5 || len(pilots) < 2 || len(commands) < minimum {
		fail("incomplete Hangar A attack dispatch")
	}
}

// mprRegroupOK is the entrance's save, regroup and hallway closure order.
func mprRegroupOK(saves, regroup, closeCalls Arr) bool {
	return len(saves) == 1 && len(regroup) == 1 && len(closeCalls) == 1 &&
		num(get(saves, 0, "seq")) < num(get(regroup, 0, "seq")) &&
		num(get(regroup, 0, "seq")) < num(get(closeCalls, 0, "seq"))
}

// sierraRoute exercises the exported script gates without claiming a traversal.
func sierraRoute(call Call, caseName, captures string, revert bool) {
	route := call("campaign.route", nil)
	centres := map[string]Arr{}
	for _, r := range asArr(get(route, "route")) {
		centres[str(get(r, "trigger"))] = asArr(get(r, "centre"))
	}
	name := mprSandbox(caseName) + "-sierra"
	evidence := Obj{"case": caseName, "method": "controlled room placements near trigger centres", "route": route, "samples": Arr{}}
	destination := join(captures, name+"-route.json")

	sample := func(trigger string, placed bool) Obj {
		state := call("sim.view", Obj{"roots": Arr{"player", "at"}})
		objectives := Obj{}
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			n := get(g, "name")
			if n == "g_cc_obj_control" || n == "g_jw_obj_control" {
				objectives[n.(string)] = get(g, "value", "number")
			}
		}
		squads := asArr(get(call("sim.ai.squads", nil), "squads"))
		actors := Obj{}
		for _, s := range squads {
			actors[str(get(s, "name"))] = get(s, "actors")
		}
		row := Obj{"trigger": trigger, "placed": placed, "at": get(state, "at"), "player": opt(get(state, "player"), "0"),
			"objectives": objectives, "actors": actors}
		row["saves"] = mprCalls(call, "game_save")
		row["placements"] = mprCalls(call, "ai_place")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		if trigger == "start" || trigger == "tv_jw_03" {
			row["ai"] = call("world.ai", Obj{"movement": true})
			row["squads"] = squads
			if trigger == "start" {
				evidence["alliances"] = mprCalls(call, "ai_allegiance")
			} else if strings.HasPrefix(caseName, "halo3:") {
				characters := Obj{}
				for _, t := range asArr(get(call("edit.tags", Obj{"group": "char", "limit": 512}), "tags")) {
					characters[mprKey(get(t, "tag"))] = get(t, "name")
				}
				row["characters"] = characters
				support := Obj{}
				row["support"] = support
				for _, actor := range asArr(get(row, "ai", "actors")) {
					if mprNum(get(actor, "team"), 7) {
						obj := get(call("world.object", Obj{"id": get(actor, "unit")}), "object")
						support[str(get(actor, "unit"))] = Obj{"pos": get(obj, "pos"), "support": get(obj, "physics", "support")}
					}
				}
			}
		}
		mprAppend(evidence, "samples", row)
		mprSaveEvidence(destination, evidence)
		if has(row, "ai") {
			checkSierraTeams(squads, asArr(get(row, "ai", "actors")), asArr(get(evidence, "alliances")))
		}
		if has(row, "support") {
			captain := checkJungleRank(squads, asArr(get(row, "ai", "actors")), asObj(get(row, "characters")))
			unit := get(captain, "unit")
			if !truthy(unit) {
				fail("Jungle Walk Captain Major has no live unit")
			}
			row["captain_model"] = call("object.markers", Obj{"object": mprLastDot(str(unit))})
			mprSaveEvidence(destination, evidence)
			checkCaptainAppearance(str(unit), asObj(row["captain_model"]))
			checkJungleSupport(asObj(row["support"]))
		}
		if mprDead(row["player"]) {
			fail("%s: player died during route probe", trigger)
		}
		return row
	}

	var firstSave Obj
	start := sample("start", false)
	evidence["floor"] = Obj{}
	func() {
		defer mprSaveEvidence(destination, evidence)
		checkJungleFloor(call, centres["tv_jw_03"], evidence["floor"].(Obj))
	}()
	for _, squad := range []string{"sq_johnson_marines", "sq_arbiter", "sq_marines"} {
		if !truthy(opt(get(start, "actors"), squad)) {
			fail("no living actors in %s at spawn", squad)
		}
	}
	gates := sierraGates(revert)
	row := start
	for step, g := range gates {
		trigger, control, expected := g.trigger, g.control, g.expected
		centre, ok := centres[trigger]
		if !ok {
			fail("script route lacks %s", trigger)
		}
		// A trigger's centre can be inside collision. Let the engine find
		// a nearby floor, then use the objective to verify the gate fired.
		// Adjacent volumes overlap. If the script already advanced, let
		// the player land instead of moving a falling unit a second time.
		placed := control == "" || mprObjective(row, control) < float64(expected)
		var pos any
		if placed {
			// The centre of 02 is obstructed for the Halo 1 player.
			// BSP 0 sector 159 is inside 02 alone, before the zone change.
			if trigger == "tv_jw_02" {
				pos = floats(-38.292, 165.065, 8.983)
			} else {
				pos = centre
			}
			call("sim.state.set", Obj{"player": "player.0", "pos": pos})
		}
		// The source wait at 05 has a 30-tick polling period.
		settle := map[string]int{"tv_cc_01": 45, "tv_jw_03": 42, "tv_jw_05": 42}[trigger]
		if settle == 0 {
			settle = 9
		}
		call("session.wait", Obj{"until": Obj{"ticks": settle}, "timeout_ms": 30000})
		row = sample(trigger, placed)
		if placed {
			row["requested_position"] = pos
			mprSaveEvidence(destination, evidence)
		}
		if trigger == "tv_cc_01" {
			if mprCheckpointBusy(row) {
				call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 30000})
				row = sample("tv_cc_01_settled", false)
			}
			firstSave = row
			// Keep testing the independent script gates even on a failed save.
		}
		if control != "" && mprObjective(row, control) < float64(expected) {
			fail("%s: %s did not reach %d", trigger, control, expected)
		}
		if revert && step == 1 {
			if !checkpointWritten(start, firstSave) {
				fail("Crater revert needs a completed first checkpoint")
			}
			row = craterRevert(call, firstSave, row, func(label string) Obj { return sample(label, false) })
			fmt.Printf("%s  Crater checkpoint restored, replaying 02\n", caseName)
			continue
		}
		if trigger == "tv_jw_03" {
			actors := get(row, "actors")
			if !truthy(opt(actors, "sq_jw_u_cov_01_grunts")) || !(truthy(opt(actors, "sq_jw_u_cov_01")) || truthy(opt(actors, "sq_jw_u_cov_01_heroic"))) {
				fail("%s: expected live Brute and Grunt squads", trigger)
			}
			frame := call("render.capture", nil)
			copyFile(str(get(frame, "path")), join(captures, name+"-encounter.png"))
		}
		total := 0.0
		for _, v := range asObj(get(row, "actors")) {
			total += num(v)
		}
		fmt.Printf("%s\t%s\tactors=%d\tsave_requests=%d\n", caseName, trigger, int(total), len(asArr(get(row, "saves"))))
	}
	if !checkpointWritten(start, firstSave) {
		fail("tv_cc_01: first checkpoint write unconfirmed: %s", repr(get(firstSave, "checkpoint")))
	}
	if mprSeqCount(asArr(evidence["samples"])) < 6 {
		fail("missing scripted saves across crater and Jungle Walk")
	}
}

// mprKey is a JSON object key for a tag handle (a string or an integer).
func mprKey(x any) string {
	if s, ok := x.(string); ok {
		return s
	}
	if f, ok := x.(float64); ok && f == math.Trunc(f) {
		return strconv.FormatInt(int64(f), 10)
	}
	return repr(x)
}

// mprLastDot is s.rsplit(".", 1)[-1].
func mprLastDot(s string) string {
	if i := strings.LastIndex(s, "."); i >= 0 {
		return s[i+1:]
	}
	return s
}

// workertownRoute checks trigger order, objective state and actual saves,
// independent of traversal.
func workertownRoute(call Call, caseName, captures string) {
	route := call("campaign.route", nil)
	centres := map[string]Arr{}
	for _, item := range asArr(get(route, "route")) {
		centres[str(get(item, "trigger"))] = asArr(get(item, "centre"))
	}
	destination := join(captures, mprSandbox(caseName)+"-workertown-route.json")
	evidence := Obj{"case": caseName, "method": "controlled Workertown placements and a walk through Warehouse switch 4",
		"route": route, "samples": Arr{}}

	sample := func(trigger string) Obj {
		state := call("sim.view", Obj{"roots": Arr{"player", "at"}})
		var control any
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			if mprEq(get(g, "name"), "g_wt_obj_control") {
				control = get(g, "value", "number")
				break
			}
		}
		row := Obj{"trigger": trigger, "player": opt(get(state, "player"), "0"), "at": get(state, "at"), "control": control}
		row["saves"] = mprCalls(call, "game_save")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		mprAppend(evidence, "samples", row)
		mprSaveEvidence(destination, evidence)
		if mprDead(row["player"]) {
			fail("%s: player died during Workertown check", trigger)
		}
		if control == nil {
			fail("%s: missing g_wt_obj_control", trigger)
		}
		return row
	}

	// Trigger 10 sits inside transfer 4, where PLAYER_PLACE_NEAR refuses
	// placements. Walk from the actual settled WT09 player. Sectors 934
	// through 936 share the same strip in source BSP 0 and both H2 slots.
	walkGate := func(prior Obj) Obj {
		links := mprSwitches(route, func(s Obj) bool { return mprNum(get(s, "volume"), 4) })
		before := call("sim.bsps", nil)
		if len(links) != 1 || !mprFromTo(links[0], 0, 1) || !mprBsp(before, 0, 0) || !mprNum(prior["control"], 9) {
			fail("tv_wt_10: expected Workertown control 9 and switch 4 from 0 to 1")
		}
		start := []float64{-97.331, 8.108, -0.350}
		end := []float64{-89.900, 8.100, -0.458}
		walk := Obj{"start": floats(start...), "end": floats(end...), "before": before}
		evidence["warehouse_switch"] = walk

		floor := func(label string) float64 {
			hit := call("collision.trace", Obj{"start": floats(end[0], end[1], 0.1), "delta": floats(0, 0, -1), "flags": 1})
			walk[label] = hit
			mprSaveEvidence(destination, evidence)
			f := num(get(hit, "fraction"))
			if !truthy(get(hit, "hit_type")) || !(0 <= f && f <= 1) {
				fail("tv_wt_10: missing retained floor %s", label)
			}
			return 0.1 - f
		}

		surface := floor("floor_before")
		walk["movement"] = walkTransfer(call, start, end, 105)
		call("session.wait", Obj{"until": Obj{"ticks": 45}, "timeout_ms": 90000})
		row := sample("tv_wt_10")
		bsp := call("sim.bsps", nil)
		walk["after"] = bsp
		faults := asArr(get(call("hs.faults", nil), "faults"))
		walk["faults"] = faults
		height := floor("floor_after")
		if !mprBsp(bsp, 1, 1) || len(faults) > 0 {
			fail("tv_wt_10: automatic transfer failed: %s, faults=%s", repr(bsp), repr(faults))
		}
		player := asObj(row["player"])
		// Deck contact can sit 0.108 above the base mesh.
		if !truthy(opt(player, "unit")) || !mprEq(player["unit"], opt(prior["player"], "unit")) ||
			truthy(get(player, "physics", "airborne")) ||
			!(dist(vec(get(player, "pos"))[:2], end[:2]) <= 1.5) ||
			!(math.Abs(height-surface) <= 0.03) ||
			!(math.Abs(num(get(player, "pos", 2))-height) <= 0.16) {
			fail("tv_wt_10: player or retained floor changed during the walk")
		}
		return row
	}

	recordWalkFailure := func(err error) {
		// A failed capture leaves no movement rows. Keep any later reads
		// separate from the proof samples and never retry the walk.
		failure := Obj{"reason": err.Error()}
		mprSetDefault(evidence, "warehouse_switch")["failure"] = failure
		mprSaveEvidence(destination, evidence)
		if mprTimeout(err) {
			return
		}
		type probe struct {
			method string
			params Obj
		}
		for _, p := range []probe{{"sim.view", Obj{"roots": Arr{"player", "at"}}}, {"sim.bsps", Obj{}},
			{"hs.globals", Obj{}}, {"hs.faults", Obj{}}, {"campaign.checkpoint", Obj{}}} {
			stop := false
			if derr := try(func() {
				report := mprRPC(call, p.method, p.params)
				if p.method == "hs.globals" {
					kept := Arr{}
					for _, g := range asArr(get(report, "globals")) {
						if mprEq(get(g, "name"), "g_wt_obj_control") {
							kept = append(kept, g)
						}
					}
					report["globals"] = kept
				}
				failure[p.method] = report
			}); derr != nil {
				failure[p.method] = Obj{"error": derr.Error()}
				stop = mprTimeout(derr)
			}
			if stop {
				break
			}
		}
		mprSaveEvidence(destination, evidence)
	}

	first := sample("start")
	row := first
	for n := 1; n < 15; n++ {
		trigger := fmt.Sprintf("tv_wt_%02d", n)
		centre, ok := centres[trigger]
		if !ok {
			fail("script route lacks %s", trigger)
		}
		if n == 10 {
			if err := try(func() { row = walkGate(row) }); err != nil {
				recordWalkFailure(err)
				panic(err)
			}
		} else {
			if num(row["control"]) < float64(n) {
				call("sim.state.set", Obj{"player": "player.0", "pos": centre})
				call("session.wait", Obj{"until": Obj{"ticks": 45}, "timeout_ms": 90000})
			}
			row = sample(trigger)
		}
		if mprCheckpointBusy(row) {
			call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 180000})
			row = sample(trigger + "_settled")
		}
		// The second gate wakes a scene without assigning control to two.
		if n != 2 && num(row["control"]) < float64(n) {
			fail("%s: objective stalled at %v", trigger, row["control"])
		}
		fmt.Printf("%s  %s  control=%v  saves=%d\n", caseName, trigger, row["control"], len(asArr(row["saves"])))
	}
	if !mprAnyWritten(first, asArr(evidence["samples"])[1:]) {
		fail("no new Workertown checkpoint confirmed")
	}
	if mprSeqCount(asArr(evidence["samples"])) < 5 {
		fail("missing Workertown save requests")
	}
}

type mprHangarGate struct {
	name   string
	index  float64
	sector int
	point  []float64
}

// crowsNestRoute verifies the opening through Hangar A position 3 on the loaded map.
func crowsNestRoute(call Call, caseName, captures string) {
	route := call("campaign.route", nil)
	path := join(captures, mprSandbox(caseName)+"-crows-nest-route.json")
	evidence := Obj{"case": caseName, "method": "controlled placements and walks through switches 153 and 155",
		"route": route, "placements": Arr{}, "samples": Arr{}}

	sample := func(label string) Obj {
		state := call("sim.view", Obj{"roots": Arr{"player", "at"}})
		controls := Obj{}
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			controls[str(get(g, "name"))] = opt(g, "value", "number")
		}
		row := Obj{"trigger": label, "at": get(state, "at"), "player": opt(get(state, "player"), "0"),
			"control": controls["base_obj_control"], "insertion": controls["g_insertion_index"],
			"position": controls["var_hangar_a_pos"]}
		row["bsp"] = call("sim.bsps", nil)
		row["saves"] = mprCalls(call, "game_save")
		row["shown"] = mprCalls(call, "objectives_show_up_to")
		row["faults"] = get(call("hs.faults", nil), "faults")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		if label == "hangar_a_entrance_trig" {
			for _, kn := range [][2]string{{"regroup", "volume_teleport_players_not_inside"}, {"close", "device_set_position_immediate"}} {
				row[kn[0]] = mprByScript(mprCalls(call, kn[1]), "020_04_hangar_a")
			}
		}
		if label == "hangar_a_start_trig" || label == "hangar_a_door_entrance_trig" || label == "hangar_a_var03" {
			linked := true
			for _, n := range []string{"phantom_ready", "hangar_a_perf_hack"} {
				if !has(controls, n) {
					linked = false
				}
			}
			row["attack_linked"] = linked
			if linked {
				attack := Obj{}
				for _, n := range []string{"ai_place", "cs_run_command_script", "vehicle_load_magic", "vehicle_unload"} {
					attack[n] = mprCalls(call, n)
				}
				row["attack"] = attack
			}
		}
		mprAppend(evidence, "samples", row)
		mprSaveEvidence(path, evidence)
		origin := get(evidence, "samples", 0)
		checkpoint := get(row, "checkpoint")
		if truthy(get(checkpoint, "revert_requested")) || !mprEq(get(checkpoint, "reverted_tick"), get(origin, "checkpoint", "reverted_tick")) ||
			num(get(row, "at", "tick")) < num(get(origin, "at", "tick")) {
			fail("%s: Crow's Nest reverted during the route", label)
		}
		if mprDead(row["player"]) || truthy(row["faults"]) {
			fail("%s: missing player or script faults", label)
		}
		return row
	}

	floor := func(record Obj, phase string, pos []float64) {
		readings := Obj{}
		record[phase] = readings
		for _, flags := range []int{1, 5} {
			hit := call("collision.trace", Obj{"start": floats(pos[0], pos[1], pos[2]+0.5), "delta": floats(0, 0, -1), "flags": flags})
			readings[strconv.Itoa(flags)] = hit
			mprSaveEvidence(path, evidence)
			if !truthy(get(hit, "hit_type")) || !(math.Abs(num(get(hit, "fraction"))-0.65) < 0.02) {
				fail("%v: expected floor in sector %v %s", record["trigger"], record["sector"], phase)
			}
		}
	}

	var first Obj
	place := func(label string, pos []float64, ticks int, sector int) Obj {
		placement := Obj{"trigger": label, "sector": sector, "pos": floats(pos...)}
		mprAppend(evidence, "placements", placement)
		floor(placement, "before", pos)
		if err := try(func() { call("sim.state.set", Obj{"player": "player.0", "pos": floats(pos...)}) }); err != nil {
			if strings.Contains(err.Error(), "PLAYER_PLACE_NEAR") {
				placement["refused"] = Obj{"error": err.Error(), "bsp": call("sim.bsps", nil),
					"player": opt(get(call("sim.view", Obj{"roots": Arr{"player"}}), "player"), "0"),
					"faults": get(call("hs.faults", nil), "faults")}
				mprSaveEvidence(path, evidence)
			}
			panic(err)
		}
		call("session.wait", Obj{"until": Obj{"ticks": 15}, "timeout_ms": 180000})
		landed := sample(label + "_landing")["player"]
		floor(placement, "after", pos)
		if truthy(get(landed, "physics", "airborne")) || !mprEq(get(landed, "unit"), get(first, "player", "unit")) ||
			!(dist(vec(get(landed, "pos")), []float64{pos[0], pos[1], pos[2] - 0.15}) < 0.18) {
			fail("%s: player did not land on sector %d", label, sector)
		}
		ticks -= 15
		call("session.wait", Obj{"until": Obj{"ticks": ticks}, "timeout_ms": 180000})
		return sample(label)
	}

	cross := func(key, label string, volume, sector int, start, end []float64, ticks, destBsp int, control float64, tolerance float64) Obj {
		walk := Obj{"trigger": label, "volume": volume, "sector": sector, "start": floats(start...), "end": floats(end...)}
		evidence[key] = walk
		floor(walk, "before", end)
		walk["movement"] = walkTransfer(call, start, end, ticks)
		call("session.wait", Obj{"until": Obj{"ticks": 30}, "timeout_ms": 90000})
		row := sample(label)
		if !mprBsp(row["bsp"], float64(destBsp), float64(destBsp)) {
			fail("section %d did not activate at switch %d", destBsp, volume)
		}
		floor(walk, "after", end)
		player := row["player"]
		if !mprEq(get(walk, "movement", "model"), mprSandbox(caseName)) || !mprNum(row["control"], control) || !mprNum(row["insertion"], 1) ||
			!mprEq(get(player, "unit"), get(first, "player", "unit")) || truthy(get(player, "physics", "airborne")) ||
			!(dist(vec(get(player, "pos"))[:2], end[:2]) < tolerance) ||
			!(math.Abs(num(get(player, "pos", 2))-(end[2]-0.15)) < 0.08) {
			fail("lost player or objective control while crossing switch %d", volume)
		}
		p := vec(get(player, "pos"))
		floor(walk, "contact", []float64{p[0], p[1], end[2]})
		return row
	}

	first = sample("handoff")
	if !mprNum(first["control"], 10) || !mprNum(first["insertion"], 1) || !mprNum(get(first, "bsp", "active"), 0) {
		fail("missing Command Center handoff")
	}
	for _, ni := range []struct {
		name  string
		index float64
	}{{"command_center_intro_marines", 82}, {"cave_a_start_trig", 8}, {"cave_a_marine_1", 39}, {"highway_a_start_trig", 7}} {
		if !mprSingleIndex(route, ni.name, ni.index) {
			fail("missing or mismatched Crow's Nest wait %s", ni.name)
		}
	}
	// Source navigation sectors in 020_base BSP 0, then BSP 1 at Highway A.
	// Start 0.15 above each floor.
	row := place("marines", []float64{-31.074, 45.880, -4.85}, 310, 153)
	shownObj := false
	for _, c := range asArr(row["shown"]) {
		if mprEq(opt(c, "script"), "obj_init_set") {
			shownObj = true
		}
	}
	if !shownObj || len(asArr(row["saves"])) < 2 {
		fail("missing objective or title checkpoint")
	}
	row = place("cave", []float64{-25.484, 43.294, -7.35}, 90, 231)
	if !mprNum(row["control"], 20) || !mprNum(get(row, "bsp", "active"), 0) {
		fail("Cave A did not hold control before the section change")
	}
	links := mprSwitches(route, func(s Obj) bool { return mprNum(get(s, "volume"), 153) })
	if len(links) != 1 || !mprFromTo(links[0], 0, 1) || !truthy(get(links[0], "centre")) {
		fail("missing Highway A activation box")
	}

	// PLAYER_PLACE_NEAR excludes the interior of outgoing switches.
	// Start inside Marine wait 39 and prepare 154. Walk south through
	// volume 153 at Y 19.631, on the shared floor before the hallway door.
	start := []float64{-25.0, 20.68, -4.65}
	end := []float64{-25.0, 19.04, -4.65}
	row = place("cave_a_marine_1", start, 30, 1537)
	player := row["player"]
	if !mprBsp(row["bsp"], 0, 0) || !mprNum(row["control"], 20) ||
		!mprNum(row["insertion"], 1) || !mprEq(get(player, "unit"), get(first, "player", "unit")) ||
		truthy(get(player, "physics", "airborne")) || !(dist(vec(get(player, "pos")), []float64{start[0], start[1], -4.8}) < 0.18) {
		fail("unstable Cave A approach to switch 153")
	}
	row = cross("walk", "activation", 153, 1730, start, end, 24, 1, 20, 0.45)
	row = place("highway", []float64{-46.792, 24.269, -6.65}, 90, 121)
	if mprCheckpointBusy(row) {
		call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 180000})
		row = sample("highway_settled")
	}
	if !mprBsp(row["bsp"], 1, 1) || !mprNum(row["control"], 30) ||
		!mprEq(get(row, "player", "unit"), get(first, "player", "unit")) || truthy(get(row, "player", "physics", "airborne")) ||
		mprSeqCount(asArr(evidence["samples"])) < 4 {
		fail("Highway A objective or save requests incomplete")
	}
	// A save requested before a landing sample may commit after it.
	if !mprAnyWritten(first, asArr(evidence["samples"])[1:]) {
		fail("no new Crow's Nest checkpoint confirmed")
	}
	if !mprBsp(row["bsp"], 1, 1) || !mprNum(row["position"], 0) || mprCheckpointBusy(row) {
		fail("Highway A did not settle before the Hangar A crossing")
	}

	gates := []mprHangarGate{
		{"hangar_a_entrance_trig", 145, 243, []float64{-25.862, 3.999, -6.65}},
		{"hangar_a_door_entrance_trig", 3, 1460, []float64{-21.082, 3.998, -6.65}},
		{"hangar_a_var02", 95, 1596, []float64{-13.239, 1.285, -8.65}},
		{"hangar_a_var03", 142, 1713, []float64{-7.917, 6.048, -9.65}},
	}
	waits := []mprHangarGate{{name: "hangar_a_start_trig", index: 2}}
	waits = append(waits, gates...)
	for _, w := range waits {
		if !mprSingleIndex(route, w.name, w.index) {
			fail("missing or mismatched Hangar A wait %s", w.name)
		}
	}
	for _, volume := range []float64{155, 207} {
		vl := mprSwitches(route, func(s Obj) bool { return mprNum(get(s, "volume"), volume) })
		if len(vl) != 1 || !mprFromTo(vl[0], 1, 2) || !truthy(get(vl[0], "centre")) {
			fail("missing Hangar A activation box %v", volume)
		}
	}

	requireHangar := func(sampled Obj, position float64) {
		player := sampled["player"]
		if !mprBsp(sampled["bsp"], 2, 2) ||
			!mprNum(sampled["control"], 40) || !mprNum(sampled["position"], position) || !mprNum(sampled["insertion"], 1) ||
			truthy(get(player, "physics", "airborne")) || !mprEq(get(player, "unit"), get(first, "player", "unit")) ||
			truthy(opt(sampled["checkpoint"], "revert_requested")) {
			fail("%v: expected live Hangar A control 40 and position %v", sampled["trigger"], position)
		}
	}

	requests := func(sampled Obj) Arr { return mprByScript(asArr(sampled["saves"]), "020_04_hangar_a") }

	// In source BSP 1 sector 245, start 2 begins at Y -0.270, then
	// commit 155 at Y 0.406. Stay clear of the entrance save in 145.
	start = []float64{-34.23, -0.58, -6.65}
	end = []float64{-34.23, 0.77, -6.65}
	row = place("hangar_approach", start, 30, 245)
	player = row["player"]
	if !mprBsp(row["bsp"], 1, 1) || !mprNum(row["control"], 30) ||
		!mprNum(row["position"], 0) || !mprNum(row["insertion"], 1) || len(requests(row)) > 0 ||
		!mprEq(get(player, "unit"), get(first, "player", "unit")) || truthy(get(player, "physics", "airborne")) ||
		!(dist(vec(get(player, "pos")), []float64{start[0], start[1], -6.8}) < 0.18) {
		fail("unstable Highway A approach to switch 155")
	}
	before := cross("hangar_walk", "hangar_a_start_trig", 155, 245, start, end, 20, 2, 40, 0.30)
	requireHangar(before, 0)
	if len(requests(before)) > 0 {
		fail("Hangar A saved before crossing the entrance")
	}

	checkDispatch := func(sampled Obj, minimum int) {
		if !mprEq(get(sampled, "attack_linked"), get(before, "attack_linked")) {
			fail("Hangar A attack globals changed during traversal")
		}
		if !truthy(get(sampled, "attack_linked")) {
			return
		}
		mprAttackDispatch(asObj(get(sampled, "attack")), minimum)
	}

	checkDispatch(before, 2)
	var saves Arr
	for position, g := range gates {
		row = place(g.name, g.point, 60, g.sector)
		requireHangar(row, float64(position))
		if position == 0 {
			saves = requests(row)
			if !mprRegroupOK(saves, asArr(get(row, "regroup")), asArr(get(row, "close"))) {
				fail("missing Hangar A entrance save, regroup or hallway closure")
			}
			if !checkpointWritten(before, row) {
				call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 180000})
				row = sample("hangar_settled")
				requireHangar(row, 0)
			}
			if !checkpointWritten(before, row) {
				fail("no new Hangar A entrance checkpoint confirmed")
			}
		}
		for _, c := range requests(row) {
			if !mprEq(get(c, "seq"), get(saves, 0, "seq")) {
				fail("replayed Hangar A entrance save")
			}
		}
		if position == 1 {
			checkDispatch(row, 3)
		}
	}
	frame := call("render.capture", nil)
	copyFile(str(get(frame, "path")), join(captures, mprSandbox(caseName)+"-hangar-a.png"))
	fmt.Printf("%s  Hangar A control 40, BSP 2, entrance checkpoint and positions 1–3 confirmed\n", caseName)
}

type mprWalk struct {
	name   string
	volume int
	origin []float64
	target []float64
}

// warehouseRoute uses loaded trigger shapes. It never issues a manual BSP
// change or save. openingDoors is the hs.calls list of
// device_set_position_immediate taken before the route.
func warehouseRoute(call Call, caseName, captures string, openingDoors Arr) {
	route := call("campaign.route", nil)
	centres := map[string]Arr{}
	for _, item := range asArr(get(route, "route")) {
		centres[str(get(item, "trigger"))] = asArr(get(item, "centre"))
	}
	destination := join(captures, mprSandbox(caseName)+"-warehouse-route.json")
	evidence := Obj{"case": caseName, "method": "controlled placements and five normal-input switch walks",
		"route": route, "samples": Arr{}}

	if openingDoors == nil {
		openingDoors = Arr{}
	}
	evidence["opening_doors"] = openingDoors

	// Each previous objective has a usable approach outside the outgoing
	// switch. The co-op placement routine refuses points inside it. Cross
	// the remaining 2.7 units with the pad, including the Warehouse catwalk.
	// Source BSP sector pairs are 886/892, 445/452, 41/434, 215/401 and
	// 10810/284. The Factory entrance joins BSP 3 to BSP 4 in both slots.
	walks := map[int]mprWalk{
		1: {"tv_wh_11", 6, []float64{-66.24, 28.65, 0.15}, []float64{-66.24, 31.35, 0.15}},
		2: {"tv_ta_04", 8, []float64{-49.8, 33.5, -1.35}, []float64{-47.1, 33.5, -1.35}},
		3: {"tv_lb_10", 10, []float64{30.7, -9.2, -1.35}, []float64{30.7, -11.9, -1.4}},
		4: {"tv_fb_05", 12, []float64{-3.05, -19.5, -1.4}, []float64{-5.75, -19.5, -1.4}},
		5: {"tv_la_06", 18, []float64{1.84, -71.0, -4.682}, []float64{4.54, -71.0, -4.361}},
	}
	approaches := map[string][]float64{}
	for _, w := range walks {
		approaches[w.name] = w.origin
	}

	// Several trigger centres sit in solid leaves, below a floor, or over
	// a deep drop. Use a retained H3 navigation sector inside the same box,
	// raised 0.15 above it. Check the loaded collision before placing.
	// Keep these separate from centres so a missing script wait still fails.
	landings := map[string][]float64{
		"tv_wh_12":             {-66.4, 33.55, 0.15},      // BSP 1 sector 383
		"tv_wh_13a":            {-62.48, 36.99, -1.35},    // BSP 1 sector 1239
		"tv_enc_warehouse":     {-66.933, -17.242, 0.15},  // BSP 1 sector 44
		"tv_lb_01":             {-43.76, 17.314, -1.35},   // BSP 3 sector 3684
		"tv_lb_02":             {-38.058, 12.836, -1.35},  // BSP 3 sector 3683
		"tv_enc_factory_arm_b": {26.375, -15.966, -1.38},  // BSP 4 sector 230
		"tv_fb_01":             {31.521, -15.102, -1.35},  // BSP 4 sector 237
		"tv_fb_03":             {10.7, -19.2, -0.35},      // BSP 4 sector 1104
		"tv_la_01a":            {-7.922, -40.606, -2.706}, // BSP 5 sector 10643, also LA2
		"tv_la_02":             {-7.922, -40.606, -2.706},
		"tv_la_09":             {20.208, -79.961, 0.034}, // BSP 5 sector 9192
	}
	for k, v := range approaches {
		landings[k] = v
	}

	sample := func(label string) Obj {
		state := call("sim.view", Obj{"roots": Arr{"player", "at"}})
		controls := Obj{}
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			controls[str(get(g, "name"))] = opt(g, "value", "number")
		}
		control := controls["g_wh_obj_control"]
		row := Obj{"trigger": label, "transition": controls["g_ta_obj_control"],
			"ship":    controls["g_fs_obj_control"],
			"factory": controls["g_fb_obj_control"], "lake_a": controls["g_la_obj_control"],
			"lakebed": controls["g_lb_obj_control"], "player": opt(get(state, "player"), "0"), "at": get(state, "at")}
		row["bsp"] = call("sim.bsps", nil)
		row["control"] = control
		row["saves"] = mprCalls(call, "game_save")
		row["doors"] = mprCalls(call, "device_set_position_immediate")
		row["faults"] = get(call("hs.faults", nil), "faults")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		mprAppend(evidence, "samples", row)
		mprSaveEvidence(destination, evidence)
		if mprDead(row["player"]) || truthy(row["faults"]) {
			fail("%s: no live player or script faults during Warehouse check", label)
		}
		missing := false
		for _, k := range []string{"control", "transition", "lakebed", "factory", "lake_a", "ship"} {
			if row[k] == nil {
				missing = true
			}
		}
		if !mprNum(get(row, "bsp", "count"), 8) || missing {
			fail("%s: incomplete Warehouse route", label)
		}
		return row
	}

	place := func(label string, pos any) Obj {
		if landing, ok := landings[label]; ok {
			pos = floats(landing...)
			flags := 1
			if _, isApproach := approaches[label]; isApproach {
				flags = 5
			}
			hit := call("collision.trace", Obj{"start": pos, "delta": floats(0, 0, -0.4), "flags": flags})
			mprSetDefault(evidence, "landings")[label] = Obj{"pos": pos, "hit": hit}
			mprSaveEvidence(destination, evidence)
			f := num(get(hit, "fraction"))
			if !truthy(get(hit, "hit_type")) || !(0 <= f && f <= 1) {
				fail("%s: missing retained collision floor", label)
			}
			if _, isApproach := approaches[label]; isApproach && math.Abs(f*0.4-0.15) > 0.03 {
				fail("%s: wrong approach floor", label)
			}
		}
		if err := try(func() { call("sim.state.set", Obj{"player": "player.0", "pos": pos}) }); err != nil {
			evidence["refused"] = Obj{"label": label, "pos": pos, "error": err.Error()}
			mprSaveEvidence(destination, evidence)
			panic(err)
		}
		call("session.wait", Obj{"until": Obj{"ticks": 60}, "timeout_ms": 90000})
		return sample(label)
	}

	crossing := func(row Obj, start, end int, volumes []int) Obj {
		links := mprSwitches(route, func(s Obj) bool { return mprFromTo(s, float64(start), float64(end)) })
		got := []int{}
		for _, s := range links {
			got = append(got, intv(get(s, "volume")))
		}
		sort.Ints(got)
		noCentre := false
		for _, s := range links {
			if get(s, "centre") == nil {
				noCentre = true
			}
		}
		if !mprEq(got, volumes) || noCentre {
			fail("missing automatic changes from %d to %d", start, end)
		}
		label := fmt.Sprintf("automatic change %d to %d", start, end)
		if start != 0 { // Workertown already walked from 0 to 1.
			w := walks[start]
			name, volume, origin, target := w.name, w.volume, w.origin, w.target
			p := row["player"]
			if !mprBsp(row["bsp"], float64(start), float64(start)) ||
				!truthy(opt(p, "unit")) || truthy(get(p, "physics", "airborne")) ||
				!(dist(vec(get(p, "pos")), []float64{origin[0], origin[1], origin[2] - 0.15}) <= 0.35) {
				fail("%s: unstable approach at %s", label, name)
			}
			leg := Obj{"volume": volume, "origin": floats(origin...), "target": floats(target...)}
			mprSetDefault(evidence, "walks")[name] = leg

			floor := func(key string) float64 {
				hit := call("collision.trace", Obj{"start": floats(target...), "delta": floats(0, 0, -0.4), "flags": 5})
				leg[key] = hit
				f := num(get(hit, "fraction"))
				if !truthy(get(hit, "hit_type")) || !(math.Abs(f*0.4-0.15) <= 0.03) {
					fail("%s: wrong %s floor", label, key)
				}
				return target[2] - f*0.4
			}

			func() {
				defer mprSaveEvidence(destination, evidence)
				if err := try(func() {
					surface := floor("before")
					movement := walkTransfer(call, origin, target, 38)
					leg["movement"] = movement
					if !mprEq(get(movement, "model"), mprSandbox(caseName)) {
						fail("%s: wrong movement model", label)
					}
					call("session.wait", Obj{"until": Obj{"ticks": 30}, "timeout_ms": 90000})
					row = sample(fmt.Sprintf("switch_%d_%d", start, end))
					player := row["player"]
					if !mprBsp(row["bsp"], float64(end), float64(end)) ||
						!mprEq(opt(player, "unit"), get(p, "unit")) || truthy(get(player, "physics", "airborne")) ||
						!(dist(vec(get(player, "pos"))[:2], target[:2]) <= 0.55) ||
						!(math.Abs(floor("after")-surface) <= 0.03) ||
						!(math.Abs(num(get(player, "pos", 2))-surface) <= 0.2) {
						fail("%s: lost player, retained floor or destination structure", label)
					}
				}); err != nil {
					leg["error"] = err.Error()
					panic(err)
				}
			}()
		}
		if !mprBsp(row["bsp"], float64(end), float64(end)) {
			fail("%s stalled", label)
		}
		return row
	}

	before := sample("workertown")
	row := crossing(before, 0, 1, []int{3, 4})
	for _, name := range []string{"tv_enc_warehouse", "tv_wh_01"} {
		if _, ok := centres[name]; !ok {
			fail("script route lacks %s", name)
		}
		if num(row["control"]) < 1 {
			row = place(name, centres[name])
		}
	}
	if mprCheckpointBusy(row) {
		call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 180000})
		row = sample("warehouse_settled")
	}
	if num(row["control"]) < 1 || !checkpointWritten(before, row) {
		fail("no new Warehouse checkpoint confirmed")
	}
	// The trace ring is bounded and earlier phases can expire between
	// placements. Use sequence IDs to count each recorded command once.
	calls := func(key, script string) map[int64]Obj {
		records := Arr{}
		for _, s := range asArr(evidence["samples"]) {
			records = append(records, asArr(get(s, key))...)
		}
		if key == "doors" {
			records = append(records, openingDoors...)
		}
		out := map[int64]Obj{}
		for _, c := range records {
			if mprEq(opt(c, "script"), script) && opt(c, "script") != nil {
				out[int64(num(get(c, "seq")))] = asObj(c)
			}
		}
		return out
	}

	if len(calls("doors", "gs_lock_doors")) < 4 {
		fail("Warehouse door commands incomplete")
	}
	advance := func(row Obj, key, name string, target int) Obj {
		// Shared trigger space may advance two gates on one placement.
		_, known := centres[name]
		if row[key] == nil || !known {
			fail("missing objective or script wait at %s", name)
		}
		_, isApproach := approaches[name]
		if num(row[key]) < float64(target) || isApproach {
			row = place(name, centres[name])
		}
		if num(row[key]) < float64(target) {
			fail("%s: objective stalled at %v", name, row[key])
		}
		if mprCheckpointBusy(row) {
			call("session.wait", Obj{"until": Obj{"ticks": 215}, "timeout_ms": 180000})
			row = sample(name + "_settled")
			if num(row[key]) < float64(target) {
				fail("%s: objective lost after save", name)
			}
		}
		return row
	}

	for n := 2; n < 14; n++ {
		if n == 12 {
			row = crossing(row, 1, 2, []int{5, 6})
		}
		if _, ok := centres["tv_wh_13b"]; n == 13 && !ok {
			fail("missing the alternate Warehouse exit")
		}
		suffix := ""
		if n == 13 {
			suffix = "a"
		}
		row = advance(row, "control", fmt.Sprintf("tv_wh_%02d", n)+suffix, n)
	}
	initialCalls := map[int64]bool{}
	for _, c := range asArr(before["saves"]) {
		initialCalls[int64(num(get(c, "seq")))] = true
	}
	requests := 0
	for seq := range calls("saves", "enc_warehouse") {
		if !initialCalls[seq] {
			requests++
		}
	}
	if requests < 8 {
		fail("only %d of eight Warehouse save requests", requests)
	}
	if len(calls("doors", "gs_lock_doors")) < 7 {
		fail("retirement door commands incomplete")
	}
	beforeLake := row
	previous := 2.0
	for n := 1; n < 8; n++ {
		if n == 5 {
			row = crossing(row, 2, 3, []int{7, 8})
		}
		row = advance(row, "transition", fmt.Sprintf("tv_ta_%02d", n), n)
		// The second commit box overlaps TA5 through TA7. The encounter
		// wake and the automatic section switch are independent.
		active := num(get(row, "bsp", "active"))
		if (active != 2 && active != 3) || !mprNum(get(row, "bsp", "loaded"), active) || active < previous {
			fail("Transition A lost its destination structure")
		}
		previous = active
	}
	doors := calls("doors", "gs_lock_doors")
	if len(doors) < 12 {
		fail("Lakebed B door commands incomplete")
	}
	mprCheckDoorTail(doors, [5]float64{0, 0, 1, 0.85, 0}, "Lakebed B door command")
	if _, ok := centres["tv_enc_lakebed_b"]; !ok {
		fail("missing Lakebed B encounter trigger")
	}
	if len(calls("saves", "enc_lakebed_b")) == 0 {
		row = place("tv_enc_lakebed_b", centres["tv_enc_lakebed_b"])
	}
	if len(calls("saves", "enc_lakebed_b")) == 0 {
		fail("missing Lakebed B entry save")
	}
	for n := 1; n < 11; n++ {
		row = advance(row, "lakebed", fmt.Sprintf("tv_lb_%02d", n), n)
		if !mprBsp(row["bsp"], 3, 3) {
			fail("Lakebed B lost its destination structure")
		}
	}
	if len(calls("saves", "enc_lakebed_b")) != 7 {
		fail("expected seven Lakebed B save requests")
	}
	if !mprWrittenWith(beforeLake, asArr(evidence["samples"]), "enc_lakebed_b") {
		fail("no new Lakebed B checkpoint confirmed")
	}
	// The landing can already satisfy the first Factory save.
	beforeFactory := row
	row = crossing(row, 3, 4, []int{9, 10})
	if _, ok := centres["tv_enc_factory_arm_b"]; !ok {
		fail("missing Factory Arm B entrance")
	}
	if mprNum(row["factory"], 0) {
		row = place("tv_enc_factory_arm_b", centres["tv_enc_factory_arm_b"])
	}
	previous = 4
	for n := 1; n < 8; n++ {
		if n == 6 {
			row = crossing(row, 4, 5, []int{11, 12, 13, 14, 15, 16, 17})
		}
		row = advance(row, "factory", fmt.Sprintf("tv_fb_%02d", n), n)
		// The centre of FB6 and FB7 also lies in commit volume 12.
		active := num(get(row, "bsp", "active"))
		if (active != 4 && active != 5) || !mprNum(get(row, "bsp", "loaded"), active) || active < previous {
			fail("Factory Arm B lost its destination structure")
		}
		previous = active
	}
	if len(calls("saves", "enc_factory_arm_b")) != 7 {
		fail("expected seven Factory Arm B save requests")
	}
	if !mprWrittenWith(beforeFactory, asArr(evidence["samples"]), "enc_factory_arm_b") {
		fail("no new Factory Arm B checkpoint confirmed")
	}
	doors = calls("doors", "gs_lock_doors")
	if len(doors) < 17 {
		fail("Factory Arm B and Lakebed A door commands incomplete")
	}
	mprCheckDoorTail(doors, [5]float64{0, 0.85, 0, 0, 0.65}, "Factory Arm B or Lakebed A door command")
	for _, name := range []string{"tv_enc_lakebed_a_01", "tv_enc_lakebed_a_02", "tv_la_01a", "tv_la_01b", "tv_la_01c"} {
		if _, ok := centres[name]; !ok {
			fail("missing Lakebed A trigger %s", name)
		}
	}
	if mprNum(row["lake_a"], 0) {
		row = place("tv_enc_lakebed_a_01", centres["tv_enc_lakebed_a_01"])
	}
	previous = 5
	for n := 1; n < 10; n++ {
		if n == 7 {
			row = crossing(row, 5, 6, []int{18})
		}
		name := fmt.Sprintf("tv_la_%02d", n)
		if n == 1 {
			name = "tv_la_01a"
		}
		row = advance(row, "lake_a", name, n)
		// LA7, LA8 and LA9 overlap volume 18 on the Lakebed side of the seam.
		active := num(get(row, "bsp", "active"))
		limit := 6.0
		if n < 7 {
			limit = 5
		}
		if active < previous || active > limit || !mprNum(get(row, "bsp", "loaded"), active) {
			fail("Lakebed A lost its destination structure")
		}
		previous = active
	}
	for _, name := range []string{"sc_la_mid_save01", "sc_la_mid_save02"} {
		if len(calls("saves", name)) != 1 {
			fail("%s did not issue one safety-gated save", name)
		}
	}
	// The two Floodship sections share one crossing. Do not move the
	// player to a synthetic cluster trigger or advance the script by hand.
	internal := mprFloodshipInternal(asArr(get(route, "switches")))
	if internal != mprFloodshipExpected {
		fail("unexpected Floodship cluster switches %s", internal)
	}
	// BSP 6 surface 4636 lies in volume 90 and in both slots'
	// shared corridor. The engine must switch to the complete ship there.
	beforeShip := row
	if !mprNum(row["ship"], 0) {
		fail("Floodship dispatched before the entrance")
	}
	if _, ok := centres["tv_enc_floodship"]; !ok {
		fail("missing tv_enc_floodship")
	}
	centres["tv_enc_floodship"] = Arr{22.6468, -81.2, -4.10}
	row = advance(row, "ship", "tv_enc_floodship", 1)
	if !mprBsp(row["bsp"], 7, 7) {
		fail("Floodship did not load the complete ship")
	}
	doors = calls("doors", "gs_lock_doors")
	if len(doors) != 18 {
		fail("missing final Floodship door closure")
	}
	if bad, _ := mprDoorOperandsBad(doors[mprSortedSeqs(doors)[len(doors)-1]], 0.0); bad {
		fail("missing final Floodship door closure")
	}
	if len(calls("saves", "enc_floodship")) != 1 || !checkpointWritten(beforeShip, row) {
		fail("no new Floodship checkpoint confirmed")
	}
	fmt.Printf("%s  Warehouse 13, Transition A 7, Lakebed B 10, Factory Arm B 7, "+
		"Lakebed A 9, Floodship entry checkpoint and 18 door commands\n", caseName)
}

// mprWrittenWith is `any(checkpoint_written(before, r) for r in samples if
// any(c.get("script") == script for c in r["saves"]))`.
func mprWrittenWith(before Obj, samples Arr, script string) bool {
	for _, r := range samples {
		if len(mprByScript(asArr(get(r, "saves")), script)) == 0 {
			continue
		}
		if checkpointWritten(before, asObj(r)) {
			return true
		}
	}
	return false
}
