// Run from the repository root with go run scripts/incursion/eras/concept.go.
// Inputs are private text studies. The output contains aggregate observations
// and an attribution ledger. No source pixels or prose enter the models.
package main

import (
	"bufio"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"math"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
)

type note struct{ ID, Source, Text, Faction string }
type record struct {
	Use       string   `json:"use"`
	ID        string   `json:"id"`
	Game      string   `json:"game,omitempty"`
	Evidence  string   `json:"evidence,omitempty"`
	Group     string   `json:"group,omitempty"`
	Host      string   `json:"host,omitempty"`
	Occupants []string `json:"occupants,omitempty"`
	Setting   string   `json:"setting,omitempty"`
	Mentions  []string `json:"mentions,omitempty"`
	Exclude   string   `json:"exclude,omitempty"`
	InCorpus  bool     `json:"in_corpus"`
}
type term struct {
	name string
	re   *regexp.Regexp
}

func words(name, s string) term { return term{name, regexp.MustCompile(`(?i)\b(?:` + s + `)\b`)} }

var terms = []term{
	// A drawing's page layout, a static framed view or a hanging object
	// alone cannot establish rise, a reveal or projecting cover.
	words("overhead", "overhang(s|ing)?|underside|projects past (its )?supports|landing projects from|folds under itself|overhead|beneath (the )?(paired )?(upper )?(routes?|bridges?|decks?)|ceiling(s)?"),
	words("silhouette", "silhouette(s)?|skyline|spire(s)?|blade(s)?|shaft|tower|peak|outline(s)?"),
	words("gap", "gap(s)?|opening(s)?|slot(s)?|window(s)?|door(s|ways)?|sky between|recess(es)?|mouths"),
	words("support", "support(s)?|base with|sloped foot|pier(s)?|beam(s)?|leg(s)?|rib(s|bed)?|fin(s)?|brace(s)?|pillar(s)?|upright(s)?|rests on"),
	words("height", "high (shelf|mass)|tall(er)?|elevated|numbered elevations|height(s)?|(upper|lower) (central )?(crossing|routes?|return|floor)|raised (floors?|strips?)|stacked bays|edge above|field below|shelves and below|steep bank|summit|ascents|terraces|level changes"),
	words("reveal", "reveal(s)?|hides (part of )?(the )?(upper )?route|shows over the hill|exposes (the )?(narrow )?passage"),
	words("shelter", "shelter(s|ed)?|canop(y|ies)|awning(s)?|tent(s)?|roof(s)?|hangar(s)?|cave(s)?"),
	words("ecology", "tree(s)?|growth|grasses|grass|grove|forest|woods|wooded|moss(y)?|plant(ed|s)|vine(s)?|garden|trunks|overgrown|landscaped"),
	words("route", "span(s)?|street(s)?|path(s)?|crossing(s)?|passage(s)?|track|bridge(s)?|road(s)?|route(s)?|approach|ramp(s)?|stairs|return|trail|climbs|tunnels?|landing(s)?|links?"),
	words("field_occupation", "dropship|marines|human base|camp(s)?|crowd|elite(s)?|human and covenant craft"),
	words("camp", "camp(s)?|encampment(s)?|tent(s)?|bivouac"),
	words("built_surface", "slab(s)?|panels?|floor(s)?|paving|concrete|plaster|hull|steel|metal"),
	words("lighting", "light(s|ing)?|lamps?|lit|glow|shadow(s)?|haze|display(s)?"),
}
var settings = []term{
	words("water", "water(s|course|falls|side)?|lake|sea|shore(line)?|inlet|offshore|river(side)?|stream(s)?|pool(s)?"),
	words("interior", "indoor(s)?|inside|interior|room(s)?|hall(s)?|chamber(s)?|ceiling(s)?|cavern|tunnel(s)?"),
	words("terrain", "cliff(s)?|ground|grass|hill(s)?|valley|rock|slope|ridge|bank(s)?|tree(s)?|trunks|landscape|ravine|field|shoreline"),
}

