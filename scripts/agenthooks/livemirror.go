package main

// Compare two runs from the same local gameplay snapshot, with one input log.
//
//	scripts/agent-hook live-mirror --game SOCKET --editor SOCKET \
//	    --snapshot NAME --replay NAME [--ticks N]
//
// Use a disposable offline game and a windowed editor. Keep the physical pads
// idle. The game must support snapshots, input.replay, sim.hashes and live.*.
// The replay must cover --ticks ticks starting one tick after the snapshot.
// Both endpoints are agent sockets. The game endpoint may also be tcp://host:port.
// Prints aggregate measurements only. The game resumes after the second pass.

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"math"
	"reflect"
	"sort"
	"strings"
	"time"
)

func require(ok bool, msg string) error {
	if !ok {
		return errors.New(msg)
	}
	return nil
}

func waitFor(read func() (map[string]any, error), ready func(map[string]any) bool, what string) (map[string]any, error) {
	deadline := time.Now().Add(15 * time.Second)
	for {
		r, err := read()
		if err != nil {
			return nil, err
		}
		if ready(r) {
			return r, nil
		}
		if !time.Now().Before(deadline) {
			return nil, fmt.Errorf("timed out waiting for %s", what)
		}
		time.Sleep(30 * time.Millisecond)
	}
}

func loadPaused(game Call, snapshot string) (int64, error) {
	loaded, err := game("state.load", map[string]any{"name": snapshot})
	if err != nil {
		return 0, err
	}
	if err := require(truthy(at(loaded, "hash", "checked")) && truthy(at(loaded, "hash", "equal")), "snapshot RAM hash mismatch"); err != nil {
		return 0, err
	}
	// state.load completes between slices. Wait until the game has actually
	// returned to the tick observer, even when both passes start at the same tick.
	status, err := waitFor(func() (map[string]any, error) {
		s, err := game("session.status", nil)
		return obj(s["at"]), err
	}, func(a map[string]any) bool {
		return truthy(a["paused"]) && num(a["ticks"]) > num(at(loaded, "at", "ticks"))
	}, "the first held tick after the snapshot")
	if err != nil {
		return 0, err
	}
	if err := require(str(status["phase"]) == "gameplay" && integer(status["tick"]) == integer(loaded["tick"])+1,
		"snapshot did not restore to the expected gameplay tick"); err != nil {
		return 0, err
	}
	return integer(status["tick"]), nil
}

func replay(game Call, name string, start int64, ticks int) (rows []any, reads int64, elapsed float64, err error) {
	if _, err = game("input.replay", map[string]any{"name": name}); err != nil {
		return
	}
	began := time.Now()
	last, stepErr := game("session.step", map[string]any{"ticks": ticks})
	elapsed = time.Since(began).Seconds()
	counts, stopErr := game("input.stop", nil)
	if stepErr != nil {
		err = stepErr
		return
	}
	if stopErr != nil {
		err = stopErr
		return
	}
	l := obj(last["at"])
	if err = require(truthy(l["paused"]) && integer(l["tick"]) == start+int64(ticks), "step missed the requested tick"); err != nil {
		return
	}
	if err = require(num(counts["matched"]) == num(counts["replayed"]) && num(counts["replayed"]) > 0 && num(counts["past_end"]) == 0,
		"input replay ran out, read no inputs, or saw different controller handles"); err != nil {
		return
	}
	hashes, herr := game("sim.hashes", map[string]any{"from_tick": start + 1, "max": ticks})
	if herr != nil {
		err = herr
		return
	}
	rows, _ = hashes["rows"].([]any)
	ok := len(rows) == ticks
	for i := 0; ok && i < ticks; i++ {
		ok = integer(obj(rows[i])["tick"]) == start+1+int64(i)
	}
	if err = require(ok, "sim.hashes did not cover every requested tick"); err != nil {
		return
	}
	return rows, integer(counts["replayed"]), elapsed, nil
}

type objView struct {
	Common       []any
	Def, Pos     any
	Body, Shield any
	Flags        string
}

