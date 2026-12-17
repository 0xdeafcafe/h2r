package main

import (
	"math"
	"os"
	"path/filepath"
	"testing"
)

func TestCascadeSections(t *testing.T) {
	for i, r := range cascadeRows {
		row := river(r.x)
		lastY := math.Inf(-1)
		for j := range 6 {
			q := point{r.x, row.y + (float64(j)*.4-1)*(row.w+.35), level(r.x)}
			v := corner{point: q}
			c := cascadeCorner(v, false)
			if c != cascadeCorner(c, false) || c.normal.X <= 0 || c.normal.Z <= 0 || c.Y <= lastY {
				t.Fatal("non-repeatable or reversed", i, j, c)
			}
			lastY = c.Y
			if (j == 0 || j == 5 || i == 0) && c.point != q {
				t.Fatal("moved shore or crest", c)
			}
			if i == 0 || i == 4 {
				pool := cascadeCorner(v, true)
				if pool.point != c.point || pool.normal != c.normal || pool.uv != v.uv {
					t.Fatal("open join", c)
				}
			}
			if i > 0 && j > 0 && j < 5 && c.X <= q.X {
				t.Fatal("flat interior", c)
			}
		}
	}
	other := corner{point: point{-248, 0, 20}, uv: uv{.3, .4}}
	if cascadeCorner(other, false) != other {
		t.Fatal("changed headwaters")
	}
}

func TestCascadeSavedFold(t *testing.T) {
	dir := os.Getenv("FOLD_EXPORTS")
	if dir == "" {
		t.Skip("set FOLD_EXPORTS to the directory holding saved-mesh.json")
	}
	var m surfaceMesh
	readJSON(filepath.Join(dir, "saved-mesh.json"), &m)
	water := map[point]point{}
	count := 0
	for _, f := range m.Faces {
		if f.Material != 3 && f.Material != 4 {
			continue
		}
		var tri [3]corner
		for i, k := range f.Verts {
			tri[i].point = m.pos(k)
		}
		out := cascadePool(tri)
		if f.Material == 4 {
			out = cascade(tri)
		}
		for i, v := range out {
			p := tri[i].point
			if prev, ok := water[p]; ok && prev != v.point {
				t.Fatal("crack", p)
			}
			water[p] = v.point
		}
		if tri == out {
			continue
		}
		n := out[1].point.sub(out[0].point).cross(out[2].point.sub(out[0].point))
		if n.Z <= 0 {
			t.Fatal("inverted surface", f.ID, n, out)
		}
		if f.Material == 4 {
			count++
			if n.X <= 0 || out != cascade(out) {
				t.Fatal("invalid fall", f.ID)
			}
			for _, v := range out {
				if v.U <= 0 || v.U >= 1 || v.V <= 0 || v.V >= 1 {
					t.Fatal("wrapped UV", v)
				}
			}
			// A connected curtain can still vanish behind the rock face.
			// Sample inside every panel, away from the deliberately buried
			// outer bank edge, against the saved ground triangles.
			c := out[0].point.add(out[1].point).add(out[2].point)
			if z, _, mat := m.floor(c.X/3, c.Y/3); mat < 0 || z >= c.Z/3 {
				t.Fatal("curtain clips terrain", f.ID, z, c.Z/3)
			}
		}
	}
	if count != 40 {
		t.Fatal("unexpected curtain triangle count", count)
	}
}

func TestCascadeFroth(t *testing.T) {
	for _, i := range []int{0, len(cascadeRows) - 1} {
		for j := range 6 {
			u := float64(j) / 5
			start := froth(i, u, 0)
			join := cascadeCorner(start, false)
			if start.point != join.point || math.Abs(start.U-join.U) > 1e-6 || math.Abs(start.V-join.V) > 1e-6 {
				t.Fatal("foam breaks at the edge", i, j, start, join)
			}
			end := froth(i, u, 1)
			if end.U > .02 || end.Z >= level(end.X) {
				t.Fatal("exposed end of foam", end)
			}
			if j > 0 && j < 5 && froth(i, u, .23).Z <= start.Z {
				t.Fatal("submerged at impact", i, j)
			}
		}
	}
	count := 0
	whitewater(func(tri [3]corner) {
		count++
		a, b, c := tri[0].point, tri[1].point, tri[2].point
		if b.sub(a).cross(c.sub(a)).Z <= 0 {
			t.Fatal("folded spray", tri)
		}
	})
	if count != 340 {
		t.Fatal("missing foam strip", count)
	}
}