func observe(r *record, text string) {
	if r.Host == "" {
		r.Host = "unknown"
	}
	r.Setting = "unknown"
	for _, s := range settings {
		if s.re.MatchString(text) {
			r.Setting = s.name
			break
		}
	}
	for _, m := range terms {
		if m.re.MatchString(text) {
			r.Mentions = append(r.Mentions, m.name)
		}
	}
}
func must(err error) {
	if err != nil {
		panic(err)
	}
}
func check(ok bool, id string) {
	if !ok {
		panic("unverified input: " + id)
	}
}
func read(path string) string { b, e := os.ReadFile(path); must(e); return string(b) }
func tsv(path string, lo, hi int) map[int][]string {
	lines := strings.Split(strings.TrimSpace(read(path)), "\n")
	rows := map[int][]string{}
	for _, line := range lines[1:] {
		f := strings.Split(line, "\t")
		check(len(f) == 5, path)
		i, e := strconv.Atoi(f[0])
		must(e)
		check(i >= lo && i <= hi && rows[i] == nil && f[1] != "" && f[4] != "", path+" "+f[0])
		rows[i] = f
	}
	check(len(rows) == hi-lo+1, path)
	return rows
}

// A title identifies only the named frame. Adjacent art on the same page
// gets no implied attribution. The book's page numbers are just join keys.
func book(r *record, s string) {
	var text string
	frame := func(marker string) string {
		_, tail, ok := strings.Cut(s, marker)
		check(ok, r.ID)
		x, _, _ := strings.Cut(tail, ".")
		return marker + x
	}
	switch r.ID {
	case "book-032":
		if !strings.Contains(s, "Lower capture from the second game. The sergeant on large stone paving slabs") {
			r.Exclude = "unverified frame"
			return
		}
		r.Game = "halo2"
		r.Group = "SergeantPaving"
		r.Evidence = "Lower capture from the second game"
		r.Occupants = []string{"human"}
		text = "Sergeant on large stone paving slabs in raking warm light with a hard diagonal shadow, a plain concrete wall behind"
	case "book-046":
		if !strings.Contains(s, "early Halo 2 shot in a dark alley on an Earth level") {
			r.Exclude = "mixed titles"
			return
		}
		r.Game = "halo2"
		r.Group = "EarthAlley"
		r.Evidence = "Lower inset caption, early Halo 2 Earth level"
		r.Host = "human"
		r.Occupants = []string{"covenant"}
		text = "Jackal on grey paving in a dark alley"
	case "book-077":
		r.Game = "halo2"
		r.Group = "Headlong"
		r.Evidence = "Halo 2 map Headlong"
		r.Host = "human"
		text = frame("Small blue plan of the Halo 2 map Headlong")
	case "book-078":
		check(strings.Contains(s, "Folio 63. Full-page Eddie Smith painting.") && strings.Contains(s, "tall narrow grey blade"), r.ID)
		r.Game = "halo2"
		r.Group = "Smith63"
		r.Evidence = "Matching folio 63 print caption Halo 2 Concept Art by Eddie Smith"
		r.Host = "forerunner"
		text = s
	case "book-081":
		r.Game = "halo2"
		r.Group = "BurialMounds"
		r.Evidence = "Burial Mounds screenshot"
		text = frame("Screenshot of Burial Mounds")
	case "book-085":
		if !strings.Contains(s, "Two screenshots of the Pillar of Autumn bridge:") {
			r.Exclude = "mixed titles"
			return
		}
		r.Game = "halo1"
		r.Group = "Autumn"
		r.Evidence = "Pillar of Autumn bridge screenshots only, CE opening"
		r.Host = "human"
		text = frame("dark room, dense small amber")
	case "book-087":
		r.Game = "halo1"
		r.Group = "BloodGulch"
		r.Evidence = "Blood Gulch upper frame only"
		text = strings.TrimPrefix(frame("Upper screenshot of Blood Gulch"), "Upper screenshot of Blood Gulch: ")
	case "book-088":
		r.Game = "halo2"
		r.Group = "Waterworks"
		r.Evidence = "Waterworks screenshot"
		r.Host = "forerunner"
		text = strings.ReplaceAll(frame("Waterworks screenshot"), "lower right", "")
	case "book-135":
		check(strings.Contains(frame("Panoramic H1 screenshot"), "Covenant craft on grass by a shore"), r.ID)
		r.Game = "halo1"
		r.Group = "H1shore"
		r.Evidence = "Panoramic H1 screenshot"
		text = "Human and Covenant craft on grass by a shore"
		r.Occupants = []string{"human", "covenant"}
	case "book-152":
		check(strings.Contains(s, "Halo 2 E3 2003 demo") && strings.Contains(s, "Elite"), r.ID)
		r.Game = "halo2"
		r.Group = "E3demo"
		r.Evidence = "Halo 2 E3 2003 demo"
		r.Occupants = []string{"covenant"}
		text = "Elite occupants in " + frame("a sunken court")
	default:
		r.Exclude = "no uniquely titled environment observation"
		return
	}
	observe(r, text)
}
func filename(link string) string {
	name, e := url.PathUnescape(filepath.Base(link))
	must(e)
	return strings.TrimPrefix(name, "File:")
}