func compareObjects(game, editor Call, tick int64) (int, error) {
	if _, err := waitFor(func() (map[string]any, error) { return editor("mirror.status", nil) },
		func(v map[string]any) bool { return integer(at(v, "store", "tick")) == tick },
		fmt.Sprintf("the editor to apply tick %d", tick)); err != nil {
		return 0, err
	}
	mir, err := editor("mirror.objects", map[string]any{"at_tick": tick, "limit": 2048})
	if err != nil {
		return 0, err
	}
	sim, err := game("sim.objects", map[string]any{"max": 2048})
	if err != nil {
		return 0, err
	}
	if err := require(integer(at(sim, "at", "tick")) == integer(mir["tick"]) && integer(mir["tick"]) == tick && truthy(at(sim, "at", "paused")),
		"object results have different stamps"); err != nil {
		return 0, err
	}
	if err := require(!truthy(sim["truncated"]) && !truthy(mir["truncated"]), "incomplete object list"); err != nil {
		return 0, err
	}
	flagNames := []string{"active", "awake", "post", "new", "deleting", "defer", "attach", "child"}
	common := []string{"kind", "parent", "forward", "up", "scale", "velocity"}
	pick := func(o map[string]any) []any {
		v := make([]any, len(common))
		for i, k := range common {
			v[i] = o[k]
		}
		return v
	}
	simObjs, _ := sim["objects"].([]any)
	mirObjs, _ := mir["objects"].([]any)
	expected, actual := map[string]objView{}, map[string]objView{}
	for _, x := range simObjs {
		o := obj(x)
		var names []any
		names, _ = o["flags"].([]any)
		var fl []string
		for _, n := range names {
			fl = append(fl, str(n))
		}
		sort.Strings(fl)
		expected[fmt.Sprint(o["id"])] = objView{pick(o), o["definition"], o["position"],
			at(o, "vitality", "body"), at(o, "vitality", "shield"), strings.Join(fl, ",")}
	}
	for _, x := range mirObjs {
		o := obj(x)
		bits := int64(num(o["flags"]))
		var fl []string
		for i, n := range flagNames {
			if bits&(1<<i) != 0 {
				fl = append(fl, n)
			}
		}
		sort.Strings(fl)
		actual[fmt.Sprint(o["id"])] = objView{pick(o), o["tag"], o["pos"], o["body"], o["shield"], strings.Join(fl, ",")}
	}
	if err := require(len(expected) > 0 && len(actual) == len(mirObjs) && len(expected) == len(simObjs),
		"empty pool or repeated salted object handle"); err != nil {
		return 0, err
	}
	ok := len(expected) == len(actual)
	for k := range expected {
		if _, in := actual[k]; !in {
			ok = false
		}
	}
	if err := require(ok, fmt.Sprintf("object handle sets differ at tick %d", tick)); err != nil {
		return 0, err
	}
	for h, e := range expected {
		if !reflect.DeepEqual(e, actual[h]) {
			return 0, fmt.Errorf("object %s differs at tick %d", h, tick)
		}
	}
	return len(actual), nil
}

type cleanups []func()

func (c *cleanups) add(f func()) { *c = append(*c, f) }
func (c cleanups) run() {
	for i := len(c) - 1; i >= 0; i-- {
		c[i]()
	}
}

type mirrorArgs struct {
	game, editor, snapshot, replay string
	ticks                          int
}

func accounted(s map[string]any) float64 {
	return num(s["frames"]) + num(s["dropped"]) + num(s["skipped"])
}

func firstStream(status map[string]any) map[string]any {
	s, _ := status["streams"].([]any)
	if len(s) == 0 {
		return nil
	}
	return obj(s[0])
}

func streamCount(status map[string]any) int {
	s, _ := status["streams"].([]any)
	return len(s)
}

