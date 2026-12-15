// Offline study. Run go run scripts/incursion/eras/layout/main.go -game halo2 -occupant human -seed 42.
// A shared authored section derives from the owner's cliff sketch, low-angle
// study and Eddie Smith lake composition. Studio model brief digests are
// checked below. No approved cards, image inputs, game or publication calls.
package main

import (
	"crypto/sha256"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"math"
	"math/rand/v2"
	"os"
	"path/filepath"
	"strconv"
)

const setting = "forerunner/terrain"

var briefs = map[string]string{
	"../ancient-brief.json": "21f40048b8cbc0c8aa221eb64c9571bcad14d2d19fa5b48d2f31d49601b6b3c2",
	"../alien-brief.json":   "c46801f1820b5ad8dae32258c60fae15e3ed0c6a6c1d777ad3e48d68cdf2d383",
	"../field-brief.json":   "7c6c99969aeaece4af613ad9d0de711bb3a0189073f3d1c15f8f298b5c07ccc6",
}

type design struct {
	Schema string
	Briefs []struct{ File, SHA256 string }
	Rules  struct {
		Host struct {
			Rise, Overhang float64
			Thickness      float64 `json:"span_thickness"`
			Roots          int     `json:"root_count"`
			Width          float64 `json:"opening_width"`
			Height         float64 `json:"opening_height"`
		}
		Human struct {
			Bench  []float64 `json:"occupied_bench"`
			Canopy []float64 `json:"canopy_extent"`
			Pad    []float64 `json:"bare_apron"`
			Case   []float64 `json:"largest_case"`
			Path   float64   `json:"central_path_min_width"`
		}
		Covenant struct {
			Radius float64 `json:"shell_radius"`
			Sweep  float64 `json:"shell_sweep_deg"`
			Rise   float64 `json:"ramp_rise"`
			Path   float64 `json:"central_path_min_width"`
		}
	} `json:"original_proposals"`
}
type estimate struct {
	Groups int      `json:"mention_groups"`
	Mean   *float64 `json:"mean"`
}
type cell struct {
	Groups int                 `json:"groups"`
	Motifs map[string]estimate `json:"motifs"`
}
type profile struct {
	Game  string
	Cells map[string]cell `json:"host_setting"`
}
type point [3]float64
type box struct {
	Min point `json:"min"`
	Max point `json:"max"`
}

func (a box) overlaps(b box) bool {
	for i := range a.Min {
		if a.Min[i] >= b.Max[i] || b.Min[i] >= a.Max[i] {
			return false
		}
	}
	return true
}
func (a box) contains(b box) bool {
	for i := range a.Min {
		if b.Min[i] < a.Min[i] || b.Max[i] > a.Max[i] {
			return false
		}
	}
	return true
}

type host struct {
	Section       section     `json:"authored_section"`
	Shelf         box         `json:"shelf"`
	Roots         [2][2]point `json:"inclined_root_axes"`
	RootHalfWidth float64     `json:"root_half_width"`
	LowerFloor    box         `json:"lower_floor"`
	Lift          box         `json:"lift_at_rest"`
	Rise          float64     `json:"lift_travel"`
	Route         []point     `json:"reversible_route"`
	Width         float64     `json:"reserved_width"`
	Height        float64     `json:"reserved_height"`
	Lee           box         `json:"sheltered_volume"`
	Apron         box         `json:"clear_arrival_volume"`
}

// These sections are design alternatives. Their dimensions are authored in
// metres, never estimated from the concept notes. All use the same shelf.
type section struct {
	Reading   string         `json:"design_cue"`
	Blocks    map[string]box `json:"solids"`
	Extension []point        `json:"root_continuation_axis,omitempty"`
}

