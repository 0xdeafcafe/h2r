package main

import (
	"fmt"
	"math"
	"reflect"
	"sort"
	"strconv"
	"strings"
)

// Ports of scripts/h3-mp-check.py's retained-ground crossings, the Sierra,
// Tsavo, Covenant and Floodgate routes and the Ark Bowl 1 check.

// mpaTargets maps an origin BSP to the BSPs a crossing may end in.
type mpaTargets map[int][]int

// mpaWalk is an outside approach sector, the approach and landing at
// floor + 0.15, and the forward ticks.
type mpaWalk struct {
	sector int
	start  []float64
	end    []float64
	ticks  int
}

// mpaCrossing places the player and records one crossing. sector is nil
// when there is none.
type mpaCrossing func(label string, pos []float64, targets mpaTargets, sector any, walk *mpaWalk) (Obj, func())

// mpaGate is a control value and a placement.
type mpaGate struct {
	expected int
	pos      []float64
}

// mpaEq is `x == want` for a decoded number (nil and non-numbers differ).
func mpaEq(x any, want float64) bool { return isNum(x) && num(x) == want }

// mpaIsClose is math.isclose with abs_tol.
func mpaIsClose(a, b, absTol float64) bool {
	return math.Abs(a-b) <= math.Max(1e-9*math.Max(math.Abs(a), math.Abs(b)), absTol)
}

// mpaCompare orders decoded values like Python tuples: numbers by value,
// lists element by element, anything else by its JSON text.
func mpaCompare(a, b any) int {
	if isNum(a) && isNum(b) {
		x, y := num(a), num(b)
		switch {
		case x < y:
			return -1
		case x > y:
			return 1
		}
		return 0
	}
	la, oka := a.(Arr)
	lb, okb := b.(Arr)
	if oka && okb {
		for i := 0; i < len(la) && i < len(lb); i++ {
			if c := mpaCompare(la[i], lb[i]); c != 0 {
				return c
			}
		}
		return len(la) - len(lb)
	}
	return strings.Compare(repr(a), repr(b))
}

// mpaSorted sorts tuples (as lists) in place and returns them.
func mpaSorted(rows []Arr) []Arr {
	sort.SliceStable(rows, func(i, j int) bool { return mpaCompare(rows[i], rows[j]) < 0 })
	return rows
}

func mpaSame(a, b []Arr) bool { return repr(a) == repr(b) }

func mpaIn(n int, list []int) bool {
	for _, v := range list {
		if v == n {
			return true
		}
	}
	return false
}

func mpaRange(low, high int) []int {
	var out []int
	for i := low; i < high; i++ {
		out = append(out, i)
	}
	return out
}

// mpaGlobal is the "number" of the named hs global, or nil.
func mpaGlobal(call Call, name string) any {
	for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
		if get(g, "name") == name {
			return get(g, "value", "number")
		}
	}
	return nil
}

func mpaSandbox(caseName string) string {
	return strings.SplitN(caseName, ":", 2)[0]
}

func mpaPlayer0(call Call) any {
	return opt(call("sim.view", Obj{"roots": Arr{"player"}}), "player", "0")
}

