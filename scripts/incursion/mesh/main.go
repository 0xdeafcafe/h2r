// Offline convex shape codec for Ick director.incursion geometry receipts.
package main

import (
	"encoding/json"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"strings"
)

type point [3]float64
type plane [4]float64
type profile [20]float64
type hull struct {
	Faces []struct {
		Material string
		Ring     []point
	}
	Planes []plane
}
type site struct {
	Instances []struct {
		ID    string
		Hulls []hull
	}
	Report struct {
		Design struct{ Kind, Scale, Exit, Side, Approach string }
		ToDeck []point `json:"to_deck"`
		Checks struct {
			Stores []point `json:"stores_walk"`
			Native struct {
				Surfaces []struct {
					Instance string
					Hull     int
				}
			} `json:"native_corridor"`
		}
	}
}

// The six axis planes come from the bounding box. Store the inset of
// each remaining edge and corner plane relative to the unit cube.
var dirs = func() (out []point) {
	for a := -1.; a <= 1; a++ {
		for b := -1.; b <= 1; b++ {
			for c := -1.; c <= 1; c++ {
				if a*a+b*b+c*c >= 2 {
					out = append(out, point{a, b, c})
				}
			}
		}
	}
	return
}()

func dot(a, b point) float64 { return a[0]*b[0] + a[1]*b[1] + a[2]*b[2] }

type shape struct {
	Mid, Half point
	Insets    profile
}

func measure(h hull) shape {
	lo, hi := point{1e9, 1e9, 1e9}, point{-1e9, -1e9, -1e9}
	for _, f := range h.Faces {
		for _, v := range f.Ring {
			for j, x := range v {
				lo[j] = min(lo[j], x)
				hi[j] = max(hi[j], x)
			}
		}
	}
	var s shape
	for j := range lo {
		s.Mid[j] = (hi[j] + lo[j]) / 2
		s.Half[j] = (hi[j] - lo[j]) / 2
		if s.Half[j] <= 0 {
			panic("degenerate hull")
		}
	}
	for i, n := range dirs {
		d := math.Inf(-1)
		for _, f := range h.Faces {
			for _, v := range f.Ring {
				for j := range v {
					v[j] = (v[j] - s.Mid[j]) / s.Half[j]
				}
				d = max(d, dot(v, n))
			}
		}
		s.Insets[i] = dot(n, n) - d
	}
	return s
}

// Convert supports back to unit-normal world planes. A bad prediction
// must remain visible to the evaluation, never silently replace it.
func (s shape) planes(p profile) []plane {
	var out []plane
	for i := range s.Mid {
		for _, sign := range []float64{-1, 1} {
			var a plane
			a[i] = sign
			a[3] = sign*s.Mid[i] + s.Half[i]
			out = append(out, a)
		}
	}
	for i, n := range dirs {
		if p[i] <= 0 {
			continue
		}
		d := dot(n, n) - p[i]
		for j := range n {
			n[j] /= s.Half[j]
		}
		k := math.Sqrt(dot(n, n))
		out = append(out, plane{n[0] / k, n[1] / k, n[2] / k, (d + dot(n, s.Mid)) / k})
	}
	return out
}

// Same capsule expansion as pathfind::incursion::blocks_walk.
func blocks(ps []plane, a, b point) bool {
	enter, exit := 0., 1.
	for _, p := range ps {
		dist := func(v point) float64 {
			return p[0]*v[0] + p[1]*v[1] + p[2]*(v[2]+.12) + min(0., p[2])*1.6 - p[3] - .55*math.Hypot(p[0], p[1])
		}
		u, v := dist(a), dist(b)
		if u > 0 && v > 0 {
			return false
		}
		if u > 0 {
			enter = max(enter, u/(u-v))
		} else if v > 0 {
			exit = min(exit, u/(u-v))
		}
		if enter > exit {
			return false
		}
	}
	return true
}

const latent = 6

type net struct {
	Enc  [latent]profile
	Dec  [latent]profile
	Bias profile
}

