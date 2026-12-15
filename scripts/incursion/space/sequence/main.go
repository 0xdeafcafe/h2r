// Train a next-station cover model from Studio tunnel runs on stdin.
package main

import (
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
	width   = 5
	seed    = 29417
	epochs  = 400
	rate    = .35
	decay   = .004
)

type dict = map[string]any
type key struct {
	level string
	bsp   int
	run   string
}
type station struct {
	step     int
	geometry [3]float64
	covered  int
}
type input [7]float64
type sample struct {
	level  string
	x      input
	target int
}

// Labels identify how the sampler found a station. Only actual ray measurements
// can determine cover here, including when a station is outside the main span.
func measure(left, right, ceiling float64) station {
	scale := func(d float64) float64 {
		return 2*math.Log1p(math.Min(d, horizon))/math.Log1p(horizon) - 1
	}
	s := station{geometry: [3]float64{scale(math.Min(left, right)), scale(math.Max(left, right)), scale(ceiling)}}
	if ceiling <= horizon {
		s.covered = 1
	}
	return s
}

func parse(data []byte) ([]sample, int, error) {
	runs := map[key][]station{}
	var order []key
	for i, line := range bytes.Split(data, []byte("\n")) {
		if len(bytes.TrimSpace(line)) == 0 {
			continue
		}
		var r struct {
			Map, Run             string
			BSP, Step            *int
			Left, Right, Ceiling json.RawMessage
		}
		if err := json.Unmarshal(line, &r); err != nil {
			return nil, 0, fmt.Errorf("line %d: %w", i+1, err)
		}
		level := strings.ToLower(strings.TrimSpace(r.Map))
		run := strings.TrimSpace(r.Run)
		if level == "" || run == "" || r.BSP == nil || *r.BSP < 0 || r.Step == nil {
			return nil, 0, fmt.Errorf("line %d: expected map, bsp, run and step", i+1)
		}
		var d [3]float64
		for j, raw := range []json.RawMessage{r.Left, r.Right, r.Ceiling} {
			if string(raw) == "null" {
				d[j] = math.Inf(1)
				continue
			}
			if err := json.Unmarshal(raw, &d[j]); err != nil || d[j] < 0 {
				return nil, 0, fmt.Errorf("line %d: missing or invalid %s", i+1, []string{"left", "right", "ceiling"}[j])
			}
		}
		k := key{level, *r.BSP, run}
		if len(runs[k]) == 0 {
			order = append(order, k)
		}
		s := measure(d[0], d[1], d[2])
		s.step = *r.Step
		runs[k] = append(runs[k], s)
	}
	if len(order) == 0 {
		return nil, 0, fmt.Errorf("no tunnel runs")
	}
	var rows []sample
	for _, k := range order {
		stations := runs[k]
		sort.Slice(stations, func(i, j int) bool { return stations[i].step < stations[j].step })
		if len(stations) < 3 {
			return nil, 0, fmt.Errorf("run %v needs at least three stations", k)
		}
		for j := 1; j < len(stations); j++ {
			if stations[j].step != stations[j-1].step+1 {
				return nil, 0, fmt.Errorf("run %v has duplicate or missing steps near %d", k, stations[j].step)
			}
		}
		for j := 1; j < len(stations)-1; j++ {
			for _, dir := range []int{1, -1} {
				prev, cur, next := stations[j-dir], stations[j], stations[j+dir]
				var x input
				copy(x[:3], prev.geometry[:])
				copy(x[3:6], cur.geometry[:])
				x[6] = float64(cur.covered)
				rows = append(rows, sample{k.level, x, next.covered})
			}
		}
	}
	return rows, len(order), nil
}

type net struct {
	Hidden  [width][len(input{}) + 1]float64
	Readout [width + 1]float64
}

func (m *net) predict(x input) ([width]float64, float64) {
	var h [width]float64
	z := m.Readout[width]
	for j, w := range m.Hidden {
		v := w[len(x)]
		for k, d := range x {
			v += d * w[k]
		}
		h[j] = math.Tanh(v)
		z += m.Readout[j] * h[j]
	}
	return h, 1 / (1 + math.Exp(-z))
}

type fit struct {
	model      net
	transition [2]float64
}

