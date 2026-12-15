// Score a balanced four-arm Studio Incursion audit from JSONL on stdin.
// Profile and seed shares are marginal sums of squares in a crossed design.
// The remainder includes their interaction. Constant features earn zero.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"io"
	"math"
	"os"
	"sort"
)

var profiles = []string{"neutral", "high", "low", "explorer", "yard", "deck"}
var arms = []string{"A", "B", "C", "D"}
var features = []string{"fork_span", "road_bend", "deck_offset", "walk_stretch", "rim_relief", "rim_asymmetry", "overhead"}

type dict = map[string]any
type key struct {
	Arm     string
	Seed    uint32
	Profile string
	Slot    int
}
type row struct {
	Layout     string
	Projection string
	Features   []float64
	Attempt    int
	Reserve    bool
}
type data map[key]row
type vector [7]float64

func read(r io.Reader) (data, []uint32, error) {
	rows := data{}
	seen := map[uint32]bool{}
	s := bufio.NewScanner(r)
	s.Buffer(nil, 1<<20)
	for n := 1; s.Scan(); n++ {
		var rec struct {
			Arm, Profile, Layout, Projection string
			Seed                             *uint32
			Slot                             int
			Attempt                          *int
			Reserve                          *bool
			Rejections                       []string
			Features                         []*float64
		}
		if err := json.Unmarshal(s.Bytes(), &rec); err != nil {
			return nil, nil, fmt.Errorf("row %d: %w", n, err)
		}
		if rec.Seed == nil || rec.Attempt == nil || rec.Reserve == nil || rec.Layout == "" || len(rec.Features) != 7 || *rec.Attempt < 0 || *rec.Attempt > 4 || *rec.Attempt != len(rec.Rejections) || (*rec.Attempt == 4) != *rec.Reserve {
			return nil, nil, fmt.Errorf("invalid audit row %d", n)
		}
		k := key{rec.Arm, *rec.Seed, rec.Profile, rec.Slot}
		if _, ok := rows[k]; ok {
			return nil, nil, fmt.Errorf("duplicate %+v", k)
		}
		if rec.Projection == "" || rec.Slot == 4 && rec.Layout != rec.Projection {
			return nil, nil, fmt.Errorf("invalid terminal projection in row %d", n)
		}
		x := row{rec.Layout, rec.Projection, make([]float64, 7), *rec.Attempt, *rec.Reserve}
		for i, v := range rec.Features {
			if v == nil || *v < 0 || *v > 1 {
				return nil, nil, fmt.Errorf("invalid %s in row %d", features[i], n)
			}
			x.Features[i] = *v
		}
		rows[k] = x
		seen[k.Seed] = true
	}
	if err := s.Err(); err != nil {
		return nil, nil, err
	}
	if len(seen) < 2 {
		return nil, nil, fmt.Errorf("need at least two seeds for held-out recovery")
	}
	var seeds []uint32
	for seed := range seen {
		seeds = append(seeds, seed)
	}
	sort.Slice(seeds, func(i, j int) bool { return seeds[i] < seeds[j] })
	for _, seed := range seeds {
		for _, a := range arms {
			for _, p := range profiles {
				for slot := 1; slot <= 4; slot++ {
					k := key{a, seed, p, slot}
					if _, ok := rows[k]; !ok {
						return nil, nil, fmt.Errorf("missing %+v", k)
					}
				}
			}
		}
	}
	if len(rows) != len(seeds)*len(arms)*len(profiles)*4 {
		return nil, nil, fmt.Errorf("unexpected arm, profile or slot")
	}
	return rows, seeds, nil
}
func sq(v float64) float64 { return v * v }

func slotMetrics(rows data, seeds []uint32, a string, slot int) (dict, bool, bool) {
	var mean, total, bySeed, byProfile vector
	seedMeans := make([]vector, len(seeds))
	profileMeans := make([]vector, len(profiles))
	layouts := map[string]int{}
	joint := make([]map[string]int, len(profiles))
	n := float64(len(seeds) * len(profiles))
	for i, p := range profiles {
		joint[i] = map[string]int{}
		for j, s := range seeds {
			r := rows[key{a, s, p, slot}]
			layouts[r.Layout]++
			joint[i][r.Layout]++
			for f, x := range r.Features {
				mean[f] += x / n
				seedMeans[j][f] += x / float64(len(profiles))
				profileMeans[i][f] += x / float64(len(seeds))
			}
		}
	}
	var bits float64
	for i, p := range profiles {
		for _, s := range seeds {
			r := rows[key{a, s, p, slot}]
			bits += math.Log2(float64(joint[i][r.Layout]*len(profiles))/float64(layouts[r.Layout])) / n
			for f, x := range r.Features {
				total[f] += sq(x - mean[f])
			}
		}
	}
	passing := 0
	for f := range mean {
		if total[f] < 1e-20 {
			continue
		}
		for _, v := range profileMeans {
			byProfile[f] += float64(len(seeds)) * sq(v[f]-mean[f]) / total[f]
		}
		for _, v := range seedMeans {
			bySeed[f] += float64(len(profiles)) * sq(v[f]-mean[f]) / total[f]
		}
		if byProfile[f] >= .25 {
			passing++
		}
	}
	return dict{"slot": slot, "profile_share": byProfile, "seed_share": bySeed, "features_passing": passing, "layout_bits": bits, "distinct_layouts": len(layouts)}, passing >= 4, bits >= .3
}

