package main

import (
	"math"
	"strings"
	"testing"
)

func mpbJSON(t *testing.T, s string) Obj {
	t.Helper()
	return asObj(decode(t, s))
}

func mpbFails(t *testing.T, want string, fn func()) {
	t.Helper()
	err := try(fn)
	if err == nil {
		t.Fatalf("expected failure containing %q", want)
	}
	if !strings.Contains(err.Error(), want) {
		t.Fatalf("got %q want %q", err, want)
	}
}

func mpbRow(x, y, z, vz float64) Obj {
	return Obj{"position": floats(x, y, z), "velocity": floats(0, 0, vz)}
}

func mpbWalk(model string, mutate func(rows []Obj)) Obj {
	rows := make([]Obj, 61)
	for i := range rows {
		rows[i] = mpbRow(float64(i)*0.1, 0, 5, 0)
	}
	if mutate != nil {
		mutate(rows)
	}
	ticks := Arr{}
	for _, r := range rows[1:] {
		ticks = append(ticks, r)
	}
	return Obj{"model": model, "initial": rows[0], "ticks": ticks}
}

func TestCheckWalk(t *testing.T) {
	z, d := checkWalk(mpbWalk("halo3", nil), "halo3")
	if z != 5 || d < 4 {
		t.Fatal(z, d)
	}
	mpbFails(t, "expected halo1 movement", func() { checkWalk(mpbWalk("halo3", nil), "halo1") })
	mpbFails(t, "unstable spawn", func() {
		checkWalk(mpbWalk("halo3", func(r []Obj) { r[3] = mpbRow(0.3, 0, 5.5, 0) }), "halo3")
	})
	mpbFails(t, "unstable spawn", func() {
		checkWalk(mpbWalk("halo3", func(r []Obj) { r[3] = mpbRow(0.3, 0, 5, 2) }), "halo3")
	})
	mpbFails(t, "did not walk", func() {
		checkWalk(mpbWalk("halo3", func(r []Obj) {
			for i := range r {
				r[i] = mpbRow(0, 0, 5, 0)
			}
		}), "halo3")
	})
}

func TestCheckLaunch(t *testing.T) {
	mk := func(dx, dy, rise float64) Obj {
		ticks := Arr{}
		for i := 0; i < 90; i++ {
			f := float64(i) / 89
			ticks = append(ticks, Obj{"position": floats(dx*f, dy*f, rise*f)})
		}
		return Obj{"model": "halo3", "initial": Obj{"position": floats(0, 0, 0)}, "ticks": ticks}
	}
	if r := checkLaunch(mk(2, 2, 3), "halo3", []float64{0, 0, 0}, 1); r != 3 {
		t.Fatal(r)
	}
	if r := checkLaunch(mk(0, 0, 3), "halo3", []float64{0, 0, 0}, 0); r != 3 {
		t.Fatal(r)
	}
	mpbFails(t, "missed launch", func() { checkLaunch(mk(0.5, 2, 3), "halo3", []float64{0, 0, 0}, 1) })
	mpbFails(t, "missed launch", func() { checkLaunch(mk(2, 2, 1), "halo3", []float64{0, 0, 0}, 1) })
	mpbFails(t, "wrong movement model", func() { checkLaunch(mk(2, 2, 3), "halo1", []float64{0, 0, 0}, 1) })
}

func TestH3JumpLanded(t *testing.T) {
	row := func(mode string, grounded bool, since float64) any {
		return Obj{"store": Obj{"h3": Obj{"mode": mode, "grounded": grounded, "since_jump": since}}}
	}
	good := Arr{row("ground", true, 9), row("airborne", false, 0), row("airborne", false, 1), row("ground", true, 3)}
	if !h3JumpLanded(good) {
		t.Fatal("good jump")
	}
	if h3JumpLanded(Arr{}) {
		t.Fatal("empty")
	}
	if h3JumpLanded(Arr{row("ground", true, 9), row("airborne", false, 4), row("ground", true, 5)}) {
		t.Fatal("walked off an edge is not a launch")
	}
	if h3JumpLanded(Arr{row("ground", true, 9), row("airborne", false, 0), row("airborne", false, 1)}) {
		t.Fatal("not grounded at the end")
	}
	if h3JumpLanded(Arr{row("ground", true, 9), row("ground", false, 9), row("ground", true, 9)}) {
		t.Fatal("inconsistent grounded flag")
	}
}

