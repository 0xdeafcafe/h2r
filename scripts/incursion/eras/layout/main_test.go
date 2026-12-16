package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func inputs(t *testing.T) (design, cell) {
	t.Helper()
	var d design
	d.Schema = "incursion.architecture.study.v1"
	for path, sha := range briefs {
		d.Briefs = append(d.Briefs, struct{ File, SHA256 string }{path, sha})
	}
	h := &d.Rules.Host
	h.Rise, h.Overhang, h.Thickness, h.Roots, h.Width, h.Height = 12, 18, 3, 2, 6, 5
	u := &d.Rules.Human
	u.Bench, u.Canopy, u.Pad, u.Case, u.Path = []float64{9, 5}, []float64{4, 3}, []float64{12, 12}, []float64{1.2, .7, .6}, 3
	v := &d.Rules.Covenant
	v.Radius, v.Sweep, v.Rise, v.Path = 5, 100, 1, 3
	return d, cell{Groups: 3, Motifs: map[string]estimate{"height": {}, "overhead": {}, "reveal": {}, "camp": {}}}
}
func TestSameHostAndDifferentApproaches(t *testing.T) {
	d, c := inputs(t)
	turns := map[point]bool{}
	for i := range 256 {
		p := proposal{Game: []string{"halo1", "halo2", "halo3"}[i%3], Seed: uint64(i)}
		q := p
		if e := compose(&p, d, c, "human"); e != nil {
			t.Fatal(i, e)
		}
		if e := compose(&q, d, c, "covenant"); e != nil {
			t.Fatal(i, e)
		}
		if !reflect.DeepEqual(p.Host, q.Host) || p.HostHash != q.HostHash {
			t.Fatal("changed the ancient host")
		}
		turns[p.Host.Route[1]] = true
		if len(q.Camp.Shell) != 21 || len(q.Camp.Ramp) != 21 || q.Camp.Ramp[20][2] != 1 {
			t.Fatal("missing curved ramp")
		}
		for j, pt := range q.Camp.Ramp {
			if q.Camp.Shell[j][2]-pt[2] < 2.99 {
				t.Fatal("headroom")
			}
		}
	}
	if len(turns) < 40 {
		t.Fatal("approaches repeat")
	}
}
func TestIntrusions(t *testing.T) {
	d, c := inputs(t)
	p := proposal{Game: "halo2"}
	if e := compose(&p, d, c, "human"); e != nil {
		t.Fatal(e)
	}
	h := p.Host
	h.Lee.Min[0] = 0
	p.Camp.Parts["transit_case_0"] = box{point{5, 1, 0}, point{6, 2, 1}}
	if check(h, p.Camp) == nil {
		t.Fatal("case on route")
	}
	h.Lee.Min[1] = -9
	p.Camp.Parts["transit_case_0"] = box{point{10, -6, 0}, point{11, -5, 1}}
	if check(h, p.Camp) == nil {
		t.Fatal("case on apron")
	}
	d.Rules.Covenant.Rise = 4
	if compose(&p, d, c, "covenant") == nil {
		t.Fatal("excessive slope")
	}
}
func TestIsolation(t *testing.T) {
	d, c := inputs(t)
	dir := filepath.Join(t.TempDir(), "eras")
	if err := os.Mkdir(dir, 0700); err != nil {
		t.Fatal(err)
	}
	write := func(name string, v any) {
		b, e := json.Marshal(v)
		if e != nil {
			t.Fatal(e)
		}
		if e = os.WriteFile(filepath.Join(dir, name), b, 0600); e != nil {
			t.Fatal(e)
		}
	}
	write("architecture.json", d)
	m := profile{Game: "halo2", Cells: map[string]cell{setting: c}}
	write("concept-halo1.json", m)
	if _, e := load(dir, "halo1", "human", 42); e == nil {
		t.Fatal("accepted wrong game")
	}
	write("concept-halo2.json", m)
	if _, e := load(dir, "halo2", "human", 42); e == nil {
		t.Fatal("missing Studio receipt")
	}
	for name, sha := range briefs {
		write(name, map[string]string{"sha256": sha})
	}
	const field = "../field-brief.json"
	write(field, map[string]string{"sha256": briefs["../ancient-brief.json"]})
	if _, e := load(dir, "halo2", "human", 42); e == nil {
		t.Fatal("mismatched Studio receipt")
	}
	write(field, map[string]string{"sha256": briefs[field]})
	p, e := load(dir, "halo2", "human", 42)
	if e != nil {
		t.Fatal(e)
	}
	if p.Evidence["camp"].Mean != nil {
		t.Fatal("invented camp evidence")
	}
	if _, e = load(dir, "halo2", "", 42); e == nil {
		t.Fatal("missing occupant")
	}
	n := .6
	c.Motifs["height"] = estimate{1, &n}
	write("concept-halo2.json", m)
	if _, e = load(dir, "halo2", "human", 42); e == nil {
		t.Fatal("unsupported mention rate")
	}
	c.Motifs["height"] = estimate{2, &n}
	write("concept-halo2.json", m)
	q, e := load(dir, "halo2", "human", 42)
	if e != nil {
		t.Fatal(e)
	}
	if q.Host.Rise != p.Host.Rise+1.2 {
		t.Fatal("supported local motif ignored")
	}
	delete(m.Cells, setting)
	write("concept-halo2.json", m)
	if _, e = load(dir, "halo2", "human", 42); e == nil {
		t.Fatal("borrowed from another cell")
	}
}

