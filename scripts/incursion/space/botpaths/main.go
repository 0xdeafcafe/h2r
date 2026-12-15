// Adapt Studio nav.bots walk portals to the connections station sampler.
// No game assets or polygon data are written by this tool.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

type point [3]float64

func (p *point) UnmarshalJSON(data []byte) error {
	var q []*float64
	if err := json.Unmarshal(data, &q); err != nil {
		return err
	}
	if len(q) != 3 || q[0] == nil || q[1] == nil || q[2] == nil {
		return fmt.Errorf("invalid xyz")
	}
	*p = point{*q[0], *q[1], *q[2]}
	return nil
}

type poly struct {
	BSP, Poly, Index *int
	Center           *point
	Outside          *bool `json:"out_of_map"`
	Verts            []point
}
type link struct {
	BSP, From, To, Index, Link *int
	Kind                       string
	A, B                       *point
	OneWay                     *bool `json:"one_way"`
}
type capture struct {
	RetainedLinks     *int   `json:"retained_links"`
	RetainedPolys     *int   `json:"retained_polys"`
	Navigation        string `json:"navigation"`
	StudioMap         string `json:"studio_map"`
	Game, Map, Source string
	Origins           []string
	Counts            struct {
		Polys, Links *int
		Outside      *int `json:"out_of_map"`
	}
	Polys []poly
	Links []link
}
type inventory struct {
	Map    string `json:"map"`
	Mode   string `json:"mode"`
	Game   string `json:"game,omitempty"`
	Status string `json:"status"`
	Custom bool   `json:"custom,omitempty"`
}
type coverage struct {
	Identity      string `json:"studio_identity,omitempty"`
	LinkCheck     string `json:"link_coverage,omitempty"`
	InBoundsLinks int    `json:"in_map_links"`
	StudioMap     string `json:"studio_map,omitempty"`
	inventory
	State    string   `json:"state"`
	Issue    string   `json:"issue,omitempty"`
	SHA      string   `json:"capture_sha256,omitempty"`
	Source   string   `json:"source,omitempty"`
	Origins  []string `json:"origins,omitempty"`
	Polys    int      `json:"measurable_polys"`
	Outside  int      `json:"out_of_map_polys"`
	Walk     int      `json:"eligible_directed_walks"`
	Pairs    int      `json:"shared_walk_pairs"`
	Stations int      `json:"stations"`
	Runs     int      `json:"runs"`
}
type face struct {
	Game, Map          string
	Index, BSP, Sector int
	Center             point
	Floor              bool
	Ring               []point
	Links              []int
}
type portal struct {
	from, to int
	a, b     point
}