// retainedCrossings records the surface below each placement before and
// after the engine switches. counts is the allowed number of structures.
func retainedCrossings(call Call, caseName, captures, mission string, counts []int) (Obj, mpaCrossing) {
	route := call("campaign.route", nil)
	destination := join(captures, mpaSandbox(caseName)+"-"+mission+"-route.json")
	evidence := Obj{"case": caseName, "method": "controlled placements over shared floors", "route": route, "samples": Arr{}}

	save := func() { writeJSON(destination, evidence, true) }

	active := func() int {
		bsp := call("sim.bsps", nil)
		if !mpaIn(intv(get(bsp, "count")), counts) || repr(get(bsp, "active")) != repr(get(bsp, "loaded")) {
			fail("unsettled %s structures: %s", mission, repr(bsp))
		}
		return intv(get(bsp, "active"))
	}

	floor := func(pos []float64) float64 {
		// A ray through both collision trees must reach the same surface
		// height. Surface indices can change when the next zone loads.
		start := []float64{pos[0], pos[1], pos[2] + 0.5}
		hit := call("collision.trace", Obj{"start": floats(start...), "delta": Arr{0, 0, -1}, "flags": 1})
		fraction := num(get(hit, "fraction"))
		if !truthy(get(hit, "hit_type")) || !(0 <= fraction && fraction <= 1) {
			fail("missing %s floor below %s", mission, repr(pos))
		}
		return start[2] - fraction
	}

	crossing := func(label string, pos []float64, targets mpaTargets, sector any, walk *mpaWalk) (Obj, func()) {
		origin := active()
		sample := Obj{"label": label, "pos": floats(pos...), "start": origin}
		if sector != nil {
			sample["sector"] = sector
		}
		evidence["samples"] = append(asArr(evidence["samples"]), sample)
		save()
		if _, ok := targets[origin]; !ok {
			fail("%s: unexpected origin", label)
		}
		sample["before"] = floor(pos)
		save()

		place := func(point []float64) {
			if err := try(func() {
				call("sim.state.set", Obj{"player": "player.0", "pos": floats(point...)})
			}); err != nil {
				if strings.Contains(err.Error(), "PLAYER_PLACE_NEAR") {
					sample["refused"] = Obj{"pos": floats(point...), "error": err.Error(), "bsp": call("sim.bsps", nil),
						"player": mpaPlayer0(call),
						"faults": get(call("hs.faults", nil), "faults")}
					save()
				}
				panic(err)
			}
		}

		var prior any
		if walk != nil {
			// The co-op placement routine rejects the interior of an
			// outgoing BSP switch (0x14e61c). Enter on foot and prove the
			// transfer before sampling the original objective farther in.
			start, end := walk.start, walk.end
			prior = get(evidence["samples"], -2, "player", "unit")
			leg := Obj{"sector": walk.sector, "approach": floats(start...), "landing": floats(end...)}
			sample["walk"] = leg
			originFloor, beforeFloor := floor(start), floor(end)
			leg["origin_floor"], leg["before"] = originFloor, beforeFloor
			save()
			if math.Abs(originFloor-(start[2]-0.15)) > 0.01 || math.Abs(beforeFloor-(end[2]-0.15)) > 0.01 {
				fail("%s: unexpected transfer floor", label)
			}
			place(start)
			waitTicks(call, 30, 90000)
			legStart := active()
			leg["start"] = legStart
			p := mpaPlayer0(call)
			leg["from_player"] = p
			leg["faults"] = get(call("hs.faults", nil), "faults")
			save()
			if legStart != origin || truthy(leg["faults"]) || !truthy(p) || !reflect.DeepEqual(opt(p, "unit"), prior) ||
				num(get(p, "health")) <= 0 || truthy(get(p, "physics", "airborne")) ||
				dist(vec(get(p, "pos")), []float64{start[0], start[1], originFloor}) > 0.35 {
				fail("%s: unstable transfer approach", label)
			}
			probe := walkTransfer(call, start, end, walk.ticks)
			leg["probe"] = probe
			save()
			waitTicks(call, 30, 90000)
			legEnd := active()
			leg["end"] = legEnd
			p = mpaPlayer0(call)
			leg["to_player"] = p
			leg["faults"] = get(call("hs.faults", nil), "faults")
			save()
			if get(probe, "model") != mpaSandbox(caseName) || !mpaIn(legEnd, targets[legStart]) ||
				truthy(leg["faults"]) || !truthy(p) || !reflect.DeepEqual(opt(p, "unit"), prior) ||
				num(get(p, "health")) <= 0 || truthy(get(p, "physics", "airborne")) ||
				dist(vec(get(p, "pos"))[:2], end[:2]) > 0.45 {
				fail("%s: failed automatic walk transfer", label)
			}
			after, contact := floor(end), floor(vec(get(p, "pos")))
			leg["after"], leg["contact"] = after, contact
			save()
			if math.Abs(beforeFloor-after) > 0.01 || math.Abs(num(get(p, "pos", 2))-contact) > 0.08 {
				fail("%s: transfer floor changed or contact lost", label)
			}
		}
		place(pos)
		waitTicks(call, 60, 90000)
		end := active()
		sample["end"] = end
		player := mpaPlayer0(call)
		sample["player"] = player
		sample["faults"] = get(call("hs.faults", nil), "faults")
		save()
		if !mpaIn(end, targets[origin]) {
			fail("%s: wrong destination partition", label)
		}
		afterFloor := floor(pos)
		sample["after"] = afterFloor
		save()
		if math.Abs(num(sample["before"])-afterFloor) > 0.01 {
			fail("%s: floor changed under player", label)
		}
		if truthy(sample["faults"]) || !truthy(player) || num(get(player, "health")) <= 0 ||
			truthy(get(player, "physics", "airborne")) ||
			(walk != nil && !reflect.DeepEqual(opt(player, "unit"), prior)) ||
			dist(vec(get(player, "pos")), []float64{pos[0], pos[1], afterFloor}) > 0.35 {
			fail("%s: failed to settle on retained ground", label)
		}
		frame := str(get(call("render.capture", nil), "path"))
		copyFile(frame, join(captures, mpaSandbox(caseName)+"-"+mission+"-"+label+".png"))
		return sample, save
	}

	save()
	return route, crossing
}

// gruntCamp checks the camp actors and controls on the chosen route.
func gruntCamp(call Call, crossing mpaCrossing, alternate bool) {
	// Sector centres from BSP 3 which do not cross any automatic change.
	// The last alternative also lies in 06a, after 06c has already fired.
	type gate struct {
		label    string
		pos      []float64
		expected any
	}
	pick := func(a, b gate) gate {
		if alternate {
			return a
		}
		return b
	}
	gates := []gate{
		{"tv_enc_grunt_camp", []float64{-50.190, 94.486, 9.502}, nil},
		{"tv_gc_ini_01", []float64{-49.537, 93.264, 4.980}, nil},
		{"tv_gc_01", []float64{-55.498, 73.628, 2.209}, 1},
		pick(gate{"tv_gc_03", []float64{-46.272, 63.224, 1.860}, 3}, gate{"tv_gc_02", []float64{-36.652, 84.864, 3.241}, 2}),
		pick(gate{"tv_gc_05", []float64{-34.644, 63.211, 0.873}, 5}, gate{"tv_gc_04", []float64{-32.331, 71.170, 0.552}, 4}),
		pick(gate{"tv_gc_06c", []float64{-47.786, 58.816, 4.531}, 6}, gate{"tv_gc_06a", []float64{-22.001, 53.748, 7.766}, 6}),
		pick(gate{"tv_gc_07b", []float64{-29.563, 52.782, 4.319}, 7}, gate{"tv_gc_07a", []float64{-46.158, 58.879, 4.198}, 7}),
	}
	for _, g := range gates {
		row, save := crossing(g.label, g.pos, mpaTargets{3: {3}}, nil, nil)
		row["control"] = mpaGlobal(call, "g_gc_obj_control")
		row["saves"] = get(call("hs.calls", Obj{"builtin": "game_save"}), "calls")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		actors := Obj{}
		for _, s := range asArr(get(call("sim.ai.squads", nil), "squads")) {
			if strings.HasPrefix(str(get(s, "name")), "sq_gc_") {
				actors[str(get(s, "name"))] = get(s, "actors")
			}
		}
		row["camp_actors"] = actors
		save()
		if row["control"] == nil || (g.expected != nil && !mpaEq(row["control"], float64(g.expected.(int)))) {
			fail("%s: unexpected camp objective %s", g.label, repr(row["control"]))
		}
		if g.label == "tv_enc_grunt_camp" {
			for _, squad := range []string{"sq_gc_grunt_01", "sq_gc_grunt_02", "sq_gc_grunt_03"} {
				if !truthy(actors[squad]) {
					fail("%s: no living actors in %s", g.label, squad)
				}
			}
		}
	}
}

