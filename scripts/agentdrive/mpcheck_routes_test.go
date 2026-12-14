package main

import "testing"

func mprMustFail(t *testing.T, what string, fn func()) {
	t.Helper()
	if err := try(fn); err == nil {
		t.Fatalf("%s: expected a failure", what)
	}
}

func TestSierraGates(t *testing.T) {
	g := sierraGates(false)
	if len(g) != 11+1+8 || g[0].trigger != "tv_cc_01" || g[10].expected != 11 {
		t.Fatalf("gates: %v", g)
	}
	if g[11].trigger != "tv_enc_jungle_walk" || g[11].control != "" {
		t.Fatalf("encounter gate: %v", g[11])
	}
	if g[17].trigger != "tv_jw_06a" || g[17].expected != 6 || g[19].trigger != "tv_jw_08" {
		t.Fatalf("jungle gates: %v", g)
	}
	r := sierraGates(true)
	if len(r) != len(g)+1 || r[1].trigger != "tv_cc_02" || r[2].trigger != "tv_cc_02" || r[3].trigger != "tv_cc_03" {
		t.Fatalf("revert gates: %v", r[:5])
	}
}

func TestDoorOperands(t *testing.T) {
	ok := Obj{"args": Arr{"0x1234", 0.85}}
	if bad, _ := mprDoorOperandsBad(ok, 0.85); bad {
		t.Fatal("valid operands refused")
	}
	if bad, _ := mprDoorOperandsBad(ok, 0.0); !bad {
		t.Fatal("wrong position accepted")
	}
	for _, first := range []any{"None", "0xFFFFFFFF", "-1", nil} {
		if bad, _ := mprDoorOperandsBad(Obj{"args": Arr{first, 0.0}}, 0); !bad {
			t.Fatalf("null object %v accepted", first)
		}
	}
	if bad, _ := mprDoorOperandsBad(Obj{"args": Arr{"0x1"}}, 0); !bad {
		t.Fatal("one operand accepted")
	}
	if bad, _ := mprDoorOperandsBad(Obj{}, 0); !bad {
		t.Fatal("no operands accepted")
	}
}

func TestDoorTail(t *testing.T) {
	doors := map[int64]Obj{}
	vals := []float64{0, 0, 1, 0.85, 0}
	for i, v := range vals {
		doors[int64(10+i)] = Obj{"args": Arr{"0xa", v}}
	}
	doors[1] = Obj{"args": Arr{"0xa", 9.0}} // before the tail: ignored
	mprCheckDoorTail(doors, [5]float64{0, 0, 1, 0.85, 0}, "door")
	mprMustFail(t, "tail", func() { mprCheckDoorTail(doors, [5]float64{0, 0, 1, 0, 0}, "door") })
}

func TestFloodshipInternal(t *testing.T) {
	sw := Arr{
		Obj{"volume": 122.0, "from": 6.0, "to": 7.0, "clusters": Arr{3.0, 5.0}},
		Obj{"volume": 121.0, "from": 7.0, "to": 6.0, "clusters": Arr{0.0, 3.0}},
		Obj{"volume": 90.0, "from": 5.0, "to": 6.0},
	}
	if got := mprFloodshipInternal(sw); got != mprFloodshipExpected {
		t.Fatalf("got %s", got)
	}
	sw[0].(Obj)["clusters"] = Arr{3.0, 4.0}
	if mprFloodshipInternal(sw) == mprFloodshipExpected {
		t.Fatal("changed clusters accepted")
	}
}

func TestAttackDispatch(t *testing.T) {
	place := Arr{}
	for i := 0; i < 5; i++ {
		place = append(place, Obj{"script": "020_04_hangar_a"})
	}
	place = append(place, Obj{"script": "020_04_covenant_phantom_attack"}, Obj{"script": "020_04_covenant_phantom_attack"})
	cmds := Arr{Obj{"script": "020_04_covenant_phantom_attack"}, Obj{"script": "020_04_covenant_phantom_attack"}}
	calls := Obj{"ai_place": place, "cs_run_command_script": cmds}
	mprAttackDispatch(calls, 2)
	mprMustFail(t, "minimum", func() { mprAttackDispatch(calls, 3) })
	calls["ai_place"] = place[1:]
	mprMustFail(t, "ground", func() { mprAttackDispatch(calls, 2) })
}

func TestRegroupOrder(t *testing.T) {
	s, r, c := Arr{Obj{"seq": 1.0}}, Arr{Obj{"seq": 2.0}}, Arr{Obj{"seq": 3.0}}
	if !mprRegroupOK(s, r, c) || mprRegroupOK(s, c, r) || mprRegroupOK(Arr{}, r, c) {
		t.Fatal("regroup order")
	}
}

func TestRouteIndexesAndSwitches(t *testing.T) {
	route := Obj{"route": Arr{Obj{"trigger": "a", "index": 8.0}, Obj{"trigger": "b", "index": 7.0}},
		"switches": Arr{Obj{"volume": 153.0, "from": 0.0, "to": 1.0, "centre": Arr{1.0}}}}
	if !mprSingleIndex(route, "a", 8) || mprSingleIndex(route, "a", 7) || mprSingleIndex(route, "z", 0) {
		t.Fatal("indexes")
	}
	l := mprSwitches(route, func(s Obj) bool { return mprNum(get(s, "volume"), 153) })
	if len(l) != 1 || !mprFromTo(l[0], 0, 1) || mprFromTo(l[0], 1, 0) {
		t.Fatal("switches")
	}
}

func TestSeqCountAndHelpers(t *testing.T) {
	samples := Arr{
		Obj{"saves": Arr{Obj{"seq": 1.0}, Obj{"seq": 2.0}}},
		Obj{"saves": Arr{Obj{"seq": 2.0}, Obj{"seq": 3.0}}},
	}
	if mprSeqCount(samples) != 3 {
		t.Fatal("seq count")
	}
	if !mprDead(nil) || !mprDead(Obj{"health": 0.0}) || mprDead(Obj{"health": 1.0}) || mprDead(Obj{}) != true {
		t.Fatal("dead")
	}
	if mprObjective(Obj{"objectives": Obj{}}, "g") != -1 || mprObjective(Obj{"objectives": Obj{"g": 3.0}}, "g") != 3 {
		t.Fatal("objective")
	}
	if mprLastDot("player.0x1f") != "0x1f" || mprLastDot("abc") != "abc" || mprKey(12.0) != "12" || mprKey("x") != "x" {
		t.Fatal("strings")
	}
	if !mprIsClose(0.85, 0.850001, 1e-5) || mprIsClose(0.85, 0.9, 1e-5) {
		t.Fatal("isclose")
	}
}
