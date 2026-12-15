// Train a next-station area-change model from a single title and mode of navigation runs.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math"
	"math/rand"
	"os"
	"reflect"
	"sort"
	"strings"
)

const (
	threshold = 1.35
	width     = 6
	seed      = 5917
	epochs    = 350
	rate      = .3
	decay     = .004
)
const (
	opening = iota
	steady
	compression
)

const schema = "incursion-nav-composition-v2"
const nativeSource = "nav.pathfinding"
const botSource = "nav.bots"
const legacySource = "Studio Halo 2 native navigation"

var inputs = []string{"previous_area", "previous_degree", "current_area", "current_degree", "incoming_rise"}
var classes = []string{"opening", "steady", "compression"}
var layers = []int{len(input{}), width, 3}
var areaCuts = [...]float64{4, 8, 16, 24, 32, 40, 48}

type dict = map[string]any
type key struct {
	level string
	bsp   int
	run   string
}
type station struct {
	step   int
	area   float64
	degree int
	rise   float64
}
type input [5]float64
type sample struct {
	level       string
	x           input
	bin, target int
}

type cohort struct{ game, mode string }

func (q cohort) validate() error {
	if q.mode == "" && q.game == "halo2" {
		return nil
	}
	if (q.game != "halo1" && q.game != "halo2" && q.game != "halo3") || (q.mode != "sp" && q.mode != "mp") {
		return fmt.Errorf("specify both -game halo1|halo2|halo3 and -mode sp|mp, or omit both for legacy Halo 2")
	}
	return nil
}

func (q cohort) group(level string) string {
	// Keep campaign holdouts aligned with surfaces/train.go splitUnits.
	// Map aliases share a fold but retain distinct station and score records.
	if q.mode == "sp" {
		level = strings.TrimPrefix(level, "game/"+q.game+"/sp/")
		level = strings.TrimPrefix(level, q.game+"_")
		switch q.game + "/" + level {
		case "halo1/a10", "halo1/d40":
			return "a10+d40"
		case "halo1/a50", "halo1/d20":
			return "a50+d20"
		case "halo1/b40", "halo1/c40":
			return "b40+c40"
		case "halo2/03a_oldmombasa", "halo2/03b_newmombasa":
			return "03a_oldmombasa+03b_newmombasa"
		case "halo2/04a_gasgiant", "halo2/04b_floodlab":
			return "04a_gasgiant+04b_floodlab"
		case "halo2/00a_introduction", "halo2/07a_highcharity", "halo2/07b_forerunnership":
			return "00a_introduction+07a_highcharity+07b_forerunnership"
		case "halo2/08a_deltacliffs", "halo2/08b_deltacontrol":
			return "08a_deltacliffs+08b_deltacontrol"
		case "halo3/040_voi", "halo3/050_floodvoi", "halo3/110_hc":
			return "040_voi+050_floodvoi+110_hc"
		}
	}
	if q.game != "halo2" || q.mode == "mp" {
		return level
	}

	switch level {
	case "06a_sentinelwalls", "06b_floodzone":
		if q.mode == "sp" {
			return "06a_sentinelwalls+06b_floodzone"
		}
	case "07a_highcharity", "07b_forerunnership":
		return "07a_highcharity+07b_forerunnership"
	case "01a_tutorial", "01b_spacestation":
		return "01a_tutorial+01b_spacestation"
	case "05a_deltaapproach", "05b_deltatowers":
		return "05a_deltaapproach+05b_deltatowers"
	}
	return level
}

func features(level string, prev, cur station, reverse bool) sample {
	// Rise is stored on the destination of the forward edge. For reverse
	// traversal recover that same edge's slope from the previous station.
	rise := cur.rise
	if reverse {
		rise = -prev.rise
	}
	area := func(a float64) float64 { return math.Tanh(math.Log2(a) / 5) }
	degree := func(d int) float64 { return float64(min(d, 8))/4 - 1 }
	p := sample{level: level, target: steady, x: input{area(prev.area), degree(prev.degree), area(cur.area), degree(cur.degree), math.Tanh(rise)}}
	for _, cut := range areaCuts {
		if cur.area >= cut {
			p.bin++
		}
	}
	return p
}
func observe(level string, prev, cur, next station, reverse bool) sample {
	p := features(level, prev, cur, reverse)
	if next.area > threshold*cur.area {
		p.target = opening
	} else if next.area < cur.area/threshold {
		p.target = compression
	}
	return p
}