func TestCheckJump(t *testing.T) {
	mk := func(model string, final float64) Obj {
		ticks := Arr{}
		for i := 0; i < 80; i++ {
			z := 0.0
			mode, grounded := "ground", true
			if i >= 5 && i < 60 {
				z, mode, grounded = 1.0, "airborne", false
			}
			if i == 79 {
				z = final
			}
			since := float64(i)
			if i == 5 {
				since = 0
			}
			ticks = append(ticks, Obj{"position": floats(0, 0, z), "airborne": false,
				"store": Obj{"h3": Obj{"mode": mode, "grounded": grounded, "since_jump": since}}})
		}
		return Obj{"model": model, "initial": Obj{"position": floats(0, 0, 0)}, "ticks": ticks}
	}
	if r := checkJump(mk("halo3", 0), "halo3"); r != 1 {
		t.Fatal(r)
	}
	mpbFails(t, "standing jump rose", func() { checkJump(mk("halo3", 0.5), "halo3") })
	mpbFails(t, "wrong movement model", func() { checkJump(mk("halo2", 0), "halo3") })
}

func TestCheckLedgeWalk(t *testing.T) {
	start := []float64{0, 0, 0}
	mk := func(final float64) Obj {
		ticks := Arr{}
		for i := 0; i < 104; i++ {
			x := 0.0
			switch {
			case i >= 25:
				x = 0.1
			}
			if i >= 30 {
				x = final
			}
			// yaw 90: local x runs along world y.
			ticks = append(ticks, Obj{"position": floats(0, x, 0)})
		}
		return Obj{"model": "halo3", "ticks": ticks}
	}
	f, r := checkLedge(mk(1.0), start, 90, 0, false)
	if f != 1.0 || r != 0 {
		t.Fatal(f, r)
	}
	mpbFails(t, "walk control did not stop", func() { checkLedge(mk(1.6), start, 90, 0, false) })
	mpbFails(t, "wrong movement model", func() {
		checkLedge(Obj{"model": "halo2", "ticks": Arr{}}, start, 90, 0, false)
	})
}

func mpbMachine(name string, pos []float64, position float64, id string) Obj {
	return Obj{"kind": "machine", "id": id, "tag_name": gateTags + "\\" + name + "\\" + name,
		"pos": floats(pos...), "position": position}
}

func TestGateDevices(t *testing.T) {
	page := func(p float64) Obj {
		return Obj{"objects": Arr{
			mpbMachine("house_gate", gateMachines[0].pos, p, "machine.1"),
			mpbMachine("zan_barricade", gateMachines[1].pos, p, "machine.2"),
		}}
	}
	ids := gateDevices(page(0), 0, nil)
	if ids["house_gate"] != "machine.1" {
		t.Fatal(ids)
	}
	gateDevices(page(1), 1, ids)
	mpbFails(t, "travel", func() { gateDevices(page(0.5), 0, nil) })
	mpbFails(t, "was replaced", func() { gateDevices(page(1), 1, map[string]any{"house_gate": "other", "zan_barricade": "machine.2"}) })
	p := page(0)
	p["more"] = true
	mpbFails(t, "incomplete", func() { gateDevices(p, 0, nil) })
	bad := page(0)
	asArr(bad["objects"])[0].(Obj)["pos"] = floats(0, 0, 0)
	mpbFails(t, "wrong house_gate placement", func() { gateDevices(bad, 0, nil) })
}

func TestCheckLastResortWheel(t *testing.T) {
	wheel := func(phase float64, ticks float64) Obj {
		// phase 0 and 0.25: angle 0 and pi/2.
		angle := phase * 4 * 3.141592653589793 / 2
		return Obj{"at": Obj{"map_ticks": ticks, "activation": 1.0}, "objects": Arr{Obj{
			"kind": "machine", "id": "m.0", "placement": 0.0, "position": phase,
			"tag_name": gateTags + `\big_wheel\big_wheel`,
			"device": Obj{"animated": true, "power": 1.0, "pose_dirty": false,
				"node_forward": floats(mpbCos(angle), 0, -mpbSin(angle))},
		}}}
	}
	// 0.04 turns/s at 30 Hz is 750 ticks per turn; 187.5 ticks is a quarter turn.
	turns := checkLastResortWheel(wheel(0, 100), wheel(0.25, 287.5))
	if turns < 0.2499 || turns > 0.2501 {
		t.Fatal(turns)
	}
	mpbFails(t, "big_wheel travel", func() { checkLastResortWheel(wheel(0, 100), wheel(0.5, 287.5)) })
	b := wheel(0, 100)
	asObj(get(b, "objects", 0))["device"] = Obj{"animated": false}
	mpbFails(t, "no powered", func() { checkLastResortWheel(b, wheel(0.25, 287.5)) })
}

