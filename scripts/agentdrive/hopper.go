package main

import (
	"flag"
	"fmt"
	"os"
	"strings"
	"time"
)

// repro-mm-hopper: start signed in at the Xbox Live menu on a local Live
// server's default lineup, queue for Clanker Doubles and wait for gameplay
// with phantoms (docs/live/live-hle/live-matchmaking-hoppers.md).
//
//	scripts/agent-drive repro-mm-hopper [--socket SOCKET]
//
// Prints one JSON line on success. On failure prints the error, then the
// last ui.audit and live.matchmaking.trace to stderr, and exits 1.

type hopperRow struct {
	index int
	texts []string
}

// hopperRows lists the active panes' rows: each row's enabled label texts,
// else its own text.
func hopperRows(audit Obj) []hopperRow {
	var out []hopperRow
	active, _ := opt(audit, "active", "panes").(Arr)
	for _, pane := range active {
		if !truthy(opt(pane, "active")) {
			continue
		}
		for _, l := range asArr(get(pane, "lists")) {
			for _, row := range asArr(get(l, "rows")) {
				var texts []string
				if labels, ok := opt(row, "labels").(Arr); ok {
					for _, lab := range labels {
						if truthy(opt(lab, "enabled")) && truthy(opt(lab, "text")) {
							texts = append(texts, str(get(lab, "text")))
						}
					}
				}
				if len(texts) == 0 {
					texts = []string{strOr(opt(row, "text"))}
				}
				out = append(out, hopperRow{index: intv(get(row, "index")), texts: texts})
			}
		}
	}
	return out
}

// hopperWanted is the index of the first row with a label equal to label,
// ignoring case and surrounding space.
func hopperWanted(rows []hopperRow, label string) (int, bool) {
	for _, r := range rows {
		for _, t := range r.texts {
			if strings.EqualFold(label, strings.TrimSpace(t)) {
				return r.index, true
			}
		}
	}
	return 0, false
}

// hopperScan folds new matchmaking transitions (sequence above baseline)
// into the flags: a search lifecycle (6) and a phantom peer on hopper 10.
func hopperScan(trace Arr, baseline float64, search, phantom bool) (bool, bool) {
	for _, row := range trace {
		if num(get(row, "sequence")) <= baseline {
			continue
		}
		state := get(row, "state")
		for _, key := range []string{"squad", "target"} {
			session, _ := opt(state, key).(Obj)
			if session == nil || !isNum(session["hopper"]) || num(session["hopper"]) != 10 {
				continue
			}
			if num(get(state, "lifecycle")) == 6 {
				search = true
			}
			peers, _ := session["peers"].(Arr)
			for _, p := range peers {
				if truthy(opt(p, "phantom")) {
					phantom = true
				}
			}
		}
	}
	return search, phantom
}

func hopperRun(call Call) {
	ticks := func(n int) { call("session.wait", Obj{"until": Obj{"ticks": n}, "timeout_ms": 10000}) }
	choose := func(label string) {
		deadline := time.Now().Add(20 * time.Second)
		var audit Obj
		for time.Now().Before(deadline) {
			audit = call("ui.audit", nil)
			wanted, found := hopperWanted(hopperRows(audit), label)
			if !found || audit["focused_row"] == nil || !truthy(audit["target"]) {
				ticks(4)
				continue
			}
			focus := intv(audit["focused_row"])
			action := "up"
			if wanted == focus {
				action = "choose"
			} else if wanted > focus {
				action = "down"
			}
			ack := call("ui.press", Obj{"target": audit["target"], "row": focus, "action": action})
			if !truthy(ack["delivered"]) {
				fail("Undelivered %s on %s", action, label)
			}
			ticks(4)
			if action == "choose" {
				return
			}
		}
		fail("Could not choose %s: %s", label, repr(audit))
	}

	baseline := 0.0
	for _, r := range asArr(call("live.matchmaking.trace", nil)["transitions"]) {
		if s := num(get(r, "sequence")); s > baseline {
			baseline = s
		}
	}
	choose("Clankermatch")
	choose("Clanker Doubles")
	deadline := time.Now().Add(240 * time.Second)
	sawSearch, sawPhantom, started := false, false, false
	for time.Now().Before(deadline) {
		trace := asArr(call("live.matchmaking.trace", nil)["transitions"])
		sawSearch, sawPhantom = hopperScan(trace, baseline, sawSearch, sawPhantom)
		status := get(call("session.status", nil), "at")
		if sawSearch && sawPhantom && opt(status, "phase") == "gameplay" {
			fmt.Println(repr(Obj{"playlist": "Clanker Doubles", "hopper": 10, "at": status}))
			return
		}
		if !sawSearch && !started {
			var start string
			for _, r := range hopperRows(call("ui.audit", nil)) {
				for _, t := range r.texts {
					l := strings.ToLower(strings.TrimSpace(t))
					if start == "" && (l == "start game" || l == "start matchmaking" || l == "find match") {
						start = strings.TrimSpace(t)
					}
				}
			}
			if start != "" {
				choose(start)
				started = true
			}
		}
		ticks(15)
	}
	fail("Did not reach gameplay with phantoms: search=%v, phantom=%v", sawSearch, sawPhantom)
}

func runReproMMHopper(args []string) int {
	fs := flag.NewFlagSet("repro-mm-hopper", flag.ContinueOnError)
	socket := fs.String("socket", "", "the game's agent socket (default: the one `h2 agent` finds)")
	if err := fs.Parse(args); err != nil {
		return 2
	}
	call := agentCaller("h2", *socket, 15, nil)
	if err := try(func() { hopperRun(call) }); err != nil {
		fmt.Fprintln(os.Stderr, err)
		for _, method := range []string{"ui.audit", "live.matchmaking.trace"} {
			// The diagnostics must not hide the failure: a failed call prints its error.
			if derr := try(func() { fmt.Fprintln(os.Stderr, repr(call(method, nil))) }); derr != nil {
				fmt.Fprintln(os.Stderr, derr)
			}
		}
		return 1
	}
	return 0
}
