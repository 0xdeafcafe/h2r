package main

import (
	"fmt"
	"math"
	"os"
	"strings"
	"sync"
)

// h3-showcase: Halo 3 sandbox showcase driver (docs/games/h3/sandbox-audit.md).
// Run it through scripts/h3-showcase.sh. It drives a running `h2 serve`
// through `h2 agent`: weapons, grenades and movement on guardian, vehicles on
// riverworld. Per step it takes screenshots (`render.capture`, default frame
// names under ~/Library/Caches/h2recomp/frames), keeps the probe report as
// JSON, and judges pass or fail. It writes summary-<phase>.md and
// steps-<phase>.json to the output directory.
//
// Usage: h3-showcase guardian|riverworld SOCKET OUTDIR

const showcaseW3 = "halo3\\objects\\"

// checkSet is an ordered set of named booleans (a Python dict).
type checkSet []struct {
	name string
	ok   bool
}

func (c *checkSet) add(name string, ok bool) {
	*c = append(*c, struct {
		name string
		ok   bool
	}{name, ok})
}

func (c checkSet) all() bool {
	for _, x := range c {
		if !x.ok {
			return false
		}
	}
	return true
}

func (c checkSet) obj() Obj {
	o := Obj{}
	for _, x := range c {
		o[x.name] = x.ok
	}
	return o
}

// pyDict is the Python repr of the set: {'a': True, 'b': False}.
func (c checkSet) pyDict() string {
	parts := make([]string, len(c))
	for i, x := range c {
		v := "False"
		if x.ok {
			v = "True"
		}
		parts[i] = fmt.Sprintf("'%s': %s", x.name, v)
	}
	return "{" + strings.Join(parts, ", ") + "}"
}

type stepResult struct {
	step   string
	pass   bool
	checks checkSet
	frames []string
	err    string
	detail Obj
}

func (r stepResult) obj() Obj {
	frames := make(Arr, len(r.frames))
	for i, f := range r.frames {
		frames[i] = f
	}
	var e any
	if r.err != "" {
		e = r.err
	}
	var d any
	if r.detail != nil {
		d = r.detail
	}
	return Obj{"step": r.step, "pass": r.pass, "checks": r.checks.obj(), "frames": frames, "error": e, "detail": d}
}

type showcase struct {
	sock, out string
	results   []stepResult
}

// call is one agent call with its own CLI timeout; a reply that is not JSON
// comes back as {"raw": text}.
func (s *showcase) call(method string, params Obj, timeout int) Obj {
	if params == nil {
		params = Obj{}
	}
	return agentCallerOpts("", s.sock, timeout, nil, true)(method, params)
}

func (s *showcase) ticks(n int) {
	s.call("session.wait", Obj{"until": Obj{"ticks": n}, "timeout_ms": 60000}, 70)
}

// shot is the path of a new frame; a missing frame is reported, never fatal.
func (s *showcase) shot() string {
	var path string
	if err := try(func() { path = strOr(s.call("render.capture", Obj{}, 60)["path"]) }); err != nil {
		return "capture failed: " + err.Error()
	}
	return path
}

// showcaseHexID is an object id's hex digits: the part after the last ".",
// no 0x, lower case. v is a string or a reply object.
func showcaseHexID(v any) string {
	var s string
	if str, ok := v.(string); ok {
		s = str
	} else if m, ok := v.(Obj); ok {
		if truthy(m["id"]) {
			s = fmt.Sprint(m["id"])
		} else if truthy(m["object"]) {
			s = fmt.Sprint(m["object"])
		}
	}
	parts := strings.Split(s, ".")
	return strings.ToLower(strings.TrimPrefix(parts[len(parts)-1], "0x"))
}

func (s *showcase) player() Obj {
	return asObj(get(s.call("world.query", Obj{"kind": Arr{"player"}, "limit": 1}, 60), "objects", 0))
}

