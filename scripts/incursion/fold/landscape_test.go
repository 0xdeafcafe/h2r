package main

import (
	"math"
	"strings"
	"testing"
)

func TestJumpKeepsBypassAndRunout(t *testing.T) {
	a, b := drives[0][10], drives[0][11]
	r := runout{point{(a.X + b.X) / 2, (a.Y + b.Y) / 2, 4}, math.Atan2(b.Y-a.Y, b.X-a.X)}
	road := r
	r.Lip = road.at(0, -11.6)
	for x := -24.; x <= 25; x++ {
		for y := -4.; y <= 4; y++ {
			p := road.at(x, y)
			if r.grade(p) != p {
				t.Fatalf("jump deformed road at %v", p)
			}
		}
	}
	if r.grade(r.at(0, 0)).Z < 6.8 || r.grade(r.at(12, 0)).Z > 4 {
		t.Fatal("missing crest or receiving slope")
	}
	for _, p := range []point{r.at(-21, 0), r.at(9, 4), r.at(29, -3)} {
		if (scenePlan{Jumps: []runout{r}}).clear(p) {
			t.Fatal("landing open to scenery", p)
		}
	}
	for _, heading := range []float64{0, -.7, 1.3, math.Pi} {
		r.Heading = heading
		u, v := r.local(r.at(-11, 6))
		if math.Abs(u+11) > 1e-6 || math.Abs(v-6) > 1e-6 {
			t.Fatal("bad local frame")
		}
	}
}

func TestWaterfallAndOmissions(t *testing.T) {
	var m surfaceMesh
	for i, p := range []point{{40, -6, 9}, {40, 6, 9}, {43, -6, -12}, {43, 6, -12}, {-100, -5, 50}, {-101, -5, 52}, {-100, 5, 50}} {
		m.Verts = append(m.Verts, struct {
			ID       int
			Position [3]float64
		}{i, wu(p)})
	}
	m.Faces = []surfaceFace{{0, 4, []int{0, 1, 2}}, {1, 4, []int{1, 2, 3}}, {2, 4, []int{4, 5, 6}}}
	var p scenePlan
	p.falls(m)
	if len(p.Spray) != 6 {
		t.Fatal("wrong number of spray anchors")
	}
	for _, o := range p.Spray {
		if fromWU(o.Position).X < 39 {
			t.Fatal("upstream cascade captured")
		}
	}
	p = scenePlan{}
	p.falls(surfaceMesh{})
	p.incident(surfaceMesh{})
	if len(p.Pods)+len(p.Spray) > 0 {
		t.Fatal("placement without ground")
	}
}

func TestWorldSpaceCover(t *testing.T) {
	for i := range cells {
		if coord(world(i)) != i {
			t.Fatal("material shifted", i)
		}
	}
	if hash(-9, 100, 73) == hash(-9, 100, 42) {
		t.Fatal("seed ignored")
	}
	for _, x := range []float64{-2., 0, 14.} {
		if math.Abs(noise(x-1e-5, 1.8, 73)-noise(x+1e-5, 1.8, 73)) > 1e-6 {
			t.Fatal("noise seam")
		}
	}
}

func TestStagingChecksNewIndices(t *testing.T) {
	base := []planting{{Index: 0}, {Index: 1}}
	plan := scenePlan{Trees: append([]planting(nil), base...), Shrubs: []grove{{Palette: 19}, {Palette: 20}}}
	plan.Trees[1].Position[0] = 1
	for _, withPods := range []bool{false, true} {
		if withPods {
			plan.Pods = []placement{object(6, point{}, .5, .1, -.2, "pod")}
		}
		count, moves, variant := 0, 0, false
		for _, c := range plan.stage(base, "tiles", "seed") {
			switch c.Method {
			case "scenario.move":
				moves++
				if c.Params["index"] != 1 {
					t.Fatal("moved wrong tree")
				}
			case "scenario.add":
				if c.ExpectIndex == nil || *c.ExpectIndex != len(base)+count {
					t.Fatal("wrong new index", c)
				}
				count++
			case "scenario.set":
				if c.Params["index"] != len(base)+count-1 {
					t.Fatal("setting the wrong row", c)
				}
			case "tag.set":
				variant = variant || c.Params["path"] == "default_variant"
			case "shader.set", "bitmap.import":
				key := "tag"
				if c.Method == "bitmap.import" {
					key = "bitmap"
				}
				if !strings.Contains(c.Params[key].(string), `scenarios\`) {
					t.Fatal("material bound to an import-specific slot", c)
				}
			default:
				t.Fatal("unexpected Studio action", c)
			}
		}
		if count != len(plan.Shrubs)+len(plan.Pods) || moves != 1 || variant != withPods {
			t.Fatal("stale placement", count, moves, variant)
		}
	}
}

func TestColdOpenScenery(t *testing.T) {
	p := scenePlan{Trees: []planting{{Index: 0}}, Pods: []placement{object(6, point{0, 0, 9}, 0, 0, 0, "pod")}}
	saved := []planting{{Index: 0}, {Index: 1, Position: p.Pods[0].Position}}
	if err := p.checkScenery(saved); err != nil {
		t.Fatal(err)
	}
	if p.checkScenery(saved[:1]) == nil {
		t.Fatal("missing pod")
	}
	saved[1].Position[2] += .01
	if p.checkScenery(saved) == nil {
		t.Fatal("displaced pod")
	}
}
