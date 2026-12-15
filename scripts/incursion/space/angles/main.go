// Fit a local cover probability from sixteen horizontal rays per region.
package main

import (
	"bufio"
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"math/rand"
	"os"
	"sort"
	"strings"
)

const (
	horizon = 16
	width   = 6
	seed    = 21477
	epochs  = 600
	rate    = .35
	penalty = .003
)

type dict = map[string]any
type region struct{ level, bsp, id string }
type sample struct {
	rays    [16]float64
	ceiling float64
	mask    uint8
}

func distance(raw json.RawMessage) (float64, error) {
	if string(raw) == "null" {
		return math.Inf(1), nil
	}
	var v float64
	if json.Unmarshal(raw, &v) != nil || v < 0 {
		return 0, fmt.Errorf("expected nonnegative ray length or null")
	}
	return v, nil
}

func identifier(raw json.RawMessage) bool {
	if len(raw) == 0 {
		return false
	}
	if raw[0] == '"' {
		var s string
		return json.Unmarshal(raw, &s) == nil && strings.TrimSpace(s) != ""
	}
	var n int64
	return string(raw) != "null" && json.Unmarshal(raw, &n) == nil
}

func add(groups map[region]*sample, line []byte) error {
	var row struct {
		Map                           string
		BSP, ID, Left, Right, Ceiling json.RawMessage
		Angle                         *int
	}
	if err := json.Unmarshal(line, &row); err != nil {
		return err
	}
	level := strings.ToLower(strings.TrimSpace(row.Map))
	if string(row.BSP) == "null" {
		row.BSP = nil
	}
	if level == "" || !identifier(row.ID) || (row.BSP != nil && !identifier(row.BSP)) {
		return fmt.Errorf("invalid map, bsp or id")
	}
	if row.Angle == nil || *row.Angle < 0 || *row.Angle >= 8 {
		return fmt.Errorf("expected angle index 0..7")
	}
	a := *row.Angle
	l, err := distance(row.Left)
	if err != nil {
		return fmt.Errorf("left: %w", err)
	}
	r, err := distance(row.Right)
	if err != nil {
		return fmt.Errorf("right: %w", err)
	}
	c, err := distance(row.Ceiling)
	if err != nil {
		return fmt.Errorf("ceiling: %w", err)
	}
	key := region{level, string(row.BSP), string(row.ID)}
	p := groups[key]
	if p == nil {
		p = &sample{ceiling: c}
		groups[key] = p
	}
	if p.mask&(1<<a) != 0 {
		return fmt.Errorf("duplicate angle %d in %+v", a, key)
	}
	if p.ceiling != c {
		return fmt.Errorf("inconsistent ceiling in %+v", key)
	}
	p.rays[a], p.rays[a+8] = math.Min(l, horizon), math.Min(r, horizon)
	p.mask |= 1 << a
	return nil
}

// Canonicalize only for deduplication. Retain the circular order so regions
// with equal histograms but different spatial arrangements remain distinct.
func signature(s sample) [17]byte {
	var best [17]byte
	for i := range s.rays {
		for _, direction := range []int{1, -1} {
			var k [17]byte
			for j := range s.rays {
				k[j] = byte(math.Round(4 * s.rays[(i+direction*j+16)%16]))
			}
			if i == 0 && direction == 1 || bytes.Compare(k[:], best[:]) < 0 {
				best = k
			}
		}
	}
	best[16] = 65
	if s.ceiling <= horizon {
		best[16] = byte(math.Round(4 * s.ceiling))
	}
	return best
}

type point struct {
	level string
	full  [16]float64
	pair  [2]float64
	hit   float64
}

