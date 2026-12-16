// Run go run /path/to/main.go next to space.jsonl. Fit a scalar probability of
// nearby overhead cover from just the pair of local horizontal ray distances.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"math"
	"math/rand"
	"os"
	"sort"
	"strings"
)

const (
	seed    = 21477
	epochs  = 600
	rate    = .35
	penalty = .003
	horizon = 16
	width   = 6
)

type dict = map[string]any
type point struct {
	level string
	x     [2]float64
	bin   int
	hit   float64
}

func observe(level string, left, right, ceiling float64) point {
	if left > right {
		left, right = right, left
	}
	scale := func(d float64) float64 { return 2*math.Log1p(math.Min(d, horizon))/math.Log1p(horizon) - 1 }
	p := point{level: level, x: [2]float64{scale(left), scale(right)}}
	// Keep the original baseline's distinction between exactly 16 and no
	// hit within 16. The continuous model sees an identical saturated value.
	for _, cut := range [...]float64{1, 2, 4, 8} {
		if left >= cut {
			p.bin++
		}
	}
	if left > horizon {
		p.bin++
	}
	if ceiling <= horizon {
		p.hit = 1
	}
	return p
}
func parse(data []byte) ([]point, error) {
	var points []point
	seen := map[[2]string]bool{}
	for i, line := range bytes.Split(data, []byte("\n")) {
		if len(bytes.TrimSpace(line)) == 0 {
			continue
		}
		var row struct {
			Map                  string
			ID                   json.RawMessage
			Left, Right, Ceiling json.RawMessage
		}
		if err := json.Unmarshal(line, &row); err != nil {
			return nil, fmt.Errorf("line %d: %w", i+1, err)
		}
		level := strings.ToLower(strings.TrimSpace(row.Map))
		if level == "" {
			return nil, fmt.Errorf("missing map on line %d", i+1)
		}
		if len(row.ID) > 0 && string(row.ID) != "null" {
			key := [2]string{level, string(row.ID)}
			if seen[key] {
				return nil, fmt.Errorf("repeated sample on line %d", i+1)
			}
			seen[key] = true
		}
		var rays [3]float64
		for j, raw := range [...]json.RawMessage{row.Left, row.Right, row.Ceiling} {
			if string(raw) == "null" {
				rays[j] = math.Inf(1)
				continue
			}
			if err := json.Unmarshal(raw, &rays[j]); err != nil || rays[j] < 0 {
				return nil, fmt.Errorf("missing or invalid %s at line %d", [...]string{"left", "right", "ceiling"}[j], i+1)
			}
		}
		points = append(points, observe(level, rays[0], rays[1], rays[2]))
	}
	if len(points) == 0 {
		return nil, fmt.Errorf("no observations")
	}
	return points, nil
}

type net struct {
	Hidden  [width][3]float64
	Readout [width + 1]float64
}

func (m *net) predict(x [2]float64) ([width]float64, float64) {
	var h [width]float64
	z := m.Readout[width]
	for j, w := range m.Hidden {
		h[j] = math.Tanh(w[0]*x[0] + w[1]*x[1] + w[2])
		z += m.Readout[j] * h[j]
	}
	return h, 1 / (1 + math.Exp(-z))
}

type fit struct {
	weights  net
	prior    float64
	baseline [6]float64
}