func checkMirror(game, editor Call, a mirrorArgs) error {
	pair, err := editor("game.status", nil)
	if err != nil {
		return err
	}
	original := ""
	if str(pair["state"]) == "connected" {
		original = str(pair["socket"])
	}
	if err := require(str(pair["state"]) == "off" || original == a.game,
		"use an idle editor window or one paired to the game under test"); err != nil {
		return err
	}
	in, err := game("input.state", nil)
	if err != nil {
		return err
	}
	if err := require(str(in["mode"]) == "live", "an input recording or replay is active"); err != nil {
		return err
	}
	if _, err := game("session.claim", nil); err != nil {
		return err
	}
	var cleanup cleanups
	defer cleanup.run()
	cleanup.add(func() { game("session.release", nil) })
	if _, err := game("session.pause", map[string]any{"max_ms": 600000}); err != nil {
		return err
	}
	if original != "" {
		cleanup.add(func() { editor("game.connect", map[string]any{"socket": original}) })
		if _, err := editor("game.disconnect", nil); err != nil {
			return err
		}
		if _, err := waitFor(func() (map[string]any, error) { return editor("game.status", nil) },
			func(p map[string]any) bool { return str(p["state"]) == "off" }, "unpair"); err != nil {
			return err
		}
	}
	liveStatus := func() (map[string]any, error) { return game("live.status", nil) }
	if _, err := waitFor(liveStatus, func(s map[string]any) bool { return streamCount(s) == 0 }, "zero subscribers"); err != nil {
		return err
	}
	start, err := loadPaused(game, a.snapshot)
	if err != nil {
		return err
	}
	off, reads, _, err := replay(game, a.replay, start, a.ticks)
	if err != nil {
		return err
	}
	st, err := liveStatus()
	if err != nil {
		return err
	}
	if err := require(streamCount(st) == 0, "subscriber appeared during the baseline"); err != nil {
		return err
	}

	again, err := loadPaused(game, a.snapshot)
	if err != nil {
		return err
	}
	if err := require(again == start, "snapshot start tick changed"); err != nil {
		return err
	}
	if _, err := editor("game.connect", map[string]any{"socket": a.game}); err != nil {
		return err
	}
	cleanup.add(func() { editor("game.disconnect", nil) })
	status, err := waitFor(liveStatus, func(s map[string]any) bool { return streamCount(s) == 1 }, "the editor subscription")
	if err != nil {
		return err
	}
	streamID := firstStream(status)["stream"]
	// Subscription takes an initial key even when the game is paused. Wait
	// for it so its bytes are outside the replay measurement.
	if _, err := compareObjects(game, editor, start); err != nil {
		return err
	}
	ms, err := editor("mirror.status", nil)
	if err != nil {
		return err
	}
	meta := obj(ms["stream"])
	tickRate := num(meta["tick_rate"])
	if err := require(reflect.DeepEqual(meta["stream"], streamID) && tickRate > 0, "invalid stream tick rate"); err != nil {
		return err
	}
	st, err = liveStatus()
	if err != nil {
		return err
	}
	before := firstStream(st)
	if err := require(before != nil && reflect.DeepEqual(before["stream"], streamID) && num(before["frames"]) >= 1, "missing initial key"); err != nil {
		return err
	}
	layers := map[string]bool{}
	ls, _ := before["layers"].([]any)
	for _, l := range ls {
		layers[str(l)] = true
	}
	if err := require(len(layers) == 2 && layers["objects"] && layers["players"] && num(before["every"]) == 1,
		"expected both mirror layers at every tick"); err != nil {
		return err
	}
	on, onReads, elapsed, err := replay(game, a.replay, start, a.ticks)
	if err != nil {
		return err
	}
	if err := require(reads == onReads, "replay read counts differ"); err != nil {
		return err
	}
	for i := range off {
		if !reflect.DeepEqual(off[i], on[i]) {
			return fmt.Errorf("sim.hashes differs at tick %d", integer(obj(off[i])["tick"]))
		}
	}
	end := start + int64(a.ticks)

	// A step can finish before its encoder/writer. Each subscribed tick
	// yields a completed write, a dropped frame, or a skipped capture.
	status, err = waitFor(liveStatus, func(v map[string]any) bool {
		return streamCount(v) == 1 && accounted(firstStream(v))-accounted(before) >= float64(a.ticks)
	}, "the writer to finish the replay frames")
	if err != nil {
		return err
	}
	after := firstStream(status)
	if err := require(streamCount(status) == 1 && reflect.DeepEqual(after["stream"], before["stream"]),
		"subscriber changed during measurement"); err != nil {
		return err
	}
	byteCount := num(after["bytes"]) - num(before["bytes"])
	if err := require(byteCount > 0 && num(after["frames"]) > num(before["frames"]), "stream sent no frames"); err != nil {
		return err
	}
	cost := obj(status["capture_us"])
	// Dropping the final replay frame is legal. Once the worker has drained,
	// take an isolated step for a precise second comparison.
	stepped, err := game("session.step", map[string]any{"ticks": 1})
	if err != nil {
		return err
	}
	sampled := integer(at(stepped, "at", "tick"))
	objects, err := compareObjects(game, editor, sampled)
	if err != nil {
		return err
	}
	within := num(cost["p99"]) <= num(cost["budget"])
	report := struct {
		FirstTick           int64          `json:"first_tick"`
		LastTick            int64          `json:"last_tick"`
		EqualHashRows       int            `json:"equal_hash_rows"`
		ObjectTick          int64          `json:"object_tick"`
		EqualObjects        int            `json:"equal_objects"`
		ReplayedReads       int64          `json:"replayed_reads"`
		Frames              float64        `json:"frames"`
		Bytes               float64        `json:"bytes"`
		TickRate            float64        `json:"tick_rate"`
		SimulatedSeconds    float64        `json:"simulated_seconds"`
		BytesPerSimSecond   float64        `json:"bytes_per_simulated_second"`
		StepWallSeconds     float64        `json:"step_wall_seconds"`
		BytesPerWallSecond  float64        `json:"bytes_per_wall_second"`
		Dropped             float64        `json:"dropped"`
		Skipped             float64        `json:"skipped"`
		CaptureUS           map[string]any `json:"capture_us"`
		WithinCaptureBudget bool           `json:"within_capture_budget"`
	}{start + 1, end, len(on), sampled, objects, reads,
		num(after["frames"]) - num(before["frames"]), byteCount, tickRate, float64(a.ticks) / tickRate,
		math.Round(byteCount * tickRate / float64(a.ticks)), elapsed, math.Round(byteCount / elapsed),
		num(after["dropped"]) - num(before["dropped"]), num(after["skipped"]) - num(before["skipped"]),
		cost, within}
	b, _ := json.MarshalIndent(report, "", "  ")
	fmt.Println(string(b))
	return require(within, "capture p99 exceeded its budget")
}

func runLiveMirror(args []string) error {
	fs := flag.NewFlagSet("live-mirror", flag.ContinueOnError)
	var a mirrorArgs
	fs.StringVar(&a.game, "game", "", "game agent endpoint")
	fs.StringVar(&a.editor, "editor", "", "windowed editor's Unix socket")
	fs.StringVar(&a.snapshot, "snapshot", "", "existing state.save name")
	fs.StringVar(&a.replay, "replay", "", "existing input.record name")
	fs.IntVar(&a.ticks, "ticks", 300, "replay ticks (1..1800)")
	if err := fs.Parse(args); err != nil {
		return err
	}
	if a.game == "" || a.editor == "" || a.snapshot == "" || a.replay == "" {
		return errors.New("--game, --editor, --snapshot and --replay are required")
	}
	if a.ticks < 1 || a.ticks > 1800 {
		return errors.New("--ticks must be between 1 and 1800")
	}
	g, err := dialAgent(a.game)
	if err != nil {
		return err
	}
	defer g.Close()
	e, err := dialAgent(a.editor)
	if err != nil {
		return err
	}
	defer e.Close()
	return checkMirror(g.CallStrict, e.CallStrict, a)
}
