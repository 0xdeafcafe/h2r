package main

import "testing"

func hopperAudit() Obj {
	return Obj{"active": Obj{"panes": Arr{
		Obj{"active": false, "lists": Arr{Obj{"rows": Arr{Obj{"index": 9.0, "text": "Hidden"}}}}},
		Obj{"active": true, "lists": Arr{Obj{"rows": Arr{
			Obj{"index": 0.0, "text": "Plain"},
			Obj{"index": 1.0, "text": "outer", "labels": Arr{
				Obj{"text": "Off", "enabled": false}, Obj{"text": " Clanker Doubles ", "enabled": true}}},
		}}}},
	}}}
}

func TestHopperRowsAndWanted(t *testing.T) {
	rows := hopperRows(hopperAudit())
	if len(rows) != 2 || rows[1].texts[0] != " Clanker Doubles " {
		t.Fatalf("labels win over row text, inactive panes are skipped: %v", rows)
	}
	if i, ok := hopperWanted(rows, "clanker doubles"); !ok || i != 1 {
		t.Fatal("case and space folding")
	}
	if _, ok := hopperWanted(rows, "Hidden"); ok {
		t.Fatal("a row of an inactive pane is not offered")
	}
}

func TestHopperScan(t *testing.T) {
	row := func(seq float64, lifecycle float64, hopper float64, phantom bool) any {
		return Obj{"sequence": seq, "state": Obj{"lifecycle": lifecycle,
			"squad": Obj{"hopper": hopper, "peers": Arr{Obj{"phantom": phantom}}}}}
	}
	s, p := hopperScan(Arr{row(1, 6, 10, true)}, 1, false, false)
	if s || p {
		t.Fatal("transitions at or below the baseline are old")
	}
	s, p = hopperScan(Arr{row(2, 6, 10, false), row(3, 5, 10, true)}, 1, false, false)
	if !s || !p {
		t.Fatalf("search and phantom seen across rows: %v %v", s, p)
	}
	s, p = hopperScan(Arr{row(2, 6, 11, true)}, 1, false, false)
	if s || p {
		t.Fatal("another hopper does not count")
	}
}
