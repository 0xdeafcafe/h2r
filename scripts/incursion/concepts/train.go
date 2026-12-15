// Offline study of term mentions in the concept inventory. No runtime inputs.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"math/rand"
	"os"
	"strings"
	"unicode"
)

const seed = 42177
const hidden = 6
const epochs = 240

var families = [...]string{"book", "h2", "h3"}
var factions = [...]string{"forerunner", "covenant", "human", "unknown"}

type lexicon struct{ Name, Terms string }

var contexts = [...]lexicon{
	{"land", "land ground rock rocks cliff cliffs valley hillside mountain ridge canyon gorge terrain plateau"},
	{"water", "water lake river sea shore coastal coastline beach wetland swamp waterfall waterfalls"},
	{"inside", "interior interiors inside indoor hall halls corridor corridors room rooms chamber cavern caves"},
	{"outside", "exterior outside outdoor sky clouds cloud forest jungle trees vegetation landscape"},
	{"urban", "street streets city urban settlement district districts industrial buildings"},
	{"space", "space ship ships orbital planet station hull spacecraft"},
}
var motifs = [...]lexicon{
	{"projecting_span", "span spans bridge bridges overhead underside cantilever cantilevered overhang overhangs suspended hanging projecting projects"},
	{"framing", "frame frames framed framing reveal reveals glimpse vista sightline sightlines silhouette silhouettes foreground backdrop"},
	{"verticality", "tall height heights vertical stacked elevated lower upper raised rising rise climb climbs stepped tower towers shaft"},
	{"circulation", "route routes road roads path paths trail walk walking foot approach approaches ramp ramps crossing crossings circulation passage passages return detour"},
	{"opening", "opening openings aperture apertures window windows door doors doorway doorways slot slots gap gaps portal portals threshold thresholds"},
}

const n = len(factions) + len(contexts)

type input = [n]float64
type output = [len(motifs)]float64
type observation struct {
	family string
	x      input
	y      output
}
type model struct {
	Hidden  [hidden][n + 1]float64
	Readout [len(motifs)][hidden + 1]float64
}
type inventory struct {
	Total, Secondary, Repeated, Used int
	SHA256                           string
}

func matches(words map[string]bool, vocabulary string) float64 {
	for _, t := range strings.Fields(vocabulary) {
		if words[t] {
			return 1
		}
	}
	return 0
}

func extract(data []byte) ([]observation, inventory, error) {
	var obs []observation
	inv := inventory{SHA256: fmt.Sprintf("%x", sha256.Sum256(data))}
	ids, urls, notes := map[string]bool{}, map[string]bool{}, map[string]bool{}
	for i, line := range bytes.Split(data, []byte("\n")) {
		if len(bytes.TrimSpace(line)) == 0 {
			continue
		}
		var r struct{ ID, Source, Text, Faction string }
		if e := json.Unmarshal(line, &r); e != nil {
			return nil, inv, fmt.Errorf("line %d: %w", i+1, e)
		}
		inv.Total++
		f, _, _ := strings.Cut(r.ID, "-")
		if (f != "book" && f != "h2" && f != "h3") || strings.Contains(r.Source, "encyclopedia/") {
			inv.Secondary++
			continue
		}
		tokens := strings.FieldsFunc(strings.ToLower(r.Text), func(c rune) bool { return !unicode.IsLetter(c) && !unicode.IsDigit(c) })
		k := strings.Join(tokens, " ")
		if k == "" || strings.TrimSpace(r.Source) == "" {
			return nil, inv, fmt.Errorf("line %d: empty note or source", i+1)
		}
		if ids[r.ID] || urls[r.Source] || notes[k] {
			inv.Repeated++
			continue
		}
		ids[r.ID], urls[r.Source], notes[k] = true, true, true
		o := observation{family: f}
		o.x[len(factions)-1] = 1
		for j, name := range factions {
			if r.Faction == name {
				o.x[len(factions)-1] = 0
				o.x[j] = 1
			}
		}
		words := map[string]bool{}
		for _, token := range tokens {
			words[token] = true
		}
		for j, c := range contexts {
			o.x[len(factions)+j] = matches(words, c.Terms)
		}
		for j, m := range motifs {
			o.y[j] = matches(words, m.Terms)
		}
		obs = append(obs, o)
	}
	inv.Used = len(obs)
	return obs, inv, nil
}

func (m model) predict(x input) ([hidden]float64, output) {
	var h [hidden]float64
	var y output
	for j, w := range m.Hidden {
		z := w[n]
		for k, a := range x {
			z += w[k] * a
		}
		h[j] = math.Tanh(z)
	}
	for i, w := range m.Readout {
		z := w[hidden]
		for j, v := range h {
			z += w[j] * v
		}
		y[i] = 1 / (1 + math.Exp(-z))
	}
	return h, y
}

func means(rows []observation) output {
	var p output
	for _, r := range rows {
		for j, b := range r.y {
			p[j] += b
		}
	}
	for i := range p {
		p[i] /= float64(len(rows))
	}
	return p
}