func (q cohort) stationsByRun(data []byte) (map[key][]station, []key, string, error) {
	if err := q.validate(); err != nil {
		return nil, nil, "", err
	}
	records := map[key][]station{}
	var keys []key
	var source string
	for i, line := range bytes.Split(data, []byte("\n")) {
		if len(bytes.TrimSpace(line)) == 0 {
			continue
		}
		var row struct {
			Game, Mode, Map, Run string
			Source               json.RawMessage
			BSP, Step, Degree    *int
			Area, Rise           *float64
		}
		if err := json.Unmarshal(line, &row); err != nil {
			return nil, nil, "", fmt.Errorf("line %d: %w", i+1, err)
		}
		if row.Game != q.game {
			return nil, nil, "", fmt.Errorf("line %d: expected explicit game %q, got %q", i+1, q.game, row.Game)
		}
		if row.Mode != q.mode {
			return nil, nil, "", fmt.Errorf("line %d: expected mode %q, got %q", i+1, q.mode, row.Mode)
		}
		// Native station rows predate the source field. An explicitly empty
		// or null source is malformed, not an omitted native tag.
		src := nativeSource
		if row.Source != nil {
			src = ""
			if err := json.Unmarshal(row.Source, &src); err != nil || (src != nativeSource && src != botSource) {
				return nil, nil, "", fmt.Errorf("line %d: invalid navigation source %s", i+1, row.Source)
			}
		}
		if q.mode == "" && src != nativeSource {
			return nil, nil, "", fmt.Errorf("line %d: legacy rows require native navigation", i+1)
		}
		if source != "" && src != source {
			return nil, nil, "", fmt.Errorf("line %d: mixed navigation sources %s and %s", i+1, source, src)
		}
		source = src
		level := strings.ToLower(strings.TrimSpace(row.Map))
		run := strings.TrimSpace(row.Run)
		if level == "" || run == "" || row.BSP == nil || *row.BSP < 0 || row.Step == nil || *row.Step < 0 ||
			row.Degree == nil || *row.Degree < 0 || row.Area == nil || *row.Area <= 0 || row.Rise == nil {
			return nil, nil, "", fmt.Errorf("line %d: invalid map, bsp, run, step, degree, area or rise", i+1)
		}
		k := key{level, *row.BSP, run}
		if len(records[k]) == 0 {
			keys = append(keys, k)
		}
		records[k] = append(records[k], station{*row.Step, *row.Area, *row.Degree, *row.Rise})
	}
	return records, keys, source, nil
}
func (q cohort) parse(data []byte) ([]sample, int, string, error) {
	records, keys, source, err := q.stationsByRun(data)
	if err != nil {
		return nil, 0, "", err
	}
	sort.Slice(keys, func(i, j int) bool {
		a, b := keys[i], keys[j]
		if a.level != b.level {
			return a.level < b.level
		}
		if a.bsp != b.bsp {
			return a.bsp < b.bsp
		}
		return a.run < b.run
	})
	var rows []sample
	for _, k := range keys {
		r := records[k]
		if len(r) < 3 {
			return nil, 0, "", fmt.Errorf("run %v needs three stations", k)
		}
		sort.Slice(r, func(i, j int) bool { return r[i].step < r[j].step })
		for i := 1; i < len(r); i++ {
			if r[i].step != r[i-1].step+1 {
				return nil, 0, "", fmt.Errorf("run %v has duplicate or missing steps near %d", k, r[i].step)
			}
		}
		for i := 1; i+1 < len(r); i++ {
			rows = append(rows, observe(k.level, r[i-1], r[i], r[i+1], false), observe(k.level, r[i+1], r[i], r[i-1], true))
		}
	}
	return rows, len(keys), source, nil
}

type probs [3]float64
type net struct {
	BaseLogits [len(areaCuts) + 1]probs
	Hidden     [width][len(input{}) + 1]float64
	Readout    [3][width + 1]float64
}

func (m *net) predict(x input, bin int) ([width]float64, probs) {
	var h [width]float64
	for j, w := range m.Hidden {
		z := w[len(x)]
		for k, a := range x {
			z += w[k] * a
		}
		h[j] = math.Tanh(z)
	}
	var p probs
	for j, w := range m.Readout {
		p[j] = w[width] + m.BaseLogits[bin][j]
		for k, a := range h {
			p[j] += w[k] * a
		}
	}
	peak := max(p[0], p[1], p[2])
	var sum float64
	for j, z := range p {
		p[j] = math.Exp(z - peak)
		sum += p[j]
	}
	for j := range p {
		p[j] /= sum
	}
	return h, p
}

type fit struct {
	model  net
	pooled probs
	area   [len(areaCuts) + 1]probs
}