func observe(level string, s sample) point {
	p := point{level: level}
	// Opposed long rays describe a through axis. Adjacent long rays do
	// not, even with exactly the same histogram of individual distances.
	var pairs [8][2]float64
	scale := func(d float64) float64 { return 2*math.Log1p(d)/math.Log1p(horizon) - 1 }
	for i := range pairs {
		a, b := s.rays[i], s.rays[i+8]
		pairs[i] = [2]float64{scale(min(a, b)), scale(max(a, b))}
	}
	p.pair = pairs[0]
	sort.Slice(pairs[:], func(i, j int) bool {
		a, b := pairs[i], pairs[j]
		if a[0] != b[0] {
			return a[0] < b[0]
		}
		return a[1] < b[1]
	})
	for i, pair := range pairs {
		p.full[2*i], p.full[2*i+1] = pair[0], pair[1]
	}
	if s.ceiling <= horizon {
		p.hit = 1
	}
	return p
}

func parse(data []byte) ([]point, map[string]int, error) {
	groups := map[region]*sample{}
	scan := bufio.NewScanner(bytes.NewReader(data))
	for i := 1; scan.Scan(); i++ {
		if len(bytes.TrimSpace(scan.Bytes())) == 0 {
			continue
		}
		if err := add(groups, scan.Bytes()); err != nil {
			return nil, nil, fmt.Errorf("line %d: %w", i, err)
		}
	}
	if err := scan.Err(); err != nil {
		return nil, nil, err
	}
	keys := make([]region, 0, len(groups))
	for k := range groups {
		keys = append(keys, k)
	}
	sort.Slice(keys, func(i, j int) bool {
		a, b := keys[i], keys[j]
		if a.level != b.level {
			return a.level < b.level
		}
		if a.bsp != b.bsp {
			return a.bsp < b.bsp
		}
		return a.id < b.id
	})
	seen := map[[17]byte]bool{}
	totals := map[string]int{}
	var rows []point
	for _, k := range keys {
		s := *groups[k]
		if s.mask != 255 {
			return nil, nil, fmt.Errorf("incomplete sample %+v, angle mask %08b", k, s.mask)
		}
		totals[k.level]++
		key := signature(s)
		if seen[key] {
			continue
		}
		seen[key] = true
		rows = append(rows, observe(k.level, s))
	}
	return rows, totals, nil
}

type net struct {
	Hidden  [width][]float64
	Readout [width + 1]float64
}

func newNet(n int) net {
	var m net
	for j := range m.Hidden {
		m.Hidden[j] = make([]float64, n+1)
	}
	return m
}
func (m *net) predict(x []float64) ([width]float64, float64) {
	var h [width]float64
	z := m.Readout[width]
	for j, w := range m.Hidden {
		var a float64
		for i, v := range x {
			a += v * w[i]
		}
		h[j] = math.Tanh(a + w[len(x)])
		z += m.Readout[j] * h[j]
	}
	return h, 1 / (1 + math.Exp(-z))
}

type example struct {
	x           []float64
	hit, weight float64
}

func fit(rows []point, exclude string, pair bool) (net, float64) {
	counts := map[string]int{}
	for _, p := range rows {
		if p.level != exclude {
			counts[p.level]++
		}
	}
	n := 16
	if pair {
		n = 2
	}
	var train []example
	var prior float64
	for i := range rows {
		p := &rows[i]
		if p.level == exclude {
			continue
		}
		w := 1 / float64(len(counts)*counts[p.level])
		x := p.full[:]
		if pair {
			x = p.pair[:]
		}
		train = append(train, example{x, p.hit, w})
		prior += w * p.hit
	}
	rng := rand.New(rand.NewSource(seed))
	m := newNet(n)
	for j, w := range m.Hidden {
		for i := 0; i < n; i++ {
			w[i] = .5 * math.Sqrt(2/float64(n)) * rng.NormFloat64()
		}
		m.Readout[j] = .4 * rng.NormFloat64()
	}
	g := newNet(n)
	for step := 0; step < epochs; step++ {
		for _, w := range g.Hidden {
			clear(w)
		}
		clear(g.Readout[:])
		for _, p := range train {
			h, y := m.predict(p.x)
			d := p.weight * (p.hit - y)
			g.Readout[width] += d
			for j, v := range h {
				g.Readout[j] += d * v
				dh := d * m.Readout[j] * (1 - v*v)
				w := g.Hidden[j]
				for k, a := range p.x {
					w[k] += dh * a
				}
				w[n] += dh
			}
		}
		r := rate / (1 + float64(step)/epochs)
		m.Readout[width] += r * g.Readout[width]
		for j, w := range m.Hidden {
			m.Readout[j] += r * (g.Readout[j] - penalty*m.Readout[j])
			for i := 0; i < n; i++ {
				w[i] += r * (g.Hidden[j][i] - penalty*w[i])
			}
			w[n] += r * g.Hidden[j][n]
		}
	}
	return m, prior
}

