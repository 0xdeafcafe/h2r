// Convert Studio nav.pathfinding sector records into scalar observations.
package main

import (
	"bufio"
	"container/heap"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"sort"
	"strings"
)

type point [3]float64

func (p point) mix(q point, t float64) point {
	for i := range p {
		p[i] += (q[i] - p[i]) * t
	}
	return p
}
func (p point) dist(q point) float64 {
	var s float64
	for i, v := range p {
		s += (v - q[i]) * (v - q[i])
	}
	return math.Sqrt(s)
}

type group struct {
	level string
	bsp   int
}
type sector struct {
	Game, Map          string
	BSP, Sector, Index int
	Links              []int
	Ring               []point
	Center             point
	Floor              bool
	edges              []edge
}
type edge struct {
	to   int
	a, b point
}

func (e edge) portal() point { return e.a.mix(e.b, .5) }
func (e edge) near(p point) bool {
	var dot, d2 float64
	for i, x := range e.a {
		v := e.b[i] - x
		dot += (p[i] - x) * v
		d2 += v * v
	}
	return d2 > 0 && e.a.mix(e.b, math.Max(0, math.Min(1, dot/d2))).dist(p) < 4
}

type graph []sector

func (g graph) connect() error {
	sort.Slice(g, func(i, j int) bool { return g[i].Sector < g[j].Sector })
	type side struct {
		from int
		a, b point
	}
	owners := map[int][]side{}
	for i, s := range g {
		if i > 0 && s.Sector == g[i-1].Sector {
			return fmt.Errorf("duplicate sector %d", s.Sector)
		}
		for k, l := range s.Links {
			owners[l] = append(owners[l], side{i, s.Ring[k], s.Ring[(k+1)%len(s.Ring)]})
		}
	}
	// Sort to break equal-length path ties by link ID. Repeated links between
	// the same sectors represent one neighbour for graph degree purposes.
	var ids []int
	for l, s := range owners {
		if len(s) == 2 {
			ids = append(ids, l)
		}
	}
	sort.Ints(ids)
	for _, l := range ids {
		a, b := owners[l][0], owners[l][1]
		if a.from == b.from || !g[a.from].Floor || !g[b.from].Floor || a.a != b.b || a.b != b.a || a.a == a.b {
			continue
		}
		for _, pair := range [][2]side{{a, b}, {b, a}} {
			x, y := pair[0], pair[1]
			g[x.from].edges = append(g[x.from].edges, edge{y.from, x.a, x.b})
		}
	}
	return nil
}

// Scan-convert the union of reachable floor projections at quarter-unit pitch.
// A disc cell has to fit entirely within radius four. Overlaps count only once.
func footprint(p point, g graph, nodes []int) float64 {
	var cells [32][32]bool
	count := 0
	for _, i := range nodes {
		ring := g[i].Ring
		var intersections []float64
		for y := 0; y < 32; y++ {
			dy := (float64(y) - 15.5) / 4
			scan := p[1] + dy
			intersections = intersections[:0]
			for j, a := range ring {
				b := ring[(j+1)%len(ring)]
				if (a[1] > scan) != (b[1] > scan) {
					intersections = append(intersections, a[0]+(scan-a[1])*(b[0]-a[0])/(b[1]-a[1]))
				}
			}
			sort.Float64s(intersections)
			for k := 1; k < len(intersections); k += 2 {
				for x := 0; x < 32; x++ {
					dx := (float64(x) - 15.5) / 4
					if !cells[y][x] && p[0]+dx >= intersections[k-1] && p[0]+dx < intersections[k] && math.Hypot(math.Abs(dx)+.125, math.Abs(dy)+.125) <= 4 {
						cells[y][x] = true
						count++
					}
				}
			}
		}
	}
	return float64(count) / 16
}

type station struct {
	pos  point
	node int
}
type row struct {
	Game   string  `json:"game"`
	Map    string  `json:"map"`
	BSP    int     `json:"bsp"`
	Run    string  `json:"run"`
	Step   int     `json:"step"`
	Area   float64 `json:"area"`
	Degree int     `json:"degree"`
	Rise   float64 `json:"rise"`
	Branch bool    `json:"branch"`
	Rejoin bool    `json:"rejoin"`
	Delta  float64 `json:"delta_area"`
	Pinch  bool    `json:"pinch"`
}