func (m *net) pass(x, target profile, lr float64) (y profile) {
	var z [latent]float64
	y = m.Bias
	for k, w := range m.Enc {
		for i, v := range w {
			z[k] += v * x[i]
		}
		z[k] = math.Tanh(z[k])
		for i, v := range m.Dec[k] {
			y[i] += v * z[k]
		}
	}
	if lr > 0 {
		var delta profile
		for i := range x {
			delta[i] = lr * (target[i] - y[i])
			m.Bias[i] += delta[i]
		}
		for k, h := range z {
			g := 0.
			for i, d := range delta {
				g += d * m.Dec[k][i]
				m.Dec[k][i] += d * h
			}
			for i, v := range x {
				m.Enc[k][i] += g * (1 - h*h) * v
			}
		}
	}
	for i := range y {
		y[i] = max(0., y[i])
	}
	return
}
func train(xs, targets []profile, seed int64) net {
	r := rand.New(rand.NewSource(seed))
	var m net
	for k := range m.Enc {
		for i := range m.Enc[k] {
			m.Enc[k][i] = r.NormFloat64() * .15
			m.Dec[k][i] = r.NormFloat64() * .15
		}
	}
	for epoch := 0; epoch < 300; epoch++ {
		for _, i := range r.Perm(len(xs)) {
			m.pass(xs[i], targets[i], .025/(1+float64(epoch)/60))
		}
	}
	return m
}
func key(x profile) (k [20]int) {
	for i, v := range x {
		k[i] = int(math.Round(1000 * v))
	}
	return
}
func mse(x, y profile) float64 {
	v := 0.
	for i, a := range x {
		v += (a - y[i]) * (a - y[i])
	}
	return v / 20
}
func must(err error) {
	if err != nil {
		panic(err)
	}
}
func save(path string, v any) {
	b, e := json.MarshalIndent(v, "", "  ")
	must(e)
	must(os.WriteFile(path, append(b, '\n'), 0644))
}
func main() {
	if len(os.Args) != 3 {
		panic("expected input directory and output directory")
	}
	var paths []string
	for _, kind := range []string{"freight", "landing", "shore"} {
		for _, scale := range []string{"compact", "wide"} {
			for _, exit := range []string{"pass", "tunnel"} {
				paths = append(paths, filepath.Join(os.Args[1], kind+"-"+scale+"-"+exit+".json"))
			}
		}
	}
	out := os.Args[2]
	must(os.MkdirAll(out, 0755))
	var sites []site
	var inputs, heldInputs, trainSet, testSet []profile
	seen := map[[20]int]struct{}{}
	for _, path := range paths {
		name := filepath.Base(path)
		data, e := os.ReadFile(path)
		must(e)
		var s site
		must(json.Unmarshal(data, &s))
		d := s.Report.Design
		if name != d.Kind+"-"+d.Scale+"-"+d.Exit+".json" || d.Side != "north" || d.Approach != "split" {
			panic("receipt mismatch " + name)
		}
		if len(s.Report.ToDeck) < 2 || len(s.Report.Checks.Stores) < 2 || len(s.Instances) == 0 || len(s.Report.Checks.Native.Surfaces) != 5 {
			panic("missing geometry or route in " + path)
		}
		sites = append(sites, s)
		for _, a := range s.Instances {
			for _, h := range a.Hulls {
				if len(h.Planes) < 4 || len(h.Faces) < 4 {
					panic("missing planes or faces")
				}
				if !architecture(h) {
					continue
				}
				sh := measure(h)
				x := sh.Insets
				input := condition(sh, h.Faces[0].Material)
				k := key(x)
				if _, ok := seen[k]; ok {
					continue
				}
				test := strings.HasPrefix(filepath.Base(path), "shore-")
				seen[k] = struct{}{}
				if test {
					heldInputs = append(heldInputs, input)
					testSet = append(testSet, x)
				} else {
					inputs = append(inputs, input)
					trainSet = append(trainSet, x)
				}
			}
		}
	}
	if len(trainSet) == 0 || len(testSet) == 0 {
		panic("need nonempty training and unique shore profiles")
	}
	var avg profile
	for _, x := range trainSet {
		for i, v := range x {
			avg[i] += v / float64(len(trainSet))
		}
	}
	var results []map[string]any
	for _, seed := range []int64{7, 29, 101} {
		m := train(trainSet, trainSet, seed)
		generator := train(inputs, trainSet, seed)
		completion := corners(trainSet, testSet, seed, out)
		var box, mean, learned, generated, nearest float64
		for j, x := range testSet {
			z := heldInputs[j]
			generated += mse(x, generator.pass(z, profile{}, 0))
			best := math.Inf(1)
			var ref profile
			for k, c := range inputs {
				if d := mse(z, c); d < best {
					best = d
					ref = trainSet[k]
				}
			}
			nearest += mse(x, ref)
			box += mse(x, profile{})
			mean += mse(x, avg)
			learned += mse(x, m.pass(x, profile{}, 0))
		}
		n := float64(len(testSet))
		results = append(results, map[string]any{"seed": seed, "box_mse": box / n, "mean_mse": mean / n, "codec_mse": learned / n, "generator_mse": generated / n, "nearest_mse": nearest / n})
		save(filepath.Join(out, fmt.Sprintf("net-%d.json", seed)), m)
		save(filepath.Join(out, fmt.Sprintf("generator-%d.json", seed)), generator)
		if seed == 7 {
			for j, s := range sites {
				name := filepath.Base(paths[j])
				if strings.HasPrefix(name, "shore-") {
					evaluate(s, filepath.Join(out, "codec-"+name), func(sh shape, mat string) profile { return m.pass(sh.Insets, profile{}, 0) })
					evaluate(s, filepath.Join(out, "gen-"+name), func(sh shape, mat string) profile { return generator.pass(condition(sh, mat), profile{}, 0) })
					evaluate(s, filepath.Join(out, "outline-"+name), func(sh shape, mat string) profile { return complete(completion, sh.Insets) })
				}
			}
		}
	}
	report := map[string]any{"sites": len(sites), "train_profiles": len(trainSet), "unique_shore_profiles": len(testSet), "runs": results}
	save(filepath.Join(out, "summary.json"), report)
	must(json.NewEncoder(os.Stdout).Encode(report))
}
func architecture(h hull) bool {
	mat := h.Faces[0].Material
	return strings.HasPrefix(mat, "starter/human_") || strings.HasPrefix(mat, "starter/forerunner_")
}