func TestCheckScenarioAndBiped(t *testing.T) {
	call := func(method string, p Obj) Obj {
		switch method {
		case "edit.tags":
			if p["group"] == "scnr" {
				return Obj{"scenario": "0x1", "tags": Arr{Obj{"tag": "0x1", "name": `halo3\levels\multi\zanzibar\zanzibar`}}}
			}
			return Obj{"tags": Arr{Obj{"tag": "0xb", "name": `halo1\characters\cyborg\cyborg`}}}
		}
		return Obj{}
	}
	if got := checkScenario(call, "halo3/zanzibar", "zanzibar"); !strings.HasSuffix(got, "zanzibar") {
		t.Fatal(got)
	}
	if got := checkScenario(call, "halo3_zanzibar", "halo3_zanzibar"); got == "" {
		t.Fatal(got)
	}
	mpbFails(t, "loaded guardian, expected halo3/zanzibar", func() { checkScenario(call, "halo3/zanzibar", "guardian") })
	mpbFails(t, "loaded scenario", func() { checkScenario(call, "halo1/zanzibar", "zanzibar") })
	if got := checkPlayerBiped(call, Obj{"definition": "0xb"}, "halo1"); !strings.HasPrefix(got, "halo1") {
		t.Fatal(got)
	}
	mpbFails(t, "expected halo3 player", func() { checkPlayerBiped(call, Obj{"definition": "0xb"}, "halo3") })
	mpbFails(t, "no player biped", func() { checkPlayerBiped(call, nil, "halo3") })
}

func TestCheckLoadout(t *testing.T) {
	armed, bare := Obj{"ammo": Arr{1.0}}, Obj{}
	checkLoadout(`halo3\levels\multi\guardian\guardian`, false, armed)
	checkLoadout(`halo3\levels\solo\020_base\020_base`, true, bare)
	mpbFails(t, "no starting weapon", func() { checkLoadout(`halo3\x`, false, bare) })
	mpbFails(t, "unexpected starting loadout", func() { checkLoadout(`HALO3\levels\solo\020_base\020_base`, true, armed) })
}

func TestSpawnWalkSteps(t *testing.T) {
	if get(spawnWalkSteps(true), 1, "ticks") != 5 || get(spawnWalkSteps(true), 2, "ticks") != 40 {
		t.Fatal("crow's nest")
	}
	if get(spawnWalkSteps(false), 1, "ticks") != 40 || get(spawnWalkSteps(false), 2, "ticks") != 5 {
		t.Fatal("default")
	}
}

func TestCheckpointWritten(t *testing.T) {
	cp := func(slot any, valid Arr, saving bool, level float64) Obj {
		return Obj{"slot": slot, "valid": valid, "saving": saving, "save_level": level}
	}
	start := Obj{"checkpoint": cp(0.0, Arr{true, false}, false, 0.0), "saves": Arr{Obj{"seq": 1.0}}}
	row := func(slot any, valid Arr, saving bool, saves ...float64) Obj {
		s := Arr{}
		for _, q := range saves {
			s = append(s, Obj{"seq": q})
		}
		return Obj{"checkpoint": cp(slot, valid, saving, 0), "saves": s}
	}
	if !checkpointWritten(start, row(1.0, Arr{true, true}, false, 1, 2)) {
		t.Fatal("a new save in a new slot")
	}
	if checkpointWritten(start, row(1.0, Arr{true, true}, false, 1)) {
		t.Fatal("no new save")
	}
	if checkpointWritten(start, row(0.0, Arr{true, true}, false, 1, 2)) {
		t.Fatal("same valid slot")
	}
	if checkpointWritten(start, row(nil, Arr{true, true}, false, 1, 2)) {
		t.Fatal("no slot")
	}
	if checkpointWritten(start, row(1.0, Arr{true, true}, true, 1, 2)) {
		t.Fatal("still saving")
	}
}

