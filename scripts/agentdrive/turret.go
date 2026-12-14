package main

import (
	"flag"
	"fmt"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"time"
)

// h1-turret-crate-check: slice 8's live check (docs/games/h1/physics.md,
// "Slices"): a Halo 1 turret running Halo 1's vehicle step on a converted
// level, with a Halo 2 crate resting on it, for 600 ticks of a headless
// `h2 serve`.
//
//	H2_DISC=halo2.iso H2_IMAGE=<image dir> H2_DATA=<data root> \
//	    scripts/agent-drive h1-turret-crate-check [--level a50] [--ticks 600]
//
// Needs h2, a built image and `h2 import halo1` (the level in the store).
// The serve runs with `game.sandbox=native`, so the level's own movement
// model (`halo1`) is the match's.
//
// Steps, all through the agent API:
//
//  1. `session.wait` for gameplay; `edit.tags` finds the turret `vehi` (name
//     containing `--turret`) and a Halo 2 `bloc` (the first one whose name is
//     not under `halo1\`, or `--crate`).
//  2. `sim.spawn` the turret `--drop` units above `--pos` (default: player
//     0's position plus 4 units along its forward) and let it settle for
//     `--settle` ticks; then the crate 1.5 units above the turret.
//  3. Every `--every` ticks for `--ticks` ticks, `world.object` of both.
//
// Verdict (exit 0 on pass, 1 on fail), each line printed:
//
//   - both objects stay in the world, every position finite;
//   - the turret's last half of the run moves less than `--still` per axis,
//     and it stays within `--drift` of where it settled;
//   - the crate's last half moves less than `--still` per axis, it ends above
//     the turret's origin and within `--drift` of it horizontally (it rests on
//     the turret, not beside it);
//   - the serve log names Halo 1's step as running (the tail's
//     animation gap, logged once by `StepHost::note_gap`) and never the
//     structure gap (`NO_STRUCTURE`: "lends no structure") nor a panic.
//
// A material the Halo 1 type table cannot name logs "a structure material
// with no Halo 1 type" once: printed as a warning, not a failure.
//
// Writes the serve log and a JSON of every sample to a temporary
// directory it prints. Lanes do not run it.

const (
	turretRan         = "vehicle animation update (0x41b40) is not ported"
	turretNoStructure = "lends no structure"
	turretUntyped     = "a structure material with no Halo 1 type"
)

type turretArgs struct {
	level, turret, crate, pos string
	drop                      float64
	settle, ticks, every      int
	still, drift              float64
}