// No ring coordinates, instance identifiers or original corner cuts reach
// the conditional decoder. The builder supplies box dimensions and material.
func condition(sh shape, material string) (x profile) {
	for j, v := range sh.Half {
		x[j] = math.Tanh(math.Log(v) / 3)
		x[3+j] = math.Tanh(math.Log(v/sh.Half[(j+1)%3]) / 3)
	}
	for i, id := range []string{"human_concrete", "human_floor", "human_light", "human_metal", "human_trim", "human_wall", "forerunner_metal", "forerunner_panel", "forerunner_wall"} {
		if material == "starter/"+id {
			x[6+i] = 1
		}
	}
	x[15] = 1
	return
}

// A builder may specify three projected outlines without specifying how
// the planes meet in 3D. Hold out the eight diagonal corner measurements.
func outlines(x profile) profile {
	for i, n := range dirs {
		if dot(n, n) == 3 {
			x[i] = 0
		}
	}
	return x
}
func complete(m net, x profile) profile {
	y := m.pass(outlines(x), profile{}, 0)
	for i, n := range dirs {
		if dot(n, n) == 2 {
			y[i] = x[i]
		}
	}
	return y
}
func cornerError(x, y profile) float64 {
	var total float64
	for i, n := range dirs {
		if dot(n, n) == 3 {
			total += (x[i] - y[i]) * (x[i] - y[i])
		}
	}
	return total / 8
}
func corners(trainSet, testSet []profile, seed int64, out string) net {
	var inputs, targets []profile
	var avg profile
	for _, x := range trainSet {
		inputs = append(inputs, outlines(x))
		var t profile
		for i, v := range x {
			if dot(dirs[i], dirs[i]) == 3 {
				t[i] = v
				avg[i] += v / float64(len(trainSet))
			}
		}
		targets = append(targets, t)
	}
	m := train(inputs, targets, seed)
	var learned, mean, nearest, analytic float64
	for _, x := range testSet {
		q := outlines(x)
		best := math.Inf(1)
		var ref profile
		for j, p := range inputs {
			if d := mse(p, q); d < best {
				best = d
				ref = targets[j]
			}
		}
		// A corner cannot extend past any of its three projected edges.
		var lower profile
		for i, n := range dirs {
			if dot(n, n) == 3 {
				for j, e := range dirs {
					if dot(n, e) == 2 {
						lower[i] = max(lower[i], q[j])
					}
				}
			}
		}
		analytic += cornerError(x, lower)
		learned += cornerError(x, complete(m, x))
		mean += cornerError(x, avg)
		nearest += cornerError(x, ref)
	}
	n := float64(len(testSet))
	save(filepath.Join(out, fmt.Sprintf("corners-%d.json", seed)), map[string]any{"network": m, "mean_mse": mean / n, "nearest_mse": nearest / n, "edge_bound_mse": analytic / n, "corner_mse": learned / n})
	return m
}