func shape(game string, h host) (section, error) {
	s := section{Blocks: map[string]box{}}
	lip, z := h.Shelf.Max[0], h.Shelf.Max[2]
	switch game {
	case "halo1":
		// The upright reads broad across the approach but thin on return.
		s.Reading = "Narrow blade above a deepened bridge end"
		s.Blocks["blade"] = box{point{lip - 10, 19, z}, point{lip - 4, 20, z + 17}}
		s.Blocks["bridge_haunch"] = box{point{lip - 7, 13, h.Shelf.Min[2] - 2}, point{lip, 17, h.Shelf.Min[2]}}
	case "halo2":
		s.Reading = "Stepped court with an inclined rib emerging above the landing"
		for i := range 3 {
			d := float64(i)
			s.Blocks[fmt.Sprintf("terrace_%d", i)] = box{point{lip - 6 + d, 18.5 + .5*d, z + .5*d}, point{lip, 21, z + .5*(d+1)}}
		}
		// Continue the second axis at the same slope through the slab.
		base, end := h.Roots[1][0], h.Roots[1][1]
		slope := (end[0] - base[0]) / (end[2] - base[2])
		for _, height := range []float64{z, z + 2} {
			s.Extension = append(s.Extension, point{end[0] + slope*(height-end[2]), end[1], height})
		}
	case "halo3":
		// Leave one missing bay for a sightline through the dividing wall.
		s.Reading = "Three wall modules around one open bay"
		for _, i := range []int{0, 1, 3} {
			x := 1 + float64(i)*4
			s.Blocks[fmt.Sprintf("bay_%d", i)] = box{point{x, 19, z}, point{x + 3.8, 20.5, z + 5}}
		}
	default:
		return section{}, errors.New("missing design era")
	}
	return s, nil
}

type camp struct {
	Occupant string         `json:"occupant"`
	Parts    map[string]box `json:"part_envelopes"`
	Radius   float64        `json:"radius,omitempty"`
	Sweep    float64        `json:"sweep_deg,omitempty"`
	Width    float64        `json:"ramp_width,omitempty"`
	Ramp     []point        `json:"receiving_ramp_centerline,omitempty"`
	Shell    []point        `json:"shell_soffit_centerline,omitempty"`
}
type proposal struct {
	Game        string              `json:"game"`
	Seed        uint64              `json:"seed"`
	Units       string              `json:"coordinates"`
	Briefs      map[string]string   `json:"brief_digests"`
	RulesHash   string              `json:"architecture_sha256"`
	ProfileHash string              `json:"concept_sha256"`
	Setting     string              `json:"motif_cell"`
	Evidence    map[string]estimate `json:"mention_rates"`
	Host        host                `json:"ancient_host"`
	HostHash    string              `json:"host_sha256"`
	Camp        camp                `json:"authored_occupation"`
	Checks      []string            `json:"checks"`
	Limits      []string            `json:"limits"`
}

