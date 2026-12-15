// Run from the corpus directory with go run /path/to/train.go -save cells.json.
// Repeat in a clean directory with -replay cells.json. Both write profile.json.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"unicode"
)

type dict = map[string]any
type vec = [4]float64
type row struct {
	Game, Map, Material, Source, Text, Faction, ID string
	Mode, Basis                                    string
	Area                                           float64
}

var names = []string{"forerunner", "covenant", "human"}
var contexts = []string{"open", "covered"}

const seed = 42177

type sample struct {
	Group  string
	Cell   int
	Target vec
	Weight float64
	Direct int
	Rows   int
}
type network struct {
	Hidden  [10][6]float64
	Readout [4][11]float64
}

func norm(a vec) vec {
	n := 0.
	for _, v := range a {
		n += v
	}
	if n > 0 {
		for i := range a {
			a[i] /= n
		}
	}
	return a
}
func (m *network) pass(c int) ([6]float64, [11]float64, vec) {
	var x [6]float64
	x[c/2] = 1
	x[3+c%2] = 1
	x[5] = 1
	var h [11]float64
	h[10] = 1
	for j, w := range m.Hidden {
		for k, v := range w {
			h[j] += x[k] * v
		}
		h[j] = math.Tanh(h[j])
	}
	var y vec
	for i, w := range m.Readout {
		for j, v := range w {
			y[i] += h[j] * v
		}
		y[i] = math.Exp(y[i])
	}
	return x, h, norm(y)
}
func fit(samples []sample) network {
	rng := rand.New(rand.NewSource(seed))
	var m network
	for j := range m.Hidden {
		for k := range m.Hidden[j] {
			m.Hidden[j][k] = .24 * rng.NormFloat64()
		}
	}
	for i := range m.Readout {
		for j := range m.Readout[i] {
			m.Readout[i][j] = .24 * rng.NormFloat64()
		}
	}
	for epoch := 0; epoch < 750; epoch++ {
		var g network
		for _, s := range samples {
			x, h, y := m.pass(s.Cell)
			for i, t := range s.Target {
				d := (t - y[i]) * s.Weight
				for j, v := range h {
					g.Readout[i][j] += d * v
					if j < 10 {
						for k, u := range x {
							g.Hidden[j][k] += d * m.Readout[i][j] * (1 - v*v) * u
						}
					}
				}
			}
		}
		rate := .55 / (1 + float64(epoch)/750.)
		for j := range m.Hidden {
			for k := range m.Hidden[j] {
				m.Hidden[j][k] += rate * g.Hidden[j][k]
			}
		}
		for i := range m.Readout {
			for j := range m.Readout[i] {
				m.Readout[i][j] += rate * g.Readout[i][j]
			}
		}
	}
	return m
}

var roles = []string{"metal metals metallic alloy alloys iron steel titanium aluminium aluminum gunmetal brass bronze copper rusted plate plates grating grate", "masonry sandstone stone concrete brick bricks tile tiles marble granite plaster limestone pavement paved", "panel panels paneling panelling cladding plating fascia trim strips trimwork", "light lights lamp lamps lighting glow glowing luminescent luminous emissive fluorescent flourescent halogen"}
var hints = []string{"open outdoor outdoors exterior outside ext street streets sky daylight beach shore shoreline canyon cliff cliffs courtyard forest valley", "covered indoor indoors interior inside int ceiling ceilings tunnel tunnels hall hallway corridor corridors room chamber gallery cavern hangar"}