func (s *showcase) teleport(pos any, yaw any) {
	p := Obj{"player": 0, "pos": pos}
	if yaw != nil {
		p["yaw"] = yaw
	}
	s.call("sim.state.set", p, 60)
	s.ticks(5)
}

func (s *showcase) record(name string, checks checkSet, shots []string, detail Obj, errText string) {
	ok := errText == "" && checks.all()
	s.results = append(s.results, stepResult{step: name, pass: ok, checks: checks, frames: shots, err: errText, detail: detail})
	verdict := "FAIL "
	if ok {
		verdict = "PASS "
	}
	fmt.Println(verdict+name, checks.pyDict(), errText)
}

// runProbe runs a probe in a goroutine and takes a screenshot shotAt ticks in.
func (s *showcase) runProbe(method string, params Obj, shotAt int) (r Obj, errText string, shots []string) {
	var wg sync.WaitGroup
	wg.Add(1)
	go func() {
		defer wg.Done()
		if err := try(func() { r = s.call(method, params, 120) }); err != nil {
			errText = err.Error()
		}
	}()
	if err := try(func() {
		s.ticks(shotAt)
		shots = append(shots, s.shot())
	}); err != nil {
		shots = append(shots, "capture failed: "+err.Error())
	}
	wg.Wait()
	return
}

func (s *showcase) save(name string, report any) {
	writeJSON(join(s.out, name+".json"), report, true)
}

// probeRows is the initial row followed by the tick rows of a probe report.
func probeRows(r Obj) Arr {
	return append(Arr{get(r, "initial")}, asArr(get(r, "ticks"))...)
}

// objOr is x as an object, or an empty one (a Python .get(k, {}) chain).
func objOr(x any) Obj {
	if m, ok := x.(Obj); ok {
		return m
	}
	return Obj{}
}

// commandText joins the lower-cased "what" of every command of the tick
// rows whose source passes keep.
func commandText(r Obj, keep func(c any) bool) string {
	var parts []string
	for _, row := range asArr(get(r, "ticks")) {
		cmds, _ := opt(row, "commands").(Arr)
		for _, c := range cmds {
			if keep(c) {
				parts = append(parts, strings.ToLower(str(get(c, "what"))))
			}
		}
	}
	return strings.Join(parts, " ")
}

// weaponChecks judges a probe.weapon report of the given kind: fire,
// melee, charge or lock.
func weaponChecks(r Obj, kind string) checkSet {
	rows := probeRows(r)
	init := rows[0]
	projectiles := 0
	for _, row := range asArr(get(r, "ticks")) {
		shots, _ := opt(row, "shots").(Arr)
		for _, sh := range shots {
			if ps, ok := opt(sh, "projectiles").(Arr); ok {
				projectiles += len(ps)
			}
		}
	}
	cmds := commandText(r, func(any) bool { return true })
	var w3 []Obj
	for _, x := range rows {
		w3 = append(w3, objOr(opt(x, "store", "weapon", "h3_weapon")))
	}
	var c checkSet
	if kind == "melee" {
		c.add("melee_command", strings.Contains(cmds, "melee") || strings.Contains(cmds, "strike"))
		return c
	}
	minLoaded, maxHeat := math.Inf(1), math.Inf(-1)
	for _, x := range rows {
		minLoaded = math.Min(minLoaded, num(get(x, "loaded")))
		maxHeat = math.Max(maxHeat, num(get(x, "heat")))
	}
	c.add("ammo_dropped", minLoaded < num(get(init, "loaded")) || maxHeat > num(get(init, "heat"))+0.01)
	c.add("projectile_spawned", projectiles > 0)
	if kind == "charge" {
		charged := false
		for _, x := range w3 {
			if s, ok := x["t0_state"].(string); ok && strings.HasPrefix(s, "charg") {
				charged = true
			}
		}
		c.add("charged", charged)
	}
	if kind == "lock" {
		locked := false
		for _, x := range w3 {
			lock, present := x["lock"]
			if !present {
				lock = -1.0
			}
			if (lock != nil && !(isNum(lock) && num(lock) == -1)) || truthy(x["locked"]) {
				locked = true
			}
		}
		c.add("locked", locked)
	}
	return c
}