func (q cohort) train(rows []sample, exclude string, plain bool) fit {
	count := map[string]int{}
	nTrain := 0
	for _, p := range rows {
		if q.group(p.level) != exclude {
			count[p.level]++
			nTrain++
		}
	}
	var f fit
	weights := make([]float64, len(rows))
	for i, p := range rows {
		if q.group(p.level) == exclude {
			continue
		}
		w := 1 / float64(len(count)*count[p.level])
		weights[i] = w
		f.pooled[p.target] += w
		f.area[p.bin][p.target] += w
	}
	for i, b := range f.area {
		mass := b[0] + b[1] + b[2]
		if !plain {
			// Restore window-count scale before adding one observation per class.
			n := float64(nTrain)
			for c, w := range b {
				f.model.BaseLogits[i][c] = math.Log((w*n + 1) / (mass*n + 3))
			}
		}
		if mass == 0 {
			f.area[i] = f.pooled
			continue
		}
		for j := range b {
			f.area[i][j] /= mass
		}
	}
	rng := rand.New(rand.NewSource(seed))
	m := &f.model
	for j := range m.Hidden {
		for k := 0; k < len(input{}); k++ {
			m.Hidden[j][k] = .35 * rng.NormFloat64()
		}
	}
	for j := range m.Readout {
		for k := 0; k < width; k++ {
			m.Readout[j][k] = .25 * rng.NormFloat64()
		}
	}
	for step := 0; step < epochs; step++ {
		var g net
		for i, p := range rows {
			if weights[i] == 0 {
				continue
			}
			h, y := m.predict(p.x, p.bin)
			var dh [width]float64
			for c, q := range y {
				d := -q
				if c == p.target {
					d++
				}
				d *= weights[i]
				for j, v := range h {
					g.Readout[c][j] += d * v
					dh[j] += d * m.Readout[c][j]
				}
				g.Readout[c][width] += d
			}
			for j, v := range h {
				d := dh[j] * (1 - v*v)
				for k, x := range p.x {
					g.Hidden[j][k] += d * x
				}
				g.Hidden[j][len(p.x)] += d
			}
		}
		lr := rate / (1 + float64(step)/epochs)
		update := func(w, g []float64) {
			for k, d := range g {
				if k < len(w)-1 {
					d -= decay * w[k]
				}
				w[k] += lr * d
			}
		}
		for j := range m.Hidden {
			update(m.Hidden[j][:], g.Hidden[j][:])
		}
		for j := range m.Readout {
			update(m.Readout[j][:], g.Readout[j][:])
		}
	}
	return f
}

func brier(p probs, target int) float64 {
	p[target]--
	return p[0]*p[0] + p[1]*p[1] + p[2]*p[2]
}

type scores struct{ network, area, pooled float64 }

func (s scores) report(n float64) dict {
	return dict{"brier": s.network / n, "area_brier": s.area / n, "pooled_brier": s.pooled / n,
		"delta_vs_area": (s.network - s.area) / n, "delta_vs_pooled": (s.network - s.pooled) / n}
}

// Validation only. Both predictors see the same training prior and examples.
type confusion [3][3]int
type classification struct {
	Precision probs     `json:"precision"`
	Recall    probs     `json:"recall"`
	F1        probs     `json:"f1"`
	MacroF1   float64   `json:"macro_f1"`
	Counts    confusion `json:"actual_by_predicted"`
}
type decisions [2][2]classification // rule, predictor

func choose(p, prior probs, balanced bool) int {
	best := -1.
	index := steady
	for c, v := range p {
		if balanced {
			if prior[c] == 0 {
				continue
			}
			v /= prior[c]
		}
		if v > best {
			index, best = c, v
		}
	}
	return index
}

func (d *decisions) observe(network, area, prior probs, target int) {
	for rule := range d {
		for i, p := range [2]probs{network, area} {
			d[rule][i].Counts[target][choose(p, prior, rule == 1)]++
		}
	}
}

// Average map-level metrics with equal map weights. Counts remain raw totals.
func (d *decisions) addMap(fold decisions, nMaps int) {
	ratio := func(a, b int) float64 {
		if b == 0 {
			return 0
		}
		return float64(a) / float64(b) / float64(nMaps)
	}
	for r := range d {
		for i := range d[r] {
			out := &d[r][i]
			m := fold[r][i].Counts
			for c := range m {
				var predicted, actual int
				for j := range m {
					actual += m[c][j]
					predicted += m[j][c]
					out.Counts[c][j] += m[c][j]
				}
				out.Precision[c] += ratio(m[c][c], predicted)
				out.Recall[c] += ratio(m[c][c], actual)
				f := ratio(2*m[c][c], actual+predicted)
				out.F1[c] += f
				out.MacroF1 += f / 3
			}
		}
	}
}
func (d decisions) report() dict {
	return dict{"ordinary": dict{"network": d[0][0], "area": d[0][1]}, "balanced": dict{"network": d[1][0], "area": d[1][1]}}
}

