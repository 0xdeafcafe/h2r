package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"sort"
)

// First environment pass on the Studio document. IDs come from geometry.read.
// The output is a list of mesh.apply operations, never a replacement BSP.
type surfaceFace struct {
	ID, Material int
	Verts        []int
}
type surfaceMesh struct {
	Verts []struct {
		ID       int
		Position [3]float64
	}
	Faces []surfaceFace
}
type op map[string]any

const metres = 3.048

func wu(p point) [3]float64 { return [3]float64{p.X / metres, p.Y / metres, p.Z / metres} }
func along(a, b, p point) (float64, float64) {
	u, v := b.X-a.X, b.Y-a.Y
	t := min(1, max(0, ((p.X-a.X)*u+(p.Y-a.Y)*v)/(u*u+v*v)))
	return math.Hypot(p.X-a.X-t*u, p.Y-a.Y-t*v), mix(a.Z, b.Z, t)
}

// Two shelves meet at a shallow ford. The north track runs past the landing,
// the south track reaches the emitter and overlooks the drop.
var drives = [][]point{
	{{-172, -61, 5}, {-134, -51, 6}, {-98, -60, 9}, {-73, -60, 8}, {-42, -37, 4}, {-19, -12, 1.3}, {2, -6, 2}, {27, -22, 2}, {57, -42, 3}, {86, -46, 3}, {114, -53, 4}, {157, -57, 4}, {181, -63, 4}},
	{{-171, 91, 9}, {-128, 106, 9}, {-88, 101, 8}, {-56, 73, 6}, {-30, 39, 4}, {-4, 48, 5}, {28, 51, 6}, {62, 37, 5}, {90, 30, 4}, {114, 47, 4}, {151, 56, 4}, {182, 63, 5}},
	{{-19, -12, 1.3}, {-18, 3, -.79}, {-21, 14, -.72}, {-30, 39, 4}},
}