func holdSteps(t int) Arr { return Arr{Obj{"buttons": Arr{"rt"}, "ticks": t}} }

// repeat is `list * n`.
func repeat(steps Arr, n int) Arr {
	var out Arr
	for i := 0; i < n; i++ {
		out = append(out, steps...)
	}
	return out
}

type weaponCase struct {
	name, tag, kind string
	ticks           int
	steps           Arr
	shotAt          int
}

// name, tag under halo3\objects\, kind, capture ticks, pad steps, screenshot tick
var showcaseWeapons = []weaponCase{
	{"assault_rifle", "weapons\\rifle\\assault_rifle\\assault_rifle", "fire", 70, holdSteps(45), 20},
	{"battle_rifle", "weapons\\rifle\\battle_rifle\\battle_rifle", "fire", 70,
		repeat(Arr{Obj{"buttons": Arr{"rt"}, "ticks": 3}, Obj{"ticks": 10}}, 3), 6},
	{"spartan_laser", "weapons\\support_high\\spartan_laser\\spartan_laser", "charge", 170,
		append(holdSteps(110), Obj{"ticks": 40}), 70},
	{"shotgun", "weapons\\rifle\\shotgun\\shotgun", "fire", 70,
		repeat(Arr{Obj{"buttons": Arr{"rt"}, "ticks": 2}, Obj{"ticks": 30}}, 2), 4},
	{"mauler", "weapons\\pistol\\excavator\\excavator", "fire", 70,
		repeat(Arr{Obj{"buttons": Arr{"rt"}, "ticks": 2}, Obj{"ticks": 12}}, 3), 4},
	{"spiker", "weapons\\rifle\\spike_rifle\\spike_rifle", "fire", 70, holdSteps(40), 20},
	{"brute_shot", "weapons\\support_low\\brute_shot\\brute_shot", "fire", 90,
		repeat(Arr{Obj{"buttons": Arr{"rt"}, "ticks": 2}, Obj{"ticks": 30}}, 2), 4},
	{"gravity_hammer", "weapons\\melee\\gravity_hammer\\gravity_hammer", "melee", 80,
		repeat(Arr{Obj{"buttons": Arr{"b"}, "ticks": 2}, Obj{"ticks": 38}}, 2), 6},
	{"needler", "weapons\\pistol\\needler\\needler", "fire", 70, holdSteps(40), 20},
}

// Rocket lock-on: a warthog 25 units ahead, zoom held to acquire, then fire.
var showcaseLock = weaponCase{"rocket_lock_on", "weapons\\support_high\\rocket_launcher\\rocket_launcher", "lock", 140,
	Arr{Obj{"buttons": Arr{"rs"}, "ticks": 60}, Obj{"buttons": Arr{"rs", "rt"}, "ticks": 3}, Obj{"ticks": 70}}, 62}

const showcaseAR = "weapons\\rifle\\assault_rifle\\assault_rifle"

func (s *showcase) give(path string) string {
	r := s.call("sim.give", Obj{"player": "player.0", "weapon": showcaseW3 + path}, 60)
	s.ticks(5)
	if o, ok := r["object"]; ok {
		return showcaseHexID(o)
	}
	return showcaseHexID(r)
}

func (s *showcase) ahead(distance, up float64) []float64 {
	me := s.player()
	fwd := []float64{1, 0, 0}
	if f, ok := me["forward"].(Arr); ok {
		fwd = vec(f)
	}
	p := vec(get(me, "pos"))
	pos := make([]float64, 3)
	for i := range pos {
		pos[i] = p[i] + fwd[i]*distance
	}
	pos[2] += up
	return pos
}