var groupName = regexp.MustCompile(`(_.*|DesignDoc.*|PaperSketch.*|Whiteboard.*|JungleSketch.*)$`)

func gallery(r *record, f []string, link string, n note) {
	prefix := strings.ToUpper(r.ID[:2]) + "_"
	name := filename(link)
	check(strings.HasPrefix(name, prefix) && filename(f[1]) == name, r.ID)
	r.Game = "halo" + r.ID[1:2]
	r.Evidence = prefix + " gallery title"
	if strings.HasPrefix(f[4], "Exclud") {
		r.Exclude = "non-environment study"
		return
	}
	check(n.ID == r.ID && n.Source == f[1], r.ID)
	switch r.ID {
	case "h2-027", "h2-028", "h2-029", "h2-030", "h2-031", "h2-032", "h2-034", "h3-025", "h3-039", "h3-048", "h3-061":
		r.Exclude = "rules, narrative or external reference"
		return
	}
	title := strings.TrimSuffix(name[3:], filepath.Ext(name))
	r.Group = groupName.ReplaceAllString(title, "")
	switch r.ID {
	case "h3-014":
		r.Group = "Sandtrap"
	case "h3-028":
		r.Group = "Grandfatherlands"
	case "h3-056":
		r.Group = "Grandfatherlands"
	case "h3-063", "h3-066":
		r.Group = "Voi"
	}
	// Map titles describe the host. A faction word in a board's name can
	// name the party arriving there and is never itself a builder label.
	switch r.Group {
	case "CovenantShip", "HighCharity", "Midship":
		r.Host = "covenant"
	case "Headlong", "Zanzibar", "Crow'sNest", "ThePit", "Voi", "TheStorm", "HighGround":
		r.Host = "human"
	case "Ascension", "DeltaTemple", "Waterworks", "Lockout", "Construct", "ForeCity", "GuardianForest", "Halo", "Sandtrap":
		r.Host = "forerunner"
	}
	if r.ID == "h3-056" {
		r.Host = "forerunner"
	}
	parts := strings.Split(f[4], ". ")
	first := 0
	switch r.ID {
	case "h3-037", "h3-038", "h3-056":
		first = 1
	}
	observe(r, parts[first])
}
func addenda(n note) record {
	r := record{ID: n.ID, InCorpus: true}
	text := read(strings.Split(n.Source, "#")[0])
	for _, line := range strings.Split(text, "\n") {
		f := strings.Split(line, "|")
		if len(f) < 4 || strings.TrimSpace(f[2]) != n.Text {
			continue
		}
		title := strings.TrimSpace(f[1])
		if strings.HasPrefix(n.ID, "x40-") {
			check(strings.Contains(text, "storyboard for a first-game cinematic") && strings.HasPrefix(strings.TrimSpace(f[3]), "X40 "), n.ID)
			r.Group = "X40"
			r.Game = "halo1"
			r.Evidence = strings.TrimSpace(f[3]) + " first-game storyboard"
			if n.ID >= "x40-03" {
				r.Occupants = []string{"human"}
			}
		} else {
			r.Evidence = title
			r.Host = "forerunner"
			r.Group = n.ID
			switch {
			case strings.HasPrefix(title, "Halo 2, Delta Halo"):
				r.Game = "halo2"
				r.Group = "DeltaTemple"
			case strings.HasPrefix(title, "Halo 2"):
				r.Game = "halo2"
			case strings.HasPrefix(title, "Halo CE,"), strings.HasPrefix(title, "Halo PC, Danger Canyon"):
				r.Game = "halo1"
			default:
				panic(title)
			}
		}
		observe(&r, n.Text)
		return r
	}
	panic(n.ID)
}
func audit(k string) []record {
	study := filepath.Join(k, "source-study") + "/"
	notes := map[string]note{}
	sc := bufio.NewScanner(strings.NewReader(read(filepath.Join(k, "corpus/concept.jsonl"))))
	for sc.Scan() {
		var n note
		must(json.Unmarshal(sc.Bytes(), &n))
		check(n.ID != "" && notes[n.ID].ID == "", n.ID)
		notes[n.ID] = n
	}
	must(sc.Err())
	review := tsv(filepath.Join(k, "creative/art-direction/review.tsv"), 1, 177)
	var out []record
	urls := map[string]bool{}
	for _, batch := range []struct {
		file, kind string
		lo, hi     int
	}{{"book1", "book", 1, 88}, {"book89", "book", 89, 177}, {"h2", "h2", 1, 42}, {"h3", "h3", 1, 67}} {
		rows := tsv(study+batch.file+".tsv", batch.lo, batch.hi)
		var links []string
		if batch.kind != "book" {
			links = strings.Fields(read(study + "inventory-" + batch.kind + ".urls"))
			check(len(links) == batch.hi, batch.kind)
		}
		for i := batch.lo; i <= batch.hi; i++ {
			f := rows[i]
			id := fmt.Sprintf("%s-%03d", batch.kind, i)
			n, ok := notes[id]
			check(f[2] == "seen" && !urls[f[1]] && (!ok || n.Source == f[1]), id)
			urls[f[1]] = true
			r := record{ID: id, InCorpus: ok}
			if batch.kind == "book" {
				v := review[i]
				check(v[1] == "seen" && v[4] == f[1] && strings.HasSuffix(f[1], fmt.Sprintf("/%d.webp", i)), id)
				book(&r, v[2])
			} else {
				gallery(&r, f, links[i-1], n)
			}
			if r.Exclude != "" {
				r.Use = "excluded"
			} else {
				r.Use = "train"
			}
			out = append(out, r)
		}
	}
	for _, kind := range []string{"study", "x40"} {
		for i := 1; i <= 6; i++ {
			id := fmt.Sprintf("%s-%02d", kind, i)
			check(notes[id].ID == id, id)
			r := addenda(notes[id])
			r.Use = "train"
			out = append(out, r)
		}
	}
	return out
}