func digest(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }
func load(dir, game, occupant string, seed uint64) (proposal, error) {
	var p proposal
	if (game != "halo1" && game != "halo2" && game != "halo3") || (occupant != "human" && occupant != "covenant") {
		return p, errors.New("require -game halo1|halo2|halo3 and -occupant human|covenant")
	}
	var d design
	var model profile
	read := func(name string, v any) (string, error) {
		b, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil {
			return "", err
		}
		return digest(b), json.Unmarshal(b, v)
	}
	var err error
	if p.RulesHash, err = read("architecture.json", &d); err != nil {
		return p, err
	}
	if p.ProfileHash, err = read("concept-"+game+".json", &model); err != nil {
		return p, err
	}
	if model.Game != game {
		return p, errors.New("concept profile game mismatch")
	}
	seen := map[string]bool{}
	for _, b := range d.Briefs {
		if b.SHA256 == "" || briefs[b.File] != b.SHA256 || seen[b.File] {
			return p, errors.New("unexpected Studio brief")
		}
		// Read only the pinned file names, never a path supplied by the
		// receipt. Its sha256 is Studio's brief digest, not a file hash.
		var receipt struct{ SHA256 string }
		if _, err := read(b.File, &receipt); err != nil {
			return p, err
		}
		if receipt.SHA256 != b.SHA256 {
			return p, fmt.Errorf("Studio receipt %s has a different digest", b.File)
		}
		seen[b.File] = true
	}
	if len(seen) != len(briefs) || d.Schema != "incursion.architecture.study.v1" {
		return p, errors.New("missing design provenance")
	}
	p.Game, p.Seed, p.Briefs, p.Setting = game, seed, briefs, setting
	if err = compose(&p, d, model.Cells[setting], occupant); err != nil {
		return proposal{}, err
	}
	return p, nil
}
func compose(p *proposal, d design, c cell, occupant string) error {
	a, u, v := d.Rules.Host, d.Rules.Human, d.Rules.Covenant
	if a.Roots != 2 || a.Rise < 10 || a.Overhang < 18 || a.Thickness <= 0 || a.Width != 6 || a.Height < 3 || u.Path < 3 || v.Path < 3 || a.Width < max(u.Path, v.Path) || v.Radius <= 0 || v.Sweep <= 0 || v.Sweep > 160 || v.Rise <= 0 {
		return errors.New("unsupported section dimensions")
	}
	for i, size := range [][]float64{u.Bench, u.Canopy, u.Pad, u.Case} {
		if (i < 3 && len(size) != 2) || (i == 3 && len(size) != 3) {
			return errors.New("unexpected dimensions")
		}
		for _, n := range size {
			if n <= 0 || n > 50 {
				return errors.New("invalid size")
			}
		}
	}
	// The three adjustments are authored mappings of game-specific text
	// frequencies. Never pool across games, cells or occupant labels.
	if c.Groups < 1 {
		return errors.New("missing terrain cell")
	}
	p.Evidence = map[string]estimate{}
	for _, key := range []string{"height", "overhead", "reveal", "camp"} {
		e, ok := c.Motifs[key]
		if !ok || e.Groups < 0 || e.Groups > c.Groups || (e.Mean != nil && (e.Groups < 2 || *e.Mean < 0 || *e.Mean > 1)) {
			return fmt.Errorf("invalid %s evidence", key)
		}
		p.Evidence[key] = e
	}
	adjust := func(key string, strength float64) float64 {
		if n := p.Evidence[key].Mean; n != nil {
			return math.Round(10*strength*(*n)) / 10
		}
		return 0
	}
	rng := rand.New(rand.NewPCG(p.Seed, 0x53544550))
	rise := a.Rise + float64(rng.IntN(5)-2) + adjust("height", 2)
	lip := a.Overhang + float64(rng.IntN(6)) + adjust("overhead", 3)
	turn := -21 - float64(rng.IntN(10)) - adjust("reveal", 8)
	approach := 6 + float64((2*rng.IntN(2)-1)*(6+rng.IntN(10)))
	bend := 13 + float64(rng.IntN(3))
	pillar := float64(rng.IntN(3))
	h := host{
		Shelf:         box{point{0, 0, rise - a.Thickness}, point{lip, 21, rise}},
		RootHalfWidth: 1,
		Lee:           box{point{9, 0, 0}, point{lip, 12, rise - a.Thickness}},
		Lift:          box{point{-6, bend - 3, -.4}, point{0, bend + 3, 0}},
		Rise:          rise, Width: a.Width, Height: a.Height,
		Route:      []point{{approach, turn - 12, 0}, {approach, turn, 0}, {6, turn, 0}, {6, bend, 0}, {-3, bend, 0}, {-3, bend, rise}, {lip - 3, bend, rise}},
		LowerFloor: box{point{-14, turn - 16, -1}, point{max(26, lip), 23, 0}},
		Apron:      box{point{9, -3 - u.Pad[1], 0}, point{9 + u.Pad[0], -3, rise + 5}},
	}
	for i, y := range []float64{4, 20} {
		h.Roots[i] = [2]point{{-5 - pillar, y, 0}, {2 + float64(i), y, rise - a.Thickness}}
	}
	sec, err := shape(p.Game, h)
	if err != nil {
		return err
	}
	h.Section = sec
	p.Host = h
	b, err := json.Marshal(h)
	if err != nil {
		return err
	}
	p.HostHash = digest(b)
	p.Camp = camp{Occupant: occupant, Parts: map[string]box{}}
	parts := p.Camp.Parts
	if occupant == "human" {
		x := 9 + (lip-9-u.Bench[0])/2
		y := 3 + float64(rng.IntN(3))
		parts["olive_canvas_tent"] = box{point{x, y, 0}, point{x + u.Canopy[0], y + u.Canopy[1], 2.6}}
		for i := 0; i < 2; i++ {
			cx := x + u.Bench[0] - u.Case[0]
			cy := y + float64(i)*(u.Case[1]+.5)
			parts[fmt.Sprintf("transit_case_%d", i)] = box{point{cx, cy, 0}, point{cx + u.Case[0], cy + u.Case[1], u.Case[2]}}
		}
	} else {
		p.Camp.Radius, p.Camp.Sweep, p.Camp.Width = v.Radius, v.Sweep, v.Path
		// End due north of the centre. The tangent runs west onto a
		// solid plinth, so the complete width meets a level, flush edge.
		const depth = 2.5
		cx, cy := h.Lee.Min[0]+depth+(lip-18)/2, 5.
		sweep := v.Sweep * math.Pi / 180
		half := v.Path / 2
		if v.Radius <= half || v.Rise/((v.Radius-half)*sweep) > math.Tan(15*math.Pi/180) {
			return errors.New("ramp exceeds 15 degrees")
		}
		for i := 0; i <= 20; i++ {
			t := float64(i) / 20
			s, co := math.Sincos((1 - t) * sweep)
			pt := point{cx + v.Radius*s, cy + v.Radius*co, t * v.Rise}
			p.Camp.Ramp = append(p.Camp.Ramp, pt)
			pt[2] += 3
			p.Camp.Shell = append(p.Camp.Shell, pt)
		}
		y0, y1 := cy+v.Radius*math.Cos(sweep)-half, cy+v.Radius+half
		x1 := cx + v.Radius + half
		parts["receiving_ramp"] = box{point{cx, y0, 0}, point{x1, y1, v.Rise}}
		parts["bowed_shell"] = box{point{cx, y0, 3}, point{x1, y1, 3.4 + v.Rise}}
		parts["landing_plinth"] = box{point{cx - depth, cy + v.Radius - half, 0}, point{cx, y1, v.Rise}}
	}
	if err := check(h, p.Camp); err != nil {
		return err
	}
	p.Units = "metres, XYZ, +Z up. Route points are feet. Subtract lift_at_rest from lower_floor. Move the lift by lift_travel on +Z."
	p.Checks = []string{"occupation in lee", "part envelopes disjoint", "route and apron clear of occupation", "apron clear of shelf and roots", "lift and upper slab meet"}
	if occupant == "covenant" {
		p.Checks = append(p.Checks, "grounded level plinth meets full ramp width")
	}
	p.Limits = []string{"Offline boxes and axes only. No mesh, collision, nav, actor, vehicle or sightline certification.", "The era section and occupations are authored. No camp inference. Only supported terrain mentions add up to 2 m rise, 3 m projection or 8 m approach setback. Null leaves the authored value unchanged."}
	return nil
}