func (s *showcase) weaponStep(w weaponCase, target bool) {
	spawned := ""
	defer func() {
		if spawned != "" {
			_ = try(func() { s.call("world.object.delete", Obj{"id": "vehicle." + spawned}, 60) })
		}
	}()
	if err := try(func() {
		obj := s.give(w.tag)
		if target {
			spawned = showcaseHexID(s.call("sim.spawn", Obj{"tag": "vehi:" + showcaseW3 + "vehicles\\warthog\\warthog",
				"pos": floats(s.ahead(25, 1.0)...)}, 60))
			s.ticks(30)
		}
		r, e, shots := s.runProbe("probe.weapon", Obj{"player": 0, "object": obj, "ticks": w.ticks, "steps": w.steps}, w.shotAt)
		if e != "" {
			s.record(w.name, nil, shots, nil, e)
			return
		}
		s.save("weapon-"+w.name, r)
		s.record(w.name, weaponChecks(r, w.kind), shots, Obj{"gaps": r["gaps"]}, "")
	}); err != nil {
		s.record(w.name, nil, nil, nil, err.Error())
	}
}

type grenadeCase struct {
	name string
	slot int
	eqip string // the eqip tag to pick up, or "" for the sim.state.set supply
}

var showcaseGrenades = []grenadeCase{{"frag", 0, ""}, {"plasma", 1, ""},
	{"spike", 2, "weapons\\grenade\\claymore_grenade\\claymore_grenade"},
	{"firebomb", 3, "weapons\\grenade\\firebomb_grenade\\firebomb_grenade"}}

// grenadeChecks judges a throw from a probe.weapon report.
func grenadeChecks(r Obj, slot int) (checkSet, [][]float64) {
	var counts [][]float64
	for _, x := range probeRows(r) {
		c := []float64{0, 0, 0, 0}
		if cs, ok := opt(x, "grenades", "counts").(Arr); ok {
			c = vec(cs)
		}
		counts = append(counts, c)
	}
	cmds := commandText(r, func(c any) bool { return opt(c, "source") == "grenade" })
	hasSlot := len(counts[0]) > slot
	maxC, minC := math.Inf(-1), math.Inf(1)
	if hasSlot {
		for _, c := range counts {
			maxC, minC = math.Max(maxC, c[slot]), math.Min(minC, c[slot])
		}
	}
	var c checkSet
	c.add("had_grenade", hasSlot && maxC > 0)
	c.add("count_dropped", hasSlot && minC < maxC)
	c.add("throw_released", strings.Contains(cmds, "release"))
	return c, counts
}

func (s *showcase) grenadeStep(g grenadeCase) {
	step := "grenade_" + g.name
	if err := try(func() {
		if g.eqip == "" {
			s.call("sim.state.set", Obj{"player": 0, "grenades": Obj{"frag": 4, "plasma": 4}}, 60)
		} else { // spike and firebomb come by pickup: drop one ahead and walk onto it
			s.call("sim.spawn", Obj{"tag": "eqip:" + showcaseW3 + g.eqip, "pos": floats(s.ahead(1.5, 0)...)}, 60)
			s.ticks(5)
			s.call("probe.move", Obj{"player": 0, "ticks": 30, "steps": Arr{Obj{"left": floats(0, 1), "ticks": 25}}}, 60)
		}
		obj := s.give(showcaseAR)
		steps := append(repeat(Arr{Obj{"buttons": Arr{"white"}, "ticks": 2}, Obj{"ticks": 6}}, g.slot),
			Obj{"buttons": Arr{"lt"}, "ticks": 2}, Obj{"ticks": 45})
		n := 0
		for _, st := range steps {
			n += intv(get(st, "ticks"))
		}
		r, e, shots := s.runProbe("probe.weapon", Obj{"player": 0, "object": obj, "ticks": n, "steps": steps}, n-30)
		if e != "" {
			s.record(step, nil, shots, nil, e)
			return
		}
		s.save("grenade-"+g.name, r)
		checks, counts := grenadeChecks(r, g.slot)
		s.record(step, checks, shots, Obj{"counts_start": floats(counts[0]...), "counts_end": floats(counts[len(counts)-1]...)}, "")
	}); err != nil {
		s.record(step, nil, nil, nil, err.Error())
	}
}