func TestGroundedRampEnd(t *testing.T) {
	d, c := inputs(t)
	p := proposal{Game: "halo2"}
	if err := compose(&p, d, c, "covenant"); err != nil {
		t.Fatal(err)
	}
	end := p.Camp.Ramp[len(p.Camp.Ramp)-1]
	const key = "landing_plinth"
	b := p.Camp.Parts[key]
	if b.Max[0] != end[0] || b.Max[2] != end[2] || b.Min[2] != 0 || b.Max[1]-b.Min[1] != 3 {
		t.Fatal("plinth must sit on floor with full-width contact")
	}
	for _, bad := range []box{
		{point{b.Min[0], b.Min[1], .1}, b.Max},
		{b.Min, point{b.Max[0] - .1, b.Max[1], b.Max[2]}},
		{b.Min, point{b.Max[0], b.Max[1] - .1, b.Max[2]}},
		{b.Min, point{b.Max[0], b.Max[1], b.Max[2] - .1}},
		{point{8, b.Min[1], 0}, b.Max},
	} {
		p.Camp.Parts[key] = bad
		if check(p.Host, p.Camp) == nil {
			t.Fatalf("accepted broken landing %+v", bad)
		}
	}
	d.Rules.Covenant.Radius = 6
	if compose(&p, d, c, "covenant") == nil {
		t.Fatal("accepted out-of-bounds ramp")
	}
}

// Opt in with -args -samples DIR so normal tests stay independent of private evidence.
var sampleDir = flag.String("samples", "", "export paired proposals beside the supplied era profiles")

func TestPairedProfiles(t *testing.T) {
	if *sampleDir == "" {
		t.Skip("no private profile directory")
	}
	dir := filepath.Join(*sampleDir, "layouts")
	if err := os.MkdirAll(dir, 0755); err != nil {
		t.Fatal(err)
	}
	for _, game := range []string{"halo1", "halo2", "halo3"} {
		for _, seed := range []uint64{42, 71} {
			var prior string
			for _, occupant := range []string{"human", "covenant"} {
				p, err := load(*sampleDir, game, occupant, seed)
				if err != nil {
					t.Fatal(err)
				}
				if prior != "" && prior != p.HostHash {
					t.Fatal("host drift")
				}
				prior = p.HostHash
				encoded, err := json.MarshalIndent(p, "", "  ")
				if err != nil {
					t.Fatal(err)
				}
				name := fmt.Sprintf("%s-%s-%d.json", game, occupant, seed)
				if err = os.WriteFile(filepath.Join(dir, name), append(encoded, '\n'), 0644); err != nil {
					t.Fatal(err)
				}
				t.Log(name, p.HostHash, p.Host.Rise, p.Host.Shelf.Max[0], p.Host.Route[1])
			}
		}
	}
}

func TestAuthoredSectionsWithoutLearnedSignal(t *testing.T) {
	d, c := inputs(t)
	var common host
	for _, game := range []string{"halo1", "halo2", "halo3"} {
		p := proposal{Game: game, Seed: 42}
		if err := compose(&p, d, c, "human"); err != nil {
			t.Fatal(err)
		}
		for _, e := range p.Evidence {
			if e.Mean != nil {
				t.Fatal("borrowed evidence")
			}
		}
		s := p.Host.Section
		switch game {
		case "halo1":
			if s.Blocks["bridge_haunch"].Max[2] != p.Host.Shelf.Min[2] || s.Blocks["blade"].Min[2] != p.Host.Rise {
				t.Fatal("detached bridge or blade")
			}
		case "halo2":
			if len(s.Extension) != 2 || s.Extension[0][2] != p.Host.Rise || len(s.Blocks) != 3 {
				t.Fatal("missing elevated rib or terraces")
			}
		case "halo3":
			if _, ok := s.Blocks["bay_2"]; ok || len(s.Blocks) != 3 {
				t.Fatal("missing open bay")
			}
		}
		p.Host.Section = section{}
		if game == "halo1" {
			common = p.Host
		} else if !reflect.DeepEqual(common, p.Host) {
			t.Fatal("authoring altered common route")
		}
	}
}
