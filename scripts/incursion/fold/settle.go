package main

import (
	"fmt"
	"math"
	"strings"
)

type planting struct {
	Index    int        `json:"index"`
	Position [3]float64 `json:"position"`
	Label    string     `json:"label,omitempty"`
}

// Studio's saved triangles are the ground truth after subdivision, including
// the undersides of shelves. The highest intersection wins at an overhang.
func (m surfaceMesh) floor(x, y float64) (z, nz float64, material int) {
	z, material = math.Inf(-1), -1
	p := point{x, y, 0}
	at := func(id int) point {
		v := m.Verts[id].Position
		return point{v[0] * metres, v[1] * metres, v[2] * metres}
	}
	for _, f := range m.Faces {
		if f.Material > 2 {
			continue
		}
		a, b, c := at(f.Verts[0]), at(f.Verts[1]), at(f.Verts[2])
		if x < min(a.X, b.X, c.X) || x > max(a.X, b.X, c.X) || y < min(a.Y, b.Y, c.Y) || y > max(a.Y, b.Y, c.Y) {
			continue
		}
		u, v, w := b.sub(a), c.sub(a), p.sub(a)
		n := u.cross(v)
		if n.Z <= 1e-8 {
			continue
		}
		s, t := w.cross(v).Z/n.Z, u.cross(w).Z/n.Z
		h := a.Z + s*u.Z + t*v.Z
		if s >= -1e-6 && t >= -1e-6 && s+t <= 1.000001 && h > z {
			z, nz, material = h, n.unit().Z, f.Material
		}
	}
	return
}

func (m surfaceMesh) settle(trees []planting) []planting {
	var moves []planting
	var used []point
	clearance := math.Inf(1)
	for _, tree := range trees {
		found := false
		gap := 5.8
		if strings.Contains(tree.Label, "bush") {
			gap = 3.1
		}
		for i := range 480 {
			r := 1.4 * math.Sqrt(float64(i))
			angle := float64(i) * 2.39996323
			p := point{tree.Position[0]*metres + r*math.Cos(angle), tree.Position[1]*metres + r*math.Sin(angle), 0}
			dist, _ := drive(p)
			if dist < 6.4 || margin(p) < 5 || math.Hypot(p.X+79, p.Y+93) < 41 || math.Hypot(p.X-37, p.Y-78) < 23 {
				continue
			}
			crowded := false
			for _, q := range used {
				if math.Hypot(p.X-q.X, p.Y-q.Y) < gap {
					crowded = true
					break
				}
			}
			if crowded {
				continue
			}
			z, n, mat := m.floor(p.X, p.Y)
			if mat != 0 || n < .82 || z < level(p.X)+.7 || z > 32 || z > height(p.X, p.Y)+3.6 {
				continue
			}
			p.Z = z - .18
			if i != 0 || math.Abs(tree.Position[2]*metres-p.Z) > .015 {
				moves = append(moves, planting{Index: tree.Index, Position: wu(p)})
			}
			used = append(used, p)
			clearance = min(clearance, dist)
			found = true
			break
		}
		if !found {
			panic(fmt.Sprintf("no ground for tree %d", tree.Index))
		}
	}
	fmt.Printf("%d of %d plants adjusted, minimum centreline clearance %.2f m\n", len(moves), len(trees), clearance)
	return moves
}

func (m surfaceMesh) survey() {
	for j, lane := range drives {
		peak, depth, run := 0., 0., 0.
		var last float64
		for i := 1; i < len(lane); i++ {
			a, b := lane[i-1], lane[i]
			span := math.Hypot(a.X-b.X, a.Y-b.Y)
			steps := int(math.Ceil(span))
			for k := 0; k <= steps; k++ {
				t := float64(k) / float64(steps)
				x, y := mix(a.X, b.X, t), mix(a.Y, b.Y, t)
				z, _, mat := m.floor(x, y)
				if mat < 0 {
					panic("road runs out of terrain")
				}
				if k > 0 {
					grade := math.Abs(last-z) * float64(steps) / span
					if grade > .28 {
						fmt.Printf("steep near %.2f %.2f z %.2f grade %.2f mat %d\n", x, y, z, grade, mat)
					}
					peak = max(peak, grade)
				}
				if margin(point{x, y, z}) < 0 {
					depth = max(depth, level(x)-z)
				}
				last = z
			}
			run += span
		}
		fmt.Printf("route %d length %.0f m, steepest sampled grade %.0f%%, water depth up to %.2f m\n", j+1, run, 100*peak, depth)
	}
	for _, x := range []float64{-130, -85, -18, 13, 44, 74} {
		z, _, _ := m.floor(x, river(x).y)
		fmt.Printf("channel at x=%.0f m: bed %.2f m below design level\n", x, level(x)-z)
	}
}