// moveChecks judges a probe.move report of the walk, jump and crouch.
func moveChecks(r Obj) (checkSet, float64) {
	rows := probeRows(r)
	p0, p1 := vec(get(rows[0], "position")), vec(get(rows[50], "position"))
	walked := math.Hypot(p0[0]-p1[0], p0[1]-p1[1])
	model := opt(r, "model")
	jumped := false
	switch model {
	case "halo3":
		jumped = h3JumpLanded(rows[50:])
	case "halo1", "halo2":
		for _, x := range rows[50:] {
			if truthy(get(x, "airborne")) {
				jumped = true
			}
		}
	}
	crouched := false
	for _, x := range rows {
		if truthy(opt(x, "store", "h3", "crouching")) {
			crouched = true
		}
	}
	var c checkSet
	c.add("walked", walked > 1.0)
	c.add("jumped", jumped)
	c.add("crouched", crouched)
	return c, walked
}

func (s *showcase) moveStep() {
	if err := try(func() {
		steps := Arr{Obj{"left": floats(0, 1), "ticks": 50}, Obj{"buttons": Arr{"a"}, "ticks": 2}, Obj{"ticks": 45},
			Obj{"buttons": Arr{"ls"}, "ticks": 40}}
		n := 5
		for _, st := range steps {
			n += intv(get(st, "ticks"))
		}
		r, e, shots := s.runProbe("probe.move", Obj{"player": 0, "ticks": n, "steps": steps}, 25)
		if e != "" {
			s.record("walk_jump_crouch", nil, shots, nil, e)
			return
		}
		s.save("move", r)
		checks, walked := moveChecks(r)
		s.record("walk_jump_crouch", checks, shots, Obj{"walked_units": math.Round(walked*100) / 100, "model": r["model"]}, "")
	}); err != nil {
		s.record("walk_jump_crouch", nil, nil, nil, err.Error())
	}
}

type vehicleCase struct {
	name, path string
	lift       float64
}

// name, tag under halo3\objects\vehicles\, spawn height; aircraft also hold `a`
var showcaseVehicles = []vehicleCase{{"warthog", "warthog\\warthog", 0.5}, {"mongoose", "mongoose\\mongoose", 0.5},
	{"ghost", "ghost\\ghost", 0.5}, {"banshee", "banshee\\banshee", 2.0},
	{"scorpion", "scorpion\\scorpion", 0.5}, {"hornet", "hornet\\hornet", 2.0},
	{"chopper", "brute_chopper\\brute_chopper", 0.5}}