func words(s string) []string {
	return strings.FieldsFunc(strings.ToLower(s), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) })
}
func has(s, t string) bool { return strings.Contains(" "+s+" ", " "+t+" ") }
func classify(r row, game bool) (vec, int) {
	var a vec
	var marks [2]bool
	text := r.Text
	if game {
		text = r.Material
		// Split only these two compound names for the finish classifier.
		// Keep the full original material identity for deduplication.
		if r.Game == "halo3" && r.Basis == "context" && strings.TrimPrefix(r.Map, "halo3_") == "120_halo" {
			switch strings.ToLower(strings.ReplaceAll(text, "\\", "/")) {
			case "halo3/levels/solo/120_halo/shaders/halo_metalbeams", "halo3/levels/solo/120_halo/shaders/russel/120_metalbeams":
				text += " metal"
			}
		}
	}
	ts := words(text)
	for i, t := range ts {
		for j, h := range hints {
			marks[j] = marks[j] || has(h, t)
		}
		if !game && ((i > 0 && has("no without avoid never unlit pale bright warm cool soft white blue amber reflected natural sun", ts[i-1]) && has(roles[3], t)) || (i > 0 && has("no without avoid never", ts[i-1]))) {
			continue
		}
		if !game && has("strips trim plate plates", t) {
			continue
		}
		for j, h := range roles {
			if has(h, t) {
				a[j] = 1
			}
		}
	}
	if game {
		for _, t := range ts {
			if has("sky fog cloud clouds volume volumes water glass invisible decal decals", t) {
				return vec{}, -1
			}
		}
		if strings.HasSuffix(strings.ToLower(text), "steel light") {
			a[3] = 0
		}
		// Floodgate's "blown open" describes hull damage.
		if r.Game == "halo3" && strings.EqualFold(strings.ReplaceAll(text, "\\", "/"), "halo3/levels/solo/050_floodvoi/shaders/cov_blown_open_metal") {
			marks[0] = false
		}
		for _, j := range []int{3, 2, 1, 0} {
			if a[j] > 0 {
				a = vec{}
				a[j] = 1
				break
			}
		}
	}
	c := -1
	if marks[0] != marks[1] {
		if marks[0] {
			c = 0
		} else {
			c = 1
		}
	}
	return norm(a), c
}
func check(e error) {
	if e != nil {
		panic(e)
	}
}
func digest(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }
func kind(g string) int {
	if strings.HasPrefix(g, "game/") {
		return 0
	}
	return 1
}
func key(c int) string { return names[c/2] + "/" + contexts[c%2] }
func evaluate(samples []sample, m network, base vec) any {
	if len(samples) == 0 {
		return nil
	}
	var err, prior float64
	var groups = map[string]bool{}
	for _, s := range samples {
		groups[s.Group] = true
		_, _, y := m.pass(s.Cell)
		for i, t := range s.Target {
			err += math.Abs(y[i]-t) / 4
			prior += math.Abs(base[i]-t) / 4
		}
	}
	return dict{"mae": err / float64(len(samples)), "training_mean_mae": prior / float64(len(samples)), "group_cells": len(samples), "groups": len(groups)}
}

// Store only the group-cell totals before splitting, normalization or fitting.
// Neither the original rows nor their source paths enter the replay.
type aggregate struct {
	Version int                `json:"version"`
	Game    string             `json:"game,omitempty"`
	Mode    string             `json:"mode,omitempty"`
	Table   map[string]*sample `json:"table"`
	Keys    []string           `json:"keys"`
	Groups  [2][]string        `json:"groups"`
	Counts  map[string]int     `json:"counts"`
	Hashes  map[string]string  `json:"sha256"`
}

func collect(dir string) aggregate {
	return collectFor(dir, "")
}

func validGame(game string) bool {
	return game == "halo1" || game == "halo2" || game == "halo3"
}

func collectFor(dir, game string) aggregate {
	return collectSplit(dir, game, "")
}