func train(rows []sample, exclude string) fit {
	count := map[string]int{}
	for _, r := range rows {
		if r.level != exclude {
			count[r.level]++
		}
	}
	var f fit
	var mass [2]float64
	w := make([]float64, len(rows))
	for i, r := range rows {
		if r.level == exclude {
			continue
		}
		w[i] = 1 / float64(len(count)*count[r.level])
		state := int(r.x[6])
		mass[state] += w[i]
		f.transition[state] += w[i] * float64(r.target)
	}
	prior := (f.transition[0] + f.transition[1]) / (mass[0] + mass[1])
	for i, n := range mass {
		if n > 0 {
			f.transition[i] /= n
		} else {
			f.transition[i] = prior
		}
	}
	m := &f.model
	rng := rand.New(rand.NewSource(seed))
	for j := range m.Hidden {
		for k := range (input{}) {
			m.Hidden[j][k] = .4 * rng.NormFloat64()
		}
		m.Readout[j] = .4 * rng.NormFloat64()
	}
	for epoch := 0; epoch < epochs; epoch++ {
		var g net
		for i, r := range rows {
			if w[i] == 0 {
				continue
			}
			h, y := m.predict(r.x)
			d := w[i] * (float64(r.target) - y)
			g.Readout[width] += d
			for j, v := range h {
				g.Readout[j] += d * v
				dh := d * m.Readout[j] * (1 - v*v)
				for k, u := range r.x {
					g.Hidden[j][k] += dh * u
				}
				g.Hidden[j][len(r.x)] += dh
			}
		}
		lr := rate / (1 + float64(epoch)/epochs)
		m.Readout[width] += lr * g.Readout[width]
		for j := range m.Hidden {
			m.Readout[j] += lr * (g.Readout[j] - decay*m.Readout[j])
			for k := range (input{}) {
				m.Hidden[j][k] += lr * (g.Hidden[j][k] - decay*m.Hidden[j][k])
			}
			m.Hidden[j][len(input{})] += lr * g.Hidden[j][len(input{})]
		}
	}
	return f
}

func evaluate(rows []sample, maps []string) dict {
	folds := dict{}
	var model, baseline float64
	for _, level := range maps {
		f := train(rows, level)
		var b, t float64
		var n, hits int
		for _, r := range rows {
			if r.level != level {
				continue
			}
			_, p := f.model.predict(r.x)
			diff := p - float64(r.target)
			b += diff * diff
			diff = f.transition[int(r.x[6])] - float64(r.target)
			t += diff * diff
			n++
			hits += r.target
		}
		b /= float64(n)
		t /= float64(n)
		folds[level] = dict{"rows": n, "hits": hits, "brier": b, "transition_brier": t, "brier_delta": b - t, "training_transition": f.transition}
		model += b
		baseline += t
	}
	model /= float64(len(maps))
	baseline /= float64(len(maps))
	return dict{"folds": folds, "maps": len(maps), "brier": model, "transition_brier": baseline, "brier_delta": model - baseline}
}

func profile(data []byte) (dict, error) {
	rows, runs, err := parse(data)
	if err != nil {
		return nil, err
	}
	counts := map[string]int{}
	var levels []string
	for _, r := range rows {
		if counts[r.level] == 0 {
			levels = append(levels, r.level)
		}
		counts[r.level]++
	}
	if len(levels) < 2 {
		return nil, fmt.Errorf("whole-map validation requires at least two maps")
	}
	sort.Strings(levels)
	all := train(rows, "")
	return dict{
		"schema": "incursion-sequence-cover-v1", "sha256": fmt.Sprintf("%x", sha256.Sum256(data)),
		"maps": counts, "runs": runs, "rows": len(rows), "stations": len(rows)/2 + 2*runs,
		"step_wu": 2, "horizon_wu": horizon, "layers": []int{len(input{}), width, 1},
		"inputs":      []string{"previous_near", "previous_far", "previous_ceiling", "current_near", "current_far", "current_ceiling", "current_covered"},
		"measurement": "At each station sort the side rays. Replace misses with 16 and scale each distance to 2*log1p(min(d,16))/log1p(16)-1. Cover is 1 for a ceiling hit at or within 16 wu, otherwise 0. Predict cover one station ahead in both directions.",
		"seed":        seed, "epochs": epochs, "initial_rate": rate, "weight_decay": decay,
		"training":      "Full-batch binary cross entropy. Hidden tanh and sigmoid output, trailing biases. L2 on non-bias weights. Rate = initial_rate/(1+epoch/epochs) from epoch zero. Each map has equal total weight, split equally among its windows.",
		"evaluation":    "Leave one entire map out. Training transitions are probabilities of next cover given current [uncovered, covered], with training prior for unseen states. Average Brier scores equally over held-out maps. Negative delta favours the network. Exported weights fit all maps.",
		"sampling_bias": "Candidate tunnels favour sustained cover and include deliberately sampled mouths and open ends. Overlapping windows, reverse traversals and nearby runs are correlated. These probabilities do not estimate general route frequencies.",
		"weights":       all.model, "transition": all.transition, "validation": evaluate(rows, levels),
	}, nil
}

func run(in io.Reader, out io.Writer) error {
	data, err := io.ReadAll(in)
	if err != nil {
		return err
	}
	report, err := profile(data)
	if err != nil {
		return err
	}
	enc := json.NewEncoder(out)
	enc.SetIndent("", "  ")
	return enc.Encode(report)
}

func main() {
	if err := run(os.Stdin, os.Stdout); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
