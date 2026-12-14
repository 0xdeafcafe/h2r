package main

import (
	"fmt"
	"os"
	"regexp"
	"strings"
)

// theater-e2e: from a signed-in, English local multiplayer lobby with Start
// Game available (h2 play, found the way `h2 agent` finds a game), start and
// end a game, open its Recent film from Game Setup, exercise both cameras
// and the transport, and close the player
// (docs/extensions/agent/agent-api-modes.md, "Theater").
//
//	h2-agentdrive theater-e2e [MAP DISPLAY NAME]
//
// The map name defaults to the film's recorded map filename. Exit 0 when the
// film was watched and saved, 1 with the failure on stderr.

// menuRow is one row of the active pane's lists in a ui.audit.
type menuRow struct {
	index int
	text  string
}

// findMenuRow looks for the first row whose text matches re in the active
// panes' lists. When none matches and the last row of a list is not the
// list's last item, more = true (scroll down to reveal the rest).
func findMenuRow(audit Obj, re *regexp.Regexp) (row *menuRow, more bool) {
	for _, p := range asArr(get(audit, "active", "panes")) {
		if !truthy(get(p, "active")) {
			continue
		}
		for _, l := range asArr(get(p, "lists")) {
			rows := asArr(get(l, "rows"))
			for _, r := range rows {
				if re.MatchString(strOr(opt(r, "text"))) {
					return &menuRow{index: intv(get(r, "index")), text: strOr(opt(r, "text"))}, false
				}
			}
			count := 0
			if c := opt(l, "item_count"); isNum(c) {
				count = intv(c)
			}
			if len(rows) > 0 {
				if last := opt(rows[len(rows)-1], "index"); last != nil && intv(last) < count-1 {
					more = true
				}
			}
		}
	}
	return nil, more
}

// menuLabels is every row text in the active panes (for the post-game
// surface check).
func menuLabels(audit Obj) []string {
	var out []string
	panes, _ := opt(audit, "active", "panes").(Arr)
	for _, p := range panes {
		for _, l := range asArr(get(p, "lists")) {
			for _, r := range asArr(get(l, "rows")) {
				out = append(out, strOr(opt(r, "text")))
			}
		}
	}
	return out
}

// theaterChoose reads the live labels and focus and presses until the row
// matching pattern is chosen. Re-audit after each delivered press.
func theaterChoose(call Call, pattern string) {
	re := regexp.MustCompile("(?i)" + pattern)
	waitFor("menu row "+pattern, 30, func() any {
		audit := call("ui.audit", nil)
		if !truthy(audit["target"]) || audit["focused_row"] == nil {
			return false
		}
		row, more := findMenuRow(audit, re)
		focus := intv(audit["focused_row"])
		if row != nil {
			if focus == row.index {
				call("ui.press", Obj{"target": audit["target"], "action": "choose", "row": row.index})
				return true
			}
			action := "up"
			if focus < row.index {
				action = "down"
			}
			call("ui.press", Obj{"target": audit["target"], "action": action})
			return false
		}
		if more {
			call("ui.press", Obj{"target": audit["target"], "action": "down"})
		}
		return false
	})
}

// mapFileStem is the map's recorded filename without directory or .map.
func mapFileStem(path string) string {
	path = strings.ReplaceAll(path, "\\", "/")
	path = path[strings.LastIndex(path, "/")+1:]
	return strings.TrimSuffix(path, ".map")
}

func theaterE2E(call Call, mapName string) {
	before := map[any]bool{}
	for _, row := range asArr(call("theater.list", nil)["_"]) {
		before[get(row, "id")] = true
	}
	if !truthy(call("theater.status", nil)["default_recording"]) {
		fail("The selected session needs default film recording")
	}
	theaterChoose(call, `^Start Game$`)
	call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map_ticks": 2100}, "timeout_ms": 180000})
	call("input.pad", Obj{"steps": Arr{Obj{"buttons": Arr{"start"}, "ms": 100, "reads": 2}}})
	theaterChoose(call, `^End Game$`)
	// Retail asks the leader to confirm on a separate surface.
	theaterChoose(call, `^(Yes|End Game)$`)

	film := waitFor("the local game's film", 120, func() any {
		status := call("theater.status", nil)
		if truthy(status["failure"]) {
			fail("%v", status["failure"])
		}
		for _, row := range asArr(call("theater.list", nil)["_"]) {
			if !before[get(row, "id")] {
				return row
			}
		}
		return nil
	})
	fmt.Println(repr(film))
	// Close the carnage report when it is in front of the post-game lobby.
	audit := asObj(waitFor("post-game menu", 120, func() any {
		a := call("ui.audit", nil)
		if truthy(a["active"]) && truthy(a["target"]) {
			return a
		}
		return nil
	}))
	found := false
	for _, label := range menuLabels(audit) {
		if l := strings.ToLower(label); l == "game setup" || l == "theater" {
			found = true
		}
	}
	if !found {
		call("input.pad", Obj{"steps": Arr{Obj{"buttons": Arr{"b"}, "ms": 100, "reads": 2}}})
	}
	theaterChoose(call, `^Game Setup$`)
	theaterChoose(call, `^Theater$`)
	// The newest matching map is the first result in Recent.
	name := mapFileStem(str(get(film, "map")))
	if mapName != "" {
		name = mapName
	}
	theaterChoose(call, regexp.QuoteMeta(name))
	theaterChoose(call, `^Watch$`)

	filmID := get(film, "id")
	// The child socket is opening or closing: a failed call reads as {}.
	playerState := func() Obj {
		var s Obj
		if err := try(func() { s = call("theater.state", nil) }); err != nil {
			return Obj{}
		}
		return s
	}
	playing := func() any {
		s := playerState()
		if s["id"] == filmID && !truthy(s["seeking"]) {
			return s
		}
		return false
	}

	waitFor("Watch to start the selected film", 120, playing)
	held := intv(call("theater.pause", nil)["tick"])
	for _, mode := range []string{"free", "follow"} {
		params := Obj{"mode": mode}
		if mode == "follow" {
			params["seat"] = 0
		}
		call("theater.camera", params)
		waitFor(mode+" camera", 120, func() any { return playerState()["camera"] == mode })
	}
	call("theater.step", Obj{"ticks": 1})
	waitFor("one paused step", 120, func() any { return intv(call("theater.state", nil)["tick"]) == held+1 })
	call("theater.seek", Obj{"tick": held})
	waitFor("scrub back to the held tick", 120, func() any {
		s, _ := playing().(Obj)
		return s != nil && intv(s["tick"]) == held && truthy(s["paused"])
	})
	call("theater.exit", nil)
	waitFor("return to the library", 120, func() any { return playerState()["active"] == false })
	theaterChoose(call, `^Save$`)
	waitFor("Saved pin in the original game", 120, func() any {
		for _, row := range asArr(call("theater.list", nil)["_"]) {
			if get(row, "id") == filmID && truthy(opt(row, "saved")) {
				return true
			}
		}
		return false
	})
	fmt.Println("Returned to the film detail page and saved", filmID)
}

func runTheaterE2E(args []string) int {
	mapName := ""
	if len(args) > 0 {
		mapName = args[0]
	}
	call := agentCaller("", "", 185, nil)
	if err := try(func() { theaterE2E(call, mapName) }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	return 0
}
