// Run go run train.go in the directory containing the Studio ray records.
// Estimate p(clearance bin, overhead hit | map faction). Conditioning on an
// observed lateral bin needs just one division. Map names never enter the net.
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

const seed = 21477
const bins = 6
const epochs = 600

var names = []string{"forerunner", "covenant", "human"}
var limits = []float64{1, 2, 4, 8}

type dict = map[string]any
type counts = [bins][2]int
type prob = [bins][2]float64
type point struct {
	mapName           string
	faction, bin, hit int
}
type net struct {
	Hidden  [8][4]float64
	Readout [bins * 2][9]float64
}

func (m *net) predict(f int) ([9]float64, prob) {
	var h [9]float64
	h[8] = 1
	for j, w := range m.Hidden {
		h[j] = math.Tanh(w[f] + w[3])
	}
	var y prob
	sum := 0.
	for j, w := range m.Readout {
		score := 0.
		for k, v := range h {
			score += w[k] * v
		}
		p := math.Exp(score)
		y[j/2][j%2] = p
		sum += p
	}
	for j := range y {
		y[j][0] /= sum
		y[j][1] /= sum
	}
	return h, y
}

type fit struct {
	Weights net
	Prior   float64
	ByBin   [bins]float64
	Samples [3]counts
	Maps    [3]int
}

func train(points []point, exclude string) fit {
	size := map[string]int{}
	var result fit
	for _, p := range points {
		if p.mapName != exclude {
			if size[p.mapName] == 0 {
				result.Maps[p.faction]++
			}
			size[p.mapName]++
			result.Samples[p.faction][p.bin][p.hit]++
		}
	}
	var target [3]prob
	var frac [3]float64
	var totals prob
	for _, p := range points {
		if p.mapName != exclude {
			weight := 1. / (float64(len(size)) * float64(size[p.mapName]))
			target[p.faction][p.bin][p.hit] += weight
			frac[p.faction] += weight
			totals[p.bin][p.hit] += weight
			result.Prior += weight * float64(p.hit)
		}
	}
	for b, v := range totals {
		result.ByBin[b] = result.Prior
		if v[0]+v[1] > 0 {
			result.ByBin[b] = v[1] / (v[0] + v[1])
		}
	}
	m := &result.Weights
	rng := rand.New(rand.NewSource(seed))
	for j := range m.Hidden {
		for f := 0; f < 3; f++ {
			if result.Maps[f] > 0 {
				m.Hidden[j][f] = .18 * rng.NormFloat64()
			}
		}
		m.Hidden[j][3] = .16 * rng.NormFloat64()
	}
	for j := range m.Readout {
		for k := range m.Readout[j] {
			m.Readout[j][k] = .15 * rng.NormFloat64()
		}
	}
	// Full-batch cross entropy with equal weight per map, mild shrinkage
	// towards the common intercept for factions represented on few maps.
	for step := 0; step < epochs; step++ {
		var delta net
		for f, w := range frac {
			if w > 0 {
				h, y := m.predict(f)
				for j, weights := range m.Readout {
					d := target[f][j/2][j%2] - w*y[j/2][j%2]
					for k, v := range h {
						delta.Readout[j][k] += d * v
						if k < 8 {
							dh := d * weights[k] * (1 - v*v)
							delta.Hidden[k][f] += dh
							delta.Hidden[k][3] += dh
						}
					}
				}
			}
		}
		rate := .35 / (1. + float64(step)/epochs)
		for j, w := range m.Hidden {
			for k, z := range w {
				m.Hidden[j][k] += rate * (delta.Hidden[j][k] - .003*z)
			}
		}
		for j, w := range m.Readout {
			for k, z := range w {
				m.Readout[j][k] += rate * (delta.Readout[j][k] - .003*z)
			}
		}
	}
	return result
}
func conditional(a [2]float64) float64 { return a[1] / (a[0] + a[1]) }
func square(x float64) float64         { return x * x }
func score(points []point, maps []string) any {
	if len(maps) < 2 {
		return nil
	}
	folds := map[string]any{}
	var brier, base, byBin, logLoss float64
	for _, mp := range maps {
		learned := train(points, mp)
		var e, pool, binOnly, nll float64
		n, nNew, nZero, positives := 0, 0, 0, 0
		for _, p := range points {
			if p.mapName == mp {
				_, pr := learned.Weights.predict(p.faction)
				obs := float64(p.hit)
				n++
				positives += p.hit
				if learned.Maps[p.faction] == 0 {
					nNew++
				}
				if learned.Samples[p.faction][p.bin] == [2]int{} {
					nZero++
				}
				e += square(conditional(pr[p.bin]) - obs)
				pool += square(learned.Prior - obs)
				binOnly += square(learned.ByBin[p.bin] - obs)
				nll -= math.Log(pr[p.bin][p.hit])
			}
		}
		r := float64(n)
		folds[mp] = dict{"rows": n, "hits": positives, "unseen_faction_rows": nNew, "unseen_faction_bin_rows": nZero, "train_prior": learned.Prior, "brier": e / r, "prior_brier": pool / r, "clearance_only_brier": binOnly / r, "joint_nll": nll / r}
		brier += e / r
		base += pool / r
		byBin += binOnly / r
		logLoss += nll / r
	}
	n := float64(len(maps))
	return dict{"folds": folds, "maps": len(maps), "brier": brier / n, "prior_brier": base / n, "clearance_only_brier": byBin / n, "joint_nll": logLoss / n}
}
func must(e error) {
	if e != nil {
		panic(e)
	}
}