// Navigation sector centres on Path A (BSP 4) and Substation (BSP 5).
// The last two pairs of Substation volumes overlap on walkable ground.
// One placement advances both, so require the second value each time.
var mpaPathA = []mpaGate{
	{0, []float64{-49.289, 58.611, 4.261}},
	{1, []float64{-51.375, 60.436, 3.475}},
	{2, []float64{-48.110, 51.593, 3.967}},
	{3, []float64{-62.234, 44.603, 4.470}},
	{4, []float64{-68.113, 51.741, 5.276}},
	{5, []float64{-77.601, 53.103, 3.640}},
	{6, []float64{-84.032, 47.483, 5.439}},
	{7, []float64{-79.639, 39.149, 5.366}},
	{8, []float64{-70.302, 44.457, 2.934}},
	{9, []float64{-66.109, 42.759, 3.822}},
}

var mpaSubstation = []mpaGate{
	{0, []float64{-58.204, 37.450, 6.948}},
	{1, []float64{-43.921, 31.022, 4.129}},
	{2, []float64{-52.910, 7.476, 2.202}},
	{3, []float64{-38.435, 25.399, 3.191}},
	{4, []float64{-35.023, 22.433, 3.864}},
	{5, []float64{-31.868, 15.554, -0.532}},
	{6, []float64{-21.503, 27.420, 1.791}},
	{8, []float64{-9.953, 18.344, 1.547}},
	{10, []float64{-9.463, 9.707, 0.874}},
}

// BSP 6 sectors 135, 65, 5, 43, 9, 7, 20 and 26. The switch at
// volume 17 also touches objective 6. Probe it after that objective.
var mpaPathB = []mpaGate{
	{0, []float64{1.010, 16.461, 1.345}},
	{1, []float64{8.802, 21.168, 5.359}},
	{2, []float64{-1.642, 31.240, 2.873}},
	{3, []float64{-2.307, 38.708, 1.537}},
	{4, []float64{-7.102, 39.582, 2.660}},
	{5, []float64{-7.569, 49.231, 1.661}},
	{6, []float64{-0.482, 65.102, -0.929}},
	{7, []float64{11.741, 60.237, 1.216}},
}

// checkPathBPools needs a living Jackal from each pool. row["actors"] maps a
// squad name to its live actor count.
func checkPathBPools(row Obj) {
	for _, r := range [][2]int{{2, 9}, {10, 16}} {
		low, high := r[0], r[1]
		pool := map[string]bool{}
		for i := low; i <= high; i++ {
			pool[fmt.Sprintf("sq_pb_jackal_%02d", i)] = true
		}
		found := false
		for key, live := range asObj(get(row, "actors")) {
			if truthy(live) && pool[strings.TrimSuffix(key, "_heroic")] {
				found = true
			}
		}
		if !found {
			fail("Path B has no living Jackals from pool %d–%d", low, high)
		}
	}
}

func sierraEncounter(call Call, crossing mpaCrossing, prefix string, slot int, gates []mpaGate, waves map[int][]string) {
	control := fmt.Sprintf("g_%s_obj_control", prefix)
	for _, g := range gates {
		expected := g.expected
		var label string
		if expected != 0 {
			label = fmt.Sprintf("tv_%s_%02d", prefix, expected)
		} else {
			label = map[string]string{"pa": "tv_enc_path_a", "ss": "tv_enc_substation", "pb": "tv_enc_path_b"}[prefix]
		}
		row, save := crossing(label, g.pos, mpaTargets{slot: {slot}}, nil, nil)
		row["control"] = mpaGlobal(call, control)
		row["saves"] = get(call("hs.calls", Obj{"builtin": "game_save"}), "calls")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		actors := Obj{}
		for _, s := range asArr(get(call("sim.ai.squads", nil), "squads")) {
			if strings.HasPrefix(str(get(s, "name")), fmt.Sprintf("sq_%s_", prefix)) {
				actors[str(get(s, "name"))] = get(s, "actors")
			}
		}
		row["actors"] = actors
		save()
		if !mpaEq(row["control"], float64(expected)) {
			fail("%s: expected %s=%d, got %s", label, control, expected, repr(row["control"]))
		}
		if prefix == "pb" && expected == 0 {
			checkPathBPools(row)
		}
		for _, squad := range waves[expected] {
			// An authored squad may split into difficulty-specific H2 fireteams.
			found := false
			for key, live := range actors {
				if truthy(live) && (key == squad || strings.HasPrefix(key, squad+"_ft")) {
					found = true
				}
			}
			if !found {
				fail("%s: no living actors in %s", label, squad)
			}
		}
	}
}

// sierraDam probes either set of late automatic triggers from the opening spawn.
func sierraDam(call Call, caseName, captures string, alternate, camp, station, pathB bool) {
	mission := "sierra-dam"
	if alternate {
		mission = "sierra-alt"
	}
	route, crossing := retainedCrossings(call, caseName, captures, mission, []int{9})
	// Disc navigation sector centres, raised 0.15. Each sector belongs to
	// a structure shared by both sides of the corresponding switch.
	pick := func(a, b mpaGate) mpaGate {
		if alternate {
			return a
		}
		return b
	}
	gates := []mpaGate{
		{2, []float64{-41.373, 151.308, 10.082}},
		{4, []float64{-79.523, 93.657, 7.458}},
		{7, []float64{-41.736, 90.660, 10.368}},
		{11, []float64{-65.070, 51.374, 4.960}},
		{13, []float64{-53.587, 34.413, 6.938}},
		{17, []float64{-7.823, 65.666, 1.914}},
		pick(mpaGate{162, []float64{48.483, 46.053, 4.327}}, mpaGate{19, []float64{40.718, 49.594, -2.962}}),
		pick(mpaGate{22, []float64{84.500, 16.319, -15.455}}, mpaGate{21, []float64{79.885, 50.546, -13.942}}),
	}
	var expected, changes []Arr
	for origin, volumes := range [][]int{{2}, {4}, {7}, {11}, {13}, {17}, {19, 162}, {21, 22}} {
		for _, volume := range volumes {
			expected = append(expected, Arr{volume, origin, origin + 1})
		}
	}
	for _, s := range asArr(get(route, "switches")) {
		changes = append(changes, Arr{get(s, "volume"), get(s, "from"), get(s, "to")})
	}
	if !mpaSame(mpaSorted(changes), mpaSorted(expected)) {
		fail("unexpected Sierra switches: %s", repr(changes))
	}
	for origin, g := range gates {
		volume := g.expected
		crossing(fmt.Sprintf("volume-%d", volume), g.pos, mpaTargets{origin: {origin + 1}}, nil, nil)
		if (camp || station) && volume == 7 {
			gruntCamp(call, crossing, alternate)
		}
		if station && volume == 11 {
			sierraEncounter(call, crossing, "pa", 4, mpaPathA,
				map[int][]string{0: {"sq_pa_cov_01"}, 3: {"sq_pa_cov_02"}})
		}
		if station && volume == 13 {
			sierraEncounter(call, crossing, "ss", 5, mpaSubstation,
				map[int][]string{0: {"sq_ss_cov_01", "sq_ss_cov_02", "sq_ss_cov_03"},
					4: {"sq_ss_cov_04", "sq_ss_cov_05"}})
			if pathB {
				sierraEncounter(call, crossing, "pb", 5, mpaPathB[:len(mpaPathB)-1], nil)
			}
		}
		if pathB && volume == 17 {
			sierraEncounter(call, crossing, "pb", 6, mpaPathB[len(mpaPathB)-1:], nil)
		}
	}
	fmt.Printf("%s  Sierra 117 ground checks reached the dam via volume %d\n", caseName, gates[len(gates)-1].expected)
}