type estimate struct {
	Hits   int      `json:"mentions"`
	Groups int      `json:"mention_groups"`
	Mean   *float64 `json:"mean"`
	SD     *float64 `json:"sd"`
}
type cell struct {
	Rows   int                 `json:"observations"`
	Groups int                 `json:"groups"`
	Motifs map[string]estimate `json:"motifs"`
}

func learn(rows []record) cell {
	byGroup := map[string]int{}
	hits := map[string]map[string]int{}
	for _, r := range rows {
		byGroup[r.Group]++
		for _, k := range r.Mentions {
			if hits[k] == nil {
				hits[k] = map[string]int{}
			}
			hits[k][r.Group]++
		}
	}
	c := cell{len(rows), len(byGroup), map[string]estimate{}}
	for _, m := range terms {
		h := hits[m.name]
		e := estimate{Groups: len(h)}
		// Each title group has one total vote. Summing in input order makes
		// floating-point results independent of Go's randomized map iteration.
		a := 1.
		for _, r := range rows {
			for _, k := range r.Mentions {
				if k == m.name {
					e.Hits++
					a += 1 / float64(byGroup[r.Group])
				}
			}
		}
		if c.Groups >= 2 && e.Groups >= 2 {
			n := float64(c.Groups + 2)
			mean := a / n
			sd := math.Sqrt(mean * (1 - mean) / (n + 1))
			e.Mean = &mean
			e.SD = &sd
		}
		c.Motifs[m.name] = e
	}
	return c
}

