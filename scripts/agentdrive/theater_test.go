package main

import (
	"regexp"
	"testing"
)

func auditWith(rows ...Obj) Obj {
	var rs Arr
	for _, r := range rows {
		rs = append(rs, r)
	}
	return Obj{"active": Obj{"panes": Arr{
		Obj{"active": false, "lists": Arr{Obj{"rows": Arr{Obj{"index": 0.0, "text": "Start Game"}}, "item_count": 1.0}}},
		Obj{"active": true, "lists": Arr{Obj{"rows": rs, "item_count": 5.0}}},
	}}}
}

func TestFindMenuRow(t *testing.T) {
	re := regexp.MustCompile(`(?i)^Start Game$`)
	row, more := findMenuRow(auditWith(Obj{"index": 1.0, "text": "start game"}), re)
	if row == nil || row.index != 1 || more {
		t.Fatalf("an inactive pane is ignored and case folds: %v %v", row, more)
	}
	row, more = findMenuRow(auditWith(Obj{"index": 0.0, "text": "A"}, Obj{"index": 1.0, "text": "B"}), re)
	if row != nil || !more {
		t.Fatalf("a missing row with items below scrolls: %v %v", row, more)
	}
	row, more = findMenuRow(auditWith(Obj{"index": 3.0, "text": "A"}, Obj{"index": 4.0, "text": "B"}), re)
	if row != nil || more {
		t.Fatal("at the end of the list there is nothing more to reveal")
	}
}

func TestMapFileStem(t *testing.T) {
	if got := mapFileStem(`maps\ascension.map`); got != "ascension" {
		t.Fatal(got)
	}
	if got := mapFileStem("a/b/c.map"); got != "c" {
		t.Fatal(got)
	}
}