// mpaTsavoStep is (script gate or crossing, source BSP, navigation sector,
// floor + 0.15, from, to). The last cavern gates overlap the first commit
// boxes. Enter the next member in each paired zone before testing the next
// transfer.
type mpaTsavoStep struct {
	label       string
	bsp, sector int
	pos         []float64
	from, to    int
}

var mpaTsavoSteps = []mpaTsavoStep{
	{"tv_elev_oc1", 0, 0, []float64{241.590, -169.371, -13.093}, 0, 0},
	{"tv_elev_oc2", 0, 51, []float64{234.773, -171.378, -12.850}, 0, 0},
	{"tv_elev_oc3", 0, 20, []float64{225.056, -166.988, -12.850}, 0, 0},
	{"tv_cav_oc1", 1, 2151, []float64{212.782, -164.978, -12.850}, 0, 0},
	{"tv_cav_oc2", 1, 267, []float64{189.321, -176.004, -13.274}, 0, 0},
	{"tv_cav_oc3", 1, 273, []float64{155.213, -180.993, -18.820}, 0, 0},
	{"tv_cav_oc4", 1, 828, []float64{161.774, -217.973, -28.056}, 0, 0},
	{"tv_cav_oc5", 1, 1244, []float64{159.763, -237.454, -24.635}, 0, 0},
	{"tv_cav_oc6", 1, 2012, []float64{178.864, -261.984, -26.984}, 0, 0},
	{"tv_cav_oc7", 1, 2104, []float64{170.566, -274.515, -27.956}, 0, 1},
	{"tv_cav_oc8", 1, 731, []float64{148.087, -278.691, -27.142}, 1, 1},
	{"bc_seam", 2, 1908, []float64{130.103, -281.289, -27.181}, 1, 2},
	{"cd", 2, 2881, []float64{-18.639, -201.215, -1.446}, 2, 3},
	{"cd_seam", 3, 1271, []float64{-0.901, -157.626, 0.891}, 3, 4},
	{"de", 3, 67, []float64{84.097, -55.524, -2.834}, 4, 5},
}

// Outside approach sector, approach and landing at floor + 0.15, forward ticks.
// Cross the edges of volumes 1, 2 and 4 on the retained member of each zone.
var mpaTsavoWalks = map[string]*mpaWalk{
	"tv_cav_oc7": {1388, []float64{170.927, -268.105, -27.096}, []float64{170.927, -269.345, -27.463}, 18},
	"cd":         {445, []float64{18.752, -188.989, -4.075}, []float64{17.620, -188.483, -4.065}, 18},
	"de":         {1112, []float64{63.299, -42.516, -2.499}, []float64{64.527, -42.342, -2.582}, 18},
}

