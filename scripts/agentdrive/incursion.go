package main

import (
	"bufio"
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

// incursion-run: one whole neural Incursion run, start to extraction, with
// no player (docs/apps/studio/incursion-neural.md, "Test it").
//
//	h2-agentdrive incursion-run --seed N [--force LIST] [--h2 PATH] [--out DIR]
//	h2-agentdrive incursion-run --seed N --socket SOCK --trace FILE   (attach)
//	h2-agentdrive incursion-suite [--h2 PATH] [--out DIR]
//
// It starts `h2 play --level incursion --seed N --offline` with the Director
// companion, reads the Director's trace (incursion.jsonl), and drives the
// player over the agent socket: `input.route` on foot along each place's
// road, a teleport when the route can't (no bot nav mesh on generated
// ground), `sim.unit.enter` into a delivered Warthog with `input.pad`
// steering, then the extraction Pelican. Encounters are skipped, not
// fought: the player has the `god` cheat and walks past each crew after
// watching it move. It captures four views per place and writes
// report.json. Exit 0 when every check passes, 1 otherwise, 2 for usage.

// The suite's fixed runs: a Warthog arrival, a plain seed and the forced
// seafront-then-island route.
var incSuite = []struct {
	Seed  uint32
	Force string
}{{20, "warthog"}, {42, ""}, {7, "island,causeway"}}

const incDestinations = 4

type incOpts struct {
	seed           uint32
	force, h2, out string
	socket, trace  string
	speed          string
	drive          string
	god            bool
	record         string
	recordTicks    int
	timeout        time.Duration
}

func incParse(name string, argv []string, suite bool) (*incOpts, error) {
	o := &incOpts{}
	fs := flag.NewFlagSet(name, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	seed := fs.Int64("seed", -1, "the Director's seed")
	fs.StringVar(&o.force, "force", "", "comma-separated --incursion-force list")
	fs.StringVar(&o.h2, "h2", "", "the h2 binary (default $H2_BIN, else h2)")
	fs.StringVar(&o.out, "out", "", "report directory")
	fs.StringVar(&o.socket, "socket", "", "attach to this game's agent socket instead of starting one")
	fs.StringVar(&o.trace, "trace", "", "with --socket: the run's incursion.jsonl")
	fs.StringVar(&o.speed, "speed", "", "pass --speed to h2 play")
	fs.StringVar(&o.drive, "drive", "bot", "bot (player.bot plays the seat) or route (input.route, else teleports)")
	fs.BoolVar(&o.god, "god", false, "turn the god cheat on")
	fs.StringVar(&o.record, "record", "", "record an mp4 with game sound here (scripts/agent-hook record)")
	fs.IntVar(&o.recordTicks, "record-ticks", 1800, "with --record: ticks to record (1800 is 60 s)")
	fs.DurationVar(&o.timeout, "timeout", 45*time.Minute, "give up on a run after this long")
	if err := fs.Parse(argv); err != nil {
		return nil, err
	}
	if o.drive != "bot" && o.drive != "route" {
		return nil, fmt.Errorf("--drive %q: bot or route", o.drive)
	}
	if fs.NArg() > 0 {
		return nil, fmt.Errorf("unexpected argument %q", fs.Arg(0))
	}
	if suite {
		if *seed >= 0 || o.force != "" || o.socket != "" {
			return nil, errors.New("incursion-suite runs its own seeds; use incursion-run for one")
		}
	} else {
		if *seed < 0 || *seed > math.MaxUint32 {
			return nil, errors.New("--seed N (0 to 4294967295) is required")
		}
		o.seed = uint32(*seed)
		if (o.socket == "") != (o.trace == "") {
			return nil, errors.New("--socket and --trace go together")
		}
	}
	if o.out == "" {
		o.out = filepath.Join(os.TempDir(), fmt.Sprintf("incursion-run-%d", time.Now().Unix()))
	}
	return o, nil
}

func runIncursionRun(args []string) int {
	o, err := incParse("incursion-run", args, false)
	if err != nil {
		fmt.Fprintln(os.Stderr, "incursion-run:", err)
		return 2
	}
	if incRunOne(o) {
		return 0
	}
	return 1
}

func runIncursionSuite(args []string) int {
	o, err := incParse("incursion-suite", args, true)
	if err != nil {
		fmt.Fprintln(os.Stderr, "incursion-suite:", err)
		return 2
	}
	results := Arr{}
	pass := true
	for _, c := range incSuite {
		one := *o
		one.seed, one.force = c.Seed, c.Force
		one.out = filepath.Join(o.out, fmt.Sprintf("seed-%d", c.Seed))
		ok := incRunOne(&one)
		pass = pass && ok
		results = append(results, Obj{"seed": c.Seed, "force": c.Force, "pass": ok,
			"report": filepath.Join(one.out, "report.json")})
	}
	_ = os.MkdirAll(o.out, 0o755)
	_ = try(func() { writeJSON(filepath.Join(o.out, "suite.json"), Obj{"pass": pass, "runs": results}, true) })
	fmt.Printf("incursion-suite: %s (%s)\n", map[bool]string{true: "PASS", false: "FAIL"}[pass], o.out)
	if pass {
		return 0
	}
	return 1
}

// incTrace tails the Director's incursion.jsonl.
type incTrace struct {
	path    string
	off     int64
	partial []byte
	rows    []Obj
}

func (t *incTrace) poll() {
	f, err := os.Open(t.path)
	if err != nil {
		return
	}
	defer f.Close()
	if _, err := f.Seek(t.off, io.SeekStart); err != nil {
		return
	}
	data, _ := io.ReadAll(f)
	t.off += int64(len(data))
	t.partial = append(t.partial, data...)
	for {
		i := bytes.IndexByte(t.partial, '\n')
		if i < 0 {
			break
		}
		line := t.partial[:i]
		t.partial = t.partial[i+1:]
		if row := decodeAnyObj(line); row != nil {
			t.rows = append(t.rows, row)
		}
	}
}

func decodeAnyObj(line []byte) Obj {
	var v Obj
	if err := json.Unmarshal(line, &v); err != nil {
		return nil
	}
	return v
}

// kind is every row of one kind, in order.
func incRows(rows []Obj, kind string) []Obj {
	var out []Obj
	for _, r := range rows {
		if r["kind"] == kind {
			out = append(out, r)
		}
	}
	return out
}

// incGame owns a started `h2 play`.
type incGame struct {
	cmd   *exec.Cmd
	trace chan string
	done  chan struct{}
}

var incTraceLine = regexp.MustCompile(`^play: neural Incursion.*, trace (.+)$`)

func incStart(o *incOpts, socket, logPath string) (*incGame, error) {
	args := []string{"play", "--level", "incursion", "--offline", "--seed", strconv.FormatUint(uint64(o.seed), 10)}
	if o.force != "" {
		args = append(args, "--incursion-force", o.force)
	}
	if o.speed != "" {
		args = append(args, "--speed", o.speed)
	}
	// Lab jobs skip the in-game Director unless asked (play_cmd.rs).
	if os.Getenv("H2_LAB_JOB_ID") != "" {
		args = append(args, "--lab-director")
	}
	cmd := exec.Command(h2Binary(o.h2), args...)
	cmd.Env = append(os.Environ(), "H2_AGENT="+socket)
	if o.record != "" {
		// Logical audio time, so the recorder can read the mix per tick.
		cmd.Env = append(cmd.Env, "H2_AUDIO_CLOCK=logical", "H2_MIX_THREAD=0")
	}
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	log, err := os.Create(logPath)
	if err != nil {
		return nil, err
	}
	pr, pw := io.Pipe()
	cmd.Stdout, cmd.Stderr = pw, pw
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	g := &incGame{cmd: cmd, trace: make(chan string, 1), done: make(chan struct{})}
	go func() {
		s := bufio.NewScanner(pr)
		s.Buffer(make([]byte, 1<<20), 1<<22)
		for s.Scan() {
			line := s.Text()
			fmt.Fprintln(log, line)
			if m := incTraceLine.FindStringSubmatch(line); m != nil {
				select {
				case g.trace <- strings.TrimSpace(m[1]):
				default:
				}
			}
		}
		log.Close()
	}()
	go func() {
		_ = cmd.Wait()
		pw.Close()
		close(g.done)
	}()
	return g, nil
}

func (g *incGame) alive() bool {
	select {
	case <-g.done:
		return false
	default:
		return true
	}
}

// stop closes the game and its companion (the whole process group).
func (g *incGame) stop() {
	if g == nil || !g.alive() {
		return
	}
	_ = syscall.Kill(-g.cmd.Process.Pid, syscall.SIGTERM)
	select {
	case <-g.done:
	case <-time.After(15 * time.Second):
		_ = syscall.Kill(-g.cmd.Process.Pid, syscall.SIGKILL)
		<-g.done
	}
}

// incRun is one run's driver state.
type incRun struct {
	call       Call
	o          *incOpts
	game       *incGame
	trace      *incTrace
	epoch      any
	places     map[int]Obj
	deadline   time.Time
	report     Obj
	drive      Arr
	captures   map[int]int
	shots      Arr
	actors     map[int]map[string][]float64 // index -> unit -> first position
	moved      map[int]float64
	notes      Arr
	noRoute    string // set once routes stop working: the reason
	vehicle    string // the Warthog the player drives, while it does
	pause      Obj    // the seed_on_game_menu check
	findings   Arr    // what the bot did badly: stuck spots, deaths, fallbacks
	objectives map[int]any
}

func incRunOne(o *incOpts) bool {
	if err := os.MkdirAll(o.out, 0o755); err != nil {
		fmt.Fprintln(os.Stderr, "incursion-run:", err)
		return false
	}
	r := &incRun{o: o, places: map[int]Obj{}, captures: map[int]int{}, actors: map[int]map[string][]float64{},
		moved: map[int]float64{}, objectives: map[int]any{}, deadline: time.Now().Add(o.timeout)}
	r.report = Obj{"seed": o.seed, "force": o.force, "started": time.Now().UTC().Format(time.RFC3339),
		"drive_mode": o.drive, "god": o.god}
	socket, tracePath := o.socket, o.trace
	failure := try(func() {
		if socket == "" {
			socket = filepath.Join(o.out, "agent.sock")
			_ = os.Remove(socket)
			logPath := filepath.Join(o.out, "game.log")
			r.report["log"] = logPath
			g, err := incStart(o, socket, logPath)
			if err != nil {
				fail("starting h2 play: %v", err)
			}
			r.game = g
			select {
			case dir := <-g.trace:
				tracePath = filepath.Join(dir, "incursion.jsonl")
			case <-g.done:
				fail("h2 play exited before the Director started (see %s)", logPath)
			case <-time.After(20 * time.Minute):
				fail("the Director never printed its trace line (see %s)", logPath)
			}
			r.waitUntil("the agent socket", 120, func() bool { return isSocket(socket) })
		}
		r.report["trace"] = tracePath
		r.trace = &incTrace{path: tracePath}
		r.call = agentCaller(o.h2, socket, 90, nil)
		r.play()
	})
	if failure != nil {
		r.report["failure"] = failure.Error()
		r.logf("FAIL: %s", failure)
	}
	if r.trace != nil {
		r.trace.poll()
		r.report["checks"] = incEvaluate(r.trace.rows, o.seed, r.moved, r.captures)
		if r.pause == nil {
			r.pause = Obj{"name": "seed_on_game_menu", "ok": false, "detail": "not reached"}
		}
		r.report["checks"] = append(asArr(r.report["checks"]), r.pause)
		r.report["errors"] = incErrorRows(r.trace.rows)
		if s := incRows(r.trace.rows, "summary"); len(s) > 0 {
			r.report["summary"] = s[len(s)-1]["summary"]
		}
		if e := incRows(r.trace.rows, "extraction"); len(e) > 0 {
			r.report["extraction"] = e[len(e)-1]
		}
	}
	r.report["findings"], r.report["objectives"] = r.findings, r.objectives
	r.report["drive"], r.report["captures"], r.report["notes"] = r.drive, r.shots, r.notes
	pass := failure == nil
	for _, c := range asArrOr(r.report["checks"]) {
		if opt(c, "ok") != true {
			pass = false
		}
	}
	r.report["pass"] = pass
	r.report["finished"] = time.Now().UTC().Format(time.RFC3339)
	r.game.stop()
	_ = try(func() { writeJSON(filepath.Join(o.out, "report.json"), r.report, true) })
	for _, c := range asArrOr(r.report["checks"]) {
		mark := "ok  "
		if opt(c, "ok") != true {
			mark = "FAIL"
		}
		fmt.Printf("  %s %-26s %s\n", mark, strOr(opt(c, "name")), strOr(opt(c, "detail")))
	}
	fmt.Printf("incursion-run seed %d%s: %s (%s)\n", o.seed, incForceNote(o.force),
		map[bool]string{true: "PASS", false: "FAIL"}[pass], filepath.Join(o.out, "report.json"))
	return pass
}

func incForceNote(force string) string {
	if force == "" {
		return ""
	}
	return " force " + force
}

func asArrOr(x any) Arr {
	a, _ := x.(Arr)
	return a
}

func (r *incRun) logf(format string, a ...any) {
	line := fmt.Sprintf(format, a...)
	fmt.Fprintf(os.Stderr, "incursion-run %d: %s\n", r.o.seed, line)
	r.notes = append(r.notes, line)
}

// waitUntil polls check every 250 ms for up to seconds, failing when the
// game exits or the run's deadline passes first.
// window is a time limit in game seconds: a slow build (a debug h2 runs
// at a fifth of real time) gets the same game time as a fast one. Wall
// time caps it at ten times the limit, for a game that stops ticking.
type window struct {
	wall time.Time
	game float64
	ok   bool
	secs float64
}

func (r *incRun) window(secs float64) window {
	g, ok := r.gameSeconds()
	return window{wall: time.Now(), game: g, ok: ok, secs: secs}
}

func (r *incRun) over(w window) bool {
	wall := time.Since(w.wall).Seconds()
	if wall < w.secs {
		return false
	}
	if !w.ok || wall > 10*w.secs {
		return true
	}
	g, ok := r.gameSeconds()
	return !ok || g-w.game >= w.secs
}

// gameSeconds reads the game's tick count, at 30 ticks a second.
func (r *incRun) gameSeconds() (float64, bool) {
	if r.call == nil {
		return 0, false
	}
	var s Obj
	if try(func() { s = r.call("session.status", nil) }) != nil {
		return 0, false
	}
	t, ok := opt(s, "at", "ticks").(float64)
	return t / 30, ok
}

func (r *incRun) waitUntil(what string, seconds float64, check func() bool) {
	r.waitFor(what, r.window(seconds), check)
}

// waitFor waits for check until the window closes.
func (r *incRun) waitFor(what string, w window, check func() bool) {
	for {
		if r.trace != nil {
			r.trace.poll()
		}
		if check() {
			return
		}
		if r.game != nil && !r.game.alive() {
			fail("the game exited while waiting for %s", what)
		}
		if r.trace != nil {
			if end := incRows(r.trace.rows, "end"); len(end) > 0 {
				fail("the Director ended (%s: %v) while waiting for %s", strOr(end[0]["state"]), end[0]["error"], what)
			}
		}
		if r.over(w) || time.Now().After(r.deadline) {
			fail("timed out waiting for %s", what)
		}
		sleepMs(250)
	}
}

// row waits for the first row of kind that matches.
func (r *incRun) row(kind string, seconds float64, match func(Obj) bool) Obj {
	var found Obj
	r.waitUntil("a "+kind+" trace row", seconds, func() bool {
		for _, row := range incRows(r.trace.rows, kind) {
			if match == nil || match(row) {
				found = row
				return true
			}
		}
		return false
	})
	return found
}

func (r *incRun) player() Obj {
	return asObj(get(r.call("world.object", Obj{"id": "player.0"}), "object"))
}

func (r *incRun) play() {
	// Loading does not tick: wall time.
	r.waitFor("a gameplay tick", window{wall: time.Now(), secs: 900}, func() bool {
		return try(func() { r.call("session.wait", Obj{"until": Obj{"phase": "gameplay"}, "timeout_ms": 5000}) }) == nil
	})
	canyon := r.row("canyon", 600, nil)
	r.epoch = canyon["epoch"]
	r.places[0] = asObj(get(canyon, "geometry"))
	if r.o.god {
		r.call("cheat.set", Obj{"name": "god", "value": true})
	}
	r.logf("epoch %v, god cheat %v, driving by %s", r.epoch, r.o.god, r.o.drive)
	r.arrive()
	r.capture(0)
	r.pauseSeed()
	r.recordClip()
	for i := 0; i <= incDestinations; i++ {
		r.travel(i)
	}
	r.extract()
	sum := r.row("summary", 120, nil)
	r.logf("summary: %s", repr(sum["summary"]))
}

// arrive waits for the starter delivery to finish and takes the Warthog
// when one came.
func (r *incRun) arrive() {
	arrival := r.row("arrival", 300, nil)
	r.logf("arrival %s", repr(arrival["opening"]))
	r.waitUntil("the arrival to land", 180, func() bool {
		var done bool
		_ = try(func() {
			s := r.call("incursion.arrival.status", Obj{"epoch": r.epoch})
			done = truthy(s["departed"]) || truthy(s["error"]) || !truthy(s["flight"])
		})
		return done
	})
	p := r.player()
	if v := strOr(p["vehicle"]); v != "" {
		r.vehicle = v
		r.logf("arrived seated in %s", v)
		return
	}
	var hogs Arr
	_ = try(func() {
		hogs = asArr(get(r.call("world.query", Obj{"kind": "vehicle", "tag": "warthog",
			"near": Obj{"point": p["pos"], "radius": 30}}), "objects"))
	})
	if len(hogs) == 0 {
		return
	}
	id := str(get(hogs[0], "id"))
	if err := try(func() {
		r.call("sim.unit.enter", Obj{"unit": "player.0", "vehicle": id, "seat": "warthog_d"})
	}); err != nil {
		r.drive = append(r.drive, Obj{"place": 0, "how": "warthog_enter_failed", "detail": err.Error()})
		return
	}
	r.vehicle = id
	r.logf("entered Warthog %s with sim.unit.enter warthog_d", id)
}

// travel walks or drives place i: its road to the yard, the encounter,
// the rest of the road, then waits for the next destination.
func (r *incRun) travel(i int) {
	place := r.places[i]
	road := vecs(get(place, "waypoints"))
	exit := vec(get(place, "exit"))
	split := len(road)
	if i > 0 {
		yard := vec(get(place, "yard"))
		for k, p := range road {
			if p[0] > yard[0] {
				split = k
				break
			}
		}
	}
	r.move(i, road[:split])
	if i > 0 {
		r.leaveVehicle(i)
		r.encounter(i)
		r.capture(i)
	}
	r.move(i, append(road[split:], exit))
	if i < incDestinations {
		next := r.row("reveal", 180, func(row Obj) bool { return num(row["index"]) == float64(i+1) })
		r.places[i+1] = asObj(get(next, "geometry"))
		r.logf("destination %d published (%s)", i+1, repr(opt(next, "plan", "design", "environment")))
	}
}

// move goes through points in order: the Warthog when driving, else a
// route on foot, else teleports.
func (r *incRun) move(i int, points [][]float64) {
	if len(points) == 0 {
		return
	}
	if r.vehicle != "" {
		r.driveWarthog(i, points)
		return
	}
	if r.o.drive == "bot" {
		r.botRoute(i, points, true)
		return
	}
	if r.noRoute == "" {
		done, why := r.route(points)
		if done == len(points) {
			r.drive = append(r.drive, Obj{"place": i, "how": "route", "points": len(points)})
			return
		}
		r.noRoute = why
		r.logf("input.route stopped at point %d of %d on place %d: %s; teleporting from here on", done, len(points), i, why)
		points = points[done:]
	}
	r.teleport(points)
	r.drive = append(r.drive, Obj{"place": i, "how": "teleport", "points": len(points), "why": r.noRoute})
}

// route walks points with input.route and returns how many it reached.
func (r *incRun) route(points [][]float64) (int, string) {
	legs := Arr{}
	for _, p := range points {
		legs = append(legs, Obj{"move_to": floats(p...), "tolerance": 1.5, "crouch": false})
	}
	if err := try(func() {
		r.call("input.route", Obj{"legs": legs, "timeout_ticks": 60 * len(points) * 4})
	}); err != nil {
		return 0, oneLine(err.Error())
	}
	var status Obj
	r.waitUntil("the route", float64(10+8*len(points)), func() bool {
		status = r.call("input.route.status", nil)
		return status["state"] != "running"
	})
	if status["state"] == "completed" {
		return len(points), ""
	}
	done := 0
	why := strOr(status["state"])
	for _, l := range asArrOr(status["legs"]) {
		if opt(l, "ok") == true {
			done++
		} else {
			why = fmt.Sprintf("%s: %s", why, strOr(opt(l, "reason")))
			break
		}
	}
	_ = try(func() { r.call("input.route.stop", nil) })
	return done, why
}

// teleport hops the player along points at about ten units a second, so
// the Director's samples see a plausible approach.
func (r *incRun) teleport(points [][]float64) {
	for _, p := range points {
		r.call("sim.state.set", Obj{"player": "player.0", "pos": floats(p[0], p[1], p[2]+1)})
		sleepMs(400)
		r.waitUntil("a teleport hop", 5, func() bool { return true })
	}
}

// driveWarthog steers the seated Warthog through points with the pad; a
// stall of eight seconds moves the vehicle to the point instead.
func (r *incRun) driveWarthog(i int, points [][]float64) {
	pad, hops := 0, 0
	for k := 0; k < len(points); k += 3 {
		target := points[k]
		best, since := math.Inf(1), time.Now()
		for {
			r.trace.poll()
			if time.Now().After(r.deadline) {
				fail("timed out driving the Warthog")
			}
			p := r.player()
			pos := vec(p["pos"])
			d := math.Hypot(target[0]-pos[0], target[1]-pos[1])
			if d < 5 {
				pad++
				break
			}
			if d < best-2 {
				best, since = d, time.Now()
			}
			if time.Since(since) > 8*time.Second {
				r.call("world.object.set", Obj{"id": r.vehicle, "pos": floats(target[0], target[1], target[2]+1),
					"forward": floats(1, 0, 0)})
				hops++
				sleepMs(500)
				break
			}
			yaw := 0.0
			if y, ok := p["yaw"].(float64); ok {
				yaw = y
			}
			bearing := math.Atan2(target[1]-pos[1], target[0]-pos[0]) * 180 / math.Pi
			diff := math.Mod(bearing-yaw+540, 360) - 180
			turn := math.Max(-1, math.Min(1, -diff/30))
			throttle := 1.0
			if math.Abs(diff) > 60 {
				throttle = 0.4
			}
			r.call("input.pad", Obj{"steps": Arr{Obj{"left": floats(0, throttle), "right": floats(turn, 0), "ms": 150}}})
			sleepMs(150)
		}
	}
	_ = try(func() { r.call("input.release", nil) })
	how := "warthog_pad"
	if hops > 0 {
		how = "warthog_pad_and_teleport"
	}
	r.drive = append(r.drive, Obj{"place": i, "how": how, "points_reached": pad, "teleports": hops})
}

// leaveVehicle gets out before a destination's yard: captures and routes
// need the player on foot.
func (r *incRun) leaveVehicle(i int) {
	if r.vehicle == "" {
		return
	}
	_ = try(func() { r.call("sim.vehicle.unload", Obj{"vehicle": r.vehicle}) })
	r.waitUntil("the player to leave the Warthog", 15, func() bool { return strOr(r.player()["vehicle"]) == "" })
	r.logf("left the Warthog at destination %d", i)
	r.vehicle = ""
}

// encounter waits for destination i's crew and watches it move on the
// live ground, then walks on (the encounter is skipped, not cleared).
func (r *incRun) encounter(i int) {
	err := try(func() {
		r.row("crew_activated", 90, func(row Obj) bool { return num(row["index"]) == float64(i) })
	})
	if err != nil {
		r.logf("destination %d: no crew activation (%s)", i, err)
		return
	}
	place := r.places[i]
	lo, hi := num(get(place, "entry", 0))-24, num(get(place, "exit", 0))+24
	if r.actors[i] == nil {
		r.actors[i] = map[string][]float64{}
	}
	_ = try(func() {
		r.waitUntil(fmt.Sprintf("destination %d's crew to move", i), 30, func() bool {
			s := r.call("incursion.status", Obj{"epoch": r.epoch, "index": i})
			for _, a := range asArrOr(opt(s, "native", "actors")) {
				if opt(a, "alive") != true {
					continue
				}
				pos := vec(get(a, "position"))
				if pos[0] < lo || pos[0] > hi {
					continue
				}
				unit := fmt.Sprint(get(a, "unit"))
				first, seen := r.actors[i][unit]
				if !seen {
					r.actors[i][unit] = pos
					continue
				}
				if d := dist(first, pos); d > r.moved[i] {
					r.moved[i] = d
				}
			}
			return r.moved[i] >= 1.5
		})
	})
	r.logf("destination %d: crew of %d watched, largest move %.1f", i, len(r.actors[i]), r.moved[i])
	if r.o.drive == "bot" {
		r.fight(i)
	}
}

// capture takes four views from where the player stands.
func (r *incRun) capture(i int) {
	for k, yaw := range []float64{0, 90, 180, 270} {
		err := try(func() {
			if r.vehicle == "" {
				rad := yaw * math.Pi / 180
				face := Obj{"player": "player.0", "facing": floats(math.Cos(rad), math.Sin(rad), 0)}
				// Between lives there is no unit to turn: wait for the respawn.
				r.waitUntil("player.0 to respawn", 20, func() bool {
					return try(func() { r.call("sim.state.set", face) }) == nil
				})
			}
			waitTicks(r.call, 4, 10000)
			shot := r.call("render.capture", Obj{"rpc_timeout": 60})
			dst := filepath.Join(r.o.out, fmt.Sprintf("place-%d-view-%d.png", i, k))
			copyFile(str(get(shot, "path")), dst)
			r.captures[i]++
			r.shots = append(r.shots, Obj{"place": i, "yaw": yaw, "path": dst})
		})
		if err != nil {
			r.logf("capture place %d view %d: %s", i, k, err)
		}
	}
}

// extract goes to the offered pickup and boards the Pelican, or stands
// in the zone under it.
func (r *incRun) extract() {
	offer := r.row("extraction", 180, nil)
	at := vec(get(offer, "at"))
	r.logf("extraction offered (%s) at %v", strOr(offer["why"]), at)
	r.move(incDestinations, [][]float64{at})
	board := "zone"
	r.waitUntil("the extraction", 240, func() bool {
		s := r.call("incursion.extraction.status", Obj{"epoch": r.epoch})
		if truthy(s["extracted"]) {
			board = strOr(s["how"])
			return true
		}
		_ = try(func() {
			pelicans := asArr(get(r.call("world.query", Obj{"kind": "vehicle", "tag": "pelican",
				"near": Obj{"point": floats(at...), "radius": 40}}), "objects"))
			for _, p := range pelicans {
				for _, seat := range []string{"pelican_p", "pelican_e", "pelican_g", ""} {
					params := Obj{"unit": "player.0", "vehicle": str(get(p, "id"))}
					if seat != "" {
						params["seat"] = seat
					}
					if try(func() { r.call("sim.unit.enter", params) }) == nil {
						return
					}
				}
			}
		})
		// Without a seat, standing under the waiting Pelican ends the run.
		pos := vec(r.player()["pos"])
		if math.Hypot(pos[0]-at[0], pos[1]-at[1]) > 3 {
			r.call("sim.state.set", Obj{"player": "player.0", "pos": floats(at[0], at[1], at[2]+1)})
		}
		sleepMs(1500)
		return false
	})
	r.drive = append(r.drive, Obj{"place": incDestinations, "how": "extraction_" + board})
	r.logf("extracted: %s", board)
}

// incErrorRows lists the trace's error rows.
func incErrorRows(rows []Obj) Arr {
	out := Arr{}
	for _, row := range rows {
		k := strOr(row["kind"])
		if strings.HasSuffix(k, "_error") || k == "fallback" || k == "end" && row["state"] != "completed" {
			out = append(out, row)
		}
	}
	return out
}

// incEvaluate judges a run from its trace and what the driver saw.
func incEvaluate(rows []Obj, seed uint32, moved map[int]float64, captures map[int]int) Arr {
	indices := func(kind string) map[int]bool {
		out := map[int]bool{}
		for _, row := range incRows(rows, kind) {
			if isNum(row["index"]) {
				out[intv(row["index"])] = true
			}
		}
		return out
	}
	missing := func(have map[int]bool) []int {
		var out []int
		for i := 1; i <= incDestinations; i++ {
			if !have[i] {
				out = append(out, i)
			}
		}
		return out
	}
	check := func(name string, bad []int, what string) Obj {
		if len(bad) == 0 {
			return Obj{"name": name, "ok": true, "detail": "destinations 1-4"}
		}
		return Obj{"name": name, "ok": false, "detail": fmt.Sprintf("%s at destinations %v", what, bad)}
	}
	var checks Arr
	checks = append(checks, check("destinations_published", missing(indices("reveal")), "no reveal"))
	checks = append(checks, check("encounters_started", missing(indices("crew_activated")), "no crew_activated"))
	checks = append(checks, check("encounters_stopped", missing(indices("crew_retired")), "no crew_retired"))
	still := map[int]bool{}
	for i, d := range moved {
		if d >= 1.5 {
			still[i] = true
		}
	}
	checks = append(checks, check("squads_moved_on_live_ground", missing(still), "no crew member moved 1.5 units"))

	director := Obj{"name": "director_kept_running", "ok": true, "detail": "no stop, failure or exhausted fallbacks"}
	for _, row := range rows {
		msg := repr(row["error"])
		if row["kind"] == "end" && row["state"] != "completed" || strings.Contains(msg, "fallbacks all failed") {
			director = Obj{"name": "director_kept_running", "ok": false, "detail": repr(row)}
			break
		}
	}
	checks = append(checks, director)

	extraction := Obj{"name": "extraction_offered", "ok": false, "detail": "no extraction row"}
	if e := incRows(rows, "extraction"); len(e) > 0 {
		extraction = Obj{"name": "extraction_offered", "ok": true,
			"detail": fmt.Sprintf("destination %v, %s", e[0]["index"], strOr(e[0]["why"]))}
	}
	checks = append(checks, extraction)

	summary := Obj{"name": "summary_with_seed", "ok": false, "detail": "no summary row"}
	if s := incRows(rows, "summary"); len(s) > 0 {
		got := opt(s[0], "summary", "seed")
		ok := isNum(got) && uint32(num(got)) == seed
		summary = Obj{"name": "summary_with_seed", "ok": ok, "detail": fmt.Sprintf("seed %v, merit %v",
			got, opt(s[0], "summary", "merit"))}
	}
	checks = append(checks, summary)

	var short []int
	for i := 0; i <= incDestinations; i++ {
		if captures[i] < 4 {
			short = append(short, i)
		}
	}
	sort.Ints(short)
	shots := Obj{"name": "four_views_per_place", "ok": len(short) == 0, "detail": "places 0-4"}
	if len(short) > 0 {
		shots["detail"] = fmt.Sprintf("fewer than four captures at places %v", short)
	}
	return append(checks, shots)
}

// pauseSeed opens GAME MENU with start, reads the seed line the pause
// screen draws (incursion.extraction.status seed_line), captures it and
// closes the menu again.
func (r *incRun) pauseSeed() {
	line := func() any {
		return r.call("incursion.extraction.status", Obj{"epoch": r.epoch})["seed_line"]
	}
	press := func(button string) {
		r.call("input.pad", Obj{"steps": Arr{Obj{"buttons": Arr{button}, "ms": 150, "reads": 2}}})
		sleepMs(1500)
	}
	before := line()
	press("start")
	shown := line()
	shot := ""
	_ = try(func() {
		path := str(get(r.call("render.capture", Obj{"rpc_timeout": 60}), "path"))
		shot = filepath.Join(r.o.out, "game-menu.png")
		copyFile(path, shot)
	})
	press("b")
	after := line()
	if after != nil {
		press("start")
		after = line()
	}
	ok := before == nil && isNum(shown) && uint32(num(shown)) == r.o.seed && after == nil
	r.pause = Obj{"name": "seed_on_game_menu", "ok": ok,
		"detail": fmt.Sprintf("before %v, with GAME MENU %v, after %v, capture %s", before, shown, after, shot)}
	r.logf("GAME MENU seed line: %s", r.pause["detail"])
}

// finding records something the bot did badly.
func (r *incRun) finding(kind string, place int, detail Obj) {
	detail["kind"], detail["place"] = kind, place
	r.findings = append(r.findings, detail)
	r.logf("finding: %s", repr(detail))
}

// sparse keeps every fourth road point (16 wu apart) and the last.
func sparse(points [][]float64) Arr {
	out := Arr{}
	for k, p := range points {
		if k%4 == 3 || k == len(points)-1 {
			out = append(out, floats(p...))
		}
	}
	return out
}

// botRoute hands player.0 to a Clanker (player.bot) on a route through
// points and waits for it. A waypoint the bot skips is a stuck spot; the
// harness then teleports to it and lets the bot carry on, and logs that.
func (r *incRun) botRoute(i int, points [][]float64, engage bool) {
	route := sparse(points)
	if len(route) == 0 {
		return
	}
	start := func(route Arr) {
		r.call("player.bot", Obj{"on": true, "route": route, "engage": engage, "within": 2.0, "stuck_seconds": 15})
	}
	start(route)
	skipped, deaths, teleports, handbacks := 0.0, 0.0, 0, 0
	limit := r.window(float64(60 + 12*len(route)))
	for {
		r.trace.poll()
		if r.game != nil && !r.game.alive() {
			fail("the game exited while the bot walked place %d", i)
		}
		if end := incRows(r.trace.rows, "end"); len(end) > 0 {
			fail("the Director ended (%s: %v) while the bot walked place %d", strOr(end[0]["state"]), end[0]["error"], i)
		}
		s := r.call("player.bot", nil)
		rt := asObj(orObj(s["route"]))
		if d := num(orNum(rt["deaths"])); d > deaths {
			r.finding("death", i, Obj{"at": rt["at"], "deaths": d, "brain": opt(s, "brain", "goal")})
			deaths = d
		}
		if k := num(orNum(rt["skipped"])); k > skipped {
			skipped = k
			r.finding("stuck", i, Obj{"at": rt["at"], "target": rt["target"], "notes": rt["notes"], "nav": s["nav"]})
		}
		if truthy(rt["done"]) {
			break
		}
		if off := strOr(s["off"]); off != "" && !truthy(s["on"]) {
			r.finding("handback", i, Obj{"off": off, "route": rt})
			// A real pad press (a controller on the desk) takes the seat
			// back: carry on from the waypoint it headed for.
			idx := intv(orNum(rt["index"]))
			if off != "pad" || handbacks >= 3 || idx >= len(route) {
				break
			}
			handbacks++
			route = route[idx:]
			start(route)
			sleepMs(1000)
			continue
		}
		if r.over(limit) || time.Now().After(r.deadline) {
			// Teleport to the waypoint it heads for, then go on from there.
			idx := intv(orNum(rt["index"]))
			if idx >= len(route) {
				break
			}
			p := vec(route[idx])
			r.call("sim.state.set", Obj{"player": "player.0", "pos": floats(p[0], p[1], p[2]+1)})
			teleports++
			r.finding("teleport", i, Obj{"to": route[idx], "why": "the bot made no progress", "nav": s["nav"]})
			if idx+1 >= len(route) {
				break
			}
			route = route[idx+1:]
			start(route)
			limit = r.window(float64(60 + 12*len(route)))
		}
		sleepMs(1000)
	}
	r.drive = append(r.drive, Obj{"place": i, "how": "player.bot", "waypoints": len(route), "engage": engage,
		"skipped": skipped, "deaths": deaths, "teleports": teleports})
}

func orObj(x any) any {
	if x == nil {
		return Obj{}
	}
	return x
}

func orNum(x any) any {
	if x == nil {
		return 0.0
	}
	return x
}

// fight sends the bot through destination i's yard and deck with
// engagement on until the crew is down or the objective is done, for at
// most two and a half minutes.
func (r *incRun) fight(i int) {
	place := r.places[i]
	route := [][]float64{vec(get(place, "yard"))}
	for _, p := range vecs(orArr(opt(place, "to_deck"))) {
		route = append(route, p)
	}
	route = append(route, vec(get(place, "deck")), vec(get(place, "yard")))
	r.call("player.bot", Obj{"on": true, "route": func() Arr {
		out := Arr{}
		for _, p := range route {
			out = append(out, floats(p...))
		}
		return out
	}(), "engage": true, "loop": true, "within": 2.0, "stuck_seconds": 15})
	var last Obj
	err := try(func() {
		r.waitUntil(fmt.Sprintf("destination %d's encounter", i), 150, func() bool {
			last = r.call("incursion.status", Obj{"epoch": r.epoch, "index": i})
			return truthy(last["objective_complete"]) || num(orNum(last["alive"])) == 0
		})
	})
	r.objectives[i] = Obj{"objective_complete": opt(last, "objective_complete"), "alive": opt(last, "alive"),
		"objective": opt(last, "objective"), "activity": opt(last, "activity")}
	if err != nil {
		r.finding("objective_not_taken", i, Obj{"status": r.objectives[i], "why": err.Error()})
	}
	_ = try(func() { r.call("player.bot", Obj{"on": false}) })
}

func orArr(x any) any {
	if x == nil {
		return Arr{}
	}
	return x
}

// recordClip records --record-ticks with game sound (scripts/agent-hook
// record). The recorder claims the session and steps it, so other act
// calls are refused while it runs: the bot gets destination 1's route
// first and plays on as the recorder steps the game.
func (r *incRun) recordClip() {
	if r.o.record == "" {
		return
	}
	place := r.places[0]
	route := Arr{floats(vec(get(place, "yard"))...)}
	for _, p := range vecs(orArr(opt(place, "to_deck"))) {
		route = append(route, floats(p...))
	}
	route = append(route, floats(vec(get(place, "deck"))...))
	r.call("player.bot", Obj{"on": true, "route": route, "engage": true, "within": 2.0, "stuck_seconds": 15})
	hook := filepath.Join(os.Getenv("H2_SCRIPTS_DIR"), "agent-hook")
	socket := r.o.socket
	if socket == "" {
		socket = filepath.Join(r.o.out, "agent.sock")
	}
	_ = os.MkdirAll(filepath.Dir(r.o.record), 0o755)
	r.logf("recording %d ticks to %s", r.o.recordTicks, r.o.record)
	out, err := exec.Command(hook, "record", socket, r.o.record, "--ticks", strconv.Itoa(r.o.recordTicks)).CombinedOutput()
	_ = os.WriteFile(filepath.Join(r.o.out, "record.log"), out, 0o644)
	rec := Obj{"path": r.o.record, "ticks": r.o.recordTicks}
	if err != nil {
		rec["error"] = fmt.Sprintf("%v: %s", err, strings.TrimSpace(string(out)))
	}
	r.report["recording"] = rec
	r.logf("recording done: %s", repr(rec))
	_ = try(func() { r.call("player.bot", Obj{"on": false}) })
}