func scores(full, pair, prior float64) dict {
	return dict{"brier": full, "two_ray_brier": pair, "pooled_brier": prior, "delta_vs_two_ray": full - pair, "delta_vs_pooled": full - prior}
}
func evaluate(rows []point, maps []string) dict {
	folds := dict{}
	var all, two, base float64
	for _, level := range maps {
		m, prior := fit(rows, level, false)
		b, _ := fit(rows, level, true)
		var a, t, pool, hits, n float64
		for _, p := range rows {
			if p.level != level {
				continue
			}
			_, y := m.predict(p.full[:])
			_, z := b.predict(p.pair[:])
			a += (y - p.hit) * (y - p.hit)
			t += (z - p.hit) * (z - p.hit)
			pool += (prior - p.hit) * (prior - p.hit)
			hits += p.hit
			n++
		}
		f := scores(a/n, t/n, pool/n)
		f["rows"], f["hits"], f["train_prior"] = n, hits, prior
		folds[level] = f
		all += a / n
		two += t / n
		base += pool / n
	}
	count := float64(len(maps))
	v := scores(all/count, two/count, base/count)
	v["folds"], v["maps"] = folds, len(maps)
	return v
}
func profile(data []byte) ([]byte, error) {
	rows, totals, err := parse(data)
	if err != nil {
		return nil, err
	}
	counts := map[string]int{}
	var maps []string
	var before int
	for _, n := range totals {
		before += n
	}
	for _, p := range rows {
		if counts[p.level] == 0 {
			maps = append(maps, p.level)
		}
		counts[p.level]++
	}
	if len(maps) < 2 {
		return nil, fmt.Errorf("need at least two maps after deduplication")
	}
	m, _ := fit(rows, "", false)
	return json.MarshalIndent(dict{
		"schema": "incursion-angular-cover-v1", "sha256": fmt.Sprintf("%x", sha256.Sum256(data)),
		"input_regions": before, "input_maps": totals, "duplicates": before - len(rows), "rows": len(rows), "maps": counts,
		"seed": seed, "epochs": epochs, "initial_rate": rate, "weight_decay": penalty, "layers": []int{16, width, 1}, "horizon_wu": horizon,
		"inputs":        "Eight opposing (near,far) ray pairs at 22.5 degree intervals, sorted lexicographically then flattened. Misses and distances beyond 16 wu map to 16. Transform each d to 2*log1p(d)/log1p(16)-1.",
		"target":        "One vertical hit within 16 wu per region. No vertical or identity features.",
		"deduplication": "Quarter-wu lateral ring modulo cyclic shifts and reflections, plus quarter-wu ceiling (65 if absent or beyond 16 wu). Keep lexicographically first map, bsp and id.",
		"training":      "Full-batch binary cross entropy. Hidden tanh and output sigmoid, trailing biases excluded from weight decay. Equal training weight per map then per retained region within map. Final weights use all retained maps.",
		"evaluation":    "Leave one whole map out and refit each predictor. Compare against training map-balanced hit rate and matched two-ray net at angle zero. Brier means are map-balanced. Negative deltas favour sixteen rays.",
		"validation":    evaluate(rows, maps), "weights": m,
	}, "", "  ")
}
func run() error {
	data, err := io.ReadAll(os.Stdin)
	if err != nil {
		return err
	}
	out, err := profile(data)
	if err != nil {
		return err
	}
	_, err = os.Stdout.Write(append(out, '\n'))
	return err
}
func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
