package main

import (
	"fmt"
	"math"
	"os"
	"reflect"
	"sort"
	"strings"
)

// Port of scripts/h3-mp-check.py (checks of spawns and movement with a
// dedicated, settings-enabled h2 serve). This file holds the shared checks,
// the per-case run and the Guardian, Last Resort and first-person probes;
// the campaign routes live in the other mpcheck_*.go files.

var mpbMaps = []string{"guardian", "salvation", "chill", "construct", "cyberdyne", "deadlock",
	"isolation", "riverworld", "shrine", "snowbound", "zanzibar"}

// mpbCases is the default case list: all three sandboxes on 11 Halo 3 and
// two older maps.
func mpbCases() []string {
	var levels []string
	for _, name := range mpbMaps {
		levels = append(levels, "halo3_"+name)
	}
	levels = append(levels, "halo1_bloodgulch", "lockout")
	var cases []string
	for _, sandbox := range []string{"halo3", "halo2", "halo1"} {
		for _, level := range levels {
			cases = append(cases, sandbox+":"+level)
		}
	}
	return cases
}

type guardianPush struct {
	name      string
	pos       []float64
	direction float64
}

// Feet positions inside the two "out" boxes and the "up" cylinder.
// Both horizontal components point away from the cannon in the same sign.
var guardianPushes = []guardianPush{
	{"cannon_ii", []float64{-1.41602, -0.08238, 16.89328}, -1},
	{"cannon_iii", []float64{4.26534, -19.247, 17.34771}, 1},
	{"holy_light", []float64{-11.28472, -10.06238, 15.97870}, 0},
}

// mpbPyRepr is a string's Python repr as far as the messages need it.
func mpbPyRepr(x any) string {
	if x == nil {
		return "None"
	}
	if s, ok := x.(string); ok {
		return "'" + s + "'"
	}
	return fmt.Sprint(x)
}

// mpbPy prints a value as Python would in an f-string.
func mpbPy(x any) string {
	if x == nil {
		return "None"
	}
	switch v := x.(type) {
	case bool:
		if v {
			return "True"
		}
		return "False"
	case Obj, Arr:
		return repr(x)
	}
	return fmt.Sprint(x)
}

func mpbEq(a, b any) bool { return reflect.DeepEqual(a, b) }

// mpbOrEmpty is `x or {}`.
func mpbOrEmpty(x any) Obj {
	if m, ok := x.(Obj); ok {
		return m
	}
	return Obj{}
}

func mpbFloatEq(x any, want float64) bool { return isNum(x) && num(x) == want }

func checkLaunch(report Obj, sandbox string, pos []float64, direction float64) float64 {
	ticks := asArr(get(report, "ticks"))
	if get(report, "model") != sandbox || len(ticks) != 90 {
		fail("incomplete launcher probe or wrong movement model")
	}
	rows := append(Arr{get(report, "initial")}, ticks...)
	for _, row := range rows {
		if !allFinite(vec(get(row, "position"))) {
			fail("non-finite launcher position")
		}
	}
	peak := vec(get(rows[0], "position"))
	for _, row := range rows[1:] {
		// max keeps the first of equal heights.
		if p := vec(get(row, "position")); p[2] > peak[2] {
			peak = p
		}
	}
	dx, dy, rise := peak[0]-pos[0], peak[1]-pos[1], peak[2]-pos[2]
	if rise < 1.5 || (direction != 0 && math.Min(direction*dx, direction*dy) < 1) {
		fail("missed launch, displacement at apex (%.2f, %.2f, %.2f)", dx, dy, rise)
	}
	return rise
}

func guardianLaunchers(call Call, caseName, captures string) {
	sandbox := strings.SplitN(caseName, ":", 2)[0]
	for _, p := range guardianPushes {
		call("sim.state.set", Obj{"player": "player.0", "pos": floats(p.pos...), "exact": true})
		report := call("probe.move", Obj{"player": 0, "ticks": 90, "steps": Arr{Obj{"ticks": 90}}})
		if captures != "" {
			writeJSON(join(captures, sandbox+"-guardian-"+p.name+".json"), report, false)
		}
		var rise float64
		if err := try(func() { rise = checkLaunch(report, sandbox, p.pos, p.direction) }); err != nil {
			fail("%s: %s", p.name, err)
		}
		fmt.Printf("%s\t%s\trise=%.3f\n", caseName, p.name, rise)
	}
}

func checkWalk(report Obj, sandbox string) (float64, float64) {
	if get(report, "model") != sandbox {
		fail("expected %s movement, got %s", sandbox, mpbPy(get(report, "model")))
	}
	rows := append(Arr{get(report, "initial")}, asArr(get(report, "ticks"))...)
	if len(rows) != 61 {
		fail("expected 60 ticks, got %d", len(rows)-1)
	}
	// A player falling through an instance can still move sideways. Check
	// stability *before* walking, so a slope or a drop ahead is legitimate.
	var idle []float64
	for _, r := range rows[:16] {
		idle = append(idle, num(get(r, "position", 2)))
	}
	z := idle[0]
	if !allFinite(idle) {
		fail("non-finite spawn height")
	}
	lo, hi := idle[0], idle[0]
	for _, h := range idle {
		lo, hi = math.Min(lo, h), math.Max(hi, h)
	}
	unstable := hi-lo > 0.1
	for _, r := range rows[:16] {
		if !(math.Abs(num(get(r, "velocity", 2))) <= 1) {
			unstable = true
		}
	}
	if unstable {
		fail("unstable spawn, z=%.3f to %.3f", z, idle[len(idle)-1])
	}
	origin := vec(get(rows[15], "position"))
	end := vec(get(rows[len(rows)-1], "position"))
	distance := dist(origin[:2], end[:2])
	if !finite(distance) || distance < 0.1 {
		fail("did not walk, distance=%.3f", distance)
	}
	return z, distance
}

