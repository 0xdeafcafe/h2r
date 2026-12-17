package main

import (
	"math"
	"os"
	"path/filepath"
	"testing"
)

func checkSpaceHull(t *testing.T, h spaceHull) {
	t.Helper()
	if len(h.Planes) != len(h.Faces) || len(h.Planes) > 64 {
		t.Fatal("mismatched faces or engine limit")
	}
	type edge [2][3]float64
	edges := map[edge]int{}
	for i, face := range h.Faces {
		r, p := face.Ring, h.Planes[i]
		n := point{p[0], p[1], p[2]}
		if len(r) < 3 || len(r) > 32 || math.Abs(n.X*n.X+n.Y*n.Y+n.Z*n.Z-1) > 1e-6 {
			t.Fatalf("invalid face %d", i)
		}
		for j, v := range r {
			for k, plane := range h.Planes {
				d := plane[0]*v[0] + plane[1]*v[1] + plane[2]*v[2] - plane[3]
				if d > 1e-6 || (i == k && math.Abs(d) > 1e-6) {
					t.Fatalf("corner outside supporting plane %d by %.6f", k, d)
				}
			}
			b, c := r[(j+1)%len(r)], r[(j+2)%len(r)]
			cross := fromWU(b).sub(fromWU(v)).cross(fromWU(c).sub(fromWU(b)))
			if cross.X*n.X+cross.Y*n.Y+cross.Z*n.Z <= 0 {
				t.Fatal("winding")
			}
			edges[edge{v, b}]++
		}
	}
	for pair, count := range edges {
		if count != 1 || edges[edge{pair[1], pair[0]}] != 1 {
			t.Fatal("open edge", pair)
		}
	}
}

func TestSections(t *testing.T) {
	s := section{9, 7, 2, 1.5, 2}
	for _, side := range []float64{-1, 1} {
		for _, p := range []spacePiece{
			s.socket("seat", point{}, side),
			s.ashlar("pier", point{}, side, true),
			s.ashlar("cap", point{}, side, false),
		} {
			checkSpaceHull(t, p.Hulls[0])
		}
	}
}

func TestCliffSpaces(t *testing.T) {
	b := os.Getenv("FOLD_EXPORTS")
	if b == "" {
		t.Skip("set FOLD_EXPORTS to the reopened Cascade exports")
	}
	catalog := filepath.Join(filepath.Dir(b), "world", "prefabs")
	for _, path := range []string{
		filepath.Join(catalog, "catalogue.json"),
		filepath.Join(os.Getenv("TMPDIR"), "cluster:81f01fa4:57.json"),
		filepath.Join(os.Getenv("TMPDIR"), "cluster:81f01fa4:72.json"),
	} {
		if _, err := os.Stat(path); os.IsNotExist(err) {
			t.Skip("requires Studio section catalogue and cluster exports")
		}
	}
	out := t.TempDir()
	path := filepath.Join(b, "incursion_fold_cascade-mesh.json")
	if err := spaces(path, catalog, os.Getenv("TMPDIR"), out); err != nil {
		t.Fatal(err)
	}
	var m surfaceMesh
	readJSON(path, &m)
	var survey aiReport
	readJSON(filepath.Join(b, "pursuit-survey.json"), &survey)
	for name, count := range map[string]int{"wall_complex": 5, "relic_temple": 4} {
		var pieces []spacePiece
		readJSON(filepath.Join(out, name+".json"), &pieces)
		if len(pieces) != count {
			t.Fatal("wrong number of pieces")
		}
		var front, headerBase float64
		for _, p := range pieces {
			h := p.Hulls[0]
			checkSpaceHull(t, h)
			var points []point
			for _, f := range h.Faces {
				for _, v := range f.Ring {
					points = append(points, fromWU(v))
				}
			}
			lo, hi := spaceBounds(points)
			if p.ID != "fold.wall_complex.socket0" && p.ID != "fold.wall_complex.socket1" {
				side := math.Copysign(1, lo.Y)
				face := min(side*lo.Y, side*hi.Y)
				if front == 0 {
					front, headerBase = face, lo.Z
				}
				if math.Abs(front-face) > .001 {
					t.Fatal("front faces are not aligned", p.ID)
				}
				if hi.Z <= headerBase+.001 && p.ID != "fold.relic_temple.threshold" {
					if math.Abs(headerBase-hi.Z) > .001 {
						t.Fatal("gap at lintel", p.ID)
					}
					// The upright's face must reach the lintel above exposed
					// rock along its whole height, including the bevels.
					for i := 0; i <= 16; i++ {
						z := lo.Z + (hi.Z-lo.Z)*float64(i)/16
						y, err := m.bankAt((lo.X+hi.X)/2, z, side)
						if err != nil || side*y-front < .1 {
							t.Fatalf("%s hidden by cliff at %.2f m", p.ID, z)
						}
					}
				}
			}
			cut, show, err := m.bankContact(p)
			if err != nil {
				t.Fatal(err)
			}
			t.Logf("%s bank contact %.2f m, exposed %.2f m", p.ID, cut, show)
			if cut < .1 || show < .1 || hi.Z >= 0 {
				t.Fatal("detached, buried or above grade", p.ID)
			}
			for _, site := range survey.Sites {
				for _, path := range site.Paths {
					for _, pt := range path {
						near := point{min(hi.X, max(lo.X, pt.X)), min(hi.Y, max(lo.Y, pt.Y)), 0}
						if pt.Z < hi.Z+.5 && dist(pt, near) < aiRadius {
							t.Fatal("approach obstructed", site.ID, p.ID)
						}
					}
				}
			}
		}
	}
}