func (q cohort) evaluate(rows []sample, levels []string, plain bool) dict {
	folds := dict{}
	var total scores
	var summary decisions
	models := map[string]fit{}
	for _, level := range levels {
		name := q.group(level)
		f, ok := models[name]
		if !ok {
			f = q.train(rows, name, plain)
			models[name] = f
		}
		var s scores
		var predictions decisions
		var n float64
		var classes [3]int
		for _, p := range rows {
			if p.level != level {
				continue
			}
			_, y := f.model.predict(p.x, p.bin)
			if q.mode != "" {
				predictions.observe(y, f.area[p.bin], f.pooled, p.target)
			}
			s.network += brier(y, p.target)
			s.area += brier(f.area[p.bin], p.target)
			s.pooled += brier(f.pooled, p.target)
			n++
			classes[p.target]++
		}
		fold := s.report(n)
		fold["rows"], fold["group"], fold["class_counts"] = n, name, classes
		if q.mode != "" {
			var local decisions
			local.addMap(predictions, 1)
			fold["decisions"] = local.report()
			fold["training_prior"] = f.pooled
			summary.addMap(predictions, len(levels))
		}
		folds[level] = fold
		total.network += s.network / n
		total.area += s.area / n
		total.pooled += s.pooled / n
	}
	v := total.report(float64(len(levels)))
	if q.mode != "" {
		v["decisions"] = summary.report()
	}
	v["folds"], v["groups"], v["maps"] = folds, len(models), len(levels)
	return v
}

func (q cohort) profile(data []byte, plain bool) (dict, error) {
	rows, runs, source, err := q.parse(data)
	if err != nil {
		return nil, err
	}
	groups := map[string]bool{}
	counts := map[string]int{}
	var levels []string
	for _, p := range rows {
		if counts[p.level] == 0 {
			levels = append(levels, p.level)
		}
		counts[p.level]++
		groups[q.group(p.level)] = true
	}
	if len(groups) < 2 {
		return nil, fmt.Errorf("need at least two independent map groups")
	}
	all := q.train(rows, "", plain)
	architecture := "area-residual"
	if plain {
		architecture = "plain"
	}
	doc := dict{
		"schema": schema, "architecture": architecture, "base": "Add weights.BaseLogits[current area bin] to readout before softmax. Residual uses natural log class probabilities with Laplace +1 per class on equal-map weights scaled to training window count. Plain uses zero logits.", "game": q.game, "sha256": fmt.Sprintf("%x", sha256.Sum256(data)),
		"source": legacySource, "maps": counts, "runs": runs, "rows": len(rows), "stations": len(rows)/2 + 2*runs,
		"layers": layers, "seed": seed, "epochs": epochs, "initial_rate": rate, "weight_decay": decay,
		"inputs":    inputs,
		"transform": "tanh(log2(area)/5), min(degree,8)/4-1 and tanh(incoming rise). Reverse edges negate the forward incoming rise at the previous station.",
		"classes":   classes, "threshold": threshold, "area_cuts": areaCuts,
		"training":    "Full-batch cross entropy with equal weight per map then per directed window. Hidden tanh and softmax output with trailing biases. L2 on non-bias weights. Rate = initial_rate/(1+epoch/epochs) from epoch zero.",
		"evaluation":  "Hold out each entire map. The Delta, High Charity and tutorial/space station pairs each share their own fold. Compare training class frequencies overall and in current area bins with pooled fallback. Multiclass Brier sums squared class errors per window, then averages equally per map. Negative deltas favour the network.",
		"limitations": "Local connected walkable footprint and graph degree depend on sampling and tessellation. Changes do not establish room dimensions, route quality or player intent. Overlapping and reverse windows are correlated.",
		"weights":     all.model, "pooled": all.pooled, "conditioned": all.area, "validation": q.evaluate(rows, levels, plain),
	}
	if q.mode != "" {
		doc["mode"] = q.mode
		doc["source"] = source
		doc["evaluation"] = "Whole-map holdout with shared campaign locations grouped by game. Average per-map scores equally. Ordinary selects highest probability. Balanced selects highest probability relative to training class frequency, skipping classes absent in training. Ties use class order. Undefined precision or recall is zero. Negative Brier deltas favour the network."
	}
	return doc, nil
}
func (q cohort) run(in io.Reader, out io.Writer, plain bool) error {
	data, err := io.ReadAll(in)
	if err != nil {
		return err
	}
	report, err := q.profile(data, plain)
	if err != nil {
		return err
	}
	enc := json.NewEncoder(out)
	enc.SetIndent("", "  ")
	return enc.Encode(report)
}