func fit(rows []observation) model {
	rng := rand.New(rand.NewSource(seed))
	var m model
	for j := range m.Hidden {
		for k := 0; k < n; k++ {
			m.Hidden[j][k] = .22 * rng.NormFloat64()
		}
	}
	for i, p := range means(rows) {
		m.Readout[i][hidden] = math.Log((p + .001) / (1 - p + .001))
	}
	for step := 0; step < epochs; step++ {
		var grad model
		for _, r := range rows {
			h, y := m.predict(r.x)
			for i, t := range r.y {
				d := (t - y[i]) / float64(len(rows))
				grad.Readout[i][hidden] += d
				for j, v := range h {
					grad.Readout[i][j] += d * v
					g := d * m.Readout[i][j] * (1 - v*v)
					grad.Hidden[j][n] += g
					for k, x := range r.x {
						grad.Hidden[j][k] += g * x
					}
				}
			}
		}
		for j, w := range grad.Hidden {
			for k, g := range w {
				m.Hidden[j][k] += .25 * g
			}
		}
		for i, w := range grad.Readout {
			for j, g := range w {
				m.Readout[i][j] += .25 * g
			}
		}
	}
	return m
}

type support struct {
	Rows, WithContext int
	Mentions          [len(motifs)]int
	Factions          [len(factions)]int
	Contexts          [len(contexts)]int
}

func summarize(rows []observation) (s support) {
	s.Rows = len(rows)
	for _, r := range rows {
		for i, v := range r.y {
			s.Mentions[i] += int(v)
		}
		for i := range factions {
			s.Factions[i] += int(r.x[i])
		}
		present := false
		for i := range contexts {
			v := r.x[len(factions)+i]
			s.Contexts[i] += int(v)
			present = present || v == 1
		}
		if present {
			s.WithContext++
		}
	}
	return
}

type score struct {
	Rows                  int
	Brier, PriorBrier     float64
	ByMotif, PriorByMotif output
}

func (s *score) add(y, p, prior output) {
	s.Rows++
	for j, t := range y {
		s.ByMotif[j] += (p[j] - t) * (p[j] - t)
		s.PriorByMotif[j] += (prior[j] - t) * (prior[j] - t)
	}
}
func (s score) mean() score {
	for j := range motifs {
		s.ByMotif[j] /= float64(s.Rows)
		s.PriorByMotif[j] /= float64(s.Rows)
		s.Brier += s.ByMotif[j] / float64(len(motifs))
		s.PriorBrier += s.PriorByMotif[j] / float64(len(motifs))
	}
	return s
}

type fold struct {
	Held        string
	Train, Test support
	Prior       output
	Score       score
}

func evaluate(rows []observation) ([]fold, score, error) {
	var folds []fold
	var pooled score
	for _, held := range families {
		var train, test []observation
		for _, r := range rows {
			if r.family == held {
				test = append(test, r)
			} else {
				train = append(train, r)
			}
		}
		if len(train) == 0 || len(test) == 0 {
			return nil, score{}, fmt.Errorf("empty split for %s", held)
		}
		m, p := fit(train), means(train)
		var scores score
		for _, r := range test {
			_, y := m.predict(r.x)
			scores.add(r.y, y, p)
			pooled.add(r.y, y, p)
		}
		folds = append(folds, fold{held, summarize(train), summarize(test), p, scores.mean()})
	}
	return folds, pooled.mean(), nil
}

func study(b []byte) ([]byte, error) {
	rows, inv, e := extract(b)
	if e != nil {
		return nil, e
	}
	folds, pooled, e := evaluate(rows)
	if e != nil {
		return nil, e
	}
	return json.MarshalIndent(map[string]any{
		"inventory": inv, "factions": factions, "contexts": contexts, "motifs": motifs, "seed": seed, "epochs": epochs,
		"support": summarize(rows), "folds": folds, "pooled_out_of_fold": pooled, "final_fit": fit(rows),
		"method": "One row per distinct original note. Binary faction indicators followed by context mentions, then six tanh units and independent sigmoid outputs. Bias last in each row. Seeded full-batch cross entropy. Each family held out once, compared to training-only mention rates per motif. Brier is mean squared error across notes and motifs, lower is better. Final weights use all rows after evaluation.",
		"limits": "The model estimates whether an annotator used a term. Silence gives no evidence that a feature is missing in the scene. Terms can occur in proposals, negations or unrelated senses. Labels are inferred and ambiguous. Related places and reviewer conventions can span families. No images, playable geometry or aesthetic ratings were evaluated.",
	}, "", "  ")
}
func main() {
	src := flag.String("in", "concept.jsonl", "study inventory")
	dst := flag.String("out", "motifs.json", "offline report")
	flag.Parse()
	b, e := os.ReadFile(*src)
	if e != nil {
		panic(e)
	}
	result, e := study(b)
	if e != nil {
		panic(e)
	}
	if e = os.WriteFile(*dst, append(result, '\n'), 0644); e != nil {
		panic(e)
	}
}