func (g graph) measure(v station) row {
	root := v.node
	neighbors := map[int]bool{}
	owner := map[int]int{}
	nodes := []int{root}
	for _, e := range g[root].edges {
		neighbors[e.to] = true
		if e.near(v.pos) && owner[e.to] == 0 {
			nodes = append(nodes, e.to)
			owner[e.to] = len(nodes)
		}
	}
	r := row{Game: "halo2", Map: g[root].Map, BSP: g[root].BSP, Degree: len(neighbors), Branch: len(neighbors) >= 3}
	// Two distinct portals to two different neighbours that rejoin without
	// using the root form a local cycle in the floor graph.
	for i := 1; i < len(nodes); i++ {
		n := nodes[i]
		for _, e := range g[n].edges {
			if e.to == root || !e.near(v.pos) {
				continue
			}
			if owner[e.to] == 0 {
				owner[e.to] = owner[n]
				nodes = append(nodes, e.to)
			} else if owner[e.to] != owner[n] {
				r.Rejoin = true
			}
		}
	}
	r.Area = footprint(v.pos, g, nodes)
	return r
}

type visit struct {
	node int
	d    float64
}
type frontier []visit

func (q frontier) Len() int { return len(q) }
func (q frontier) Less(i, j int) bool {
	return q[i].d < q[j].d || q[i].d == q[j].d && q[i].node < q[j].node
}
func (q frontier) Swap(i, j int) { q[i], q[j] = q[j], q[i] }
func (q *frontier) Push(x any)   { *q = append(*q, x.(visit)) }
func (q *frontier) Pop() any     { a := *q; *q = a[:len(a)-1]; return a[len(a)-1] }

// Follow shortest centre / portal paths up to roughly 35 wu, or the
// furthest reachable sector if the component ends sooner.
func (g graph) walk(start int, used []bool) ([]station, []int) {
	q := frontier{{start, 0}}
	d := map[int]float64{start: 0}
	via := map[int]edge{}
	last := start
	for len(q) > 0 {
		v := heap.Pop(&q).(visit)
		if v.d != d[v.node] {
			continue
		}
		last = v.node
		if v.d >= 35 {
			break
		}
		for _, e := range g[last].edges {
			if used[e.to] {
				continue
			}
			mid := e.portal()
			distance := v.d + g[last].Center.dist(mid) + mid.dist(g[e.to].Center)
			if prev, ok := d[e.to]; !ok || distance < prev {
				d[e.to] = distance
				via[e.to] = edge{last, e.a, e.b}
				heap.Push(&q, visit{e.to, distance})
			}
		}
	}
	var reverse []int
	for n := last; n != start; n = via[n].to {
		reverse = append(reverse, n)
	}
	if len(reverse) < 2 || d[last] < 10 {
		return nil, nil
	}
	nodes := []int{start}
	p := g[start].Center
	stations := []station{{p, start}}
	next := 5.0
	for j := len(reverse) - 1; j >= 0; j-- {
		n := reverse[j]
		for segment, end := range []point{via[n].portal(), g[n].Center} {
			length := p.dist(end)
			for next <= length {
				stations = append(stations, station{p.mix(end, next/length), nodes[len(nodes)-1]})
				next += 5
				if len(stations) == 8 {
					return stations, nodes
				}
			}
			next -= length
			p = end
			if segment == 0 {
				nodes = append(nodes, n)
			}
		}
	}
	return stations, nodes
}

func (g graph) extract(out *json.Encoder) error {
	if err := g.connect(); err != nil {
		return err
	}
	used := make([]bool, len(g))
	left := 400
	for i, s := range g {
		if left < 3 {
			break
		}
		if used[i] || !s.Floor || len(s.edges) == 0 {
			continue
		}
		points, path := g.walk(i, used)
		if len(points) > left {
			points = points[:left]
		}
		seen := map[int]bool{}
		for _, v := range points {
			seen[v.node] = true
		}
		if len(seen) < 3 {
			continue
		}
		rows := make([]row, len(points))
		valid := true
		for j, v := range points {
			r := g.measure(v)
			if r.Area == 0 {
				valid = false
				break
			}
			r.Step = j
			r.Run = fmt.Sprintf("%s-%d-%d", s.Map, s.BSP, s.Sector)
			if j > 0 {
				r.Rise = v.pos[2] - points[j-1].pos[2]
				r.Delta = r.Area - rows[j-1].Area
			}
			rows[j] = r
		}
		if !valid {
			continue
		}
		for _, n := range path {
			used[n] = true
		}
		for j, r := range rows {
			r.Pinch = j > 0 && j+1 < len(rows) && r.Area < rows[j-1].Area && r.Area < rows[j+1].Area
			if err := out.Encode(r); err != nil {
				return err
			}
			left--
		}
	}
	return nil
}