func runH1TurretCrateCheck(argv []string) int {
	fs := flag.NewFlagSet("h1-turret-crate-check", flag.ContinueOnError)
	var a turretArgs
	level := os.Getenv("H2_LEVEL")
	if level == "" {
		level = "a50"
	}
	fs.StringVar(&a.level, "level", level, "the converted level")
	fs.StringVar(&a.turret, "turret", "c gun turret", "a substring of the turret vehi tag's name")
	fs.StringVar(&a.crate, "crate", "", "the bloc tag's name (default: the first Halo 2 bloc)")
	fs.StringVar(&a.pos, "pos", "", "x,y,z of the turret's spawn (default: ahead of player 0)")
	fs.Float64Var(&a.drop, "drop", 0.5, "units above --pos")
	fs.IntVar(&a.settle, "settle", 90, "ticks to settle the turret")
	fs.IntVar(&a.ticks, "ticks", 600, "ticks to sample")
	fs.IntVar(&a.every, "every", 30, "ticks between samples")
	fs.Float64Var(&a.still, "still", 0.02, "the most an object may move per axis over the last half")
	fs.Float64Var(&a.drift, "drift", 0.5, "the most an object may drift from where it settled")
	if err := fs.Parse(argv); err != nil {
		return 2
	}
	for _, v := range []string{"H2_DISC", "H2_IMAGE", "H2_DATA"} {
		if os.Getenv(v) == "" {
			fmt.Fprintf(os.Stderr, "%s is not set (see the command's header)\n", v)
			return 1
		}
	}
	h2 := h2Binary("")
	work, err := os.MkdirTemp("", "h1-turret-crate.")
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	fmt.Println("logs: " + work)
	settings := filepath.Join(work, "settings")
	if err := os.MkdirAll(settings, 0o755); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	socket := filepath.Join(work, "game.sock")
	logPath := filepath.Join(work, "serve.log")
	tier := os.Getenv("H2_TIER")
	if tier == "" {
		tier = "clang"
	}
	env := []string{}
	for _, kv := range os.Environ() {
		if strings.HasPrefix(kv, "H2_SIM=") || strings.HasPrefix(kv, "H2_BOTS=") ||
			strings.HasPrefix(kv, "H2_LEVEL=") || strings.HasPrefix(kv, "H2_TIER=") {
			continue
		}
		env = append(env, kv)
	}
	env = append(env, "H2_LEVEL="+a.level, "H2_TIER="+tier)
	logFile, err := os.Create(logPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	serve := exec.Command(h2, "serve", os.Getenv("H2_DISC"), "--out", os.Getenv("H2_IMAGE"), "--data", os.Getenv("H2_DATA"),
		"--settings", settings, "--no-halo1", "--no-mappack", "--set", "game.sandbox=native", "--socket", socket)
	serve.Stdout, serve.Stderr, serve.Env = logFile, logFile, env
	if err := serve.Start(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		return 1
	}
	exited := make(chan struct{})
	go func() { _ = serve.Wait(); close(exited) }()
	ok := false
	runErr := try(func() { ok = turretRun(h2, socket, exited, logPath, work, a) })
	if runErr != nil {
		fmt.Fprintln(os.Stderr, runErr)
	}
	select {
	case <-exited:
	default:
		_ = serve.Process.Signal(syscall.SIGTERM)
		select {
		case <-exited:
		case <-time.After(20 * time.Second):
			_ = serve.Process.Kill()
			<-exited
		}
	}
	logFile.Close()
	if ok {
		fmt.Println("PASS")
		_ = os.RemoveAll(settings)
		return 0
	}
	fmt.Println("FAIL")
	return 1
}

func turretRun(h2, socket string, exited chan struct{}, logPath, work string, a turretArgs) bool {
	deadline := time.Now().Add(300 * time.Second)
	for {
		if _, err := os.Stat(socket); err == nil {
			break
		}
		select {
		case <-exited:
			fmt.Printf("the serve did not open its socket (log: %s)\n", logPath)
			return false
		default:
		}
		if time.Now().After(deadline) {
			fmt.Printf("the serve did not open its socket (log: %s)\n", logPath)
			return false
		}
		sleepMs(200)
	}
	call := agentCaller(h2, socket, 600, nil)
	call("session.wait", Obj{"until": Obj{"phase": "gameplay", "map_ticks": 30}, "timeout_ms": 300000})

	turretTag := turretFindTag(call, "vehi", func(n string) bool { return strings.Contains(n, a.turret) })
	crateWant := func(n string) bool { return !strings.HasPrefix(n, `halo1\`) }
	if a.crate != "" {
		crateWant = func(n string) bool { return n == a.crate }
	}
	crateTag := turretFindTag(call, "bloc", crateWant)
	if turretTag == "" || crateTag == "" {
		fmt.Printf("no tag: turret %q, crate %q (edit.tags on %s)\n", turretTag, crateTag, a.level)
		return false
	}
	fmt.Printf("turret: %s\ncrate: %s\n", turretTag, crateTag)

	var base []float64
	if a.pos != "" {
		for _, s := range strings.Split(a.pos, ",") {
			v, err := strconv.ParseFloat(strings.TrimSpace(s), 64)
			if err != nil {
				fail("bad --pos %q", a.pos)
			}
			base = append(base, v)
		}
		if len(base) != 3 {
			fail("--pos needs x,y,z")
		}
	} else {
		p := get(call("world.object", Obj{"id": "player.0"}), "object")
		pos, ok := opt(p, "pos").(Arr)
		if !ok || len(pos) < 3 {
			fmt.Println("player 0 has no position: pass --pos")
			return false
		}
		fwd := []float64{1, 0, 0}
		if f, ok := opt(p, "forward").(Arr); ok && len(f) >= 3 {
			fwd = vec(f)
		}
		pv := vec(pos)
		base = []float64{pv[0] + 4*fwd[0], pv[1] + 4*fwd[1], pv[2] + 4*fwd[2]}
	}
	spawn := call("sim.spawn", Obj{"tag": "vehi:" + turretTag, "pos": floats(base[0], base[1], base[2]+a.drop)})
	turret := "0x" + strings.TrimPrefix(str(spawn["object"]), "0x")
	start := turretNow(call, turret)
	call("session.wait", Obj{"until": Obj{"map_ticks": start + a.settle}, "timeout_ms": 120000})
	settled := vec(get(call("world.object", Obj{"id": turret}), "object", "pos"))
	spawn = call("sim.spawn", Obj{"tag": "bloc:" + crateTag, "pos": floats(settled[0], settled[1], settled[2]+1.5)})
	crate := "0x" + strings.TrimPrefix(str(spawn["object"]), "0x")

	var samples []Obj
	first := turretNow(call, turret)
	for t := 0; t <= a.ticks; t += a.every {
		if t != 0 {
			call("session.wait", Obj{"until": Obj{"map_ticks": first + t}, "timeout_ms": 120000})
		}
		row := Obj{"tick": t}
		for _, it := range [][2]string{{"turret", turret}, {"crate", crate}} {
			var o Obj
			if err := try(func() { o = asObj(get(call("world.object", Obj{"id": it[1]}), "object")) }); err != nil {
				row[it[0]] = Obj{"error": err.Error()}
				continue
			}
			row[it[0]] = Obj{"pos": opt(o, "pos"), "velocity": opt(o, "velocity")}
		}
		samples = append(samples, row)
	}
	asamples := make(Arr, len(samples))
	for i, s := range samples {
		asamples[i] = s
	}
	writeJSON(filepath.Join(work, "samples.json"),
		Obj{"turret": turret, "crate": crate, "settled": floats(settled...), "samples": asamples}, true)
	logText, _ := os.ReadFile(logPath)
	return turretVerdict(samples, settled, string(logText), a.still, a.drift)
}

// turretFindTag is the first tag of a group whose name passes want ("" when
// none). edit.tags answers a list or {"tags": [...]}.
func turretFindTag(call Call, group string, want func(string) bool) string {
	r := call("edit.tags", Obj{"group": group, "limit": 4096})
	tags, ok := r["_"].(Arr)
	if !ok {
		tags, _ = r["tags"].(Arr)
	}
	for _, t := range tags {
		if name := strOr(opt(t, "name")); want(name) {
			return name
		}
	}
	return ""
}

// turretNow is the map tick, from the stamp of a read of an object.
func turretNow(call Call, oid string) int {
	return intv(get(call("world.object", Obj{"id": oid}), "at", "map_ticks"))
}

// turretVerdict prints one line per check and returns whether all passed.
func turretVerdict(samples []Obj, settled []float64, logText string, still, drift float64) bool {
	ok := true
	check := func(cond bool, what string) {
		if cond {
			fmt.Println("ok    " + what)
		} else {
			fmt.Println("FAIL  " + what)
		}
		ok = ok && cond
	}
	for _, row := range samples {
		for _, name := range []string{"turret", "crate"} {
			pos, isList := opt(row, name, "pos").(Arr)
			if !isList || len(pos) == 0 || !allFinite(vec(pos)) {
				check(false, fmt.Sprintf("%s at tick %v: %s", name, row["tick"], repr(row[name])))
				return false
			}
		}
	}
	half := samples[len(samples)/2:]
	pos := func(row Obj, name string) []float64 { return vec(get(row, name, "pos")) }
	spread := func(name string) float64 {
		worst := 0.0
		for k := 0; k < 3; k++ {
			lo, hi := math.Inf(1), math.Inf(-1)
			for _, r := range half {
				v := pos(r, name)[k]
				lo, hi = math.Min(lo, v), math.Max(hi, v)
			}
			worst = math.Max(worst, hi-lo)
		}
		return worst
	}
	flat := func(p, q []float64) float64 { return math.Hypot(p[0]-q[0], p[1]-q[1]) }

	lastT, lastC := pos(samples[len(samples)-1], "turret"), pos(samples[len(samples)-1], "crate")
	check(spread("turret") < still, fmt.Sprintf("the turret rests: %.4f over the last half", spread("turret")))
	check(flat(lastT, settled) < drift && math.Abs(lastT[2]-settled[2]) < drift,
		fmt.Sprintf("the turret stays where it settled: %.3f across, %+.3f up", flat(lastT, settled), lastT[2]-settled[2]))
	check(spread("crate") < still, fmt.Sprintf("the crate rests: %.4f over the last half", spread("crate")))
	check(lastC[2] > lastT[2] && flat(lastC, lastT) < drift,
		fmt.Sprintf("the crate is on the turret: %+.3f up, %.3f across", lastC[2]-lastT[2], flat(lastC, lastT)))

	check(strings.Contains(logText, turretRan), "Halo 1's vehicle step ran (its tail's animation gap is logged)")
	check(!strings.Contains(logText, turretNoStructure), "no structure gap")
	check(!strings.Contains(logText, "panicked at"), "no panic")
	if strings.Contains(logText, turretUntyped) {
		fmt.Printf("warn  %s: a material name the h1-contract table lacks, or no map strings\n", turretUntyped)
	}
	return ok
}