func collectSplit(dir, game, mode string) aggregate {
	sources := map[string]string{}
	counts := map[string]int{}
	seen := map[string]bool{}
	table := map[string]*sample{}
	var keys []string
	var groups [2][]string
	added := map[string]bool{}
	paths := []string{"game.jsonl", "concept.jsonl"}
	version := 1
	if game != "" {
		version = 2
		paths = paths[:1]
		if mode != "" {
			version = 3
		}
	}
	for typ, path := range paths {
		b, e := os.ReadFile(filepath.Join(dir, path))
		if game == "" && os.IsNotExist(e) {
			counts[path+"/missing"]++
			continue
		}
		check(e)
		var selected bytes.Buffer
		for i, line := range bytes.Split(b, []byte("\n")) {
			if len(bytes.TrimSpace(line)) == 0 {
				continue
			}
			var r row
			if e := json.Unmarshal(line, &r); e != nil {
				panic(fmt.Sprintf("%s:%d %v", path, i+1, e))
			}
			if typ == 0 && (r.Mode != mode || mode != "" && r.Game != game) {
				panic(fmt.Sprintf("%s:%d unexpected game or mode", path, i+1))
			}
			if game != "" {
				if r.Game != game {
					continue
				}
				// The normalizer emits surveys/<game>/<map>.json. Refuse a
				// conflicting origin even when the row claims the right game.
				source := filepath.ToSlash(filepath.Clean(r.Source))
				if filepath.Base(filepath.Dir(source)) != game || filepath.Base(source) != r.Map+".json" {
					panic(fmt.Sprintf("%s:%d survey path disagrees with game or map", path, i+1))
				}
				selected.Write(line)
				selected.WriteByte('\n')
			}
			tag := path + "/"
			counts[tag+"total"]++
			f := -1
			for j, n := range names {
				if strings.EqualFold(r.Faction, n) {
					f = j
				}
			}
			var group, id string
			amount := 1.
			if typ == 0 {
				if r.Game == "" || r.Map == "" || r.Material == "" || r.Source == "" || r.Area <= 0 {
					counts[tag+"invalid"]++
					continue
				}
				group = "game/" + strings.ToLower(r.Game+"/"+r.Map)
				if mode != "" {
					group = "game/" + game + "/" + mode + "/" + strings.ToLower(r.Map)
					if f >= 0 && r.Basis != "token" && r.Basis != "context" {
						panic(fmt.Sprintf("%s:%d missing faction evidence", path, i+1))
					}
				}
				id = group + "/" + strings.ToLower(strings.ReplaceAll(r.Material, "\\", "/"))
				amount = r.Area
			} else {
				prefix, _, _ := strings.Cut(r.ID, "-")
				if !has("book h2 h3", prefix) || strings.Contains(r.Source, "encyclopedia/") {
					counts[tag+"secondary_excluded"]++
					continue
				}
				if r.Text == "" || r.Source == "" {
					counts[tag+"invalid"]++
					continue
				}
				group = "concept/" + prefix
				id = "text/" + strings.Join(words(r.Text), " ")
			}
			if f < 0 {
				counts[tag+"unknown_faction"]++
				continue
			}
			if seen[id] || typ == 1 && seen["url/"+r.Source] {
				counts[tag+"duplicates"]++
				continue
			}
			seen[id] = true
			if typ == 1 {
				seen["url/"+r.Source] = true
			}
			a, c := classify(r, typ == 0)
			if a == (vec{}) {
				counts[tag+"unclassified"]++
				continue
			}
			counts[tag+"eligible"]++
			if c < 0 {
				counts[tag+"ambiguous_context"]++
				amount /= 2
			}
			if !added[group] {
				groups[typ] = append(groups[typ], group)
				added[group] = true
			}
			for k := 0; k < 2; k++ {
				if c >= 0 && c != k {
					continue
				}
				cell := 2*f + k
				name := group + "/" + key(cell)
				s := table[name]
				if s == nil {
					s = &sample{Group: group, Cell: cell}
					table[name] = s
					keys = append(keys, name)
				}
				s.Rows++
				if c >= 0 {
					s.Direct++
				}
				s.Weight += amount
				for j, v := range a {
					s.Target[j] += v * amount
				}
			}
		}
		if game != "" {
			b = selected.Bytes()
		}
		sources[path] = digest(b)
	}
	sort.Strings(keys)
	return aggregate{version, game, mode, table, keys, groups, counts, sources}
}

var groupID = regexp.MustCompile(`^(game/[a-z0-9_-]+/[a-z0-9_-]+|concept/(book|h2|h3))$`)
var splitGroupID = regexp.MustCompile(`^game/halo[123]/(sp|mp)/[a-z0-9_-]+$`)