func checkScenario(call Call, level, actual string) string {
	source, stem, sep := strings.Cut(level, "/")
	if !sep {
		var ok bool
		source, stem, ok = strings.Cut(level, "_")
		if !ok || (source != "halo1" && source != "halo3") {
			source, stem = "halo2", level
		}
	}
	if actual != stem && actual != source+"_"+stem {
		fail("loaded %s, expected %s", actual, level)
	}
	index := call("edit.tags", Obj{"group": "scnr", "limit": 16})
	var path any
	for _, t := range asArr(get(index, "tags")) {
		if mpbEq(get(t, "tag"), get(index, "scenario")) {
			path = get(t, "name")
			break
		}
	}
	// The map name alone cannot distinguish Last Resort from Zanzibar.
	prefixes := map[string]string{"halo1": "halo1\\", "halo2": "scenarios\\", "halo3": "halo3\\"}
	prefix, ok := prefixes[source]
	if !ok {
		fail("KeyError: %s", source)
	}
	name := strOr(path)
	parts := strings.Split(strings.ToLower(name), "\\")
	if name == "" || !strings.HasPrefix(strings.ToLower(name), prefix) || parts[len(parts)-1] != stem {
		fail("loaded scenario %s, expected %s/%s", mpbPyRepr(path), source, stem)
	}
	return name
}

// armColours keeps the render inputs without recording the player's
// profile name.
func armColours(call Call) Obj {
	answer := call("player.appearance", nil)
	live := opt(mpbOrEmpty(opt(answer, "live")), "look")
	var primaryRGB any
	if truthy(live) {
		for _, c := range asArr(get(answer, "colours")) {
			if mpbEq(get(c, "name"), get(live, "primary")) {
				primaryRGB = get(c, "rgb")
				break
			}
		}
	}
	var liveOut any
	if truthy(live) {
		liveOut = Obj{"primary": get(live, "primary"), "secondary": get(live, "secondary")}
	}
	return Obj{
		"setting":     Obj{"primary": get(answer, "setting", "primary"), "secondary": get(answer, "setting", "secondary")},
		"live":        liveOut,
		"primary_rgb": primaryRGB,
		"pending":     get(answer, "pending"),
		"feature":     get(answer, "feature"),
	}
}

func capture(call Call, caseName, path string) Obj {
	// At spawn, geometry can be queued behind the level loader. Record
	// that state and give the loader one bounded interval before capture.
	early := call("render.first_person", nil)
	fp := early
	if o := early["outcome"]; o == "unresident" || o == "pipelines_warming" {
		call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map_ticks": num(get(early, "at", "map_ticks")) + 180},
			"timeout_ms": 220000})
		fp = call("render.first_person", nil)
	}
	player := get(call("sim.view", Obj{"roots": Arr{"player"}}), "player", "0")
	units := asArr(get(call("sim.objects", Obj{"kinds": Arr{"bipd"}}), "objects"))
	var unit any
	for _, u := range units {
		if hexInt(get(u, "id")) == hexInt(get(player, "unit")) {
			unit = u
			break
		}
	}
	if unit == nil {
		fail("no player biped at capture")
	}
	colours := armColours(call)
	camera := call("render.view.current", nil)
	frame := call("render.capture", nil)
	return Obj{"case": caseName, "scenario": path, "camera": camera, "player": player, "unit": unit,
		"arm_colours": colours, "frame": frame, "first_person": fp, "first_person_at_spawn": early}
}

// checkFirstPerson requires the selected sandbox's arms and held model on an
// armed spawn. primaryRGB is nil for None.
func checkFirstPerson(fp Obj, primaryRGB []float64, sandbox string) {
	if get(fp, "outcome") != "drawn" || !truthy(get(fp, "submitted")) {
		fail("first-person frame missing: %s", mpbPy(get(fp, "outcome")))
	}
	seen := map[string]bool{}
	for _, instance := range asArr(get(fp, "instances")) {
		path := strings.ReplaceAll(strings.ToLower(strOr(opt(instance, "model_path"))), "/", "\\")
		family := "halo3"
		if sandbox == "halo1" {
			family = "translated"
		}
		if opt(instance, "family") != family || !strings.HasPrefix(path, sandbox+"\\") {
			continue
		}
		var role string
		if strings.Contains(path, "\\characters\\") && strings.Contains(path, "\\fp\\") {
			role = "arms"
		} else if strings.Contains(path, "\\weapons\\") {
			role = "held model"
		} else {
			continue
		}
		parts := asArr(get(instance, "parts"))
		drawn := get(instance, "parts_drawn")
		if !truthy(drawn) || num(drawn) != float64(len(parts)) {
			fail("%s: incomplete first-person draw", path)
		}
		for _, part := range parts {
			palette := opt(part, "palette")
			if !truthy(get(part, "drawn")) || !truthy(palette) || !truthy(get(palette, "matrices")) {
				fail("%s: missing part or transform", path)
			}
			axes := asArr(get(palette, "axis_lengths"))
			if len(axes) != 2 {
				fail("ValueError: axis_lengths needs two values")
			}
			low, high := num(axes[0]), num(axes[1])
			if !(0.99 <= low && low <= high && high <= 1.01) {
				fail("%s: unexpected spawn scale %v..%v", path, low, high)
			}
			if role == "arms" && primaryRGB != nil {
				colours := opt(part, "change_colours")
				rgb := []float64{}
				if truthy(colours) {
					rgb = vec(get(colours, 0))
				}
				if len(rgb) != 3 {
					fail("%s: arm tint %s disagrees with live RGB %s", path, repr(rgb), repr(primaryRGB))
				}
				if len(rgb) != len(primaryRGB) {
					fail("ValueError: zip() argument 2 is shorter than argument 1")
				}
				for i := range rgb {
					if math.Abs(rgb[i]*255-primaryRGB[i]) > 1 {
						fail("%s: arm tint %s disagrees with live RGB %s", path, repr(rgb), repr(primaryRGB))
					}
				}
			}
		}
		seen[role] = true
	}
	var missing []string
	for _, role := range []string{"arms", "held model"} {
		if !seen[role] {
			missing = append(missing, role)
		}
	}
	if len(missing) > 0 {
		sort.Strings(missing)
		fail("first-person draw missing %s", strings.Join(missing, ", "))
	}
}

