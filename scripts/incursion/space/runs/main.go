// Studio Agent API only. No raw meshes or positions are saved.
package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"net"
	"os"
	"sort"
	"time"
)

type P [3]float64
type S struct {
	Index, BSP    int
	Center        P
	Plane         [4]float64
	Area, Covered float64
	Ring          []P
}
type J = map[string]any

var enc *json.Encoder
var dec *json.Decoder
var id int

func check(e error) {
	if e != nil {
		panic(e)
	}
}
func call(m string, p J, r any) {
	id++
	check(enc.Encode(J{"jsonrpc": "2.0", "id": id, "method": m, "params": p}))
	var x struct {
		ID     int
		Result json.RawMessage
		Error  *struct{ Message string }
	}
	check(dec.Decode(&x))
	if x.Error != nil {
		panic(m + ": " + x.Error.Message)
	}
	if x.ID != id {
		panic("ID")
	}
	if r != nil {
		check(json.Unmarshal(x.Result, r))
	}
}

type hit struct {
	Distance *float64
	Surface  *struct {
		BSP, Index int
		Class      string
		Plane      [4]float64
	}
}
type probe func(P, P) hit

var up = P{0, 0, 1}

func move(p, d P, t float64) P { return P{p[0] + t*d[0], p[1] + t*d[1], p[2] + t*d[2]} }
func side(d P) P               { return P{-d[1], d[0], 0} }
func reverse(d P) P            { return P{-d[0], -d[1], -d[2]} }
func dist(p, q P) float64      { return math.Hypot(math.Hypot(p[0]-q[0], p[1]-q[1]), p[2]-q[2]) }
func nearby(p P, used []P, limit float64) bool {
	for _, q := range used {
		if dist(p, q) < limit {
			return true
		}
	}
	return false
}

type point struct {
	floor                P
	left, right, ceiling *float64
}

func (p point) covered() bool { return p.ceiling != nil && *p.ceiling <= 16 }
func overhead(ray probe, p P) *float64 {
	h := ray(move(p, up, .05), up).Distance
	if h == nil {
		return nil
	}
	height := *h + .05
	return &height
}
func ground(ray probe, p P, bsp int, slack float64) (P, bool) {
	// Probe from above the permitted step up. Reject transitions to a different
	// layer or a back face. A missing hit never counts as a floor.
	q := move(p, up, .6+slack)
	h := ray(q, reverse(up))
	if h.Distance == nil || h.Surface == nil || h.Surface.BSP != bsp || h.Surface.Class != "drawn" || h.Surface.Plane[2] < math.Cos(math.Pi/6) {
		return P{}, false
	}
	q[2] -= *h.Distance
	return q, math.Abs(q[2]-p[2]) <= slack
}
func room(d *float64) float64 {
	if d == nil {
		return 24
	}
	return math.Min(24, *d)
}
func (p point) clear() bool {
	return room(p.left) >= .25 && room(p.right) >= .25 && room(p.ceiling) >= 1.0
}

// Four axes at 45-degree intervals, starting with the longest projected
// polygon edge. Prefer a long through line with nearby side walls.
func axis(ray probe, s S) (point, P, bool) {
	var base P
	var longest float64
	for i, a := range s.Ring {
		b := s.Ring[(i+1)%len(s.Ring)]
		x, y := b[0]-a[0], b[1]-a[1]
		if l := math.Hypot(x, y); l > longest {
			base = P{x / l, y / l, 0}
			longest = l
		}
	}
	if longest == 0 {
		return point{}, P{}, false
	}
	p := point{floor: s.Center, ceiling: overhead(ray, s.Center)}
	if !p.covered() || !p.clear() {
		return point{}, P{}, false
	}
	if _, ok := ground(ray, s.Center, s.BSP, .025); !ok {
		return point{}, P{}, false
	}
	eye := move(p.floor, up, .6)
	var best float64
	var dir P
	for _, d := range []P{base, move(P{}, move(base, side(base), 1), math.Sqrt(.5))} {
		a, b := ray(eye, d).Distance, ray(eye, reverse(d)).Distance
		l, r := ray(eye, side(d)).Distance, ray(eye, reverse(side(d))).Distance
		for j := 0; j < 2; j++ {
			along, across := room(a)+room(b), room(l)+room(r)
			score := along / across
			if score > best && score >= 1.15 && along >= 6 && room(l) >= .25 && room(r) >= .25 && math.Min(room(l), room(r)) <= 16 {
				best, dir, p.left, p.right = score, d, l, r
			}
			d, a, b, l, r = side(d), l, r, b, a
		}
	}
	return p, dir, best > 0
}