func key(from, to int, a, b point) portal {
	for i := range a {
		if a[i] != b[i] {
			if a[i] > b[i] {
				a, b = b, a
			}
			break
		}
	}
	return portal{from, to, a, b}
}
func valid(ids ...*int) bool {
	for _, v := range ids {
		if v == nil || *v < 0 {
			return false
		}
	}
	return true
}
func measurable(p poly) bool {
	if len(p.Verts) < 3 || p.Center == nil {
		return false
	}
	// A floor must project to a nonzero area. A walk edge alone supplies
	// no evidence for the extent of either adjacent surface.
	area := 0.
	for j, a := range p.Verts {
		b := p.Verts[(j+1)%len(p.Verts)]
		area += a[0]*b[1] - b[0]*a[1]
	}
	return math.Abs(area) > 1e-8
}
func adapt(c capture, r *coverage) ([]face, error) {
	if c.Game != r.Game || c.Map != r.Map || c.Source == "" || len(c.Origins) == 0 || !valid(c.Counts.Polys, c.Counts.Links, c.Counts.Outside) || *c.Counts.Outside > *c.Counts.Polys {
		return nil, fmt.Errorf("missing provenance or bad source/counts")
	}
	if c.Navigation != "" && c.Navigation != "nav.bots" {
		return nil, fmt.Errorf("unexpected navigation source")
	}
	r.StudioMap = c.StudioMap
	r.Identity = "unverified"
	if c.StudioMap != "" {
		if !canonical(c.Game, c.Map, c.StudioMap) {
			return nil, fmt.Errorf("Studio map disagrees with inventory")
		}
		r.Identity = "matched"
	}
	r.Source = c.Source
	r.Origins = c.Origins
	r.Outside = *c.Counts.Outside
	byIndex := map[int]poly{}
	locals := map[[2]int]bool{}
	var ids []int
	in := 0
	for _, p := range c.Polys {
		if !valid(p.Index, p.BSP, p.Poly) || p.Outside == nil || *p.Index >= *c.Counts.Polys || *p.BSP >= len(c.Origins) {
			return nil, fmt.Errorf("bad polygon identity")
		}
		k := [2]int{*p.BSP, *p.Poly}
		if locals[k] || byIndex[*p.Index].Index != nil {
			return nil, fmt.Errorf("duplicate polygon")
		}
		locals[k] = true
		byIndex[*p.Index] = p
		if *p.Outside {
			continue
		}
		in++
		if measurable(p) {
			ids = append(ids, *p.Index)
		}
	}
	if in != *c.Counts.Polys-r.Outside {
		return nil, fmt.Errorf("incomplete in-map polygon list")
	}
	if c.RetainedPolys != nil && *c.RetainedPolys != in {
		return nil, fmt.Errorf("retained polygon count mismatch")
	}
	sort.Ints(ids)
	r.Polys = len(ids)
	directed := map[portal]int{}
	seen := map[int]bool{}
	localEdge := map[[2]int]bool{}
	for _, l := range c.Links {
		if !valid(l.Index, l.Link, l.BSP, l.From, l.To) || l.A == nil || l.B == nil || l.OneWay == nil || *l.Index >= *c.Counts.Links {
			return nil, fmt.Errorf("bad directed link")
		}
		k := [2]int{*l.BSP, *l.Link}
		if seen[*l.Index] || localEdge[k] {
			return nil, fmt.Errorf("duplicate link")
		}
		seen[*l.Index], localEdge[k] = true, true
		a, b := byIndex[*l.From], byIndex[*l.To]
		if a.Index == nil || b.Index == nil {
			return nil, fmt.Errorf("missing global polygon endpoint")
		}
		if *a.BSP != *l.BSP || *b.BSP != *l.BSP {
			return nil, fmt.Errorf("cross-BSP link")
		}
		if !*a.Outside && !*b.Outside {
			r.InBoundsLinks++
		}
		if l.Kind != "walk" || *l.OneWay || *a.Outside || *b.Outside || *l.From == *l.To || *l.A == *l.B {
			continue
		}
		directed[key(*l.From, *l.To, *l.A, *l.B)]++
		r.Walk++
	}
	r.LinkCheck = "unverified"
	if c.RetainedLinks != nil {
		if *c.RetainedLinks != r.InBoundsLinks {
			return nil, fmt.Errorf("retained link count mismatch")
		}
		r.LinkCheck = "retained_count"
	}
	if len(c.Links) == *c.Counts.Links {
		r.LinkCheck = "all_indices"
	} else if r.Outside == 0 {
		return nil, fmt.Errorf("incomplete raw link list")
	}
	// Index geometric edges separately from directed links. Both faces must
	// actually contain that complete edge, in opposite winding. This excludes
	// step seams and loosely matched links between different floor heights.
	type side struct {
		index, slot int
		a, b        point
	}
	owners := map[portal][]side{}
	var faces []face
	next := 0
	for _, id := range ids {
		p := byIndex[id]
		f := face{c.Game, c.Map, id, *p.BSP, *p.Poly, *p.Center, true, p.Verts, make([]int, len(p.Verts))}
		for j, a := range p.Verts {
			b := p.Verts[(j+1)%len(p.Verts)]
			k := key(*p.BSP, 0, a, b)
			owners[k] = append(owners[k], side{len(faces), j, a, b})
			f.Links[j] = next
			next++
		}
		faces = append(faces, f)
	}
	for _, pair := range owners {
		if len(pair) != 2 {
			continue
		}
		a, b := pair[0], pair[1]
		if a.index == b.index || a.a != b.b || a.b != b.a {
			continue
		}
		i, j := faces[a.index].Index, faces[b.index].Index
		if directed[key(i, j, a.a, a.b)] == 1 && directed[key(j, i, a.a, a.b)] == 1 {
			faces[b.index].Links[b.slot] = faces[a.index].Links[a.slot]
			r.Pairs++
		}
	}
	return faces, nil
}

type station struct {
	Game   string  `json:"game"`
	Mode   string  `json:"mode"`
	Source string  `json:"source"`
	Map    string  `json:"map"`
	BSP    int     `json:"bsp"`
	Run    string  `json:"run"`
	Step   int     `json:"step"`
	Area   float64 `json:"area"`
	Degree int     `json:"degree"`
	Rise   float64 `json:"rise"`
}

