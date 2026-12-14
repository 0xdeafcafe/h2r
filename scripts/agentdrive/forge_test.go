package main

import "testing"

func TestForgeRowIndex(t *testing.T) {
	view := Obj{"start": 3.0, "rows": Arr{
		Obj{"label": "A", "enabled": true},
		Obj{"label": "B", "enabled": false},
		Obj{"label": "B", "enabled": true},
	}}
	if i, ok := forgeRowIndex(view, "B"); !ok || i != 5 {
		t.Fatalf("the enabled B is row 5, got %d %v", i, ok)
	}
	if _, ok := forgeRowIndex(view, "C"); ok {
		t.Fatal("no row C")
	}
}

// A scripted game: focus moves one row per press, and the drive must walk
// there and fail when the panel is not the one it asked for.
func TestForgeFocusWalksToRow(t *testing.T) {
	focus := 0
	var pressed []string
	call := func(method string, p Obj) Obj {
		switch method {
		case "ui.audit":
			return Obj{"target": "t", "focused_row": float64(focus), "forge_panel": Obj{
				"title": "OBJECTS", "focus": float64(focus), "start": 0.0, "current": 0.0,
				"rows": Arr{Obj{"label": "A", "enabled": true}, Obj{"label": "B", "enabled": true}, Obj{"label": "C", "enabled": true}},
			}}
		case "ui.press":
			pressed = append(pressed, p["action"].(string))
			if p["action"] == "down" {
				focus++
			} else {
				focus--
			}
			return Obj{"delivered": true}
		}
		return Obj{}
	}
	f := &forgeDriver{call: call}
	f.focus("OBJECTS", "C")
	if focus != 2 || len(pressed) != 2 || pressed[0] != "down" {
		t.Fatalf("focus %d presses %v", focus, pressed)
	}
	f.focus("OBJECTS", "A")
	if focus != 0 || pressed[2] != "up" {
		t.Fatalf("focus %d presses %v", focus, pressed)
	}
	if err := try(func() { f.focus("OTHER", "A") }); err == nil {
		t.Fatal("a different panel title must fail")
	}
}