func (a aggregate) validate() error {
	pattern := groupID
	version := 2
	prefix := "game/" + a.Game + "/"
	if a.Mode != "" {
		if !validGame(a.Game) || (a.Mode != "sp" && a.Mode != "mp") || a.Counts["game.jsonl/invalid"] != 0 || a.Counts["game.jsonl/duplicates"] != 0 {
			return fmt.Errorf("invalid split surface aggregate")
		}
		pattern, version = splitGroupID, 3
		prefix += a.Mode + "/"
	}
	if a.Game != "" {
		if a.Version != version || !validGame(a.Game) || len(a.Hashes) != 1 || a.Hashes["game.jsonl"] == "" || len(a.Groups[1]) != 0 {
			return fmt.Errorf("invalid single-game surface aggregate")
		}
		for _, g := range a.Groups[0] {
			if !strings.HasPrefix(g, prefix) {
				return fmt.Errorf("group %q does not belong to %s", g, a.Game)
			}
		}
		for k, n := range a.Counts {
			if !strings.HasPrefix(k, "game.jsonl/") || n < 0 {
				return fmt.Errorf("invalid single-game count %q", k)
			}
		}
	} else if a.Version != 1 || len(a.Keys) == 0 {
		return fmt.Errorf("unsupported or empty surface aggregate")
	}
	if len(a.Keys) != len(a.Table) {
		return fmt.Errorf("inconsistent surface table")
	}
	for p, h := range a.Hashes {
		if _, err := hex.DecodeString(h); err != nil || len(h) != sha256.Size*2 || (p != "game.jsonl" && p != "concept.jsonl") {
			return fmt.Errorf("invalid source digest")
		}
	}
	sources := []string{"game.jsonl", "concept.jsonl"}
	groupRows := make(map[string]int)
	for t, gs := range a.Groups {
		for _, g := range gs {
			_, duplicate := groupRows[g]
			if duplicate || !pattern.MatchString(g) || kind(g) != t || a.Hashes[sources[t]] == "" {
				return fmt.Errorf("invalid group %q", g)
			}
			groupRows[g] = 0
		}
	}
	var totals [2]int
	for i, k := range a.Keys {
		s := a.Table[k]
		if s == nil || i > 0 && k <= a.Keys[i-1] || s.Cell < 0 || s.Cell >= 6 || k != s.Group+"/"+key(s.Cell) {
			return fmt.Errorf("invalid cell key %q", k)
		}
		if _, ok := groupRows[s.Group]; !ok || s.Rows <= 0 || s.Direct < 0 || s.Direct > s.Rows || s.Weight <= 0 {
			return fmt.Errorf("invalid cell support %q", k)
		}
		mass := 0.
		for _, v := range s.Target {
			if v < 0 {
				return fmt.Errorf("negative mass in %q", k)
			}
			mass += v
		}
		if math.Abs(mass-s.Weight) > 1e-9*s.Weight {
			return fmt.Errorf("inconsistent mass in %q", k)
		}
		groupRows[s.Group] += s.Rows
		totals[kind(s.Group)] += s.Rows
	}
	for g, n := range groupRows {
		if n == 0 {
			return fmt.Errorf("unused group %q", g)
		}
	}
	for t, path := range sources {
		if totals[t] != a.Counts[path+"/eligible"]+a.Counts[path+"/ambiguous_context"] {
			return fmt.Errorf("inconsistent row count for %s", path)
		}
	}
	return nil
}

func load(path string) (aggregate, error) {
	return loadFor(path, "")
}

func loadFor(path, game string) (aggregate, error) {
	return loadSplit(path, game, "")
}

func loadSplit(path, game, mode string) (aggregate, error) {
	var a aggregate
	b, err := os.ReadFile(path)
	if err != nil {
		return a, err
	}
	if err := json.Unmarshal(b, &a); err != nil {
		return a, err
	}
	if a.Game != game || a.Mode != mode {
		return a, fmt.Errorf("surface replay %q/%q does not match requested %q/%q", a.Game, a.Mode, game, mode)
	}
	return a, a.validate()
}

// A pair of missions can share floor geometry. Keep both maps on the
// same side of the split while retaining separate area totals and scores.
// The first member in seeded map order determines each unit's position.
func splitUnits(game string, groups []string) [][]string {
	var units [][]string
	index := map[string]int{}
	for _, g := range groups {
		id := g
		// In campaign-only fits group return visits to the same settings.
		// Both native and converted surveys can carry a game prefix.
		prefix := "game/" + game + "/sp/"
		if strings.HasPrefix(g, prefix) {
			stem := strings.TrimPrefix(strings.TrimPrefix(g, prefix), game+"_")
			switch game + "/" + stem {
			case "halo1/a10", "halo1/d40":
				id = "autumn"
			case "halo1/a50", "halo1/d20":
				id = "cruiser"
			case "halo1/b40", "halo1/c40":
				id = "control-room"
			case "halo3/040_voi", "halo3/050_floodvoi", "halo3/110_hc":
				id = "voi"
			}
			if game == "halo2" {
				id = "game/halo2/" + stem
				switch stem {
				case "03a_oldmombasa", "03b_newmombasa":
					id = "03ab"
				case "04a_gasgiant", "04b_floodlab":
					id = "04ab"
				case "00a_introduction":
					id = "07ab"
				case "08a_deltacliffs", "08b_deltacontrol":
					id = "08ab"
				}
			}
		}
		if game == "halo2" {
			switch id {
			case "game/halo2/01a_tutorial", "game/halo2/01b_spacestation":
				id = "01ab"
			case "game/halo2/05a_deltaapproach", "game/halo2/05b_deltatowers":
				id = "05ab"
			case "game/halo2/06a_sentinelwalls", "game/halo2/06b_floodzone":
				id = "06ab"
			case "game/halo2/07a_highcharity", "game/halo2/07b_forerunnership":
				id = "07ab"
			}
		}
		i, ok := index[id]
		if !ok {
			i = len(units)
			index[id] = i
			units = append(units, nil)
		}
		units[i] = append(units[i], g)
	}
	return units
}