func convert(in io.Reader, out io.Writer, game string, unique bool) error {
	if game != "" && game != "halo2" {
		return fmt.Errorf("only -game halo2 is supported")
	}
	groups := map[group]graph{}
	var order []group
	lines := bufio.NewScanner(in)
	lines.Buffer(make([]byte, 4096), 4<<20)
	line := 0
	for lines.Scan() {
		line++
		var s sector
		s.BSP, s.Sector, s.Index = -1, -1, -1
		if err := json.Unmarshal(lines.Bytes(), &s); err != nil {
			return fmt.Errorf("line %d: %w", line, err)
		}
		if s.Game == "" {
			s.Game = game
		}
		if s.Game != "halo2" {
			return fmt.Errorf("line %d: expected halo2, pass -game halo2 for untagged captures", line)
		}
		if strings.TrimSpace(s.Map) == "" || s.BSP < 0 || s.Sector < 0 || s.Index < 0 || len(s.Ring) < 3 || len(s.Links) != len(s.Ring) {
			return fmt.Errorf("line %d: invalid sector", line)
		}
		for _, l := range s.Links {
			if l < 0 {
				return fmt.Errorf("line %d: invalid link", line)
			}
		}
		k := group{s.Map, s.BSP}
		if _, ok := groups[k]; !ok {
			order = append(order, k)
		}
		groups[k] = append(groups[k], s)
	}
	if err := lines.Err(); err != nil {
		return err
	}
	if line == 0 {
		return fmt.Errorf("empty input")
	}
	sort.Slice(order, func(i, j int) bool {
		a, b := order[i], order[j]
		return a.level < b.level || a.level == b.level && a.bsp < b.bsp
	})
	if unique {
		fmt.Fprintf(os.Stderr, "excluded %d floor sectors shared by different map/BSP groups\n", excludeShared(groups))
	}
	enc := json.NewEncoder(out)
	for _, k := range order {
		if err := groups[k].extract(enc); err != nil {
			return fmt.Errorf("%s BSP %d: %w", k.level, k.bsp, err)
		}
	}
	return nil
}
func main() {
	unique := flag.Bool("unique-floors", false, "exclude every floor ring repeated across map or BSP boundaries")
	game := flag.String("game", "", "source game for untagged Studio records (halo2)")
	flag.Parse()
	if flag.NArg() != 0 {
		flag.Usage()
		os.Exit(2)
	}
	if err := convert(os.Stdin, os.Stdout, *game, *unique); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// Same signature as the standalone overlap CLI. Preserve the original ring
// order because link indices refer to its directed edges.
type digest = [32]byte

func fingerprint(ring []point) digest {
	for i, p := range ring {
		for j, v := range p {
			if v == 0 {
				ring[i][j] = 0
			}
		}
	}
	sort.Slice(ring, func(i, j int) bool {
		for k := 0; k < 3; k++ {
			if ring[i][k] != ring[j][k] {
				return ring[i][k] < ring[j][k]
			}
		}
		return false
	})
	// Finite numbers only, as decoded from JSON.
	b, _ := json.Marshal(ring)
	return sha256.Sum256(b)
}

// Mark every copy as non-floor, preserving ownership of ambiguous links.
// A duplicate within only one BSP does not cross a sampling boundary.
func excludeShared(groups map[group]graph) int {
	type owner struct {
		k group
		s *sector
	}
	origins := map[digest][]owner{}
	for k, g := range groups {
		for i := range g {
			if !g[i].Floor {
				continue
			}
			h := fingerprint(append([]point(nil), g[i].Ring...))
			origins[h] = append(origins[h], owner{k, &g[i]})
		}
	}
	count := 0
	for _, copies := range origins {
		for _, o := range copies[1:] {
			if o.k != copies[0].k {
				for _, v := range copies {
					v.s.Floor = false
					count++
				}
				break
			}
		}
	}
	return count
}