// tsavoRoute exercises the scripted opening and the three forward zone
// changes on foot.
func tsavoRoute(call Call, caseName, captures string) {
	route, crossing := retainedCrossings(call, caseName, captures, "tsavo", []int{7})
	var transfers, pairs []Arr
	for _, s := range asArr(get(route, "switches")) {
		if get(s, "centre") != nil {
			transfers = append(transfers, Arr{get(s, "volume"), get(s, "from"), get(s, "to"), opt(s, "clusters")})
		}
	}
	mpaSorted(transfers)
	var expected []Arr
	for _, v := range []int{0, 1} {
		expected = append(expected, Arr{v, 0, 1, Arr{2, 8}})
	}
	for _, v := range []int{2, 3} {
		for _, origin := range []int{1, 2} {
			expected = append(expected, Arr{v, origin, 3, Arr{6, 13}})
		}
	}
	for _, origin := range []int{3, 4} {
		expected = append(expected, Arr{4, origin, 5, Arr{7, 23}})
	}
	for _, s := range asArr(get(route, "switches")) {
		if get(s, "centre") == nil && truthy(opt(s, "clusters")) {
			pairs = append(pairs, Arr{get(s, "from"), get(s, "to")})
		}
	}
	mpaSorted(pairs)
	wantPairs := []Arr{{1, 2}, {2, 1}, {3, 4}, {4, 3}, {5, 6}, {6, 5}}
	if !mpaSame(transfers, expected) || !mpaSame(pairs, wantPairs) {
		fail("incomplete Tsavo automatic switches")
	}
	waits := map[string]bool{}
	for _, item := range asArr(get(route, "route")) {
		waits[str(get(item, "trigger"))] = true
	}
	var previous Obj
	for _, step := range mpaTsavoSteps {
		label := step.label
		if strings.HasPrefix(label, "tv_") && !waits[label] {
			fail("missing Tsavo script wait %s", label)
		}
		row, save := crossing(label, step.pos, mpaTargets{step.from: {step.to}}, step.sector, mpaTsavoWalks[label])
		row["source_bsp"] = step.bsp
		save()
		if math.Abs(num(row["before"])-(num(get(row, "pos", 2))-0.15)) > 0.01 {
			fail("%s: unexpected Tsavo floor", label)
		}
		if !strings.HasPrefix(label, "tv_") {
			continue
		}
		if label == "tv_elev_oc3" {
			// Remain outside tv_elev_nokill for the lineup and button
			// delays. The title's independent save must settle before OC1.
			waitTicks(call, 300, 220000)
			row["button"] = get(call("hs.calls", Obj{"script": "sc_elevator_start", "builtin": "device_set_power"}), "calls")
		}
		controls := map[string]any{}
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			controls[str(get(g, "name"))] = opt(g, "value", "number")
		}
		row["insertion"] = controls["s_insertion_index"]
		row["elevator"] = controls["s_elevator_obj_control"]
		row["cavern"] = controls["s_cavern_obj_control"]
		row["saves"] = get(call("hs.calls", Obj{"builtin": "game_save"}), "calls")
		row["checkpoint"] = call("campaign.checkpoint", nil)
		if truthy(get(row, "checkpoint", "saving")) || truthy(get(row, "checkpoint", "save_level")) {
			waitTicks(call, 215, 180000)
			row["checkpoint"] = call("campaign.checkpoint", nil)
		}
		save()
		n, err := strconv.Atoi(label[len(label)-1:])
		if err != nil {
			fail("bad Tsavo label %s", label)
		}
		goal := [2]int{3, n}
		if strings.HasPrefix(label, "tv_elev") {
			goal = [2]int{n, 0}
		}
		if !mpaEq(row["insertion"], 1) || !mpaEq(row["elevator"], float64(goal[0])) || !mpaEq(row["cavern"], float64(goal[1])) {
			fail("%s: unexpected Tsavo objective", label)
		}
		if label == "tv_elev_oc1" {
			any1 := false
			for _, c := range asArr(row["saves"]) {
				if get(c, "script") == "sc_elevator_start" {
					any1 = true
				}
			}
			if !any1 {
				fail("missing Tsavo elevator save request")
			}
		}
		if label == "tv_elev_oc3" && (!truthy(row["button"]) || truthy(get(row, "checkpoint", "saving")) ||
			truthy(get(row, "checkpoint", "save_level"))) {
			fail("Tsavo entrance or checkpoint did not settle")
		}
		if label == "tv_cav_oc1" || label == "tv_cav_oc5" {
			prior := map[string]bool{}
			for _, c := range asArr(get(previous, "saves")) {
				prior[repr(get(c, "seq"))] = true
			}
			requested := false
			for _, c := range asArr(row["saves"]) {
				if get(c, "script") == "sc_cavern_start" && !prior[repr(get(c, "seq"))] {
					requested = true
				}
			}
			if !requested || !checkpointWritten(previous, row) {
				fail("%s: no new Tsavo cavern checkpoint", label)
			}
		}
		previous = row
	}
	fmt.Printf("%s  Tsavo opening controls, cavern checkpoints and transfers through de confirmed\n", caseName)
}

// covenantRoute tests the two automatic changes on retained ground,
// without selecting a BSP.
func covenantRoute(call Call, caseName, captures string) {
	route, crossing := retainedCrossings(call, caseName, captures, "covenant", mpaRange(6, 17))
	var changes []Arr
	for _, s := range asArr(get(route, "switches")) {
		if v := intv(get(s, "volume")); v == 1 || v == 170 || v == 213 {
			changes = append(changes, Arr{get(s, "volume"), get(s, "from"), get(s, "to")})
		}
	}
	mpaSorted(changes)
	if !mpaSame(changes, []Arr{{1, 2, 4}, {1, 3, 4}, {170, 0, 2}, {170, 1, 3}, {213, 0, 2}, {213, 1, 3}}) {
		fail("incomplete beach or tower changes")
	}
	var upper []any
	for _, s := range asArr(get(route, "switches")) {
		if mpaEq(get(s, "volume"), 171) && mpaEq(get(s, "from"), 4) {
			upper = append(upper, get(s, "to"))
		}
	}
	if len(upper) != 1 || !(5 <= num(upper[0]) && num(upper[0]) < num(get(call("sim.bsps", nil), "count"))) {
		fail("missing upper tower destination")
	}
	// Use 0.15 above sector 229 on BSP 0, then enter the shared collision
	// strip (cluster 2, sector 1535 of BSP 2) before approaching sector 0.
	// A direct jump to the tower can miss the internal partition switch.
	crossing("beach", []float64{-202.407, 107.969, 13.597}, mpaTargets{0: {2}}, nil, nil)
	crossing("approach", []float64{-192.959, 36.17, 43.700}, mpaTargets{2: {2, 3}}, nil, nil)
	crossing("tower", []float64{-183.787, 21.537, 26.201}, mpaTargets{2: {4}, 3: {4}}, nil, nil)
	fmt.Printf("%s  Beach and first tower activated with retained ground\n", caseName)
}