func idleTiming(call Call) Arr {
	// The idle transition reads the level's original player row, even
	// when movement attributes live in a separate globals tag.
	field := func(name string) any {
		return get(call("edit.get", Obj{"tag": `globals\globals`, "group": "matg",
			"path": "block_130[0].first_person_" + name}), "value")
	}
	return append(append(Arr{}, asArr(field("idle_time"))...), field("skip_fraction"))
}

// h3JumpLanded: from the tick before jump input, require launch and a
// grounded finish.
func h3JumpLanded(rows Arr) bool {
	// The registered motor leaves the guest landing-delay bit unchanged.
	// Its own since_jump resets on launch, never on walking off an edge.
	states := make([]Obj, len(rows))
	for i, row := range rows {
		states[i] = mpbOrEmpty(opt(row, "store", "h3"))
	}
	if len(states) == 0 || states[0]["mode"] != "ground" || states[len(states)-1]["mode"] != "ground" {
		return false
	}
	launched := false
	var previous any
	for _, state := range states {
		mode := state["mode"]
		grounded, _ := state["grounded"].(bool)
		_, gb := state["grounded"].(bool)
		if !gb || !((mode == "ground" && grounded) || (mode == "airborne" && !grounded)) {
			return false
		}
		if previous == "ground" && mode == "airborne" && mpbFloatEq(state["since_jump"], 0) {
			launched = true
		}
		previous = mode
	}
	return launched
}

func checkJump(report Obj, sandbox string) float64 {
	rows := asArr(get(report, "ticks"))
	if get(report, "model") != sandbox || len(rows) != 80 {
		fail("wrong movement model or incomplete jump trace")
	}
	z := num(get(report, "initial", "position", 2))
	heights := make([]float64, len(rows))
	for i, r := range rows {
		heights[i] = num(get(r, "position", 2)) - z
	}
	if !allFinite(heights) {
		fail("non-finite jump trajectory")
	}
	rise := heights[0]
	for _, h := range heights {
		rise = math.Max(rise, h)
	}
	if sandbox == "halo3" && !h3JumpLanded(rows[4:]) {
		fail("Halo 3 motor did not confirm jump launch and landing")
	}
	last := heights[len(heights)-1]
	if rise < 0.5 || math.Abs(last) > 0.1 || (sandbox != "halo3" && truthy(get(rows[len(rows)-1], "airborne"))) {
		fail("standing jump rose %.3f, finished %.3f above spawn", rise, last)
	}
	return rise
}

type ledge struct {
	name   string
	start  []float64
	yaw    float64
	height float64
}

// Two level landings from the supplied Xbox 360 collision surface rings
// on Last Resort. The approach is 1.38 world units from the lip in each.
// Source and target surface indices are 2194/2297 and 2347/2365.
var ledges = []ledge{
	{"south", []float64{6.09411, -23.57999, 8.84023}, 90, 9.877526},
	{"southwest", []float64{-6.43277, -23.57999, 8.84023}, 90, 9.877526},
}

func checkLedge(report Obj, start []float64, yaw, target float64, jumping bool) (float64, float64) {
	rows := asArr(get(report, "ticks"))
	if get(report, "model") != "halo3" || len(rows) != 104 {
		fail("wrong movement model or incomplete ledge trace")
	}
	angle := yaw * math.Pi / 180
	dx, dy := math.Cos(angle), math.Sin(angle)
	local := func(row any) [3]float64 {
		pos := vec(get(row, "position"))
		x, y, z := pos[0]-start[0], pos[1]-start[1], pos[2]-start[2]
		if !allFinite([]float64{x, y, z}) {
			fail("non-finite ledge position")
		}
		return [3]float64{dx*x + dy*y, dx*y - dy*x, z}
	}
	for _, r := range rows[16:20] {
		p := local(r)
		if math.Sqrt(p[0]*p[0]+p[1]*p[1]+p[2]*p[2]) > 0.07 {
			fail("did not settle at measured approach")
		}
	}
	points := make([][3]float64, len(rows))
	for i, r := range rows {
		points[i] = local(r)
	}
	rise := points[0][2]
	for _, p := range points {
		rise = math.Max(rise, p[2])
	}
	forward := points[len(points)-1][0]
	if !(0.03 < points[25][0] && points[25][0] < 0.26) || math.Abs(points[25][1]) > 0.07 {
		fail("missing six-tick approach to ledge")
	}
	if jumping {
		if !h3JumpLanded(rows[25:]) {
			fail("no grounded jump and landing")
		}
		n := len(rows)
		for i := n - 8; i < n; i++ {
			x, y, z := points[i][0], points[i][1], points[i][2]
			if !truthy(get(rows[i], "store", "h3", "grounded")) || math.Abs(start[2]+z-target) > 0.05 ||
				!(1.45 < x && x < 4.40) || math.Abs(y) > 0.65 {
				fail("missed landing, end distance %.3f, rise %.3f", forward, rise)
			}
		}
	} else if !(0.45 < forward && forward < 1.38) || rise > 0.15 {
		fail("walk control did not stop at ledge, distance %.3f, rise %.3f", forward, rise)
	}
	return forward, rise
}