// Axis-aligned legs yield exact swept boxes for the rectangular passage.
// At the lift, preserve a clear vertical shaft for the travelling platform.
func check(h host, c camp) error {
	if len(h.Route) != 7 || h.Shelf.Min[2] < h.Height || h.Lift.Max[0] != h.Shelf.Min[0] || h.Lift.Max[2]+h.Rise != h.Shelf.Max[2] || !h.LowerFloor.contains(h.Lift) {
		return errors.New("invalid floor or lift contact")
	}
	if len(c.Parts) != 3 {
		return errors.New("incomplete camp")
	}
	if c.Occupant == "covenant" {
		landing, ramp := c.Parts["landing_plinth"], c.Parts["receiving_ramp"]
		if len(c.Ramp) < 2 || c.Width < 3 || c.Ramp[0][2] != h.LowerFloor.Max[2] {
			return errors.New("invalid ramp approach")
		}
		end := c.Ramp[len(c.Ramp)-1]
		if landing.Min[2] != h.LowerFloor.Max[2] || landing.Max[2] != end[2] || ramp.Max[2] != end[2] ||
			landing.Max[0] != end[0] || ramp.Min[0] != end[0] || landing.Max[0]-landing.Min[0] < 2 ||
			landing.Min[1] > end[1]-c.Width/2 || landing.Max[1] < end[1]+c.Width/2 ||
			landing.Max[2]+3 > h.Lee.Max[2] {
			return errors.New("landing requires a supported full-width flush ramp joint and headroom")
		}
	}
	if h.Apron.overlaps(h.Shelf) {
		return errors.New("shelf over arrival")
	}
	floor := h.LowerFloor
	floor.Max[2] = h.Apron.Max[2]
	if !floor.contains(h.Apron) || !floor.contains(h.Lee) {
		return errors.New("unsupported apron or lee")
	}
	for _, root := range h.Roots {
		r := h.RootHalfWidth
		if (box{point{root[0][0] - r, root[0][1] - r, 0}, point{root[1][0] + r, root[1][1] + r, root[1][2]}}).overlaps(h.Apron) {
			return errors.New("root over arrival")
		}
	}
	// Conservative envelopes for solids and the visible angled extension.
	for name, b := range h.Section.Blocks {
		if b.Min[0] < h.Shelf.Min[0] || b.Max[0] > h.Shelf.Max[0] || b.Min[1] < h.Shelf.Min[1] || b.Max[1] > h.Shelf.Max[1] || b.Min[2] < h.Height || b.overlaps(h.Lee) || intersectsWalk(h, b) {
			return fmt.Errorf("%s breaches the shelf section", name)
		}
	}
	if ext := h.Section.Extension; len(ext) > 0 {
		r := h.RootHalfWidth
		b := box{point{ext[0][0] - r, ext[0][1] - r, ext[0][2]}, point{ext[1][0] + r, ext[1][1] + r, ext[1][2]}}
		if b.Max[0] > h.Shelf.Max[0] || b.Max[1] > h.Shelf.Max[1] || intersectsWalk(h, b) {
			return errors.New("rib outside shelf or on walk")
		}
		for _, q := range h.Section.Blocks {
			if b.overlaps(q) {
				return errors.New("rib cuts through the court")
			}
		}
	}
	for name, b := range c.Parts {
		for i := range b.Min {
			if b.Min[i] >= b.Max[i] {
				return fmt.Errorf("invalid %s", name)
			}
		}
		if b.overlaps(h.Apron) || !h.Lee.contains(b) {
			return fmt.Errorf("%s outside lee or in apron", name)
		}
		for other, q := range c.Parts {
			if name != other && q.overlaps(b) {
				return fmt.Errorf("%s overlaps %s", name, other)
			}
		}
		if intersectsWalk(h, b) {
			return fmt.Errorf("%s in passage", name)
		}
	}
	return nil
}

func intersectsWalk(h host, b box) bool {
	for i, v := range h.Route[1:] {
		u := h.Route[i]
		half := h.Width / 2
		swept := box{point{min(u[0], v[0]) - half, min(u[1], v[1]) - half, min(u[2], v[2])}, point{max(u[0], v[0]) + half, max(u[1], v[1]) + half, max(u[2], v[2]) + h.Height}}
		if b.overlaps(swept) {
			return true
		}
	}
	return false
}

func run() error {
	dir := flag.String("dir", filepath.Join(os.Getenv("RUSH_KEEP"), "corpus", "eras"), "directory with architecture.json and game concept profiles")
	game := flag.String("game", "", "halo1, halo2 or halo3")
	occupant := flag.String("occupant", "", "human or covenant")
	seed := flag.String("seed", "", "unsigned decimal seed")
	flag.Parse()
	n, err := strconv.ParseUint(*seed, 10, 64)
	if err != nil || flag.NArg() != 0 {
		return errors.New("supply -game, -occupant and -seed explicitly")
	}
	p, err := load(*dir, *game, *occupant, n)
	if err != nil {
		return err
	}
	out := json.NewEncoder(os.Stdout)
	out.SetIndent("", "  ")
	return out.Encode(p)
}
func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