// floodgateExit operates the live control and follows the game's own
// next-level request.
func floodgateExit(call Call, caseName, captures string) {
	sandbox := mpaSandbox(caseName)
	path := join(captures, sandbox+"-floodgate-exit.json")
	ending := "050_floodvoi_mission_won"
	evidence := Obj{"case": caseName}

	save := func() { writeJSON(path, evidence, true) }

	// Disc BSP 6 surface 632 faces the beacon. Approach from its northeast
	// edge at standing eye height and let the normal interaction search run.
	controls := call("world.query", Obj{"kind": Arr{"control"}, "tag": "050_floodvoi_invisible_switch"})
	evidence["controls"] = controls
	save()
	if !mpaEq(get(controls, "total"), 1) {
		fail("expected exactly one live Cortana switch")
	}
	sw := get(controls, "objects", 0)
	pos := []float64{1.1, -102.9, -15.31}
	eye := []float64{pos[0], pos[1], pos[2] + 0.65}
	swPos := vec(get(sw, "pos"))
	distance := dist(eye, swPos)
	if !(0.1 < distance && distance < 1.25) {
		fail("Cortana switch outside the approach")
	}
	facing := make([]float64, 3)
	for i := range facing {
		facing[i] = (swPos[i] - eye[i]) / distance
	}
	call("sim.state.set", Obj{"player": "player.0", "pos": floats(pos...), "facing": floats(facing...)})
	waitTicks(call, 45, 90000)
	interaction := call("sim.interaction", nil)
	evidence["interaction"] = interaction
	before := call("hs.calls", Obj{"script": ending, "builtin": "device_group_get", "limit": 1})
	evidence["before"] = before
	save()
	record := opt(interaction, "record")
	if !truthy(record) {
		record = Obj{}
	}
	if !mpaEq(opt(record, "kind"), 3) || "control."+strings.ToLower(str(get(record, "object"))[2:]) != strings.ToLower(str(get(sw, "id"))) {
		fail("player cannot interact with the Cortana switch")
	}
	if !truthy(get(before, "calls")) || !reflect.DeepEqual(opt(before, "calls", 0, "result"), Obj{"type": "real", "value": 0.0}) {
		fail("Cortana device group not waiting at zero")
	}
	copyFile(str(get(call("render.capture", nil), "path")), join(captures, sandbox+"-floodship.png"))
	func() {
		defer call("input.release", Obj{"player": 0})
		pad := call("input.pad", Obj{"player": 0, "steps": Arr{Obj{"buttons": Arr{"x"}, "ticks": 45}}})
		if !truthy(get(pad, "open")) {
			fail("player zero has no open pad")
		}
		// The script waits 53 ticks after activation. Read its calls before
		// the end countdown expires and the next map clears the call ring.
		waitTicks(call, 115, 180000)
	}()
	calls := asArr(get(call("hs.calls", Obj{"script": ending, "since": get(before, "next")}), "calls"))
	evidence["ending"] = calls
	evidence["faults"] = get(call("hs.faults", nil), "faults")
	save()
	var activated, won []any
	for _, c := range calls {
		if get(c, "builtin") == "device_group_get" && opt(c, "result", "type") == "real" && num(get(c, "result", "value")) > 0 {
			activated = append(activated, c)
		}
		if get(c, "builtin") == "game_won" {
			won = append(won, c)
		}
	}
	if len(activated) == 0 || len(won) != 1 || num(get(won[0], "seq")) <= num(get(activated[0], "seq")) || truthy(evidence["faults"]) {
		fail("Cortana switch did not lead to a clean game_won")
	}
	entered := get(call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map": "070_waste", "map_ticks": 150},
		"timeout_ms": 400000}), "at")
	evidence["arrival"] = entered
	save()
	if get(entered, "mode") != "campaign" {
		fail("The Ark did not open in campaign mode")
	}
	scenario := checkScenario(call, "halo3/070_waste", str(get(entered, "map")))
	info := capture(call, sandbox+":halo3/070_waste", scenario)
	evidence["ark"] = info
	save()
	health := opt(info, "player", "health")
	if health == nil {
		health = 0.0
	}
	if num(health) <= 0 {
		fail("no live player after Floodgate")
	}
	checkLoadout(scenario, true, asObj(get(info, "player")))
	info["player_biped"] = checkPlayerBiped(call, asObj(get(info, "unit")), sandbox)
	copyFile(str(get(info, "frame", "path")), join(captures, sandbox+"-ark-arrival.png"))
	save()
	fmt.Printf("%s  Cortana switch activated, game_won and The Ark loaded with %s\n", caseName, sandbox)
}

// mpaArkGate is a trigger index, the expected LZ and Bowl controls, a
// position and the rebuilt zone_0 floor. The landing-zone middle overlaps
// cave 0, so the cave is entered separately first to exercise the wait on
// LZ progress 30.
type mpaArkGate struct {
	volume, lz, bowl int
	pos              [3]float64
	height           float64
}

var mpaArkGates = []mpaArkGate{
	{136, 10, 0, [3]float64{119.091, 362.639, 17.245}, 17.0948},
	{139, 10, 10, [3]float64{109.716, 362.337, 17.296}, 17.1262},
	{137, 20, 10, [3]float64{104.379, 367.746, 17.290}, 17.1402},
	{274, 30, 10, [3]float64{91.449, 372.079, 16.681}, 16.5031},
	{275, 40, 10, [3]float64{85.800, 371.801, 17.482}, 17.3242},
	{138, 40, 20, [3]float64{75.629, 361.606, 17.759}, 17.6089},
	{140, 40, 30, [3]float64{74.397, 347.327, 19.192}, 19.0425},
	{273, 40, 32, [3]float64{64.068, 350.898, 19.565}, 19.4399},
	{215, 40, 35, [3]float64{67.658, 364.258, 18.198}, 18.0478},
	{141, 40, 40, [3]float64{59.557, 355.374, 18.117}, 17.9670},
}

// mpaArkRow is a Bowl 1 squad: its name, start count and Normal actors.
// game.load defaults to Normal. The second sniper is Heroic and Legendary only.
type mpaArkRow struct {
	name   string
	starts int
	count  int
}

var mpaArkRows = []mpaArkRow{
	{"cov_b1_ini", 5, 5}, {"cov_b1_ini_grunts_0", 5, 3},
	{"cov_b1_ini_brutes_0", 2, 2}, {"cov_b1_ini_jackals_0", 2, 2},
	{"cov_b1_ini_jackals_1", 2, 2}, {"cov_b1_ini_jackals_2", 1, 1},
	{"cov_b1_ini_jackals_2_ft1", 1, 0}, {"cov_b1_watchtower", 2, 2},
}