func observations(data []byte) ([]point, map[string]int, []string) {
	var points []point
	byMap := map[string]int{}
	var maps []string
	seen := map[string]bool{}
	for i, line := range bytes.Split(data, []byte("\n")) {
		if len(bytes.TrimSpace(line)) == 0 {
			continue
		}
		var r map[string]json.RawMessage
		must(json.Unmarshal(line, &r))
		get := func(key string, out any) {
			raw, ok := r[key]
			if !ok {
				panic(fmt.Sprintf("missing %s at line %d", key, i+1))
			}
			must(json.Unmarshal(raw, out))
		}
		var mp, f string
		get("map", &mp)
		get("faction", &f)
		mp = strings.ToLower(strings.TrimSpace(mp))
		fi := -1
		for k, name := range names {
			if strings.EqualFold(name, f) {
				fi = k
			}
		}
		if mp == "" || fi < 0 {
			panic(fmt.Sprintf("invalid map or faction at line %d", i+1))
		}
		if _, ok := byMap[mp]; !ok {
			maps = append(maps, mp)
		}
		if id, ok := r["id"]; ok && string(id) != "null" {
			key := mp + "/" + string(id)
			if seen[key] {
				panic("duplicate sample " + key)
			}
			seen[key] = true
		}
		byMap[mp]++
		ray := func(key string) float64 {
			var v *float64
			get(key, &v)
			if v == nil {
				return math.Inf(1)
			}
			if *v < 0 {
				panic(fmt.Sprintf("negative distance at line %d", i+1))
			}
			return *v
		}
		d := math.Min(ray("left"), ray("right"))
		b := 0
		for _, cut := range limits {
			if d >= cut {
				b++
			}
		}
		if d > 16 {
			b++
		}
		hit := 0
		if ray("ceiling") <= 16 {
			hit = 1
		}
		points = append(points, point{mp, fi, b, hit})
	}
	if len(points) == 0 {
		panic("No Studio records. No model written.")
	}
	sort.Strings(maps)
	return points, byMap, maps
}

func main() {
	data, err := os.ReadFile("space.jsonl")
	must(err)
	points, byMap, maps := observations(data)
	validation := score(points, maps)
	final := train(points, "")
	profiles := map[string]any{}
	for f, name := range names {
		if final.Maps[f] == 0 {
			continue
		}
		_, joint := final.Weights.predict(f)
		var cover, width [bins]float64
		var covered float64
		for i, t := range joint {
			width[i] = t[0] + t[1]
			cover[i] = conditional(t)
			covered += t[1]
		}
		profiles[name] = dict{"maps": final.Maps[f], "counts": final.Samples[f], "joint": joint, "clearance": width, "cover_by_bin": cover, "cover": covered}
	}
	report := dict{"schema": "incursion-space-v1", "sha256": fmt.Sprintf("%x", sha256.Sum256(data)), "seed": seed, "epochs": epochs, "rows": len(points), "maps": byMap, "profiles": profiles, "validation": validation, "weights": final.Weights, "inputs": names,
		"clearance_bins_wu": []string{"[0,1)", "[1,2)", "[2,4)", "[4,8)", "[8,16]", "no side hit within 16 wu"}, "pair_order": []string{"no_ceiling_hit", "ceiling_hit"},
		"measurement": "Studio rays at sampled drawn collision surfaces. Nearest of two side hits at 0.6 wu elevation. Null is no hit. Only hits within 16 wu count, excluding distant map enclosing surfaces. Map faction is approximate. No estimate of absolute route width, walkability or accessibility.",
		"training":    "A single map faction one-hot input, tanh hidden layer, 12-way joint softmax with trailing biases. Clearance bin then ceiling hit varies fastest. Conditional cover uses only the observed clearance bin and faction. No ceiling distance, map identifier or rendered imagery enters the network. All observations within each map have equal weight and all maps have equal weight. Output weights are a final all-map refit.",
		"evaluation":  "Leave one entire map out, fitting a new network and both baselines on remaining maps. Brier scores for conditional ceiling hits. Prior is the mean map hit rate. Clearance-only frequency ignores faction and falls back to the training prior for unseen bins. Equal map averages. Null validation means only one map. Zero support bins are extrapolations. Nearby samples are correlated."}
	out, err := json.MarshalIndent(report, "", "  ")
	must(err)
	must(os.WriteFile("space-profile.json.tmp", append(out, '\n'), 0644))
	must(os.Rename("space-profile.json.tmp", "space-profile.json"))
	fmt.Printf("rows %d, maps %d, leave-one-map-out %v\n", len(points), len(maps), validation)
}
