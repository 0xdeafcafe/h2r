// Convert Studio nav.pathfinding sector records into scalar observations.
package main

import (
	"bufio"
	"bytes"
	"container/heap"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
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
	r := row{Game: g[root].Game, Map: g[root].Map, BSP: g[root].BSP, Degree: len(neighbors), Branch: len(neighbors) >= 3}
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
	explicit := game
	if game != "" && !supported(game) {
		return fmt.Errorf("expected -game halo1|halo2|halo3")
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
			s.Game = explicit
		}
		if game == "" && line == 1 {
			game = s.Game
		}
		if !supported(game) || s.Game != game {
			return fmt.Errorf("line %d: expected one game %q, pass -game halo1|halo2|halo3 for untagged captures", line, game)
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
	batch := flag.Bool("fit-inputs", false, "produce mode-split scalar stations from the private inventory")
	unique := flag.Bool("unique-floors", false, "exclude every floor ring repeated across map or BSP boundaries")
	game := flag.String("game", "", "source game for untagged Studio records (halo1, halo2 or halo3)")
	flag.Parse()
	if flag.NArg() != 0 {
		flag.Usage()
		os.Exit(2)
	}
	if *batch {
		if err := prepare(os.Getenv("RUSH_KEEP"), os.Getenv("TMPDIR"), *game); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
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
	within, across := pruneFloors(groups, nil)
	return within + across
}

// Full fits can retain the earliest BSP's local copy. Never transfer links
// or sectors to another BSP, even when polygon coordinates are identical.
func pruneFloors(groups map[group]graph, records map[string]*coverage) (within, across int) {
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
	for _, copies := range origins {
		first := copies[0]
		sharedMap, sharedBSP := false, false
		for _, o := range copies[1:] {
			sharedMap = sharedMap || o.k.level != first.k.level
			sharedBSP = sharedBSP || o.k.bsp != first.k.bsp
			if o.k.bsp < first.k.bsp || (o.k.bsp == first.k.bsp && o.s.Sector < first.s.Sector) {
				first = o
			}
		}
		if !sharedMap && !sharedBSP {
			continue
		}
		for _, v := range copies {
			if records != nil && !sharedMap && v.s == first.s {
				continue
			}
			v.s.Floor = false
			if sharedMap {
				across++
				if records != nil {
					records[v.k.level].Across++
				}
			} else {
				within++
				if records != nil {
					records[v.k.level].Within++
				}
			}
		}
	}
	return within, across
}

func supported(game string) bool { return game == "halo1" || game == "halo2" || game == "halo3" }

type entry struct {
	NavStatus   string `json:"nav_status,omitempty"`
	NavErrors   *int   `json:"nav_errors,omitempty"`
	Pathfinding *struct {
		Sectors *int `json:"sectors"`
		Links   *int `json:"links"`
	} `json:"pathfinding,omitempty"`
	Custom bool   `json:"custom,omitempty"`
	Game   string `json:"game,omitempty"`
	Map    string `json:"map"`
	Mode   string `json:"mode"`
	Status string `json:"status"`
}
type coverage struct {
	Qualification string `json:"qualification,omitempty"`
	entry
	State    string `json:"state"`
	Issue    string `json:"issue,omitempty"`
	Broken   int    `json:"reported_broken_sectors"`
	Sectors  int    `json:"sectors"`
	Floors   int    `json:"floors"`
	Within   int    `json:"within_map_floor_sectors_removed"`
	Across   int    `json:"across_map_floor_sectors_removed"`
	Kept     int    `json:"unique_floors"`
	Stations int    `json:"stations"`
	Runs     int    `json:"runs"`
}
type count struct {
	BSP, Sectors, Links *int
	Broken              []int
	Present             *bool
}

func capture(dir, game, name string, report *coverage) (graph, error) {
	prefix := filepath.Join(dir, name)
	if _, err := os.Stat(prefix + ".partial"); err == nil {
		return nil, fmt.Errorf("capture in progress")
	}
	b, err := os.ReadFile(prefix + ".counts")
	if err != nil {
		return nil, fmt.Errorf("missing or unreadable .counts")
	}
	var receipts []count
	if json.Unmarshal(b, &receipts) != nil || receipts == nil {
		return nil, fmt.Errorf("invalid .counts")
	}
	var total, totalLinks int
	seen := map[[2]int]bool{}
	by := map[int]count{}
	for _, r := range receipts {
		if r.BSP == nil || *r.BSP < 0 || by[*r.BSP].BSP != nil || r.Sectors == nil || *r.Sectors < 0 || r.Links == nil || *r.Links < 0 || r.Present == nil || (!*r.Present && *r.Sectors != 0) {
			return nil, fmt.Errorf("invalid or duplicate BSP receipt")
		}
		for _, b := range r.Broken {
			k := [2]int{*r.BSP, b}
			if b < 0 || b >= *r.Sectors || seen[k] {
				return nil, fmt.Errorf("invalid broken sector list")
			}
			seen[k] = true
			report.Broken++
		}
		total += *r.Sectors - len(r.Broken)
		totalLinks += *r.Links
		by[*r.BSP] = r
	}
	if report.NavStatus == "ok" {
		p := report.Pathfinding
		if report.NavErrors == nil || *report.NavErrors != 0 || p == nil || p.Sectors == nil || p.Links == nil || *p.Sectors != total || *p.Links != totalLinks {
			return nil, fmt.Errorf("independent pathfinding totals or errors disagree with BSP receipts")
		}
	}
	file, err := os.Open(prefix + ".jsonl")
	if err != nil {
		return nil, fmt.Errorf("missing or unreadable .jsonl")
	}
	defer file.Close()
	var result graph
	lines := bufio.NewScanner(file)
	lines.Buffer(make([]byte, 4096), 4<<20)
	for lines.Scan() {
		var decoded struct {
			sector
			Floor  *bool
			Center []float64
		}
		s := &decoded.sector
		s.Index, s.BSP, s.Sector = -1, -1, -1
		if json.Unmarshal(lines.Bytes(), &decoded) != nil || decoded.Floor == nil || len(decoded.Center) != 3 || s.Map != name || (s.Game != "" && s.Game != game) || s.Index != len(result) || len(s.Ring) < 3 || len(s.Ring) != len(s.Links) {
			return nil, fmt.Errorf("invalid row or source at index %d", len(result))
		}
		s.Floor = *decoded.Floor
		copy(s.Center[:], decoded.Center)
		s.Game = game
		r, found := by[s.BSP]
		key := [2]int{s.BSP, s.Sector}
		if !found || s.Sector < 0 || s.Sector >= *r.Sectors || seen[key] {
			return nil, fmt.Errorf("unknown or duplicate sector at index %d", s.Index)
		}
		seen[key] = true
		for _, l := range s.Links {
			if l < 0 || l >= *r.Links {
				return nil, fmt.Errorf("invalid link at index %d", s.Index)
			}
		}
		result = append(result, *s)
	}
	if err := lines.Err(); err != nil {
		return nil, err
	}
	if len(result) != total {
		return nil, fmt.Errorf("received %d of %d sectors", len(result), total)
	}
	return result, nil
}

func replaceFile(path string, b []byte) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0755); err != nil {
		return err
	}
	f, err := os.CreateTemp(dir, ".stations-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	_, err = f.Write(b)
	closeErr := f.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(f.Name(), path)
}

func prepare(keep, tmp, game string) error {
	if !supported(game) || keep == "" || tmp == "" {
		return fmt.Errorf("require -game halo1|halo2|halo3, RUSH_KEEP and TMPDIR")
	}
	root := filepath.Join(keep, "corpus", "full")
	out := filepath.Join(root, "paths", game)
	dir := filepath.Join(tmp, "navstudy-"+game)
	if game == "halo2" {
		dir = filepath.Join(tmp, "navstudy")
	}
	inventory, err := os.ReadFile(filepath.Join(root, game+"-inventory.json"))
	if err != nil {
		return err
	}
	var maps []entry
	if json.Unmarshal(inventory, &maps) != nil || len(maps) == 0 {
		return fmt.Errorf("missing or invalid inventory")
	}
	sort.Slice(maps, func(i, j int) bool { return maps[i].Map < maps[j].Map })
	groups := map[group]graph{}
	report := struct {
		Game      string            `json:"game"`
		Inventory string            `json:"inventory_sha256"`
		Custom    int               `json:"custom_maps_excluded"`
		Removed   int               `json:"shared_floor_sectors_removed"`
		Within    int               `json:"within_map_floor_sectors_removed"`
		Across    int               `json:"across_map_floor_sectors_removed"`
		Maps      []*coverage       `json:"maps"`
		Hashes    map[string]string `json:"stations_sha256"`
	}{Game: game, Inventory: fmt.Sprintf("%x", sha256.Sum256(inventory)), Hashes: map[string]string{}}
	records := map[string]*coverage{}
	var order []group
	for _, m := range maps {
		if (m.Game != "" && m.Game != game) || m.Map == "" || m.Map == "." || m.Map == ".." || filepath.Base(m.Map) != m.Map || records[m.Map] != nil || m.Status == "" {
			return fmt.Errorf("invalid or duplicate inventory map %q", m.Map)
		}
		r := &coverage{entry: m, State: "skipped"}
		records[m.Map] = r
		report.Maps = append(report.Maps, r)
		if m.Custom {
			report.Custom++
			r.State = "custom_excluded"
			continue
		}
		if m.NavStatus != "" {
			if m.NavStatus != "ok" {
				r.Issue = "navigation status: " + m.NavStatus
				continue
			}
		} else if m.Status != "ok" {
			continue
		}
		if m.NavErrors != nil && *m.NavErrors != 0 {
			r.State = "unavailable"
			r.Issue = "Studio reported navigation errors"
			continue
		}
		if m.Mode != "mp" && m.Mode != "sp" {
			return fmt.Errorf("unsupported mode for %q", m.Map)
		}
		sectors, err := capture(dir, game, m.Map, r)
		if err != nil {
			r.State = "unavailable"
			r.Issue = err.Error()
			continue
		}
		r.State = "no_stations"
		r.Qualification = "inventory"
		if m.NavStatus == "ok" {
			r.Qualification = "nav.pathfinding"
		}
		r.Sectors = len(sectors)
		for _, s := range sectors {
			k := group{m.Map, s.BSP}
			if len(groups[k]) == 0 {
				order = append(order, k)
			}
			groups[k] = append(groups[k], s)
			if s.Floor {
				r.Floors++
			}
		}
	}
	report.Within, report.Across = pruneFloors(groups, records)
	report.Removed = report.Within + report.Across
	sort.Slice(order, func(i, j int) bool {
		a, b := order[i], order[j]
		return a.level < b.level || a.level == b.level && a.bsp < b.bsp
	})
	files := map[string]*bytes.Buffer{"mp": {}, "sp": {}}
	for _, k := range order {
		r := records[k.level]
		for _, s := range groups[k] {
			if s.Floor {
				r.Kept++
			}
		}
		var raw bytes.Buffer
		if err := groups[k].extract(json.NewEncoder(&raw)); err != nil {
			return err
		}
		enc := json.NewEncoder(files[r.Mode])
		dec := json.NewDecoder(&raw)
		next := map[string]int{}
		for dec.More() {
			var s row
			if err := dec.Decode(&s); err != nil {
				return err
			}
			if s.Map != r.Map || s.Game != game || s.BSP != k.bsp || s.Step != next[s.Run] || s.Run == "" || s.Area <= 0 {
				return fmt.Errorf("invalid or duplicate station for %s", r.Map)
			}
			next[s.Run]++
			if err := enc.Encode(struct {
				row
				Mode string `json:"mode"`
			}{s, r.Mode}); err != nil {
				return err
			}
			r.Stations++
			r.State = "ok"
		}
		r.Runs += len(next)
	}
	for _, mode := range []string{"sp", "mp"} {
		b := files[mode].Bytes()
		report.Hashes[mode] = fmt.Sprintf("%x", sha256.Sum256(b))
		if err := replaceFile(filepath.Join(out, mode, "stations.jsonl"), b); err != nil {
			return err
		}
		fmt.Fprintf(os.Stderr, "%s %s: %d stations\n", game, mode, bytes.Count(b, []byte("\n")))
	}
	b, err := json.MarshalIndent(report, "", "  ")
	if err != nil {
		return err
	}
	return replaceFile(filepath.Join(out, "coverage.json"), append(b, '\n'))
}