// arkFlights requires independent successful bindings and live playback at
// touchdown.
func arkFlights(events Arr) {
	units := map[string]bool{}
	for i, delay := range []float64{570, 690} {
		script := fmt.Sprintf("cs_lz_pelican_%d_landing", i)
		var calls, starts Arr
		for _, c := range events {
			if get(c, "script") == script {
				calls = append(calls, c)
			}
		}
		for _, c := range calls {
			if mpaEq(get(c, "index"), 203) {
				starts = append(starts, c)
			}
		}
		if len(starts) != 1 || !reflect.DeepEqual(get(starts[0], "result"), Obj{"type": "boolean", "value": true}) {
			fail("%s: missing successful relative animation", script)
		}
		start := starts[0]
		unit := get(start, "args", 0)
		if units[repr(unit)] || unit == "none" || unit == "0xffffffff" {
			fail("%s: missing distinct aircraft", script)
		}
		units[repr(unit)] = true
		playing := map[float64]bool{}
		for _, c := range calls {
			if mpaEq(get(c, "index"), 207) && reflect.DeepEqual(get(c, "args"), Arr{unit}) &&
				reflect.DeepEqual(get(c, "result"), Obj{"type": "boolean", "value": true}) {
				playing[num(get(c, "tick"))] = true
			}
		}
		live := false
		for _, c := range calls {
			value := opt(c, "result", "value")
			if value == nil {
				value = 0.0
			}
			if mpaEq(get(c, "index"), 199) && reflect.DeepEqual(get(c, "args"), Arr{unit}) && playing[num(get(c, "tick"))] &&
				num(get(c, "tick"))-num(get(start, "tick")) >= delay && num(value) > 0 {
				live = true
			}
		}
		if !live {
			fail("%s: missing live touchdown frame", script)
		}
	}
}

// arkActors compares script operands, live squad totals and distinct AI units.
func arkActors(sample Obj, orders Arr) {
	ai := get(sample, "ai")
	g := get(ai, "globals")
	if !(truthy(g) && truthy(get(g, "on")) && truthy(get(g, "initialised"))) {
		fail("Bowl 1 AI is inactive")
	}
	squads := map[string]any{}
	for _, s := range asArr(get(sample, "squads")) {
		squads[str(get(s, "name"))] = s
	}
	var expected []int64
	units := map[string]bool{}
	for _, row := range mpaArkRows {
		s, ok := squads[row.name]
		if !ok || !mpaEq(get(s, "starts"), float64(row.starts)) || !mpaEq(get(s, "actors"), float64(row.count)) {
			fail("%s: expected %d actors from %d starts, got %s", row.name, row.count, row.starts, repr(s))
		}
		if row.count != 0 {
			expected = append(expected, int64(intv(get(s, "index"))))
		}
		var live []string
		for _, a := range asArr(get(ai, "actors")) {
			if repr(get(a, "squad")) == repr(get(s, "index")) && truthy(get(a, "unit")) {
				live = append(live, str(get(a, "unit")))
			}
		}
		fresh := map[string]bool{}
		for _, u := range live {
			if !units[u] {
				fresh[u] = true
			}
		}
		if len(live) != row.count || len(fresh) != row.count {
			fail("%s: missing or repeated live AI unit", row.name)
		}
		for _, u := range live {
			units[u] = true
		}
	}
	wrong := len(orders) != len(expected)
	for i, c := range orders {
		n, err := strconv.ParseInt(str(get(c, "args", 0)), 0, 64)
		if err != nil || i >= len(expected) || n != expected[i] ||
			get(c, "script") != "bowl_1" || !mpaEq(get(c, "index"), 290) {
			wrong = true
		}
		if i+1 < len(orders) && num(get(orders[i+1], "tick"))-num(get(c, "tick")) != 1 {
			wrong = true
		}
	}
	if wrong {
		fail("wrong Bowl 1 placement sequence or spacing")
	}
}