type model struct {
	Game     string          `json:"game"`
	Overall  cell            `json:"overall"`
	Cells    map[string]cell `json:"host_setting"`
	Presence map[string]int  `json:"host_occupant_counts"`
	Method   string          `json:"method"`
}

func fit(game string, rows []record) (model, error) {
	m := model{Game: game, Cells: map[string]cell{}, Presence: map[string]int{}, Method: "Title-balanced Beta(1,1) mention rates. Null below two mentioning groups. SD is posterior uncertainty, not accuracy. Unmentioned features remain physically unknown. Overall is descriptive only. No fallback."}
	subsets := map[string][]record{}
	for _, r := range rows {
		if r.Game != game || r.Group == "" || r.Exclude != "" || r.Use != "" && r.Use != "train" {
			return model{}, fmt.Errorf("invalid split %s in %s", r.ID, game)
		}
		key := r.Host + "/" + r.Setting
		subsets[key] = append(subsets[key], r)
		for _, o := range r.Occupants {
			m.Presence[r.Host+"/"+o]++
		}
	}
	for _, host := range []string{"forerunner", "human", "covenant", "unknown"} {
		for _, setting := range []string{"terrain", "water", "interior", "unknown"} {
			k := host + "/" + setting
			m.Cells[k] = learn(subsets[k])
		}
	}
	m.Overall = learn(rows)
	return m, nil
}
func save(dir, name string, data any) {
	b, e := json.MarshalIndent(data, "", "  ")
	must(e)
	must(os.WriteFile(filepath.Join(dir, name+".json"), append(b, '\n'), 0644))
	fmt.Printf("%s %x\n", name, sha256.Sum256(append(b, '\n')))
}
func main() {
	k := flag.String("keep", os.Getenv("RUSH_KEEP"), "private study root")
	out := flag.String("out", "", "output directory, defaults to KEEP/corpus/eras")
	flag.Parse()
	if *out == "" {
		*out = filepath.Join(*k, "corpus/eras")
	}
	rows := audit(*k)
	index := retrieval(rows, tsv(filepath.Join(*k, "creative/art-direction/review.tsv"), 1, 177))
	must(os.MkdirAll(*out, 0755))
	for _, game := range []string{"halo1", "halo2", "halo3"} {
		var split []record
		for _, r := range rows {
			if r.Use == "train" && r.Game == game {
				split = append(split, r)
			}
		}
		m, e := fit(game, split)
		must(e)
		fmt.Printf("%s rows=%d groups=%d presence=%v\n", game, len(split), m.Overall.Groups, m.Presence)
		save(*out, "concept-"+game, m)
	}
	save(*out, "concept-audit", rows)
	save(*out, "concept-unassigned", index)
}

// Navigation labels for a reviewer. These page-level observations often
// describe different frames or games and have no place in a fitted split.
type reference struct {
	Page   int      `json:"page"`
	Source string   `json:"source"`
	Scope  string   `json:"scope"`
	Tags   []string `json:"tags"`
}

