package main

import (
	"fmt"
	"math"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

func isBush(t planting) bool    { return strings.Contains(t.Label, "bush") }
func dist(a, b point) float64   { return math.Hypot(a.X-b.X, a.Y-b.Y) }
func fromWU(v [3]float64) point { return point{v[0] * metres, v[1] * metres, v[2] * metres} }

type runout struct {
	Lip     point
	Heading float64
}

func (r runout) local(p point) (float64, float64) {
	u, v := math.Cos(r.Heading), math.Sin(r.Heading)
	q := p.sub(r.Lip)
	return u*q.X + v*q.Y, u*q.Y - v*q.X
}
func (r runout) at(x, y float64) point {
	u, v := math.Cos(r.Heading), math.Sin(r.Heading)
	return r.Lip.add(point{x*u - y*v, x*v + y*u, 0})
}
func (r runout) reserved(p point) bool {
	x, y := r.local(p)
	return x > -25 && x < 31 && math.Abs(y) < 6.8
}
func (r runout) grade(p point) point {
	x, y := r.local(p)
	if x < -28 || x > 32 || math.Abs(y) > 11 {
		return p
	}
	// Rising approach, short crest, shallow hollow and a long run-out.
	h := 3.15*ramp(-19, 1, x)*ramp(8, 0, x) - .66*hill(x-9, y, 7, 8)
	clearance, _ := drive(p)
	weight := ramp(4.5, 8, clearance) * ramp(10.5, 4.2, math.Abs(y)) * ramp(-28, -15, x) * ramp(32, 16, x)
	p.Z = mix(p.Z, r.Lip.Z+h, weight)
	return p
}

type scenePlan struct {
	Seed        int
	Jumps       []runout
	Approach    point
	Pods, Spray []placement
	Shrubs      []grove
	Trees       []planting
}

func (plan scenePlan) clear(p point) bool {
	for _, p0 := range plan.Pods {
		if dist(p, fromWU(p0.Position)) < 4.2 {
			return false
		}
	}
	for _, r := range plan.Jumps {
		if r.reserved(p) {
			return false
		}
	}
	return true
}

func (m surfaceMesh) plan(seed int, trees []planting) scenePlan {
	plan := scenePlan{Seed: seed}
	// Evaluate both shoulders of straight runs. Keep the centreline as a bypass.
	g := m.raster()
	for k, road := range drives[:2] {
		best := -1e9
		var chosen runout
		for j := 1; j < len(road); j++ {
			a, b := road[j-1], road[j]
			if dist(a, b) < 26 {
				continue
			}
			angle := math.Atan2(b.Y-a.Y, b.X-a.X)
			for _, sign := range []float64{-1, 1} {
				for _, t := range []float64{.36, .55, .72} {
					r := runout{point{mix(a.X, b.X, t), mix(a.Y, b.Y, t), mix(a.Z, b.Z, t)}, angle}
					r.Lip = r.at(0, sign*11.6)
					if k == 1 {
						r.Heading += math.Pi
					}
					score := hash(int(r.Lip.X), int(r.Lip.Y), seed) * 3
					for x := -20.; x <= 28; x += 3 {
						for y := -4.; y <= 4; y += 2 {
							p := r.at(x, y)
							q := g.at(coord(p.X), coord(p.Y))
							d, _ := drive(p)
							if d < 3.6 || margin(p) < 3.5 || q.stone > .5 || math.Abs(float64(q.z)-p.Z) > 5 || dist(p, point{-79, -93, 0}) < 36 || dist(p, point{37, 78, 0}) < 22 {
								score -= 150
							}
							score -= math.Abs(float64(q.z)-p.Z) * .036
						}
					}
					for _, tree := range trees {
						if r.reserved(fromWU(tree.Position)) {
							score -= .15
						}
					}
					if score > best {
						chosen, best = r, score
					}
				}
			}
		}
		if best > -100 {
			plan.Jumps = append(plan.Jumps, chosen)
		}
		fmt.Println("shoulder", k, "score", best, chosen)
	}
	return plan
}

func (m surfaceMesh) sculpt(plan scenePlan) []op {
	ground := make([]bool, len(m.Verts))
	rock := make([]bool, len(m.Verts))
	for _, f := range m.Faces {
		for _, i := range f.Verts {
			if f.Material <= 2 {
				ground[i] = true
			}
			if f.Material == 2 {
				rock[i] = true
			}
		}
	}
	var moves []any
	for i := range m.Verts {
		if !ground[i] {
			continue
		}
		p := m.pos(i)
		q := p
		// Taper the approach across the width of the ford.
		a, b := drives[2][0], drives[2][1]
		d, _ := along(a, b, p)
		if d < 12 {
			z := mix(a.Z, b.Z, ramp(a.Y-4, b.Y+2, p.Y))
			q.Z = mix(q.Z, z, ramp(12, 5, d))
			if margin(p) < -.1 {
				q.Z = min(q.Z, level(p.X)-.12)
			}
		}
		for _, r := range plan.Jumps {
			q = r.grade(q)
		}
		// Partly bury angular rock toes and disturb the edge of the shoreline.
		// Leave the water mesh, road, crossing, overhangs and fixtures untouched.
		edge := margin(p)
		lane, _ := drive(p)
		if p.X > -195 && p.X < 96 && math.Abs(edge) < 7 && lane > 8 && plan.clear(p) {
			k := ramp(7, 2, math.Abs(edge)) * ramp(8, 13, lane)
			if rock[i] {
				k *= .42
			}
			q.Z += k * (.22*noise(p.X/4, p.Y/4, plan.Seed) + .083*noise(p.X/1.5, p.Y/1.5, plan.Seed+3))
			if edge > -.03 {
				q.Z = max(q.Z, level(p.X)+.018)
			}
		}
		if q != p {
			m.Verts[i].Position = wu(q)
			moves = append(moves, []any{i, wu(q)})
		}
	}
	ops := []op{{"op": "move_verts", "moves": moves}}
	var soil, wall, apron, pad []int
	for _, f := range m.Faces {
		if f.Material == 11 {
			pad = append(pad, f.ID)
		}
		if f.Material > 2 {
			continue
		}
		a, b, c := m.pos(f.Verts[0]), m.pos(f.Verts[1]), m.pos(f.Verts[2])
		n := b.sub(a).cross(c.sub(a)).unit()
		if f.Material == 2 && n.Z < .65 {
			wall = append(wall, f.ID)
			continue
		}
		if f.Material == 2 {
			apron = append(apron, f.ID)
		}
		soil = append(soil, f.ID)
	}
	selectFaces := func(ids []int) { ops = append(ops, op{"op": "mode", "mode": "face"}, op{"op": "select", "ids": ids}) }
	selectFaces(apron)
	ops = append(ops, op{"op": "set_material", "material": 0})
	project := func(ids []int, kind string, u, v, shift float64) {
		selectFaces(ids)
		ops = append(ops, op{"op": "uv_project", "projection": kind}, op{"op": "uv_transform", "matrix": [2][3]float64{{u, 0, shift}, {0, v, shift}}})
	}
	// The gear shader requires per-object change colours, which a BSP lacks.
	if len(pad) > 0 {
		selectFaces(pad)
		ops = append(ops, op{"op": "set_material", "material": 6})
		project(pad, "box", metres/4, -metres/4, 0)
	}
	project(soil, "planar", metres/span, metres/span, .5)
	// The cliff bitmap is four times wider than tall.
	project(wall, "box", metres/42, -metres/12, 0)
	return append(ops, op{"op": "select_none"})
}

func (plan *scenePlan) dress(m surfaceMesh, trees []planting) {
	var used []point
	for _, v := range trees {
		p := fromWU(v.Position)
		for i := 0; i < 500; i++ {
			r := 1.52 * math.Sqrt(float64(i))
			ang := 2.399963 * float64(i)
			q := p.add(point{r * math.Cos(ang), r * math.Sin(ang), 0})
			d, _ := drive(q)
			if !plan.clear(q) || d < 6.4 || margin(q) < 3 {
				continue
			}
			ok := true
			for _, w := range used {
				if dist(w, q) < 3 {
					ok = false
					break
				}
			}
			if !ok {
				continue
			}
			h, n, mat := m.floor(q.X, q.Y)
			if mat != 0 || n < .80 || h > 33 || h < level(q.X)+.45 {
				continue
			}
			q.Z = h - .22
			v.Position = wu(q)
			plan.Trees = append(plan.Trees, v)
			used = append(used, q)
			break
		}
	}
	if len(plan.Trees) != len(trees) {
		panic("no safe tree relocation")
	}
	plan.incident(m)
	plan.falls(m)
	// Broken colonies favour damp banks. Leave long sightlines and gaps.
	for k := range 780 {
		x := hash(k, 1, plan.Seed)*170 - 28
		c := river(x)
		sign := math.Copysign(1, hash(k, 2, plan.Seed))
		y := c.y + sign*(c.w+6+hash(k, 3, plan.Seed)*4)
		if noise(x/17, y/18, plan.Seed+4) < .02 {
			continue
		}
		for j := range 5 {
			p := point{x + 4.4*hash(k, j+12, plan.Seed), y + 3.1*hash(k, j+31, plan.Seed), 0}
			d, _ := drive(p)
			if d < 5.4 || !plan.clear(p) || margin(p) < .7 || dist(p, point{-79, -93, 0}) < 33 || dist(p, point{37, 78, 0}) < 22 {
				continue
			}
			ok := true
			for _, w := range used {
				if dist(p, w) < 1.55 {
					ok = false
					break
				}
			}
			if !ok {
				continue
			}
			z, n, mat := m.floor(p.X, p.Y)
			if n < .78 || mat == 2 || z < level(p.X)+.16 || z > level(p.X)+4 {
				continue
			}
			p.Z = z - .09
			size := 1.25 + .45*hash(k, j+21, plan.Seed)
			pick := []int{19, 20, 19, 22, 20}[j]
			if pick == 22 {
				size *= .49
			}
			plan.Shrubs = append(plan.Shrubs, grove{pick, wu(p), size, hash(k, j+41, plan.Seed) * math.Pi})
			used = append(used, p)
		}
		if len(plan.Shrubs) >= 145 {
			break
		}
	}
}

// Verification also runs against the triangles returned by a cold open.
// Measure the corridor that must stay open before any optional jump.
func (m surfaceMesh) audit(plan scenePlan) error {
	for k, lane := range drives {
		for i := 1; i < len(lane); i++ {
			a, b := lane[i-1], lane[i]
			n := int(math.Ceil(dist(a, b)))
			last := 0.
			for j := 0; j <= n; j++ {
				t := float64(j) / float64(n)
				z, _, mat := m.floor(mix(a.X, b.X, t), mix(a.Y, b.Y, t))
				if mat < 0 || (j > 0 && math.Abs(z-last)*float64(n)/dist(a, b) > math.Tan(math.Pi/12)) {
					return fmt.Errorf("route %d unsafe at segment %d sample %d", k, i, j)
				}
				last = z
			}
		}
	}
	for _, p := range plan.Trees {
		q := fromWU(p.Position)
		d, _ := drive(q)
		if !plan.clear(q) || d < 6.39 {
			return fmt.Errorf("tree %d in vehicle space", p.Index)
		}
	}
	for i, p := range plan.Shrubs {
		q := fromWU(p.Position)
		d, _ := drive(q)
		if !plan.clear(q) || d < 5.39 {
			return fmt.Errorf("shrub %d in vehicle space", i)
		}
	}
	for _, o := range plan.Pods {
		p := fromWU(o.Position)
		z, _, _ := m.floor(p.X, p.Y)
		if math.Abs(p.Z-z-1.92) > .03 {
			return fmt.Errorf("pod lost contact at %v", p)
		}
	}
	return nil
}

func landscape(args []string) {
	var m surfaceMesh
	var trees []planting
	readJSON(args[0], &m)
	readJSON(args[1], &trees)
	seed, err := strconv.Atoi(args[3])
	if err != nil {
		panic(err)
	}
	dir := args[4]
	if err = os.MkdirAll(dir, 0755); err != nil {
		panic(err)
	}
	plan := m.plan(seed, trees)
	ops := m.sculpt(plan)
	plan.dress(m, trees)
	if err := m.audit(plan); err != nil {
		panic(err)
	}
	m.survey()
	for _, j := range plan.Jumps {
		m.profile(j)
	}
	fmt.Println("shrubs", len(plan.Shrubs), "trees", len(plan.Trees))
	writeJSON(filepath.Join(dir, "edit.json"), ops)
	writeJSON(filepath.Join(dir, "scene.json"), plan)
	if args[2] != "-" {
		g := m.raster()
		g.surround(plan.Trees, plan.Shrubs)
		g.scars(plan)
		g.bake(args[2], filepath.Join(dir, "ground.png"), 2048, seed)
		finishTower(args[2], dir)
		bakeWall(args[2], filepath.Join(dir, "wall.png"))
		writeJSON(filepath.Join(dir, "stage.json"), plan.stage(trees, args[2], dir))
	}
}