func reportFor(a aggregate) dict {
	table, keys, groups, counts, sources := a.Table, a.Keys, a.Groups, a.Counts, a.Hashes
	held := map[string]bool{}
	for i, gs := range groups {
		gs = append([]string(nil), gs...)
		groups[i] = gs
		sort.Slice(gs, func(i, j int) bool {
			return digest([]byte(fmt.Sprint(seed, gs[i]))) < digest([]byte(fmt.Sprint(seed, gs[j])))
		})
		units := splitUnits(a.Game, gs)
		if len(units) > 1 {
			for _, unit := range units[:(len(units)+4)/5] {
				for _, g := range unit {
					held[g] = true
				}
			}
		}
	}
	var train, test []sample
	var byKind [2][]sample
	var trainN [2]int
	coverage := map[string]map[string]float64{}
	for c := 0; c < 6; c++ {
		coverage[key(c)] = map[string]float64{"train_groups": 0, "direct_context_groups": 0, "holdout_groups": 0, "area": 0, "concept_mass": 0}
	}
	for _, k := range keys {
		s := *table[k]
		s.Target = norm(s.Target)
		t := kind(s.Group)
		support := coverage[key(s.Cell)]
		if held[s.Group] {
			support["holdout_groups"]++
			support["holdout_rows"] += float64(s.Rows)
			support["holdout_direct_rows"] += float64(s.Direct)
			test = append(test, s)
			byKind[t] = append(byKind[t], s)
			continue
		}
		support["train_groups"]++
		support["train_rows"] += float64(s.Rows)
		support["direct_rows"] += float64(s.Direct)
		if s.Direct > 0 {
			support["direct_context_groups"]++
		}
		if t == 0 {
			support["area"] += s.Weight
			support["train_maps"]++
			support["direct_game_rows"] += float64(s.Direct)
		} else {
			support["concept_mass"] += s.Weight
			support["train_concept_families"]++
			support["direct_concept_rows"] += float64(s.Direct)
		}
		train = append(train, s)
		trainN[t]++
	}
	support := map[string]string{}
	direct := map[string]int{}
	unsupported := 0
	if a.Game != "" {
		for cell, c := range coverage {
			direct[cell] = int(c["direct_context_groups"])
			switch {
			case a.Mode != "" && c["train_groups"] > 0 && direct[cell] == 0:
				support[cell] = "indirect_only"
			case c["train_groups"] > 0:
				support[cell] = "trained"
			case c["holdout_groups"] > 0:
				support[cell] = "holdout_only"
			default:
				support[cell] = "absent"
			}
		}
		if len(train) == 0 {
			unavailable := dict{"game": a.Game, "available": false, "reason": "no eligible material rows", "support": support, "counts": counts, "sha256": sources}
			if a.Mode != "" {
				unavailable["mode"] = a.Mode
				unavailable["direct_context_groups"] = direct
			}
			return unavailable
		}
		scored := test[:0]
		for _, s := range test {
			if coverage[key(s.Cell)]["train_groups"] > 0 {
				scored = append(scored, s)
			} else {
				unsupported++
			}
		}
		test, byKind[0] = scored, scored
	}
	if len(train) == 0 {
		panic("No eligible observations. No model written.")
	}
	var base vec
	for i, s := range train {
		t := kind(s.Group)
		pool := 1.
		if trainN[1-t] > 0 {
			pool = []float64{.9, .1}[t]
		}
		w := pool / float64(trainN[t])
		train[i].Weight = w
		for j, v := range s.Target {
			base[j] += w * v
		}
	}
	m := fit(train)
	profiles := map[string]map[string]vec{}
	for f, n := range names {
		for k, name := range contexts {
			if a.Game != "" && coverage[key(f*2+k)]["train_groups"] == 0 {
				continue
			}
			if profiles[n] == nil {
				profiles[n] = map[string]vec{}
			}
			_, _, y := m.pass(f*2 + k)
			profiles[n][name] = y
		}
	}
	report := dict{"profiles": profiles, "roles": []string{"metal", "masonry", "panel", "light"}, "seed": seed, "sha256": sources, "counts": counts, "coverage": coverage, "weights": m, "held_out": held, "groups": groups, "baseline": base, "train": evaluate(train, m, base), "test": evaluate(test, m, base), "test_game": evaluate(byKind[0], m, base), "test_concept": evaluate(byKind[1], m, base),
		"method":      "Input is one-hot forerunner covenant human open covered with trailing bias. Hidden tanh 10 with trailing bias. Readout softmax 4. Full-batch cross entropy, 750 steps. Equal training group-cell weights within source, 90% game 10% concept when both available. Errors are unweighted mean absolute differences per group-cell-role vs pooled weighted training mean. Whole maps and book/h2/h3 families split independently by seeded SHA256 ordering. Bible and derived studies excluded. Repeated shader names may occur across maps.",
		"heuristics":  "Use explicit factions. Count unique map/material by area, excluding sky, volumes, water, glass and decals. Token priority light, panel, masonry, metal. Deduplicate original concept text and URLs and count each mentioned role once per observation, ignoring simple negations and selected light adjectives, ambiguous strips, trim and plates. These weak mentions are not area measurements. Context from token hints only. Row counts include ambiguous observations in both cells, direct counts exclude them. Conflicting or absent hints give half mass to both. Cells without direct context support are extrapolations. Output is conditional on classified surfaces only, not whole-map area or recommended emissive intensity.",
		"role_tokens": roles, "context_tokens": hints, "partial": len(sources) < 2}
	if a.Game != "" {
		report["game"], report["available"] = a.Game, true
		report["support"] = support
		report["unsupported_holdout_cells"] = unsupported
		report["partial"] = false
		for _, status := range support {
			if status != "trained" {
				report["partial"] = true
			}
		}
		method := "One game only. Input is one-hot forerunner covenant human open covered with trailing bias. Hidden tanh 10 with trailing bias. Readout softmax 4. Full-batch cross entropy, 750 steps. Equal training map-cell weights. Whole maps held out by seeded SHA256 ordering. Mean absolute differences per supported map-cell-role vs training mean. No concept data. Hash covers only selected game rows with LF terminators."
		if a.Game == "halo2" || a.Mode != "" {
			report["split_units"] = splitUnits(a.Game, groups[0])
			method += " Linked missions share a split unit ordered by its earliest seeded member. Hold out the first fifth of units rounded up when at least two exist."
		}
		if a.Mode != "" {
			report["mode"] = a.Mode
			report["direct_context_groups"] = direct
			method = "Independent " + a.Game + "/" + a.Mode + " fit. " + method + " Indirect-only cells use ambiguous training mass and remain in predictions and scoring."
		}
		report["method"] = method
		report["heuristics"] = "Unique map/material area for known factions. Exclude sky, volumes, water, glass and decals. Token priority light, panel, masonry, metal. Missing or conflicting context hints give half mass to both settings. Direct counts exclude such rows. Omit cells without training support from predictions and evaluation. Shared shaders can recur across maps."
	}
	return report
}