func retrieval(rows []record, review map[int][]string) []reference {
	labels := []term{
		words("ship", "ship(s)?|hull|cruiser|frigate|starship|docking"),
		words("city", "city|plaza|avenue|street|urban|alley|court|skyline|building(s)?"),
		words("inside", "interiors?|room(s)?|corridor(s)?|hall(s)?|chamber(s)?|bay(s)?|hangar|console(s)?"),
		words("ground", "canyon|shore|mountain(s)?|cliff(s)?|ridg(e|es)|swamp|dunes|grass|valley|rock(s)?|hills?|beach|cavern"),
		words("sky", "sky|moon|storm|space|planet|cloud(s)?|sunset|star(s)?|nebula"),
		words("ring", "ring"),
		words("mass", "structure(s)?|slabs?|platform(s)?|column(s)?|wall(s)?|overpass|overhang|slanted|spindle|tower(s)?|spire(s)?|wreck(age)?"),
		words("plan", "map(s)?|plan(s)?|section(s)?|sketch(es)?|storyboard(s)?"),
		words("marking", "arrow(s)?|marks?|chevron(s)?|numerals|stripes?|glyph(s)?|symbols?"),
		words("reflection", "reflections?|reflect(s|ing)?"),
		words("hologram", "holographic|translucent"),
		words("ruin", "broken|eroded|rubble|wreckage|tilted|weathered|crashed"),
	}
	// Select by environmental content inspected in the independent reading.
	// A named fragment used for training is cut away before matching.
	const pages = "9 15 18 23 24 25 26 30 34 48 50 59 60 63 64 66 69 72 73 75 76 77 79 80 81 82 83 84 85 86 87 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107 108 109 110 113 131 132 133 139 140 141 143 144 145 150 151 153 156 157 158 159 160 161 165 166 167 168 169 170 175 176"
	var result []reference
	for _, p := range strings.Fields(pages) {
		i, e := strconv.Atoi(p)
		must(e)
		row := &rows[i-1]
		check(row.ID == fmt.Sprintf("book-%03d", i), p)
		s := review[i][2]
		item := reference{Page: i, Source: review[i][4], Scope: "environment details"}
		switch i {
		case 77:
			s, _, _ = strings.Cut(s, "Small blue plan")
			item.Scope = "untitled layered mass"
		case 81:
			_, s, _ = strings.Cut(s, "sand floor.")
			item.Scope = "canyon sketch and blue plan"
		case 85:
			s, _, _ = strings.Cut(s, "Two screenshots")
			item.Scope = "High Charity and council chamber drawings"
		case 87:
			_, s, _ = strings.Cut(s, "Lower screenshot")
			item.Scope = "generator only"
		case 158:
			item.Scope = "council plan, plaza and 06 Sentinel Wall"
		case 24:
			item.Scope = "ship bridge and holographic display"
		}
		if row.Use == "excluded" {
			row.Use = "retrieval"
		} else {
			check(row.Use == "train" && item.Scope != "environment details", p)
		}
		// Avoid positional captions and a few clear homonyms in the notes.
		s = strings.NewReplacer("upper:", "", "lower:", "", "lower left", "", "lower right", "", "upper left", "", "upper right", "", "upper capture", "", "lower capture", "", "lower-right screenshot", "", "tree list", "", "ship bridge", "ship control room", "ring-shaped lights", "lights", "infected elite", "infected figure", "red beam", "red light", "magenta canopy", "magenta", "two pale beams", "two pale lights", "pale shafts", "pale lights").Replace(strings.ToLower(s))
		for _, set := range [][]term{terms, labels} {
			for _, t := range set {
				if t.re.MatchString(s) {
					item.Tags = append(item.Tags, t.name)
				}
			}
		}
		check(len(item.Tags) > 0, p)
		result = append(result, item)
	}
	return result
}