func sample(game string, rows *bytes.Buffer, records map[string]*coverage) ([]byte, error) {
	if rows.Len() == 0 {
		return nil, nil
	}
	// Use a pipe to the common sampler. Its diagnostic fields, especially
	// next-station minima, must never be copied into this dataset.
	cmd := exec.Command("go", "run", "scripts/incursion/space/connections/main.go", "-game", game, "-unique-floors")
	cmd.Stdin = rows
	cmd.Stderr = os.Stderr
	data, err := cmd.Output()
	if err != nil {
		return nil, err
	}
	return scalar(game, data, records)
}
func scalar(game string, data []byte, records map[string]*coverage) ([]byte, error) {
	d := json.NewDecoder(bytes.NewReader(data))
	var result bytes.Buffer
	enc := json.NewEncoder(&result)
	next := map[string]int{}
	for {
		var s station
		if err := d.Decode(&s); err == io.EOF {
			break
		} else if err != nil {
			return nil, err
		}
		r := records[s.Map]
		if r == nil || s.Game != game || s.Run == "" || s.Area <= 0 || s.Step != next[s.Run] {
			return nil, fmt.Errorf("unexpected station")
		}
		next[s.Run]++
		s.Mode = "mp"
		s.Source = "nav.bots"
		if err := enc.Encode(s); err != nil {
			return nil, err
		}
		r.State = "ok"
		r.Stations++
		if s.Step == 0 {
			r.Runs++
		}
	}
	return result.Bytes(), nil
}
func write(dir, name string, b []byte) error {
	f, err := os.CreateTemp(dir, ".botpaths-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	_, err = f.Write(b)
	closeErr := f.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(f.Name(), filepath.Join(dir, name))
}
func sha(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }
func build(game, keep, tmp string) error {
	if (game != "halo1" && game != "halo2" && game != "halo3") || keep == "" || tmp == "" {
		return fmt.Errorf("require -game halo1|halo2|halo3, RUSH_KEEP and TMPDIR")
	}
	root := filepath.Join(keep, "corpus", "full")
	data, err := os.ReadFile(filepath.Join(root, game+"-inventory.json"))
	if err != nil {
		return err
	}
	var maps []inventory
	if err := json.Unmarshal(data, &maps); err != nil {
		return err
	}
	sort.Slice(maps, func(i, j int) bool { return maps[i].Map < maps[j].Map })
	out := filepath.Join(root, "botpaths", game, "mp")
	report := struct {
		Game      string      `json:"game"`
		Mode      string      `json:"mode"`
		Source    string      `json:"source"`
		Inventory string      `json:"inventory_sha256"`
		Stations  string      `json:"stations_sha256"`
		Custom    int         `json:"custom_maps_excluded"`
		Maps      []*coverage `json:"maps"`
	}{Game: game, Mode: "mp", Source: "nav.bots", Inventory: sha(data)}
	records := map[string]*coverage{}
	var rows bytes.Buffer
	enc := json.NewEncoder(&rows)
	for _, m := range maps {
		if m.Mode != "mp" {
			continue
		}
		if m.Map == "" || strings.TrimSpace(m.Map) != m.Map || filepath.Base(m.Map) != m.Map || m.Map == "." || m.Map == ".." || records[m.Map] != nil || m.Game != "" && m.Game != game {
			return fmt.Errorf("invalid map identity %q", m.Map)
		}
		m.Game = game
		r := &coverage{inventory: m, State: "skipped"}
		records[m.Map] = r
		report.Maps = append(report.Maps, r)
		if m.Custom {
			report.Custom++
			r.State = "custom_excluded"
			continue
		}
		if m.Status != "ok" {
			continue
		}
		raw, err := os.ReadFile(filepath.Join(tmp, "botstudy-"+game, m.Map+".json"))
		if err != nil {
			r.State = "unavailable"
			r.Issue = "capture missing or unreadable"
			continue
		}
		r.SHA = sha(raw)
		var c capture
		if err := json.Unmarshal(raw, &c); err != nil {
			r.State = "invalid"
			r.Issue = "malformed capture"
			continue
		}
		faces, err := adapt(c, r)
		if err != nil {
			r.State = "invalid"
			r.Issue = err.Error()
			continue
		}
		r.State = "no_stations"
		for _, f := range faces {
			if err := enc.Encode(f); err != nil {
				return err
			}
		}
	}
	if len(records) == 0 {
		return fmt.Errorf("no multiplayer inventory")
	}
	stations, err := sample(game, &rows, records)
	if err != nil {
		return err
	}
	report.Stations = sha(stations)
	summary, err := json.MarshalIndent(report, "", "  ")
	if err != nil {
		return err
	}
	if err = os.MkdirAll(out, 0755); err != nil {
		return err
	}
	if err = write(out, "stations.jsonl", stations); err != nil {
		return err
	}
	if err = write(out, "coverage.json", append(summary, '\n')); err != nil {
		return err
	}
	fmt.Fprintf(os.Stderr, "%s mp nav.bots: %d stations in %s\n", game, bytes.Count(stations, []byte("\n")), out)
	return nil
}
func main() {
	game := flag.String("game", "", "halo1, halo2 or halo3")
	flag.Parse()
	if flag.NArg() != 0 {
		flag.Usage()
		os.Exit(2)
	}
	if err := build(*game, os.Getenv("RUSH_KEEP"), os.Getenv("TMPDIR")); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

// Converted maps may be named by the source stem or its title-qualified
// import ID. Halo 2 content uses the inventory map name directly.
func canonical(game, name, studio string) bool {
	if name == studio {
		return true
	}
	if game != "halo1" && game != "halo3" {
		return false
	}
	prefix := game + "_"
	return strings.TrimPrefix(name, prefix) == strings.TrimPrefix(studio, prefix)
}