func lastResortLedges(call Call, captures string) {
	// The preceding walk probe can leave velocity on the biped. Exact
	// teleport preserves it, so settle on neutral input before positioning.
	call("probe.move", Obj{"player": 0, "ticks": 40, "steps": Arr{Obj{"ticks": 40}}})
	var failures []string
	for _, l := range ledges {
		for _, jumping := range []bool{false, true} {
			step := "walk"
			if jumping {
				step = "jump"
			}
			call("sim.state.set", Obj{"player": "player.0", "pos": floats(l.start[0], l.start[1], l.start[2]+0.025),
				"exact": true, "yaw": l.yaw, "pitch": 0})
			buttons := Arr{}
			if jumping {
				buttons = Arr{"a"}
			}
			steps := Arr{
				Obj{"ticks": 20}, Obj{"ticks": 6, "left": Arr{0, 1}},
				Obj{"ticks": 2, "left": Arr{0, 1}, "buttons": buttons},
				Obj{"ticks": 38, "left": Arr{0, 1}}, Obj{"ticks": 38},
			}
			total := 20 + 6 + 2 + 38 + 38
			report := call("probe.move", Obj{"player": 0, "ticks": total, "steps": steps})
			if captures != "" {
				path := join(captures, fmt.Sprintf("last-resort-%s-%s", l.name, step))
				writeJSON(path+".json", report, false)
				copyFile(str(get(call("render.capture", nil), "path")), path+".png")
			}
			err := try(func() {
				forward, rise := checkLedge(report, l.start, l.yaw, l.height, jumping)
				fmt.Printf("Last Resort %s %s  forward=%.3f rise=%.3f\n", l.name, step, forward, rise)
			})
			if err != nil {
				failures = append(failures, fmt.Sprintf("%s %s %s", l.name, step, err))
			}
		}
	}
	if len(failures) > 0 {
		fail("%s", strings.Join(failures, ", "))
	}
}

// Last Resort's device group 0, "gate", starts at zero and changes once.
// scnr machine slots 1 and 2 share it with control slot 0. Slot 0 of the
// machine list is the wheel; compare complete definitions, not order.
const gateTags = `halo3\objects\levels\multi\zanzibar`
const gateControl = gateTags + `\gate_control\house_gate_control`

var gateMachines = []struct {
	name string
	pos  []float64
}{
	{"house_gate", []float64{7.097287, -24.665037, 2.105722}},
	{"zan_barricade", []float64{15.424292, -27.152880, 2.128611}},
}

// gateDevices identifies the exact placements and reads normalized travel on
// live animation channels. previous is nil for None.
func gateDevices(page Obj, endpoint float64, previous map[string]any) map[string]any {
	if truthy(opt(page, "more")) {
		fail("incomplete Last Resort device list")
	}
	ids := map[string]any{}
	for _, gm := range gateMachines {
		name := gm.name
		path := gateTags + "\\" + name + "\\" + name
		var matches Arr
		for _, m := range asArr(get(page, "objects")) {
			if get(m, "kind") == "machine" && opt(m, "tag_name") == path {
				matches = append(matches, m)
			}
		}
		if len(matches) != 1 {
			fail("expected one Last Resort %s, got %d", name, len(matches))
		}
		machine := matches[0]
		ids[name] = get(machine, "id")
		if previous == nil {
			if !(dist(vec(get(machine, "pos")), gm.pos) < 0.05) {
				fail("wrong %s placement", name)
			}
		} else if !mpbEq(ids[name], previous[name]) {
			fail("%s was replaced during gate operation", name)
		}
		// world.query only publishes position for a placed machine with a
		// position graph and animation. Its world origin need not move.
		value := opt(machine, "position")
		if !isNum(value) || !(0 <= num(value) && num(value) <= 1) || math.Abs(num(value)-endpoint) > 0.001 {
			fail("%s travel %s, expected %v", name, mpbPy(value), endpoint)
		}
	}
	seen := map[string]bool{}
	for _, id := range ids {
		seen[repr(id)] = true
	}
	if len(seen) != len(ids) {
		fail("gate and barricade have the same handle")
	}
	return ids
}

// checkLastResortWheel: slot 0 is an independent powered gear. Check its
// drive and the evaluated pose.
func checkLastResortWheel(before, after Obj) float64 {
	reading := func(page Obj) (any, float64, float64) {
		wheel := gateTags + `\big_wheel\big_wheel`
		var matches Arr
		for _, m := range asArr(get(page, "objects")) {
			if opt(m, "tag_name") == wheel && get(m, "kind") == "machine" {
				matches = append(matches, m)
			}
		}
		if len(matches) != 1 || !mpbFloatEq(opt(matches[0], "placement"), 0) {
			fail("expected one big_wheel in machine slot 0")
		}
		machine := matches[0]
		device := mpbOrEmpty(opt(machine, "device"))
		pose, poseIsBool := device["pose_dirty"].(bool)
		if !(truthy(device["animated"]) && mpbFloatEq(device["power"], 1) && poseIsBool && !pose) {
			fail("big_wheel has no powered, evaluated position animation")
		}
		phase := opt(machine, "position")
		if !isNum(phase) || !(0 <= num(phase) && num(phase) <= 1) {
			fail("invalid big_wheel travel %s", mpbPy(phase))
		}
		// The device:position overlay has five quarter-turn keys about Y.
		// Interpolate the two adjacent quaternions, then normalize before
		// rotating X. A rotating channel alone cannot prove the node moved.
		quadrant, t := divmod(num(phase)*4, 1)
		half := t * math.Sqrt(0.5)
		angle := quadrant*math.Pi/2 + 2*math.Atan2(half, 1-t+half)
		forward, isList := device["node_forward"].(Arr)
		expected := []float64{math.Cos(angle), 0, -math.Sin(angle)}
		if !isList || len(forward) != 3 || !(dist(vec(forward), expected) <= 0.001) {
			fail("big_wheel node %s disagrees with travel %s", mpbPy(device["node_forward"]), mpbPy(phase))
		}
		return get(machine, "id"), num(phase), num(get(page, "at", "map_ticks"))
	}

	first, start, tick := reading(before)
	last, end, later := reading(after)
	if !mpbEq(last, first) || !mpbEq(opt(before, "at", "activation"), opt(after, "at", "activation")) {
		fail("big_wheel was replaced during gate operation")
	}
	// mach position rate 0.04 turns/s at 30 Hz. Use the observed interval,
	// which includes capture and input latency and can cross position 1.
	turns := (later - tick) / 750
	if later <= tick || start == end || math.Abs(math.Remainder(end-start-turns, 1.0)) > 0.001 {
		fail("big_wheel travel %v to %v over %v ticks", start, end, later-tick)
	}
	return turns
}