func train(rows []point, exclude string) fit {
	size := map[string]int{}
	for _, p := range rows {
		if p.level != exclude {
			size[p.level]++
		}
	}
	if len(size) == 0 {
		panic("no training maps")
	}
	var result fit
	var counts [6][2]float64
	weight := make([]float64, len(rows))
	for i, p := range rows {
		if p.level == exclude {
			continue
		}
		w := 1 / (float64(len(size)) * float64(size[p.level]))
		weight[i] = w
		result.prior += w * p.hit
		counts[p.bin][int(p.hit)] += w
	}
	for b, a := range counts {
		result.baseline[b] = result.prior
		if sum := a[0] + a[1]; sum > 0 {
			result.baseline[b] = a[1] / sum
		}
	}
	m := &result.weights
	rng := rand.New(rand.NewSource(seed))
	for j := range m.Hidden {
		m.Hidden[j][0] = .5 * rng.NormFloat64()
		m.Hidden[j][1] = .5 * rng.NormFloat64()
		m.Readout[j] = .4 * rng.NormFloat64()
	}
	for step := 0; step < epochs; step++ {
		var g net
		for i, p := range rows {
			if weight[i] == 0 {
				continue
			}
			h, y := m.predict(p.x)
			d := weight[i] * (p.hit - y)
			g.Readout[width] += d
			for j, v := range h {
				g.Readout[j] += d * v
				dh := d * m.Readout[j] * (1 - v*v)
				g.Hidden[j][0] += dh * p.x[0]
				g.Hidden[j][1] += dh * p.x[1]
				g.Hidden[j][2] += dh
			}
		}
		r := rate / (1 + float64(step)/epochs)
		m.Readout[width] += r * g.Readout[width]
		for j, row := range m.Hidden {
			m.Readout[j] += r * (g.Readout[j] - penalty*m.Readout[j])
			for k := 0; k < 2; k++ {
				m.Hidden[j][k] += r * (g.Hidden[j][k] - penalty*row[k])
			}
			m.Hidden[j][2] += r * g.Hidden[j][2]
		}
	}
	return result
}
func evaluate(rows []point, maps []string) dict {
	if len(maps) < 2 {
		return nil
	}
	folds := dict{}
	var local, base float64
	for _, level := range maps {
		m := train(rows, level)
		var score, baseline, total, n float64
		for _, p := range rows {
			if p.level != level {
				continue
			}
			_, y := m.weights.predict(p.x)
			delta := y - p.hit
			score += delta * delta
			delta = m.baseline[p.bin] - p.hit
			baseline += delta * delta
			total += p.hit
			n++
		}
		score /= n
		baseline /= n
		folds[level] = dict{"rows": n, "hits": total, "brier": score, "clearance_only_brier": baseline, "brier_delta": score - baseline}
		local += score
		base += baseline
	}
	local /= float64(len(maps))
	base /= float64(len(maps))
	return dict{"maps": len(maps), "folds": folds, "brier": local, "clearance_only_brier": base, "brier_delta": local - base}
}
func profile(data []byte) ([]byte, error) {
	rows, err := parse(data)
	if err != nil {
		return nil, err
	}
	counts := map[string]int{}
	var maps []string
	for _, p := range rows {
		if counts[p.level] == 0 {
			maps = append(maps, p.level)
		}
		counts[p.level]++
	}
	sort.Strings(maps)
	report := dict{
		"schema": "incursion-local-cover-v1", "sha256": fmt.Sprintf("%x", sha256.Sum256(data)),
		"rows": len(rows), "maps": counts, "seed": seed, "epochs": epochs, "initial_rate": rate, "weight_decay": penalty,
		"layers": []int{2, width, 1}, "horizon_wu": horizon, "inputs": []string{"narrow", "broad"},
		"measurement": "Two opposing horizontal collision rays from 0.6 wu above a drawn floor candidate. Sort shortest first and cap each distance at 16 wu, replacing misses with 16. Transform each d to 2*log1p(d)/log1p(16)-1. Target is an upward collision hit within 16 wu of the floor. No faction, map, or ceiling distance enters inference.",
		"training":    "Hidden tanh and sigmoid output with trailing biases. Full-batch binary cross entropy. Equal weight per map and per row within each map. L2 penalty on non-bias weights. Rate = initial_rate / (1 + step/epochs), starting at step zero. Final weights use all maps.",
		"evaluation":  "Hold out each entire map. Refit both predictors on remaining maps with fixed settings. The baseline uses the training hit rate by nearest ray bin [0,1), [1,2), [2,4), [4,8), [8,16], or neither within 16 wu. Empty bins use the training prior. Brier scores average equally over maps. Negative delta favours the network. Nearby observations are correlated and cover does not establish indoor status or accessibility.",
		"validation":  evaluate(rows, maps), "weights": train(rows, "").weights,
	}
	return json.MarshalIndent(report, "", "  ")
}
func main() {
	data, err := os.ReadFile("space.jsonl")
	if err != nil {
		panic(err)
	}
	out, err := profile(data)
	if err != nil {
		panic(err)
	}
	if err = os.WriteFile("local-profile.json.tmp", append(out, '\n'), 0644); err != nil {
		panic(err)
	}
	if err = os.Rename("local-profile.json.tmp", "local-profile.json"); err != nil {
		panic(err)
	}
}