func writeJSON(path string, value any) error {
	b, err := json.MarshalIndent(value, "", "  ")
	if err != nil {
		return err
	}
	if err := os.WriteFile(path+".tmp", append(b, '\n'), 0644); err != nil {
		return err
	}
	return os.Rename(path+".tmp", path)
}

func main() {
	game := flag.String("game", "", "isolate material surveys for halo1, halo2 or halo3")
	mode := flag.String("mode", "", "require isolated sp or mp material rows for the selected game")
	dir := flag.String("corpus", ".", "directory containing source JSONL files")
	replay := flag.String("replay", "", "fit from aggregate JSON instead of reading source rows")
	save := flag.String("save", "", "write the aggregate JSON before fitting")
	flag.Parse()
	flag.Visit(func(f *flag.Flag) {
		if f.Name == "mode" && (!validGame(*game) || (*mode != "sp" && *mode != "mp")) {
			fmt.Fprintln(os.Stderr, "-mode requires -game and must be sp or mp")
			os.Exit(2)
		}
		if f.Name == "game" && !validGame(*game) {
			fmt.Fprintln(os.Stderr, "-game must be halo1, halo2 or halo3")
			os.Exit(2)
		}
	})
	var a aggregate
	if *replay != "" {
		var err error
		a, err = loadSplit(*replay, *game, *mode)
		check(err)
	} else {
		a = collectSplit(*dir, *game, *mode)
		check(a.validate())
	}
	if *save != "" {
		check(writeJSON(*save, a))
	}
	report := reportFor(a)
	check(writeJSON("profile.json", report))
	fmt.Printf("rows %v\ntraining %v\nholdout %v\ncoverage %v\n", a.Counts, report["train"], report["test"], report["coverage"])
}