// lastResortGate sets up the approach, then uses the local player's
// ordinary action button.
func lastResortGate(call Call, caseName, captures string) {
	sandbox := strings.SplitN(caseName, ":", 2)[0]
	evidence := Obj{"case": caseName}
	defer func() {
		if captures != "" {
			writeJSON(join(captures, sandbox+"-last-resort-gate.json"), evidence, true)
		}
	}()
	// Neutralize velocity from the spawn walk. Disc BSP surface 1976
	// is at z=5.10, just north of the panel on the upper walkway.
	call("probe.move", Obj{"player": 0, "ticks": 40, "steps": Arr{Obj{"ticks": 40}}})
	pos := []float64{0.897056, -23.2326, 5.125}
	call("sim.state.set", Obj{"player": "player.0", "pos": floats(pos...), "exact": true})
	call("session.wait", Obj{"until": Obj{"ticks": 30}, "timeout_ms": 90000})
	page := call("world.query", Obj{"kind": Arr{"control"}, "tag": gateControl})
	evidence["control"] = page
	if !mpbFloatEq(page["total"], 1) || opt(page, "objects", 0, "tag_name") != gateControl {
		fail("expected one Last Resort gate control")
	}
	sw := get(page, "objects", 0)
	if !(dist(vec(get(sw, "pos")), []float64{0.897056, -23.782600, 5.359110}) < 0.05) {
		fail("wrong gate control placement")
	}
	// ctrl bounding sphere (+0x08), radius 0.25. Aim from this
	// sandbox's actual eye so a change of player model is harmless.
	target := vec(get(sw, "pos"))
	target[2] += 0.25
	approach := call("sim.interaction", Obj{"user": 0})
	evidence["approach"] = approach
	eyeV := opt(approach, "eye")
	if !truthy(eyeV) {
		fail("player did not settle in front of the gate control")
	}
	eye := vec(eyeV)
	if d := dist(eye, target); !(0.1 < d && d < 0.85) {
		fail("player did not settle in front of the gate control")
	}
	distance := dist(eye, target)
	facing := make([]float64, 3)
	for i := range facing {
		facing[i] = (target[i] - eye[i]) / distance
	}
	call("sim.state.set", Obj{"player": "player.0", "facing": floats(facing...)})
	call("session.wait", Obj{"until": Obj{"ticks": 10}, "timeout_ms": 90000})
	before := call("world.query", Obj{"kind": Arr{"machine"}, "tag": gateTags})
	evidence["before"] = before
	machines := gateDevices(before, 0, nil)
	selected := call("sim.interaction", Obj{"user": 0})
	evidence["selected"] = selected
	record := mpbOrEmpty(opt(selected, "record"))
	if !truthy(opt(selected, "unit")) || !mpbEq(get(selected, "unit"), opt(approach, "unit")) ||
		!mpbFloatEq(record["kind"], 3) ||
		"control."+strings.ToLower(str(get(record, "object"))[2:]) != strings.ToLower(str(get(sw, "id"))) {
		fail("player did not select the Last Resort gate control")
	}
	if captures != "" {
		copyFile(str(get(call("render.capture", nil), "path")), join(captures, sandbox+"-last-resort-switch.png"))
	}
	func() {
		defer call("input.release", Obj{"player": 0})
		pad := call("input.pad", Obj{"player": 0, "steps": Arr{Obj{"buttons": Arr{"x"}, "ticks": 45}}})
		evidence["pad"] = pad
		if !truthy(get(pad, "open")) {
			fail("player zero has no open pad")
		}
		// Both machines travel at 0.25 per second. Allow a full four
		// seconds after the 45-tick hold, plus half a second to settle.
		call("session.wait", Obj{"until": Obj{"ticks": 180}, "timeout_ms": 180000})
	}()
	after := call("world.query", Obj{"kind": Arr{"machine"}, "tag": gateTags})
	evidence["after"] = after
	gateDevices(after, 1, machines)
	turns := checkLastResortWheel(before, after)
	evidence["wheel_turns"] = turns
	settled := call("sim.interaction", Obj{"user": 0})
	evidence["settled"] = settled
	if !mpbEq(opt(settled, "unit"), get(selected, "unit")) ||
		mpbEq(opt(mpbOrEmpty(opt(settled, "record")), "object"), get(record, "object")) {
		fail("player changed or the one-use control is still offered")
	}
	fmt.Printf("%s\tgate\thouse_gate=1 zan_barricade=1 wheel_turns=%.4f\n", caseName, turns)
}

func checkLoadout(path string, campaign bool, player Obj) {
	// The command centre starts with both profile item references null.
	unarmed := campaign && strings.ToLower(path) == `halo3\levels\solo\020_base\020_base`
	if unarmed && truthy(player["ammo"]) {
		fail("unexpected starting loadout in the Crow's Nest command centre")
	}
	if !unarmed && !truthy(player["ammo"]) {
		fail("no starting weapon at spawn")
	}
}

