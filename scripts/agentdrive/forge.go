package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// forge-screenshots: drive a fresh, disposable Ascension Forge session and
// capture the player guide (docs/extensions/forge/forge-quickstart.md).
//
// Start `h2 play --editor --forge --level halo2/ascension --editor-size 1280x720`
// with an explicit H2_AGENT socket, then run, with the same H2_AGENT:
//
//	scripts/agent-drive forge-screenshots [DEST]     (default docs/images/forge)
//
// H2 names the h2 binary (default h2). Leaves one unsaved edit in the
// session. Never opens or overwrites a variant.

func forgeExpect(ok bool, detail any) {
	if !ok {
		d, isStr := detail.(string)
		if !isStr {
			d = repr(detail)
		}
		fail("Unexpected Forge state: %s", d)
	}
}

type forgeDriver struct {
	call Call
	dest string
}

func (f *forgeDriver) settle(ticks int) {
	f.call("session.wait", Obj{"until": Obj{"ticks": ticks}, "timeout_ms": 15000})
}

func (f *forgeDriver) action(name string) {
	forgeExpect(truthy(f.call("forge.input", Obj{"action": name})["queued"]), name)
	f.settle(22)
}

func (f *forgeDriver) panel(title string) Obj {
	audit := f.call("ui.audit", Obj{})
	view, _ := audit["forge_panel"].(Obj)
	forgeExpect(view != nil && view["title"] == title && view["focus"] == audit["focused_row"], view)
	return view
}

func (f *forgeDriver) press(key string) {
	audit := f.call("ui.audit", Obj{})
	params := Obj{"target": audit["target"], "action": key}
	if key == "choose" {
		params["row"] = audit["focused_row"]
	}
	forgeExpect(truthy(f.call("ui.press", params)["delivered"]), params)
	if key == "down" || key == "up" {
		f.settle(10)
	} else {
		f.settle(24)
	}
}

// forgeRowIndex is the list index of the enabled row labelled label.
func forgeRowIndex(view Obj, label string) (int, bool) {
	start := intv(get(view, "start"))
	for i, r := range asArr(get(view, "rows")) {
		if opt(r, "label") == label && truthy(opt(r, "enabled")) {
			return start + i, true
		}
	}
	return 0, false
}

func (f *forgeDriver) focus(title, label string) Obj {
	view := f.panel(title)
	index, found := forgeRowIndex(view, label)
	forgeExpect(found, view)
	delta := index - intv(view["focus"])
	for n := delta; n != 0; {
		if n > 0 {
			f.press("down")
			n--
		} else {
			f.press("up")
			n++
		}
	}
	view = f.panel(title)
	forgeExpect(intv(view["focus"]) == index, view)
	return view
}

func (f *forgeDriver) shot(name string) {
	frame := f.call("render.capture", Obj{})
	path := filepath.Join(f.dest, name+".png")
	copyFile(str(frame["path"]), path)
	fmt.Printf("%s at tick %v\n", filepath.Base(path), get(frame, "at", "tick"))
}

func (f *forgeDriver) status() Obj { return f.call("forge.status", nil) }

func forgeMain(call Call, dest string) {
	f := &forgeDriver{call: call, dest: dest}
	call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map_ticks": 90}, "timeout_ms": 60000})
	state := f.status()
	forgeExpect(truthy(state["monitor"]) && !truthy(state["ui_up"]) && !truthy(state["dirty"]) &&
		!truthy(get(state, "budget", "used")) && state["tool"] == "objects" && num(state["rotation_snap"]) == 15,
		"start a fresh Forge map")
	if err := os.MkdirAll(dest, 0o755); err != nil {
		fail("%v", err)
	}
	if truthy(get(state, "overlays", "markers")) {
		f.action("overlays")
		f.focus("OVERLAYS", "Markers")
		f.press("choose")
		f.focus("MARKERS", "Off")
		f.press("choose")
		f.press("back")
		forgeExpect(!truthy(get(f.status(), "overlays", "markers")), "markers still on")
	}

	// Rise past the starting platform and turn toward the outer tower.
	for i := 0; i < 18; i++ {
		call("forge.input", Obj{"movement": floats(0, 0, 1), "look": floats(0.85, -0.16)})
	}
	f.settle(22)
	f.action("palette")
	f.focus("OBJECTS", "Scenery")
	f.shot("objects")
	f.press("choose")
	f.focus("SCENERY", "Boulder (granite, small)")
	f.shot("scenery")
	f.press("choose")
	forgeExpect(f.status()["placing"] != nil, "no placement preview")
	for i := 0; i < 8; i++ {
		call("forge.input", Obj{"look": floats(0, -0.93)})
	}
	for i := 0; i < 8; i++ {
		call("forge.input", Obj{"rotating": true, "movement": floats(0, 1, 0)})
	}
	for i := 0; i < 10; i++ {
		call("forge.input", Obj{"movement": floats(0, 0, -1)})
	}
	f.settle(22)
	f.action("accept")
	state = f.status()
	forgeExpect(num(get(state, "budget", "used")) == 1 && truthy(state["dirty"]), "placement failed")
	f.shot("placed")
	for _, step := range []struct {
		command string
		count   float64
	}{{"undo", 0}, {"redo", 1}} {
		f.action(step.command)
		forgeExpect(num(get(f.status(), "budget", "used")) == step.count, step.command)
	}

	f.action("settings")
	f.focus("TOOL SETTINGS", "Rotation snap")
	f.press("choose")
	view := f.focus("ROTATION SNAP", "45 degrees")
	forgeExpect(get(view, "rows", intv(view["current"])-intv(view["start"]), "label") == "15 degrees", view)
	f.shot("rotation")
	f.press("choose")
	f.panel("TOOL SETTINGS")
	f.press("back")
	forgeExpect(num(f.status()["rotation_snap"]) == 45, "rotation snap")

	f.action("properties")
	title := str(get(call("ui.audit", Obj{}), "forge_panel", "title"))
	forgeExpect(strings.Contains(title, "BOULDER"), title)
	f.focus(title, "Edit")
	f.shot("actions")
	f.press("choose")
	f.focus(title, "Z")
	f.shot("coordinates")
	f.press("back")
	if truthy(f.status()["ui_up"]) {
		f.panel(title)
		f.press("back")
	}

	f.action("toggle")
	f.settle(90)
	forgeExpect(!truthy(f.status()["monitor"]), "player mode")
	f.action("toggle")
	state = f.status()
	forgeExpect(truthy(state["monitor"]) && num(get(state, "budget", "used")) == 1, "return to editing")
	f.action("menu")
	view = f.panel("FORGE")
	if view["tab"] == "Options" {
		f.press("right")
	}
	view = f.focus("FORGE", "Save")
	forgeExpect(view["tab"] == "Map variants", view)
	f.shot("variants")
	f.press("back")
	state = f.status()
	forgeExpect(!truthy(state["ui_up"]) && truthy(state["dirty"]), "return to unsaved map")
}

func runForgeScreenshots(args []string) int {
	dest := ""
	if len(args) > 0 {
		dest = args[0]
	} else {
		root := os.Getenv("H2_SCRIPTS_DIR")
		if root == "" {
			root = "scripts"
		}
		dest = filepath.Join(filepath.Dir(root), "docs/images/forge")
	}
	socket := os.Getenv("H2_AGENT")
	if socket == "" {
		fmt.Fprintln(os.Stderr, "H2_AGENT is not set")
		return 1
	}
	call := agentCaller("", socket, 70, nil)
	if err := try(func() { forgeMain(call, dest) }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	return 0
}
