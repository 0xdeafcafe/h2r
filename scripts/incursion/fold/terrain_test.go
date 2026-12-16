package main

import (
	"bufio"
	"io"
	"math"
	"testing"
)

func TestDrainage(t *testing.T) {
	m := mesh{Writer: bufio.NewWriter(io.Discard)}
	g := m.valley()
	last := math.Inf(1)
	for _, row := range g {
		x := row[0].X
		h := level(x)
		if h > last {
			t.Fatalf("uphill water at %.1f", x)
		}
		last = h
		if len(row) != len(g[0]) {
			t.Fatal("unequal bank resolution")
		}
		for j := 1; j < len(row); j++ {
			if row[j].Y <= row[j-1].Y {
				t.Fatalf("bank fold at %v", row[j])
			}
		}
		if x >= -181 && height(x, river(x).y) >= h {
			t.Fatalf("blocked outlet at %.1f", x)
		}
		if x < -202 {
			a, b := feeds(x)
			if a.y+a.w >= b.y-b.w || height(x, a.y) >= h || height(x, b.y) >= h {
				t.Fatalf("missing headwater at %.1f", x)
			}
		}
	}
	if level(-185) != level(-50) || level(103)-level(110) != 51 {
		t.Fatal("lake or ravine levels changed")
	}
	if m.count > 65535-3*3600 {
		t.Fatal("leave vertex budget for three fixtures")
	}
	g.triangles(func(a, b, c point) {
		if b.sub(a).cross(c.sub(a)).Z <= 0 {
			t.Fatalf("inverted triangle at %v", a)
		}
	})
}

func TestBedAndFord(t *testing.T) {
	depth := func(x, y float64) float64 { return level(x) - fit(point{x, y, height(x, y)}).Z }
	if d := depth(-130, river(-130).y); d < 7 || d > 12 {
		t.Fatalf("lake %.2f", d)
	}
	if d := depth(-18, river(-18).y); d < .08 || d > .35 {
		t.Fatalf("ford %.2f", d)
	}
	for x := -180.; x < 95; x++ {
		if d := depth(x, river(x).y); d <= 0 {
			t.Fatalf("dry centre at %.2f", x)
		}
	}
	for i, lane := range drives {
		for j, p := range lane {
			dist, z := drive(p)
			if dist > 1e-6 || math.Abs(z-p.Z) > .001 {
				t.Fatalf("discontinuous route at %d/%d", i, j)
			}
		}
	}
}
func TestGroundBelowScenery(t *testing.T) {
	var m surfaceMesh
	for i := range 6 {
		var v struct {
			ID       int
			Position [3]float64
		}
		v.ID = i
		v.Position = [3]float64{[3]float64{0, 1, 0}[i%3], [3]float64{0, 0, 1}[i%3], float64(i / 3)}
		m.Verts = append(m.Verts, v)
	}
	m.Faces = []surfaceFace{{0, 0, []int{0, 1, 2}}, {1, 2, []int{3, 4, 5}}}
	if z, _, mat := m.floor(.3, .4); mat != 2 || z != metres {
		t.Fatal("missed rock above grass")
	}
	if _, _, mat := m.floor(3, 3); mat != -1 {
		t.Fatal("used bounding box as triangle")
	}
	m.Faces[1].Material = 3
	if z, _, mat := m.floor(.3, .4); mat != 0 || z != 0 {
		t.Fatal("water counted as ground")
	}
}