func checkPlayerBiped(call Call, unit Obj, sandbox string) string {
	if len(unit) == 0 {
		fail("no player biped")
	}
	bipeds := asArr(get(call("edit.tags", Obj{"group": "bipd", "limit": 512}), "tags"))
	var biped any
	for _, t := range bipeds {
		if mpbEq(get(t, "tag"), get(unit, "definition")) {
			biped = get(t, "name")
			break
		}
	}
	name := strOr(biped)
	source, _, _ := strings.Cut(strings.ToLower(name), "\\")
	actual := "halo2"
	if source == "halo1" || source == "halo3" {
		actual = source
	}
	if name == "" || actual != sandbox {
		fail("expected %s player, got %s", sandbox, mpbPyRepr(biped))
	}
	return name
}

func selectSandbox(call Call, sandbox string, campaign bool) {
	// The map cache key covers both the base preset and campaign overrides.
	// Set both so a previous multiplayer case cannot change a campaign build.
	call("settings.set", Obj{"key": "game.sandbox", "value": sandbox})
	if campaign {
		call("settings.set", Obj{"key": "game.sandbox.campaign", "value": sandbox})
		for _, axis := range []string{"characters", "campaign.hud", "campaign.weapons", "campaign.vehicles",
			"campaign.bipeds", "campaign.gameplay"} {
			call("settings.set", Obj{"key": "game.sandbox." + axis, "value": "sandbox"})
		}
	}
}

func spawnWalkSteps(crowsNestRoute bool) Arr {
	// The full walk crosses Cave A before the command centre sample.
	// Keep the same stability window, total duration and distance check.
	moving := 40
	if crowsNestRoute {
		moving = 5
	}
	return Arr{Obj{"ticks": 15}, Obj{"left": Arr{0, 1}, "ticks": moving}, Obj{"ticks": 45 - moving}}
}

// mpbTimingOK is `timing == [15, 45, 0.75]`.
func mpbTimingOK(timing Arr) bool {
	want := []float64{15, 45, 0.75}
	if len(timing) != 3 {
		return false
	}
	for i, w := range want {
		if !mpbFloatEq(timing[i], w) {
			return false
		}
	}
	return true
}

// run loads one case and checks its spawn and a walk. It returns the spawn
// height and the walked distance.
func run(call Call, caseName, captures string, campaign, jump, firstPerson, crowsNest bool) (float64, float64) {
	sandbox, level, ok := strings.Cut(caseName, ":")
	if !ok {
		fail("ValueError: not enough values to unpack (expected 2, got 1)")
	}
	if get(call("session.status", nil), "at", "phase") == "gameplay" {
		call("game.menu", nil)
	}
	call("session.wait", Obj{"until": Obj{"phase": "menu"}, "timeout_ms": 220000})
	selectSandbox(call, sandbox, campaign)
	load := call("game.load", Obj{"scenario": level})
	kind := "multiplayer"
	if campaign {
		kind = "campaign"
	}
	if !truthy(get(load, "queued")) || get(load, "kind") != kind {
		fail("load refused: %s", repr(load))
	}
	state := call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map_ticks": 150}, "timeout_ms": 220000})
	path := checkScenario(call, level, str(get(state, "at", "map")))
	if get(state, "at", "mode") != kind {
		fail("expected %s, got %s", kind, mpbPy(get(state, "at", "mode")))
	}
	var rules Obj
	if !campaign {
		rules = call("rules.state", nil)
		if !truthy(get(rules, "running")) || strings.ToLower(strOr(opt(rules, "script"))) != "slayer" {
			refused := opt(rules, "refused")
			if !truthy(refused) {
				refused = opt(rules, "script")
			}
			fail("expected Slayer, got %s", mpbPy(refused))
		}
	}
	view := call("sim.view", Obj{"roots": Arr{"player"}})
	player := mpbOrEmpty(opt(view, "player", "0"))
	health := 0.0
	if h := player["health"]; h != nil {
		health = num(h)
	}
	if health <= 0 {
		fail("no live player at spawn")
	}
	var info Obj
	if captures != "" {
		info = capture(call, caseName, path)
	}
	var unit Obj
	if info != nil {
		unit, _ = info["unit"].(Obj)
	} else {
		units := asArr(get(call("sim.objects", Obj{"kinds": Arr{"bipd"}}), "objects"))
		for _, u := range units {
			if hexInt(get(u, "id")) == hexInt(get(player, "unit")) {
				unit = asObj(u)
				break
			}
		}
	}
	biped := checkPlayerBiped(call, unit, sandbox)
	var destination string
	if info != nil {
		info["player_biped"] = biped
		info["mode"] = kind
		if !campaign {
			info["rules"] = get(rules, "script")
		}
		info["eye_height"] = num(get(info, "camera", "eye", 2)) - num(get(info, "player", "pos", 2))
		if err := mpbMkdirAll(captures); err != nil {
			fail("%v", err)
		}
		name := strings.NewReplacer(":", "-", "/", "_", "\\", "_").Replace(caseName)
		copyFile(str(get(info, "frame", "path")), join(captures, name+".png"))
		destination = join(captures, name+".json")
		writeJSON(destination, info, true)
		if firstPerson && sandbox == "halo1" {
			checkFirstPerson(asObj(info["first_person"]), nil, sandbox)
		} else if firstPerson {
			timing := idleTiming(call)
			info["idle_timing"] = timing
			writeJSON(destination, info, true)
			if !mpbTimingOK(timing) {
				fail("unexpected Halo 3 first-person idle timing: %s", repr(timing))
			}
			var primary []float64
			if !campaign {
				raw := get(info, "arm_colours", "primary_rgb")
				if !truthy(raw) {
					fail("no live primary colour for the free-for-all spawn")
				}
				primary = vec(raw)
				if len(primary) != 3 {
					fail("no live primary colour for the free-for-all spawn")
				}
			}
			checkFirstPerson(asObj(info["first_person"]), primary, "halo3")
		}
	}
	checkLoadout(path, campaign, player)
	if jump {
		trace := call("probe.move", Obj{"player": 0, "ticks": 80,
			"steps": Arr{Obj{"ticks": 5}, Obj{"buttons": Arr{"a"}, "ticks": 2}, Obj{"ticks": 73}}})
		if info != nil {
			info["jump"] = trace
			writeJSON(destination, info, true)
		}
		rise := checkJump(trace, sandbox)
		if info != nil {
			info["jump_rise"] = rise
		}
		fmt.Printf("%s\tjump_rise=%.3f\n", caseName, rise)
	}
	report := call("probe.move", Obj{"player": 0, "ticks": 60, "steps": spawnWalkSteps(crowsNest)})
	z, distance := checkWalk(report, sandbox)
	if info != nil {
		info["movement"] = get(report, "model")
		info["walk_distance"] = distance
		writeJSON(destination, info, true)
	}
	return z, distance
}