// Exclude every journey of the held seed from all centroids. Inputs use
// Studio's fixed normalization. Never classify on controls or profile names.
func recovery(rows data, seeds []uint32, a string, first int) float64 {
	sums := make([][4]vector, len(profiles))
	for i, p := range profiles {
		for _, s := range seeds {
			for slot := first; slot <= 4; slot++ {
				for f, x := range rows[key{a, s, p, slot}].Features {
					sums[i][slot-1][f] += x
				}
			}
		}
	}
	credit := 0.
	for _, s := range seeds {
		for i, p := range profiles {
			distances := make([]float64, len(profiles))
			best := math.Inf(1)
			for j, q := range profiles {
				for slot := first; slot <= 4; slot++ {
					held := rows[key{a, s, q, slot}].Features
					for f, x := range rows[key{a, s, p, slot}].Features {
						centroid := (sums[j][slot-1][f] - held[f]) / float64(len(seeds)-1)
						distances[j] += sq(x - centroid)
					}
				}
				best = math.Min(best, distances[j])
			}
			if distances[i] <= best+1e-12 {
				ties := 0
				for _, d := range distances {
					if d <= best+1e-12 {
						ties++
					}
				}
				credit += 1 / float64(ties)
			}
		}
	}
	return credit / float64(len(seeds)*len(profiles))
}

func failures(rows data, seeds []uint32, a string) (dict, bool) {
	places := 4 * len(seeds) * len(profiles)
	lo, hi, bad, rejected, reserved := places, 0, 0, 0, 0
	rates := map[string]float64{}
	for _, p := range profiles {
		count := 0
		for _, s := range seeds {
			for slot := 1; slot <= 4; slot++ {
				r := rows[key{a, s, p, slot}]
				if r.Attempt > 0 || r.Reserve {
					count++
				}
				rejected += r.Attempt
				if r.Reserve {
					reserved++
				}
			}
		}
		bad += count
		if count < lo {
			lo = count
		}
		if count > hi {
			hi = count
		}
		rates[p] = float64(count) / float64(4*len(seeds))
	}
	return dict{"places": places, "affected": bad, "rejections": rejected, "reserves": reserved, "affected_rate": float64(bad) / float64(places), "by_profile": rates}, bad*10 <= places && hi <= 2*lo
}

// Match novelty() in policy.rs. At slot four, compare old layouts
// without exits because the last destination has no outbound passage.
func variety(rows data, seeds []uint32, a string) (int, float64) {
	layouts := map[string]bool{}
	repeats := 0
	for _, s := range seeds {
		for _, p := range profiles {
			seen, projected := map[string]bool{}, map[string]bool{}
			repeated := false
			for slot := 1; slot <= 4; slot++ {
				r := rows[key{a, s, p, slot}]
				if seen[r.Layout] || slot == 4 && projected[r.Projection] {
					repeated = true
				}
				seen[r.Layout] = true
				projected[r.Projection] = true
				layouts[r.Layout] = true
			}
			if repeated {
				repeats++
			}
		}
	}
	return len(layouts), float64(repeats) / float64(len(seeds)*len(profiles))
}

func report(rows data, seeds []uint32) dict {
	out := dict{}
	for _, a := range arms {
		slots := []dict{}
		variance, layout := true, true
		for slot := 1; slot <= 4; slot++ {
			m, v, l := slotMetrics(rows, seeds, a, slot)
			slots = append(slots, m)
			if slot > 1 {
				variance = variance && v
				layout = layout && l
			}
		}
		acc := recovery(rows, seeds, a, 1)
		counts, reliable := failures(rows, seeds, a)
		distinct, repeat := variety(rows, seeds, a)
		out[a] = dict{
			"slots": slots, "recovery": acc, "later_recovery": recovery(rows, seeds, a, 2),
			"failures": counts, "distinct_layouts": distinct, "repeat_journey_rate": repeat,
			"passes": dict{"variance": variance, "layout": layout, "recovery": acc >= .5, "reliability": reliable},
		}
	}
	var delta vector
	same, n := 0, 0
	for _, s := range seeds {
		for _, p := range profiles {
			for slot := 1; slot <= 4; slot++ {
				x, y := rows[key{"A", s, p, slot}], rows[key{"D", s, p, slot}]
				if x.Layout == y.Layout {
					same++
				}
				for f, v := range x.Features {
					delta[f] += math.Abs(v - y.Features[f])
				}
				n++
			}
		}
	}
	for f := range delta {
		delta[f] /= float64(n)
	}
	return dict{"seeds": seeds, "features": features, "arms": out, "A_vs_D": dict{"layout_agreement": float64(same) / float64(n), "feature_mae": delta}}
}

func main() {
	rows, seeds, err := read(os.Stdin)
	if err == nil {
		enc := json.NewEncoder(os.Stdout)
		enc.SetIndent("", "  ")
		err = enc.Encode(report(rows, seeds))
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
