package main

import (
	"bufio"
	"fmt"
	"math"
	"os"
)

func cross(a, b point) point {
	return point{a[1]*b[2] - a[2]*b[1], a[2]*b[0] - a[0]*b[2], a[0]*b[1] - a[1]*b[0]}
}
func add(a, b point, t float64) point {
	for j := range a {
		a[j] += b[j] * t
	}
	return a
}
func normal(p plane) point { return point{p[0], p[1], p[2]} }

// Intersect the convex half spaces by clipping each supporting polygon.
func mesh(ps []plane, s shape) (faces [][]point) {
	for i, p := range ps {
		n := normal(p)
		mid := add(s.Mid, n, p[3]-dot(n, s.Mid))
		axis := point{1, 0, 0}
		if math.Abs(n[0]) > .8 {
			axis = point{0, 1, 0}
		}
		u := cross(n, axis)
		v := cross(n, u)
		r := 4 * math.Sqrt(dot(s.Half, s.Half))
		var poly []point
		for _, pair := range [][2]float64{{-1, -1}, {1, -1}, {1, 1}, {-1, 1}} {
			poly = append(poly, add(add(mid, u, r*pair[0]), v, r*pair[1]))
		}
		for j, q := range ps {
			if i == j || len(poly) == 0 {
				continue
			}
			var next []point
			a := poly[len(poly)-1]
			da := dot(normal(q), a) - q[3]
			for _, b := range poly {
				db := dot(normal(q), b) - q[3]
				if (da > 0) != (db > 0) {
					next = append(next, add(a, add(b, a, -1), da/(da-db)))
				}
				if db <= 0 {
					next = append(next, b)
				}
				a, da = b, db
			}
			poly = next
		}
		var area point
		for j, a := range poly {
			area = add(area, cross(a, poly[(j+1)%len(poly)]), 1)
		}
		if dot(area, n) > 1e-10 {
			faces = append(faces, poly)
		}
	}
	return
}

type counts struct{ Bound, RawBlocks, Hulls, Invalid, Triangles, OriginalBlocks, DecodedBlocks, NewBlocks, LostBlocks int }

func evaluate(s site, path string, predict func(shape, string) profile) {
	f, e := os.Create(path + ".obj")
	must(e)
	w := bufio.NewWriter(f)
	var c counts
	for _, a := range s.Instances {
		for j, h := range a.Hulls {
			if !architecture(h) {
				continue
			}
			sh := measure(h)
			raw := sh.planes(predict(sh, h.Faces[0].Material))
			ps := raw
			faces := mesh(ps, sh)
			for _, bound := range s.Report.Checks.Native.Surfaces {
				if a.ID == bound.Instance && j == bound.Hull {
					c.Bound++
					ps = h.Planes
					faces = nil
					for _, face := range h.Faces {
						faces = append(faces, face.Ring)
					}
					break
				}
			}
			c.Hulls++
			if len(faces) < 4 {
				c.Invalid++
				continue
			}
			fmt.Fprintf(w, "o %s-%d\n", a.ID, j)
			for _, face := range faces {
				for _, p := range face {
					fmt.Fprintf(w, "v %.8f %.8f %.8f\n", p[0], p[1], p[2])
				}
				for k := 2; k < len(face); k++ {
					b, d := add(face[k-1], face[0], -1), add(face[k], face[0], -1)
					n := cross(b, d)
					if dot(n, n) < 1e-20 {
						continue
					}
					fmt.Fprintf(w, "f %d %d %d\n", -len(face), k-1-len(face), k-len(face))
					c.Triangles++
				}
			}
			for _, route := range [][]point{s.Report.ToDeck, s.Report.Checks.Stores} {
				for i := 1; i < len(route); i++ {
					x, y := route[i-1], route[i]
					old, newHit := blocks(h.Planes, x, y), blocks(ps, x, y)
					if !old && blocks(raw, x, y) {
						c.RawBlocks++
					}
					if old {
						c.OriginalBlocks++
					}
					if newHit {
						c.DecodedBlocks++
					}
					if !old && newHit {
						c.NewBlocks++
					}
					if old && !newHit {
						c.LostBlocks++
					}
				}
			}
		}
	}
	if c.Bound != 3 {
		panic("unresolved walk binding")
	}
	must(w.Flush())
	must(f.Close())
	save(path, c)
}