func drive(p point) (float64, float64) {
	best, z := math.Inf(1), 0.
	for _, lane := range drives {
		for j := 1; j < len(lane); j++ {
			d, h := along(lane[j-1], lane[j], p)
			if d < best {
				best, z = d, h
			}
		}
	}
	return best, z
}
func margin(p point) float64 {
	c := river(p.X)
	if p.X < -198 {
		a, b := feeds(p.X)
		return min(math.Abs(p.Y-a.y)-a.w, math.Abs(p.Y-b.y)-b.w)
	}
	return math.Abs(p.Y-c.y) - c.w
}
func fit(p point) point {
	// Route the low river out of sight after the conduit crossing.
	if p.X > 196 {
		p.Y += .58*(p.X-196) + 1.52*max(0, p.X-222)
		return p
	}
	// Keep a wet shelf at the shore. Alternate inside-bend gravel bars
	// and scour pools without raising the bed into the water sheet.
	edge := margin(p)
	if edge < -.03 && p.X < 100 {
		w := river(p.X)
		bend := math.Sin((p.X+26)/21) * (p.Y - w.y) / w.w
		deep := ramp(-42, -80, p.X) * ramp(-201, -166, p.X)
		depth := level(p.X) - p.Z
		depth *= 1 + .21*bend*(1-deep) + .13*bends(p.X*2.7, p.Y*3.1)
		depth += deep * ramp(6, 36, -edge) * 2.8
		p.Z = level(p.X) - max(.09, depth)
	}
	d, h := drive(p)
	if d < 19 {
		if p.X > -32 && p.X < -8 && p.Y > -9 && p.Y < 31 {
			// Ramp through the shore into the ford, with no lip at the wet edge.
			h = max(h, level(p.X)-.28)
		} else if margin(p) < -.04 {
			h = min(h, level(p.X)-.25)
		} else {
			h = max(h, level(p.X)+.12)
		}
		p.Z = mix(p.Z, h, ramp(19, 10.5, d))
		// The ford must leave a continuous channel between the graded banks.
		if edge < -.90*river(p.X).w && p.Z >= level(p.X) {
			p.Z = level(p.X) - .06
		}
	}
	return p
}
func (m surfaceMesh) ops() []op {
	if len(m.Faces) != 17298 || len(m.Verts) != 9005 {
		panic("expected the first saved Fold structure")
	}
	points := make([]point, len(m.Verts))
	ground := map[int]bool{}
	water := map[int]bool{}
	for _, f := range m.Faces {
		for _, i := range f.Verts {
			if f.Material <= 2 {
				ground[i] = true
			}
			if f.Material == 3 || f.Material == 4 {
				water[i] = true
			}
		}
	}
	var moves []any
	for _, v := range m.Verts {
		p := point{v.Position[0] * metres, v.Position[1] * metres, v.Position[2] * metres}
		q := p
		if ground[v.ID] {
			q = fit(p)
		}
		if water[v.ID] && p.X > 196 {
			q = fit(p)
		}
		if q != p {
			moves = append(moves, []any{v.ID, wu(q)})
		}
		points[v.ID] = q
	}
	ops := []op{{"op": "move_verts", "moves": moves}}
	selectFaces := func(ids []int) { ops = append(ops, op{"op": "mode", "mode": "face"}, op{"op": "select", "ids": ids}) }
	paint := func(ids []int, material int, freq float64) {
		if len(ids) == 0 {
			return
		}
		selectFaces(ids)
		ops = append(ops, op{"op": "set_material", "material": material}, op{"op": "uv_project", "projection": "box"}, op{"op": "uv_transform", "matrix": [2][3]float64{{freq, 0, 0}, {0, freq, 0}}})
	}
	var beach, cliff, refine, ripples []int
	// Grass on the tops, vertical rock around them. Choose entire local fans
	// so each outcrop has a continuous, irregular silhouette.
	fans := map[int][]int{}
	for _, f := range m.Faces {
		if f.Material == 3 {
			ripples = append(ripples, f.ID)
		}
		if f.Material > 2 {
			continue
		}
		a, b, c := points[f.Verts[0]], points[f.Verts[1]], points[f.Verts[2]]
		p := a.add(b).add(c)
		p = point{p.X / 3, p.Y / 3, p.Z / 3}
		n := b.sub(a).cross(c.sub(a)).unit()
		d := margin(p)
		width := 4.1 + 1.6*math.Sin(p.X/13+p.Y/21) + 1.1*math.Cos(p.Y/8)
		shore := d < width && p.Z-level(p.X) < 2.7 && n.Z > .72 && p.X <= 196
		if shore && !(d < -1.3 && bends(p.X*1.6, p.Y*1.2) > 1.24) {
			beach = append(beach, f.ID)
			if d > -4 && d < 2.1 && p.X > -264 && p.X < 100 {
				refine = append(refine, f.ID)
			}
		} else if f.Material == 1 {
			cliff = append(cliff, f.ID)
		}
		if n.Z > .74 && f.Material <= 1 {
			for _, i := range f.Verts {
				fans[i] = append(fans[i], f.ID)
			}
		}
	}
	paint(cliff, 2, .045)
	paint(beach, 1, .55)
	// Tighter surface detail, uninterrupted where the lake drains.
	selectFaces(ripples)
	ops = append(ops, op{"op": "uv_transform", "matrix": [2][3]float64{{6.9, 1.1, 0}, {-.7, 5.3, 0}}})
	// Three successive rings form a battered foot, the hanging lip, and cap.
	type rock struct {
		centre point
		height float64
		large  bool
	}
	var caps, stones []int
	occupied := map[int]bool{}
	rim := map[int]rock{}
	var peaks []any
	pick := func(x, y, h float64, large bool) {
		best, id := math.Inf(1), -1
		for i, p := range points {
			if len(fans[i]) < 4 || occupied[i] || p.Z > 37 || p.X > 190 || p.X < -209 {
				continue
			}
			dist := math.Hypot(x-p.X, y-p.Y)
			if dist >= best || dist > 17 {
				continue
			}
			route, _ := drive(p)
			if route < 10 || math.Hypot(p.X+79, p.Y+93) < 40 || math.Hypot(p.X-37, p.Y-78) < 24 || margin(p) < -6 || p.Z < level(p.X)-1.4 {
				continue
			}
			ok := true
			edges := map[int]int{}
			for _, j := range fans[i] {
				for _, k := range m.Faces[j].Verts {
					q := points[k]
					r, _ := drive(q)
					if occupied[k] || r < 5.7 || math.Abs(q.Z-p.Z) > h*.67+1.35 || math.Hypot(q.X-p.X, q.Y-p.Y) > 13 {
						ok = false
					}
					if k != i {
						edges[k]++
					}
				}
			}
			for _, n := range edges {
				if n != 2 {
					ok = false
				}
			}
			if ok {
				best, id = dist, i
			}
		}
		if id < 0 {
			return
		}
		p := points[id]
		if large {
			caps = append(caps, fans[id]...)
		} else {
			stones = append(stones, fans[id]...)
		}
		for _, j := range fans[id] {
			for _, k := range m.Faces[j].Verts {
				occupied[k] = true
				if k != id {
					rim[k] = rock{p, h, large}
				}
			}
		}
		peaks = append(peaks, []any{id, wu(p.add(point{0, 0, h}))})
	}
	for _, p := range []point{{-146, -80, 10}, {-54, 24, 7}, {-88, 88, 7}, {36, -60, 9}, {75, 9, 8}, {-174, 78, 11}, {-185, -42, 8}, {119, 92, 10}, {25, 108, 9}, {-3, -82, 8}, {151, -93, 12}} {
		pick(p.X, p.Y, p.Z, true)
	}
	// Broken shelves at the mouths and individual rocks in the current.
	for j := range 34 {
		x := -198. + float64(j)*8.6
		c := river(x)
		pick(x, c.y+math.Copysign(c.w-2.8, math.Cos(float64(j)*1.6)), .68+.72*math.Abs(math.Sin(x)), false)
	}
	for j := range 96 {
		x := -194 + float64((j*79)%375)
		c := river(x)
		sign := 1.
		if j%2 == 1 {
			sign = -1
		}
		pick(x, c.y+sign*(c.w+float64((j*17)%43)), 1.05+1.45*math.Abs(math.Sin(float64(j)*21)), false)
	}
	ids := append(append([]int{}, caps...), stones...)
	if len(ids) == 0 {
		panic("no eligible sites")
	}
	selectFaces(ids)
	var keys []int
	for i := range rim {
		keys = append(keys, i)
	}
	sort.Ints(keys)
	for range 3 {
		ops = append(ops, op{"op": "extrude_faces", "offset": [3]float64{0, 0, .5}})
	}
	var walls []int
	for k := range 3 * len(keys) {
		walls = append(walls, len(m.Faces)+k)
	}
	for j, id := range keys {
		r := rim[id]
		p := r.centre
		v := points[id].sub(p)
		variation := .09 * math.Sin(float64(id)*3.9)
		for layer := range 3 {
			radius := []float64{.68, .82, .59}[layer] + variation
			if !r.large {
				radius = []float64{.52, .33, .13}[layer] + variation*1.14
			}
			z := []float64{.23, .82, .96}[layer]*r.height + variation*r.height*.45
			q := point{p.X + v.X*radius + .14*z, p.Y + v.Y*radius - .06*z, p.Z + z + v.Z*.22}
			if !r.large {
				q.X += .27 * z * math.Cos(p.Y)
				q.Y += .24 * z * math.Sin(p.X)
				q.Z += variation*1.55*r.height + .13*v.Z
			}
			peaks = append(peaks, []any{len(m.Verts) + layer*len(keys) + j, wu(q)})
		}
	}
	ops = append(ops, op{"op": "move_verts", "moves": peaks})
	paint(append(walls, stones...), 2, .072)
	paint(caps, 0, .52)
	selectFaces(refine)
	ops = append(ops, op{"op": "mode", "mode": "edge"}, op{"op": "subdivide", "cuts": 1}, op{"op": "select_none"})
	fmt.Println("shore", len(beach), "subdivide", len(refine), "outcrops", len(peaks)-3*len(keys), "rock sides", len(walls))
	return ops
}
func readJSON(input string, dest any) {
	b, err := os.ReadFile(input)
	if err != nil {
		panic(err)
	}
	if err = json.Unmarshal(b, dest); err != nil {
		panic(err)
	}
}
func environment(input, output string) {
	var m surfaceMesh
	readJSON(input, &m)
	writeJSON(output, m.ops())
}