func TestSierraChecks(t *testing.T) {
	call := func(a, b string) Obj { return Obj{"script": "mission_jungle", "args": Arr{a, b}} }
	calls := Arr{call("0x3", "0x1"), call("0x1", "0x3"), call("0x2", "0x1"), call("0x1", "0x2"),
		call("0x3", "0x2"), call("0x2", "0x3"), Obj{"script": "other", "args": Arr{"0x9", "0x9"}}}
	squads := Arr{Obj{"name": "sq_marines", "index": 0.0, "actors": 1.0}, Obj{"name": "free", "index": 1.0, "actors": 1.0}}
	actors := Arr{Obj{"squad": 0.0, "team": 2.0}}
	checkSierraTeams(squads, actors, calls)
	mpbFails(t, "expected team 2", func() {
		checkSierraTeams(squads, Arr{Obj{"squad": 0.0, "team": 3.0}}, calls)
	})
	mpbFails(t, "unexpected mission_jungle alliances", func() { checkSierraTeams(squads, actors, calls[:5]) })

	captain := `halo3\objects\characters\brute\ai\brute_captain_major_no_grenade`
	sq := Arr{Obj{"name": "sq_jw_u_cov_01", "index": 4.0}}
	a := Arr{Obj{"squad": 4.0, "character": "c1"}, Obj{"squad": 9.0, "character": "c2"}}
	if got := checkJungleRank(sq, a, Obj{"c1": captain}); got["character"] != "c1" {
		t.Fatal(got)
	}
	mpbFails(t, "expected one Captain Major", func() { checkJungleRank(sq, a, Obj{"c1": "other"}) })

	markers := Obj{"owner": "abcd", "node_array": Obj{"readable": true, "region_bytes": Arr{1.0, 0.0, 0.0, 0.0, 0.0, 1.0}}}
	checkCaptainAppearance("unit.0xabcd", markers)
	markers["owner"] = "zzzz"
	mpbFails(t, "lacks its armor", func() { checkCaptainAppearance("unit.0xabcd", markers) })
}

func TestCheckJungleSupport(t *testing.T) {
	reading := func(copied bool) Obj {
		return Obj{"pos": floats(1, 2, 3), "support": Obj{
			"normal": floats(0, 0, 1), "copied": copied, "contact_point": floats(1, 2, 3),
			"words":    Arr{"0x5", "0x0", "0xffffffff"},
			"contacts": Arr{Obj{"key": "0x20000005", "flags": "0x0", "normal": floats(0, 0, 1), "point": floats(1, 2, 3)}},
		}}
	}
	if n := checkJungleSupport(Obj{"unit.1": reading(true)}); n != 1 {
		t.Fatal(n)
	}
	mpbFails(t, "lost its floor contact", func() { checkJungleSupport(Obj{"unit.1": reading(false)}) })
	mpbFails(t, "no unambiguous", func() { checkJungleSupport(Obj{}) })
}

func TestCheckFirstPerson(t *testing.T) {
	part := func(rgb []float64) Obj {
		return Obj{"drawn": true, "palette": Obj{"matrices": Arr{1.0}, "axis_lengths": floats(1, 1)},
			"change_colours": Arr{floats(rgb...)}}
	}
	inst := func(path string, rgb []float64) Obj {
		return Obj{"model_path": path, "family": "halo3", "parts_drawn": 1.0, "parts": Arr{part(rgb)}}
	}
	fp := func(insts ...Obj) Obj {
		a := Arr{}
		for _, i := range insts {
			a = append(a, i)
		}
		return Obj{"outcome": "drawn", "submitted": true, "instances": a}
	}
	arms := inst(`halo3/objects/characters/masterchief/fp/fp`, []float64{1, 0, 0})
	gun := inst(`halo3/objects/weapons/rifle/battle_rifle/battle_rifle`, nil)
	gun["parts"] = Arr{Obj{"drawn": true, "palette": Obj{"matrices": Arr{1.0}, "axis_lengths": floats(1, 1.005)}}}
	checkFirstPerson(fp(arms, gun), []float64{255, 0, 0}, "halo3")
	checkFirstPerson(fp(arms, gun), nil, "halo3")
	mpbFails(t, "arm tint", func() { checkFirstPerson(fp(arms, gun), []float64{0, 255, 0}, "halo3") })
	mpbFails(t, "missing held model", func() { checkFirstPerson(fp(arms), nil, "halo3") })
	mpbFails(t, "missing arms, held model", func() { checkFirstPerson(fp(), nil, "halo3") })
	mpbFails(t, "first-person frame missing", func() { checkFirstPerson(Obj{"outcome": "unresident"}, nil, "halo3") })
	bad := inst(`halo3/objects/weapons/x`, nil)
	bad["parts"] = Arr{Obj{"drawn": true, "palette": Obj{"matrices": Arr{1.0}, "axis_lengths": floats(1, 1.5)}}}
	mpbFails(t, "unexpected spawn scale", func() { checkFirstPerson(fp(arms, bad), nil, "halo3") })
}