// Fixed Go arrays silently truncate or pad malformed JSON arrays. Require the
// exact numeric shape emitted by the trainer before using any coefficient.
func (q cohort) load(data []byte, source string) (net, string, error) {
	var doc struct {
		Schema, Game, Mode, Architecture, Source string
		Inputs, Classes                          []string
		Layers                                   []int
		AreaCuts                                 []float64 `json:"area_cuts"`
		Threshold                                float64
		Weights                                  json.RawMessage
	}
	var m net
	if err := json.Unmarshal(data, &doc); err != nil {
		return m, "", err
	}
	if q.mode == "" {
		source = legacySource
	}
	if doc.Source != source {
		return m, "", fmt.Errorf("model source %q does not match expected %q", doc.Source, source)
	}
	if doc.Schema != schema || doc.Game != q.game || doc.Mode != q.mode || (doc.Architecture != "area-residual" && doc.Architecture != "plain") || doc.Threshold != threshold ||
		!reflect.DeepEqual(doc.Inputs, inputs) || !reflect.DeepEqual(doc.Classes, classes) || !reflect.DeepEqual(doc.Layers, layers) || !reflect.DeepEqual(doc.AreaCuts, areaCuts[:]) {
		return m, "", fmt.Errorf("incompatible game, mode or composition profile")
	}
	if err := json.Unmarshal(doc.Weights, &m); err != nil {
		return m, "", err
	}
	encoded, err := json.Marshal(m)
	if err != nil {
		return m, "", err
	}
	var original, decoded any
	if json.Unmarshal(doc.Weights, &original) != nil || json.Unmarshal(encoded, &decoded) != nil || !reflect.DeepEqual(original, decoded) {
		return m, "", fmt.Errorf("invalid weight dimensions or values")
	}
	if doc.Architecture == "plain" && m.BaseLogits != ([len(areaCuts) + 1]probs{}) {
		return m, "", fmt.Errorf("plain model has a nonzero prior")
	}
	return m, doc.Architecture, nil
}

func (q cohort) predict(model []byte, in io.Reader, out io.Writer) error {
	data, err := io.ReadAll(in)
	if err != nil {
		return err
	}
	records, keys, source, err := q.stationsByRun(data)
	if err != nil {
		return err
	}
	if len(keys) != 1 || len(records[keys[0]]) != 2 {
		return fmt.Errorf("need exactly two stations from the same map, BSP and run")
	}
	m, arch, err := q.load(model, source)
	if err != nil {
		return err
	}
	k := keys[0]
	a, b := records[k][0], records[k][1]
	step := b.step - a.step
	if step != 1 && step != -1 {
		return fmt.Errorf("steps must be adjacent in travel order")
	}
	p := features(k.level, a, b, step < 0)
	_, y := m.predict(p.x, p.bin)
	result := dict{"game": q.game, "architecture": arch, "map": k.level, "bsp": k.bsp, "run": k.run, "steps": [2]int{a.step, b.step}, "classes": classes, "probabilities": y, "area_bin": p.bin, "model_sha256": fmt.Sprintf("%x", sha256.Sum256(model))}
	if q.mode != "" {
		result["mode"] = q.mode
		result["source"] = source
	}
	return json.NewEncoder(out).Encode(result)
}

func main() {
	q := cohort{}
	flag.StringVar(&q.game, "game", "", "station source game (halo1, halo2 or halo3)")
	flag.StringVar(&q.mode, "mode", "", "station mode (sp or mp)")
	path := flag.String("predict", "", "model JSON to score two adjacent stations in travel order")
	plain := flag.Bool("plain", false, "omit the training-fold area prior")
	flag.Parse()
	explicit := false
	flag.Visit(func(f *flag.Flag) {
		if f.Name == "game" || f.Name == "mode" {
			explicit = true
		}
	})
	if !explicit {
		q.game = "halo2"
	} else if q.mode == "" {
		fmt.Fprintln(os.Stderr, "both -game and -mode required")
		os.Exit(1)
	}
	var err error
	if err = q.validate(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if flag.NArg() != 0 || (*plain && *path != "") {
		err = fmt.Errorf("use either -predict model.json or training mode with optional -plain")
	} else if *path != "" {
		var model []byte
		model, err = os.ReadFile(*path)
		if err == nil {
			err = q.predict(model, os.Stdin, os.Stdout)
		}
	} else {
		err = q.run(os.Stdin, os.Stdout, *plain)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