// checkpointWritten: a request alone or an already valid slot cannot prove
// a write.
func checkpointWritten(start, row Obj) bool {
	cp := get(row, "checkpoint")
	before := get(start, "checkpoint")
	slot := get(cp, "slot")
	previous := map[float64]bool{}
	for _, c := range asArr(get(start, "saves")) {
		previous[num(get(c, "seq"))] = true
	}
	newSave := false
	for _, c := range asArr(get(row, "saves")) {
		if !previous[num(get(c, "seq"))] {
			newSave = true
			break
		}
	}
	if !newSave || slot == nil || !truthy(get(cp, "valid", int(num(slot)))) {
		return false
	}
	if mpbEq(slot, get(before, "slot")) && truthy(get(before, "valid", int(num(slot)))) {
		return false
	}
	return !truthy(get(cp, "saving")) && mpbFloatEq(get(cp, "save_level"), 0)
}

// checkSierraTeams checks actual units, since a squad team of zero
// inherits the biped.
func checkSierraTeams(squads, actors, calls Arr) {
	type pair [2]int64
	var pairs []pair
	for _, c := range calls {
		if opt(c, "script") == "mission_jungle" {
			args := asArr(get(c, "args"))
			pairs = append(pairs, pair{hexInt(args[0]) & 0xffff, hexInt(args[1]) & 0xffff})
		}
	}
	want := []pair{{3, 1}, {1, 3}, {2, 1}, {1, 2}, {3, 2}, {2, 3}}
	if !reflect.DeepEqual(pairs, want) {
		var parts []string
		for _, p := range pairs {
			parts = append(parts, fmt.Sprintf("(%d, %d)", p[0], p[1]))
		}
		fail("unexpected mission_jungle alliances: [%s]", strings.Join(parts, ", "))
	}
	expected := map[string]float64{"sq_johnson_marines": 2, "sq_marines": 2, "sq_arbiter": 3,
		"sq_jw_u_cov_01": 7, "sq_jw_u_cov_01_heroic": 7, "sq_jw_u_cov_01_grunts": 7}
	for _, squad := range squads {
		name := str(get(squad, "name"))
		team, known := expected[name]
		if !known || !truthy(get(squad, "actors")) {
			continue
		}
		var teams []any
		bad := false
		for _, a := range actors {
			if mpbEq(get(a, "squad"), get(squad, "index")) {
				t := get(a, "team")
				teams = append(teams, t)
				if num(t) != team {
					bad = true
				}
			}
		}
		if len(teams) == 0 || bad {
			fail("%s: expected team %v, got %s", name, team, repr(teams))
		}
	}
}

// checkJungleRank uses the spawned actor's char datum, not the squad
// default inherited by a start. It returns the one Captain.
func checkJungleRank(squads, actors Arr, characters Obj) Obj {
	indices := []any{}
	for _, s := range squads {
		if n := get(s, "name"); n == "sq_jw_u_cov_01" || n == "sq_jw_u_cov_01_heroic" {
			indices = append(indices, get(s, "index"))
		}
	}
	expected := `halo3\objects\characters\brute\ai\brute_captain_major_no_grenade`
	var captains Arr
	for _, a := range actors {
		for _, i := range indices {
			if mpbEq(get(a, "squad"), i) {
				captains = append(captains, a)
				break
			}
		}
	}
	ranks := Arr{}
	for _, a := range captains {
		key, _ := get(a, "character").(string)
		ranks = append(ranks, characters[key])
	}
	if len(ranks) != 1 || ranks[0] != expected {
		fail("Jungle Walk expected one Captain Major, got %s", repr(ranks))
	}
	return asObj(captains[0])
}

// checkCaptainAppearance: the source Captain Major has major armor and
// helmet, plus the default body.
func checkCaptainAppearance(unit string, markers Obj) {
	handle := strings.TrimPrefix(unit[strings.LastIndex(unit, ".")+1:], "0x")
	node := mpbOrEmpty(markers["node_array"])
	regions, _ := node["region_bytes"].(Arr)
	if markers["owner"] != handle || !truthy(node["readable"]) || len(regions) < 6 ||
		!(mpbFloatEq(regions[0], 1) && mpbFloatEq(regions[1], 0) && mpbFloatEq(regions[5], 1)) {
		fail("Captain Major %s lacks its armor, body or helmet permutations: %s", unit, repr(regions))
	}
}