func (s *showcase) vehicleStep(v vehicleCase, home []float64, yaw any) {
	step := "vehicle_" + v.name
	vid := ""
	defer func() {
		_ = try(func() {
			s.call("input.release", Obj{"player": 0}, 60)
			s.teleport(floats(home...), yaw)
			if vid != "" {
				s.call("world.object.delete", Obj{"id": "vehicle." + vid}, 60)
			}
		})
	}()
	if err := try(func() {
		s.teleport(floats(home...), yaw)
		fwd := []float64{1, 0, 0}
		if f, ok := s.player()["forward"].(Arr); ok {
			fwd = vec(f)
		}
		pos := []float64{home[0] + fwd[0]*4, home[1] + fwd[1]*4, home[2] + v.lift}
		vid = showcaseHexID(s.call("sim.spawn", Obj{"tag": "vehi:" + showcaseW3 + "vehicles\\" + v.path, "pos": floats(pos...), "yaw": yaw}, 60))
		s.ticks(40)
		sSpawn := s.shot()
		s.call("input.pad", Obj{"player": 0, "steps": Arr{Obj{"buttons": Arr{"x"}, "ticks": 60}}}, 60)
		s.ticks(62)
		if !truthy(s.player()["vehicle"]) {
			near := s.call("sim.interaction", Obj{"radius": 8}, 60)
			s.save("vehicle-"+v.name+"-interaction", near)
			var c checkSet
			c.add("entered", false)
			s.record(step, c, []string{sSpawn}, Obj{"interaction_record": near["record"]}, "")
			return
		}
		before := vec(get(s.call("world.object", Obj{"id": "vehicle." + vid}, 60), "object", "pos"))
		flying := v.lift > 1
		buttons := Arr{}
		if flying {
			buttons = Arr{"a"}
		}
		s.call("input.pad", Obj{"player": 0, "steps": Arr{Obj{"left": floats(0, 1), "buttons": buttons, "ticks": 150}}}, 60)
		s.ticks(75)
		sDrive := s.shot()
		s.ticks(80)
		after := vec(get(s.call("world.object", Obj{"id": "vehicle." + vid}, 60), "object", "pos"))
		moved := dist(before, after)
		var c checkSet
		c.add("entered", true)
		c.add("moved", moved > 2.0)
		s.record(step, c, []string{sSpawn, sDrive}, Obj{"moved_units": math.Round(moved*100) / 100}, "")
	}); err != nil {
		s.record(step, nil, nil, nil, err.Error())
	}
}

func (s *showcase) summary(phase string) string {
	lines := []string{"# Halo 3 sandbox showcase: " + phase, "",
		"| Step | Result | Checks | Frames |", "|---|---|---|---|"}
	passed := 0
	for _, r := range s.results {
		var cks []string
		for _, c := range r.checks {
			v := "NO"
			if c.ok {
				v = "yes"
			}
			cks = append(cks, c.name+"="+v)
		}
		checks := strings.Join(cks, ", ")
		if checks == "" {
			checks = r.err
		}
		result := "FAIL"
		if r.pass {
			result = "pass"
			passed++
		}
		lines = append(lines, fmt.Sprintf("| %s | %s | %s | %s |", r.step, result, checks, strings.Join(r.frames, "<br>")))
	}
	lines = append(lines, "", fmt.Sprintf("%d of %d steps passed.", passed, len(s.results)))
	return strings.Join(lines, "\n") + "\n"
}

func runH3Showcase(args []string) int {
	if len(args) != 3 {
		fmt.Fprintln(os.Stderr, "Usage: h3-showcase guardian|riverworld SOCKET OUTDIR")
		return 2
	}
	phase := args[0]
	s := &showcase{sock: args[1], out: args[2]}
	if err := os.MkdirAll(s.out, 0o755); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	var text string
	if err := try(func() {
		me := s.player()
		s.save("player-start-"+phase, me)
		if phase == "guardian" {
			for _, w := range showcaseWeapons {
				s.weaponStep(w, false)
			}
			s.weaponStep(showcaseLock, true)
			for _, g := range showcaseGrenades {
				s.grenadeStep(g)
			}
			s.moveStep()
		} else {
			var yaw any = 0.0
			if y, ok := me["yaw"]; ok {
				yaw = y
			}
			for _, v := range showcaseVehicles {
				s.vehicleStep(v, vec(get(me, "pos")), yaw)
			}
		}
		text = s.summary(phase)
		if err := os.WriteFile(join(s.out, "summary-"+phase+".md"), []byte(text), 0o644); err != nil {
			fail("%v", err)
		}
		steps := make(Arr, len(s.results))
		for i, r := range s.results {
			steps[i] = r.obj()
		}
		s.save("steps-"+phase, steps)
	}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	fmt.Println(text)
	for _, r := range s.results {
		if !r.pass {
			return 1
		}
	}
	return 0
}