// arkBowl reads a fresh Ark opening, moving only player zero between safe floors.
func arkBowl(call Call, caseName, captures string) {
	prefix := mpaSandbox(caseName) + "-ark-"
	destination := join(captures, prefix+"bowl.json")
	at := get(call("session.status", nil), "at")
	if get(at, "mode") != "campaign" || get(at, "phase") != "gameplay" {
		fail("expected live Ark campaign")
	}
	scenario := checkScenario(call, "halo3/070_waste", str(get(at, "map")))
	events := Arr{}
	samples := Arr{}
	evidence := Obj{"case": caseName, "scenario": scenario, "method": "controlled player placements",
		"events": events, "samples": samples, "complete": false}
	cursor := 0

	save := func() {
		evidence["events"], evidence["samples"] = events, samples
		writeJSON(destination, evidence, true)
	}

	sample := func(label string, controls [2]int) Obj {
		player := mpaPlayer0(call)
		state := Obj{}
		for _, g := range asArr(get(call("hs.globals", nil), "globals")) {
			state[str(get(g, "name"))] = get(g, "value")
		}
		page := call("hs.calls", Obj{"since": cursor, "limit": 4096})
		pageCalls, next := asArr(get(page, "calls")), intv(get(page, "next"))
		lost := len(pageCalls) != next-cursor || next < cursor
		for i, c := range pageCalls {
			if !mpaEq(get(c, "seq"), float64(cursor+i)) {
				lost = true
			}
		}
		if lost {
			fail("%s: lost Ark call history", label)
		}
		cursor = next
		// Keep every successful volume hit, including an unexpected rear bypass.
		for _, c := range pageCalls {
			index := intv(get(c, "index"))
			if index == 199 || index == 203 || index == 290 || index == 291 || index == 588 || index == 751 ||
				(index == 33 || index == 207) && opt(c, "result", "value") == true {
				events = append(events, c)
			}
		}
		saves := Arr{}
		for _, c := range events {
			if mpaEq(get(c, "index"), 588) {
				saves = append(saves, c)
			}
		}
		row := Obj{"label": label, "player": player, "state": state, "faults": get(call("hs.faults", nil), "faults"),
			"checkpoint": call("campaign.checkpoint", nil), "saves": saves}
		samples = append(samples, row)
		save()
		if !truthy(player) || num(get(player, "health")) <= 0 || truthy(row["faults"]) ||
			truthy(get(row, "checkpoint", "revert_requested")) ||
			repr(get(samples, 0, "player", "unit")) != repr(get(player, "unit")) ||
			len(samples) > 1 && num(get(samples, len(samples)-2, "checkpoint", "tick")) > num(get(row, "checkpoint", "tick")) {
			fail("%s: lost player, script fault or revert", label)
		}
		values := []any{}
		for _, k := range []string{"g_insertion_index", "s_lz_progression", "s_b1_progression"} {
			values = append(values, opt(state, k, "number"))
		}
		if !mpaEq(values[0], 1) || !mpaEq(values[1], float64(controls[0])) || !mpaEq(values[2], float64(controls[1])) {
			fail("%s: unexpected Ark controls %s", label, repr(values))
		}
		return row
	}

	wait := func(ticks int) { waitTicks(call, ticks, 400000) }

	checkpoint := func(start, row Obj, script string, controls [2]int) Obj {
		if !checkpointWritten(start, row) {
			wait(215)
			row = sample(script+"-settled", controls)
		}
		if !checkpointWritten(start, row) || len(asArr(row["saves"])) != len(asArr(start["saves"]))+1 ||
			get(row, "saves", -1, "script") != script {
			fail("%s: missing fresh completed checkpoint", script)
		}
		return row
	}

	frame := func(label string) {
		copyFile(str(get(call("render.capture", nil), "path")), join(captures, prefix+label+".png"))
	}

	floor := func(pos [3]float64, expected float64) float64 {
		start := []float64{pos[0], pos[1], pos[2] + 0.5}
		hit := call("collision.trace", Obj{"start": floats(start...), "delta": Arr{0, 0, -1}, "flags": 1})
		fraction := num(get(hit, "fraction"))
		if !truthy(get(hit, "hit_type")) || !(0 <= fraction && fraction <= 1) ||
			!mpaIsClose(start[2]-fraction, expected, 0.025) {
			fail("%s: unexpected active collision floor", repr(pos))
		}
		return start[2] - fraction
	}

	defer save()
	start := sample("insertion", [2]int{0, 0})
	flags := []string{"b_lz_pelican_0_arrived", "b_lz_pelican_1_arrived"}
	freshFlights := true
	for _, k := range flags {
		if opt(get(start, "state"), k, "boolean") != false {
			freshFlights = false
		}
	}
	if truthy(start["saves"]) || !freshFlights {
		fail("expected fresh Ark flights before the chapter save")
	}
	// Drain before the per-tick cave poll can evict the intro bindings.
	wait(350)
	sample("approach", [2]int{0, 0})
	wait(500)
	chapter := checkpoint(start, sample("arrival", [2]int{0, 0}), "070_chapter_installation", [2]int{0, 0})
	arkFlights(events)
	for _, k := range flags {
		if get(chapter, "state", k, "boolean") != true {
			fail("both arrival flags required")
		}
	}
	var shown Arr
	for _, c := range events {
		if mpaEq(get(c, "index"), 751) {
			shown = append(shown, c)
		}
	}
	if len(shown) != 1 || get(shown[0], "script") != "070_chapter_installation" ||
		!reflect.DeepEqual(get(shown[0], "args"), Arr{"0"}) ||
		num(get(shown[0], "seq")) <= num(get(chapter, "saves", 0, "seq")) {
		fail("missing Ark objective zero after chapter save")
	}
	frame("chapter")
	for _, g := range mpaArkGates {
		volume, lz, bowl, pos, height := g.volume, g.lz, g.bowl, g.pos, g.height
		before := floor(pos, height)
		since := cursor
		call("sim.state.set", Obj{"player": "player.0", "pos": floats(pos[:]...), "exact": true})
		if volume == 139 || volume == 274 {
			wait(45)
		} else {
			wait(20)
		}
		row := sample(strconv.Itoa(volume), [2]int{lz, bowl})
		row["target"] = floats(pos[:]...)
		row["before"] = before
		row["after"] = floor(pos, height)
		player := row["player"]
		if truthy(get(player, "physics", "airborne")) || math.Abs(num(row["after"])-before) > 0.01 ||
			!(dist(vec(get(player, "pos")), []float64{pos[0], pos[1], num(row["after"])}) <= 0.35) {
			fail("%d: player did not land on verified floor", volume)
		}
		script := "b1_player_progression"
		if volume == 136 || volume == 137 || volume == 274 || volume == 275 {
			script = "lz_player_progression"
		}
		var hits, hitVolumes, orders Arr
		for _, c := range events {
			if num(get(c, "seq")) >= float64(since) && mpaEq(get(c, "index"), 33) && get(c, "script") == script {
				hits = append(hits, c)
				n, err := strconv.ParseInt(str(get(c, "args", 0)), 0, 64)
				if err != nil {
					fail("%d: bad volume test argument", volume)
				}
				hitVolumes = append(hitVolumes, float64(n))
			}
			if mpaEq(get(c, "index"), 290) || mpaEq(get(c, "index"), 291) {
				orders = append(orders, c)
			}
		}
		if len(hitVolumes) != 1 || hitVolumes[0] != float64(volume) {
			fail("%d: missing or unexpected positive volume test", volume)
		}
		switch {
		case lz < 30:
			row["squads"] = get(call("sim.ai.squads", nil), "squads")
			for _, s := range asArr(row["squads"]) {
				if strings.HasPrefix(str(get(s, "name")), "cov_b1_") && truthy(get(s, "actors")) {
					fail("live Bowl 1 actors before LZ control 30")
				}
			}
			if len(orders) > 0 || !reflect.DeepEqual(row["saves"], chapter["saves"]) {
				fail("Bowl 1 started before LZ control 30")
			}
		case volume == 274:
			row["ai"] = call("world.ai", nil)
			row["squads"] = get(call("sim.ai.squads", nil), "squads")
			arkActors(row, orders)
			frame("defenders")
			written := checkpoint(chapter, row, "bowl_1", [2]int{lz, bowl})
			if !(num(get(hits[0], "seq")) < num(get(written, "saves", -1, "seq")) &&
				num(get(written, "saves", -1, "seq")) < num(get(orders, 0, "seq"))) {
				fail("incorrect Bowl 1 trigger, save and placement order")
			}
		case len(orders) != 7 || len(asArr(row["saves"])) != 2:
			fail("unexpected extra Bowl 1 save or placement")
		}
	}
	frame("rear")
	evidence["complete"] = true
	fmt.Printf("%s  Ark flights, two checkpoints, 17 Normal defenders and Bowl 1 rear\n", caseName)
}