// checkJungleSupport uses unambiguous floors. Pathfinding populates the
// sector on demand. readings maps unit to its reading.
func checkJungleSupport(readings Obj) int {
	verified := 0
	units := make([]string, 0, len(readings))
	for u := range readings {
		units = append(units, u)
	}
	sort.Strings(units)
	for _, unit := range units {
		reading := readings[unit]
		support := get(reading, "support")
		contacts, _ := opt(support, "contacts").(Arr)
		if len(contacts) != 1 {
			continue
		}
		contact := contacts[0]
		key := hexInt(get(contact, "key"))
		if key>>29 != 1 || hexInt(get(contact, "flags"))&2 != 0 || num(get(contact, "normal", 2)) < 0.9 ||
			dist(vec(get(contact, "normal")), vec(get(support, "normal"))) > 0.01 ||
			dist(vec(get(contact, "point")), vec(get(reading, "pos"))) > 0.05 {
			continue
		}
		words := asArr(get(support, "words"))
		if len(words) < 3 {
			fail("ValueError: not enough values to unpack (expected 3, got %d)", len(words))
		}
		surface, instance := hexInt(words[0]), hexInt(words[2])
		if !truthy(get(support, "copied")) || instance != 0xffffffff || surface != key&0xffff ||
			!(dist(vec(get(contact, "point")), vec(get(support, "contact_point"))) < 1e-4) {
			fail("Jungle Walk 03: %s lost its floor contact %s", unit, mpbPy(get(contact, "key")))
		}
		verified++
	}
	if verified == 0 {
		fail("Jungle Walk 03: no unambiguous structure contact to verify")
	}
	return verified
}

// checkJungleFloor: the player's instance query must not lose the static
// floor at JW03. centre is the trace start (a JSON list).
func checkJungleFloor(call Call, centre any, readings Obj) {
	for _, nf := range []struct {
		name  string
		flags int
	}{{"structure", 1}, {"with_instances", 5}} {
		hit := call("collision.trace", Obj{"start": centre, "delta": Arr{0, 0, -2}, "flags": nf.flags})
		readings[nf.name] = hit
		frac := num(get(hit, "fraction"))
		if !truthy(get(hit, "hit_type")) || !(0 <= frac && frac <= 1) {
			fail("Jungle Walk 03: missing floor with %s", nf.name)
		}
	}
	if num(get(readings, "with_instances", "fraction")) > num(get(readings, "structure", "fraction"))+1e-5 {
		fail("Jungle Walk 03: instance trace passed through the structure")
	}
}

// craterRevert restores the first save after advancing to the next
// objective. sample is the caller's sampler (name -> reading).
func craterRevert(call Call, saved, moved Obj, sample func(name string) Obj) Obj {
	cp := get(saved, "checkpoint")
	if opt(cp, "slot") == nil || opt(cp, "last_save_tick") == nil ||
		!mpbFloatEq(opt(saved, "objectives", "g_cc_obj_control"), 1) ||
		!mpbFloatEq(opt(moved, "objectives", "g_cc_obj_control"), 2) ||
		dist(vec(get(saved, "player", "pos")), vec(get(moved, "player", "pos"))) < 2 {
		fail("Crater revert requires distinct positions and objectives 1 and 2")
	}
	moved["revert"] = call("campaign.revert", Obj{"activation": get(cp, "at", "activation"),
		"slot": get(cp, "slot"), "last_save_tick": get(cp, "last_save_tick")})
	call("session.wait", Obj{"until": Obj{"ticks": 15}, "timeout_ms": 30000})
	restored := sample("tv_cc_01_restored")
	after := get(restored, "checkpoint")
	if truthy(get(after, "revert_requested")) || truthy(get(after, "revert_refused")) ||
		num(get(after, "reverted_tick")) < 0 ||
		mpbEq(get(after, "reverted_tick"), get(moved, "checkpoint", "reverted_tick")) ||
		!mpbEq(get(after, "at", "map"), get(cp, "at", "map")) ||
		!mpbEq(get(restored, "objectives"), get(saved, "objectives")) ||
		!(dist(vec(get(saved, "player", "pos")), vec(get(restored, "player", "pos"))) < 1) {
		fail("Crater revert did not restore the checkpoint stamp, player and objectives")
	}
	return restored
}

// walkTransfer walks from a settled approach using normal forward input,
// then brakes.
func walkTransfer(call Call, start, end []float64, ticks int) Obj {
	length := dist(start[:2], end[:2])
	if !finite(length) || length < 0.5 {
		fail("invalid transfer walk")
	}
	facing := []float64{(end[0] - start[0]) / length, (end[1] - start[1]) / length, 0.0}
	call("sim.state.set", Obj{"player": "player.0", "facing": floats(facing...)})
	steps := Arr{Obj{"ticks": 5}, Obj{"left": Arr{0, 1}, "ticks": ticks}, Obj{"ticks": 30}}
	report := call("probe.move", Obj{"player": 0, "ticks": ticks + 35, "steps": steps})
	var positions [][]float64
	for _, row := range append(Arr{get(report, "initial")}, asArr(get(report, "ticks"))...) {
		positions = append(positions, vec(get(row, "position")))
	}
	bad := len(positions) != ticks+36
	if !bad {
		for _, p := range positions {
			if !allFinite(p) {
				bad = true
			}
		}
	}
	if bad || dist(positions[0][:2], start[:2]) > 0.35 ||
		dist(positions[len(positions)-1][:2], end[:2]) > math.Max(0.45, length*0.20) {
		var first, last any
		if len(positions) > 0 {
			first, last = positions[0], positions[len(positions)-1]
		}
		fail("transfer walk missed its landing: %s to %s", repr(first), repr(last))
	}
	return report
}

func mpbMkdirAll(dir string) error { return os.MkdirAll(dir, 0o755) }