func extend(ray probe, start point, dir P, sign float64, bsp int, used []P) []point {
	var path []point
	prev := start.floor
	exposed := 0
	for i := 0; i < 12; i++ {
		q, ok := ground(ray, move(prev, dir, 2*sign), bsp, .85)
		if !ok || nearby(q, used, 2.5) {
			break
		}
		// collision.at normalizes every ray. Compare against full 3D length.
		line := move(q, prev, -1)
		block := ray(move(prev, up, .6), line).Distance
		if block != nil && *block <= dist(q, prev) {
			break
		}
		p := point{floor: q, ceiling: overhead(ray, q)}
		if !p.covered() {
			exposed++
		} else if exposed > 0 {
			break
		}
		eye := move(q, up, .6)
		p.left = ray(eye, side(dir)).Distance
		p.right = ray(eye, reverse(side(dir))).Distance
		if !p.clear() {
			break
		}
		path = append(path, p)
		if exposed == 2 {
			break
		}
		prev = q
	}
	return path
}

func trace(ray probe, s S, used []P) []point {
	center, d, ok := axis(ray, s)
	if !ok {
		return nil
	}
	back := extend(ray, center, d, -1, s.BSP, used)
	for i, j := 0, len(back)-1; i < j; i, j = i+1, j-1 {
		back[i], back[j] = back[j], back[i]
	}
	line := append(append(back, center), extend(ray, center, d, 1, s.BSP, used)...)
	covered := 0
	for _, p := range line {
		if p.covered() {
			covered++
		}
	}
	if covered < 4 {
		return nil
	}
	return line
}
func record(m string, s S, line []point, i int) J {
	run := fmt.Sprintf("%s/%d/%d", m, s.BSP, s.Index)
	p := line[i]
	label := "open"
	if p.covered() {
		label = "covered_run"
	} else if i > 0 && line[i-1].covered() || i+1 < len(line) && line[i+1].covered() {
		label = "mouth"
	}
	return J{"map": m, "bsp": s.BSP, "run": run, "id": fmt.Sprintf("%s/%d", run, i), "step": i, "left": p.left, "right": p.right, "ceiling": p.ceiling, "label": label}
}

func survey(m string, pages, rays, limit int) {
	t := time.Now()
	call("doc.open", J{"map": m}, nil)
	defer call("doc.close", J{"doc": "map"}, nil)
	var candidates []S
	read, total := 0, 0
	for page := 0; page < pages; page++ {
		var q struct {
			Matching int
			Errors   []any
			Surfaces []S
		}
		call("collision.surfaces", J{"class": "drawn", "limit": 200, "offset": page * 200}, &q)
		if len(q.Errors) > 0 {
			panic("invalid level collision")
		}
		read += len(q.Surfaces)
		total = q.Matching
		for _, s := range q.Surfaces {
			if s.Plane[2] >= math.Cos(math.Pi/6) && s.Area >= .5 && s.Covered >= .5 && len(s.Ring) > 2 {
				candidates = append(candidates, s)
			}
		}
		if read >= total {
			break
		}
	}
	sort.SliceStable(candidates, func(i, j int) bool { return candidates[i].Area > candidates[j].Area })
	attempts, runs, calls := 0, 0, 0
	ray := func(p, d P) hit {
		var h hit
		call("collision.at", J{"origin": p, "dir": d}, &h)
		calls++
		return h
	}
	used := map[int][]P{}
	tried := map[int][]P{}
	out := json.NewEncoder(os.Stdout)
	for _, s := range candidates {
		// One seed costs at most ten rays, each extension at most five per step.
		if runs >= limit || calls+130 > rays {
			break
		}
		if nearby(s.Center, used[s.BSP], 2.5) || nearby(s.Center, tried[s.BSP], 1.5) {
			continue
		}
		tried[s.BSP] = append(tried[s.BSP], s.Center)
		attempts++
		line := trace(ray, s, used[s.BSP])
		if len(line) == 0 {
			continue
		}
		for i, p := range line {
			used[s.BSP] = append(used[s.BSP], p.floor)
			check(out.Encode(record(m, s, line, i)))
		}
		runs++
	}
	fmt.Fprintf(os.Stderr, "%s %d/%d surfaces, %d candidates, %d tried, %d rays, %d runs, %s\n", m, read, total, len(candidates), attempts, calls, runs, time.Since(t))
}
func main() {
	pages := flag.Int("pages", 24, "maximum 200-surface pages per map")
	rays := flag.Int("rays", 4800, "maximum collision rays per map")
	runs := flag.Int("runs", 16, "target distinct runs per map")
	flag.Parse()
	if flag.NArg() < 2 || *pages < 1 || *rays < 130 || *runs < 1 {
		fmt.Fprintln(os.Stderr, "usage: runs [-pages 24] [-rays 4800] [-runs 16] SOCKET MAP ...")
		os.Exit(2)
	}
	c, e := net.Dial("unix", flag.Arg(0))
	check(e)
	defer c.Close()
	enc = json.NewEncoder(c)
	dec = json.NewDecoder(c)
	seen := map[string]bool{}
	for _, m := range flag.Args()[1:] {
		if !seen[m] {
			survey(m, *pages, *rays, *runs)
			seen[m] = true
		}
	}
}
