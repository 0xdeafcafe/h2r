package main

import (
	"fmt"
	"math"
)

type placement struct {
	grove
	Rot  [3]float64 `json:"rot"`
	Role string     `json:"role"`
}

func object(index int, p point, yaw, pitch, roll float64, role string) placement {
	return placement{grove{index, wu(p), 1, yaw}, [3]float64{yaw, pitch, roll}, role}
}

// One small story in a pull-off. Use the same slope and ground tests on
// other seeds. If there is no approach and no clear sky, omit the site.
func (plan *scenePlan) incident(m surfaceMesh) {
	best := -1e9
	for k := range 480 {
		road := drives[k%2]
		j := 1 + (k/2)%(len(road)-1)
		a, b := road[j-1], road[j]
		h := math.Atan2(b.Y-a.Y, b.X-a.X)
		t := .5 + .45*hash(k, 54, plan.Seed)
		r := runout{point{mix(a.X, b.X, t), mix(a.Y, b.Y, t), mix(a.Z, b.Z, t)}, h}
		shift := math.Copysign(17+4*hash(k, 64, plan.Seed), hash(k, 71, plan.Seed))
		score := hash(k, 55, plan.Seed)
		ps := []point{r.at(-5, shift), r.at(6, shift+3)}
		ok := true
		for i, p := range ps {
			d, _ := drive(p)
			if !plan.clear(p) || d < 11 || margin(p) < 5 || p.X > 95 || p.X < -181 || dist(p, point{-79, -93, 0}) < 48 || dist(p, point{37, 78, 0}) < 30 {
				ok = false
				break
			}
			z, n, mat := m.floor(p.X, p.Y)
			if n < .94 || mat != 0 || z < level(p.X)+.9 || math.Abs(z-p.Z) > 3.2 {
				ok = false
				break
			}
			ps[i].Z = z + 1.92
			for _, tree := range plan.Trees {
				if dist(p, fromWU(tree.Position)) < 6 {
					ok = false
					break
				}
			}
			if !ok {
				break
			}
			// A driver should see the upper hull from the verge.
			for f := .15; f < 1; f += .15 {
				q := point{mix(r.Lip.X, p.X, f), mix(r.Lip.Y, p.Y, f), 0}
				g, _, _ := m.floor(q.X, q.Y)
				if g > mix(r.Lip.Z+1.8, z+3.1, f)-.5 {
					ok = false
					break
				}
			}
			score += .6*ramp(18, 6, margin(p)) + .4*n
		}
		if ok && score > best {
			best = score
			yaw := h - math.Copysign(math.Pi/2, shift)
			plan.Pods = []placement{object(6, ps[0], yaw-.25, .07, .19, "spent drop pod"), object(6, ps[1], yaw+.56, .12, -.08, "spent drop pod")}
			plan.Approach = r.Lip
		}
	}
	fmt.Println("incident", plan.Approach, plan.Pods)
}

// Determine the fall's two edges from the steep water part, not named
// coordinates. Leave the effect absent on channels without a real drop.
func (plan *scenePlan) falls(m surfaceMesh) {
	lo, hi := math.Inf(1), math.Inf(-1)
	var water []point
	for _, f := range m.Faces {
		if f.Material != 4 {
			continue
		}
		for _, i := range f.Verts {
			p := m.pos(i)
			water = append(water, p)
			lo, hi = min(lo, p.Z), max(hi, p.Z)
		}
	}
	if hi-lo < 12 {
		return
	}
	// Select the largest vertical break. Short upstream cascades share the
	// same material but must never become part of this waterfall.
	var a, b point
	longest := 0.
	for _, f := range m.Faces {
		if f.Material != 4 {
			continue
		}
		for i, id := range f.Verts {
			p, q := m.pos(id), m.pos(f.Verts[(i+1)%3])
			if p.Z < q.Z {
				p, q = q, p
			}
			if p.Z-q.Z > longest {
				a, b, longest = p, q, p.Z-q.Z
			}
		}
	}
	if longest < 4 {
		return
	}
	lo, hi = math.Inf(1), math.Inf(-1)
	for _, p := range water {
		if dist(p, a) < 27 || dist(p, b) < 27 {
			lo, hi = min(lo, p.Z), max(hi, p.Z)
		}
	}
	for i, z := range []float64{hi, lo} {
		var left, right point
		left.Y = math.Inf(1)
		right.Y = math.Inf(-1)
		for _, p := range water {
			if math.Abs(p.Z-z) > .12 || min(dist(p, a), dist(p, b)) > 26 {
				continue
			}
			if p.Y < left.Y {
				left = p
			}
			if p.Y > right.Y {
				right = p
			}
		}
		if right.Y-left.Y < 2 {
			continue
		}
		for _, t := range []float64{.24, .51, .76} {
			p := point{mix(left.X, right.X, t), mix(left.Y, right.Y, t), z + .12}
			plan.Spray = append(plan.Spray, object(32-i, p, 0, 0, 0, []string{"fall lip", "plunge pool"}[i]))
		}
	}
	fmt.Println("fall effects", plan.Spray)
}

func (m surfaceMesh) profile(r runout) {
	highest, crest, grade := -1e9, 0., 0.
	for x := -9.; x <= 6; x += .5 {
		p := r.at(x, 0)
		z, _, _ := m.floor(p.X, p.Y)
		if z > highest {
			highest, crest = z, x
		}
	}
	for _, x := range []float64{-5, -2, 0, 5, 10, 16, 24} {
		p := r.at(x+crest, 0)
		z, _, _ := m.floor(p.X, p.Y)
		if x == -5 {
			grade = (highest - z) / 5
		}
		fmt.Printf("%.1fm=%.2f ", x, z)
	}
	fmt.Printf("crest %.2fm, approach %.0f%%\n", highest-r.Lip.Z, grade*100)
}