func TestWalkTransfer(t *testing.T) {
	ticks := 10
	call := func(method string, p Obj) Obj {
		if method != "probe.move" {
			return Obj{}
		}
		rows := Arr{}
		for i := 1; i <= ticks+35; i++ {
			f := float64(i) / float64(ticks+35)
			rows = append(rows, Obj{"position": floats(2*f, 0, 0)})
		}
		return Obj{"initial": Obj{"position": floats(0, 0, 0)}, "ticks": rows}
	}
	walkTransfer(call, []float64{0, 0, 0}, []float64{2, 0, 0}, ticks)
	mpbFails(t, "missed its landing", func() { walkTransfer(call, []float64{0, 0, 0}, []float64{5, 0, 0}, ticks) })
	mpbFails(t, "invalid transfer walk", func() { walkTransfer(call, []float64{0, 0, 0}, []float64{0.1, 0, 0}, ticks) })
}

func TestParseAndValidate(t *testing.T) {
	a, err := mpbParse([]string{"--ark-bowl", "--captures", "/tmp/c", "/s.sock", "halo1:halo3/070_waste"}, nil)
	if err != nil || a.socket != "/s.sock" || len(a.cases) != 1 || !a.arkBowl || a.captures != "/tmp/c" {
		t.Fatal(a, err)
	}
	if msg := mpbValidate(a); msg != "" || !a.campaign {
		t.Fatal(msg)
	}
	a, _ = mpbParse([]string{"/s.sock", "halo3:halo3/010_jungle", "--sierra-dam", "main", "--substation", "--captures=/c"}, nil)
	if msg := mpbValidate(a); msg != "" || !a.campaign || a.sierraDam != "main" {
		t.Fatal(msg, a)
	}
	a, _ = mpbParse([]string{"--floodgate-exit", "--ark-bowl", "--captures", "/c", "/s", "halo1:halo3/050_floodvoi"}, nil)
	if msg := mpbValidate(a); msg != "" || !a.warehouseRoute || !a.workertownRoute {
		t.Fatal(msg)
	}
	a, _ = mpbParse([]string{"--gate", "/s"}, nil)
	if msg := mpbValidate(a); msg != "" || len(a.cases) != 3 {
		t.Fatal(msg, a.cases)
	}
	a, _ = mpbParse([]string{"--launchers", "/s"}, nil)
	if msg := mpbValidate(a); msg != "" || a.cases[0] != "halo3:halo3_guardian" {
		t.Fatal(msg)
	}
	for _, c := range []struct {
		args []string
		want string
	}{
		{[]string{"--first-person", "/s", "halo3:halo3/guardian"}, "--first-person requires"},
		{[]string{"--substation", "/s"}, "--substation needs --sierra-dam"},
		{[]string{"--sierra-revert", "/s"}, "--sierra-revert needs"},
		{[]string{"--tsavo-route", "--captures", "/c", "/s", "halo3:halo3/010_jungle"}, "--tsavo-route needs"},
		{[]string{"--campaign", "/s"}, "--campaign requires"},
		{[]string{"--ledges", "/s", "halo2:halo3/zanzibar"}, "--ledges needs"},
		{[]string{"--gate", "/s", "halo3:halo3/guardian"}, "--gate requires"},
		{[]string{"--launchers", "--campaign", "/s", "halo3:halo3/guardian"}, "--launchers requires"},
	} {
		a, err := mpbParse(c.args, nil)
		if err != nil {
			t.Fatal(c.args, err)
		}
		if msg := mpbValidate(a); !strings.Contains(msg, c.want) {
			t.Fatalf("%v: got %q want %q", c.args, msg, c.want)
		}
	}
	for _, args := range [][]string{{}, {"--sierra-dam", "x", "/s"}, {"--sierra-dam", "main", "--sierra-route", "/s"}, {"--bogus", "/s"}} {
		if _, err := mpbParse(args, nil); err == nil {
			t.Fatal("expected a usage error for", args)
		}
	}
}

func mpbCos(x float64) float64 { return math.Cos(x) }
func mpbSin(x float64) float64 { return math.Sin(x) }
