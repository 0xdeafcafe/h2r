package main

import (
	"fmt"
	"math"
)

// Match the Studio walking probe in world units. Everything else in this
// file, including the saved route witnesses, uses Fold metres.
const aiRadius = .55 * metres
const aiHeight = 1.6 * metres
const aiStep = .75

type aiSite struct {
	ID       string
	Road     int
	Approach point
	Posts    []point
	Paths    [][]point
	Pursuit  [][]point `json:",omitempty"`
}

const fordGuards = 6

// Keep the same six starting choices regardless of the pursuit survey.
func (a aiReport) fordSite() *aiSite {
	bank := drives[2][0]
	var site *aiSite
	best := 45.
	for i := range a.Sites {
		s := &a.Sites[i]
		d := dist(bank, s.Approach)
		if s.Road == 0 && s.Approach.Y < bank.Y && d < best && len(s.Posts) >= fordGuards {
			best, site = d, s
		}
	}
	return site
}

type aiReport struct {
	Seed     int
	Sites    []aiSite
	Rejected map[string]int
}

type aiFace struct {
	a, b, c point
	n       point
	mat     int
}

type aiIndex map[[2]int][]aiFace

func aiCell(x float64) int { return int(math.Floor(x / 8)) }

// Keep vertical faces as obstacles. Expand the index by the walking radius
// so a wall just over a bucket boundary is still tested.
func (m surfaceMesh) aiIndex() (aiIndex, error) {
	g := aiIndex{}
	for i, v := range m.Verts {
		if v.ID != i {
			return nil, fmt.Errorf("unexpected vertex %d at row %d", v.ID, i)
		}
		for _, x := range v.Position {
			if math.IsNaN(x) || math.Abs(x)*metres > span {
				return nil, fmt.Errorf("vertex %d outside Fold", i)
			}
		}
	}
	for i, f := range m.Faces {
		if len(f.Verts) != 3 || f.Material < 0 {
			return nil, fmt.Errorf("expected triangle at row %d", i)
		}
		for _, k := range f.Verts {
			if k < 0 || k >= len(m.Verts) {
				return nil, fmt.Errorf("bad vertex at face %d", i)
			}
		}
		a, b, c := m.pos(f.Verts[0]), m.pos(f.Verts[1]), m.pos(f.Verts[2])
		t := aiFace{a, b, c, b.sub(a).cross(c.sub(a)).unit(), f.Material}
		for x := aiCell(min(a.X, b.X, c.X) - aiRadius); x <= aiCell(max(a.X, b.X, c.X)+aiRadius); x++ {
			for y := aiCell(min(a.Y, b.Y, c.Y) - aiRadius); y <= aiCell(max(a.Y, b.Y, c.Y)+aiRadius); y++ {
				key := [2]int{x, y}
				g[key] = append(g[key], t)
			}
		}
	}
	return g, nil
}

func (g aiIndex) near(p point) []aiFace { return g[[2]int{aiCell(p.X), aiCell(p.Y)}] }

func (f aiFace) hit(p point) (float64, bool) {
	if math.Abs(f.n.Z) < 1e-8 {
		return 0, false
	}
	u, v, w := f.b.sub(f.a), f.c.sub(f.a), p.sub(f.a)
	d := u.cross(v).Z
	s, t := w.cross(v).Z/d, u.cross(w).Z/d
	return f.a.Z + s*u.Z + t*v.Z, s >= -1e-6 && t >= -1e-6 && s+t <= 1.000001
}

func (g aiIndex) floor(p point) (z, nz float64, material int) {
	z, material = math.Inf(-1), -1
	for _, f := range g.near(p) {
		if f.mat > 2 || f.n.Z <= 0 {
			continue
		}
		if h, ok := f.hit(p); ok && h > z {
			z, nz, material = h, f.n.Z, f.mat
		}
	}
	return
}

// Reject overlapping bounds of fixture faces and steep or inverted rock.
// Coplanar or buried water counts only if it reaches the standing surface.
func (g aiIndex) blocked(p point) bool {
	for _, f := range g.near(p) {
		if f.mat <= 2 && f.n.Z >= .7 {
			continue
		}
		if f.mat == 3 || f.mat == 4 {
			if z, ok := f.hit(p); ok && z >= p.Z-.05 {
				return true
			}
			continue
		}
		a, b, c := f.a, f.b, f.c
		if min(a.Z, b.Z, c.Z) > p.Z+aiHeight || max(a.Z, b.Z, c.Z) < p.Z-.05 ||
			min(a.X, b.X, c.X) > p.X+aiRadius || max(a.X, b.X, c.X) < p.X-aiRadius ||
			min(a.Y, b.Y, c.Y) > p.Y+aiRadius || max(a.Y, b.Y, c.Y) < p.Y-aiRadius {
			continue
		}
		return true
	}
	return false
}

type aiArea struct {
	g       aiIndex
	plan    scenePlan
	scenery []planting
}

// Each post has a direct reversible approach with measured terrain under
// the centre and both shoulders. A path is discarded as a whole on failure.
func (a aiArea) walk(start, end point) ([]point, string) {
	length := dist(start, end)
	if length < aiRadius*2 {
		return nil, "short"
	}
	// A prop between samples can still clip the body. Project its origin
	// onto the whole segment and reserve one metre beyond the walk radius.
	for _, s := range a.scenery {
		if d, _ := along(start, end, fromWU(s.Position)); d < aiRadius+1 {
			return nil, "scenery"
		}
	}
	n := int(math.Ceil(length / aiStep))
	step := length / float64(n)
	normal := point{(end.Y - start.Y) / length, (start.X - end.X) / length, 0}
	path := make([]point, 0, n+1)
	var previous [3]float64
	for j := 0; j <= n; j++ {
		t := float64(j) / float64(n)
		p := point{mix(start.X, end.X, t), mix(start.Y, end.Y, t), 0}
		if !a.plan.clear(p) {
			return nil, "reserved"
		}
		for k, shift := range [3]float64{0, -aiRadius, aiRadius} {
			q := p.add(point{normal.X * shift, normal.Y * shift, 0})
			z, nz, mat := a.g.floor(q)
			if mat < 0 || nz < math.Cos(math.Pi/12) {
				return nil, "floor"
			}
			if k == 0 {
				p.Z = z
			}
			if math.Abs(z-p.Z) > aiRadius*math.Tan(math.Pi/12) ||
				(j > 0 && math.Abs(z-previous[k]) > step*math.Tan(math.Pi/12)) {
				return nil, "grade"
			}
			q.Z = z
			if !a.plan.clear(q) || a.g.blocked(q) {
				return nil, "obstruction"
			}
			previous[k] = z
		}
		path = append(path, p)
	}
	for i, p := range path {
		eye := mix(path[0].Z, path[n].Z, float64(i)/float64(n)) + .6*metres
		if p.Z >= eye {
			return nil, "sightline"
		}
	}
	return path, ""
}

// A spur that cuts across the ford still obstructs a drive even when
// both ends are clear of the road.
func (a aiArea) spur(start, end point) ([]point, string) {
	path, why := a.walk(start, end)
	for _, p := range path {
		if d, _ := drive(p); d < 5.4 {
			return nil, "road"
		}
	}
	return path, why
}

func (a aiArea) posts(r runout, side int, rejected map[string]int) aiSite {
	var s aiSite
	start := r.at(0, float64(side)*6)
	for _, depth := range []float64{10, 14, 18, 22, 26} {
		for _, dx := range []float64{0, -4, 4, -8, 8, -12, 12} {
			end := r.at(dx, float64(side)*depth)
			if d, _ := drive(end); d < 9 {
				rejected["road"]++
				continue
			}
			path, why := a.spur(start, end)
			if why != "" {
				rejected[why]++
				continue
			}
			s.Approach = path[0]
			s.Posts = append(s.Posts, path[len(path)-1])
			s.Paths = append(s.Paths, path)
		}
	}
	return s
}

// Walk toward the crossing from the nearest guard. Keep a continuous
// chain of reversible four-metre legs, bending around scenery as needed.
func (a aiArea) pursuit(posts []point, bank point) [][]point {
	start := posts[0]
	for _, p := range posts[1:] {
		if dist(p, bank) < dist(start, bank) {
			start = p
		}
	}
	var paths [][]point
	for step := 0; step < 3; step++ {
		heading := math.Atan2(bank.Y-start.Y, bank.X-start.X)
		for _, turn := range []float64{0, -15, 15, -30, 30, -45, 45, -60, 60} {
			r := runout{start, heading + turn*math.Pi/180}
			end := r.at(4, 0)
			if dist(end, bank) > dist(start, bank)-1 {
				continue
			}
			if path, why := a.spur(start, end); why == "" {
				paths = append(paths, path)
				start = path[len(path)-1]
				break
			}
		}
		if len(paths) == step {
			break
		}
	}
	return paths
}

func (m surfaceMesh) ai(plan scenePlan, saved []planting) (aiReport, error) {
	out := aiReport{Seed: plan.Seed, Sites: []aiSite{}, Rejected: map[string]int{}}
	if err := plan.checkScenery(saved); err != nil {
		return out, err
	}
	g, err := m.aiIndex()
	if err != nil {
		return out, err
	}
	if err = m.audit(plan); err != nil {
		return out, err
	}
	a := aiArea{g, plan, saved}
	for road, lane := range drives[:2] {
		for i := 1; i < len(lane); i++ {
			p, q := lane[i-1], lane[i]
			for _, side := range []int{-1, 1} {
				var best aiSite
				for _, t := range []float64{.5, .25, .75, .1, .9} {
					r := runout{point{mix(p.X, q.X, t), mix(p.Y, q.Y, t), 0}, math.Atan2(q.Y-p.Y, q.X-p.X)}
					s := a.posts(r, side, out.Rejected)
					if len(s.Posts) > len(best.Posts) {
						best = s
					}
				}
				if len(best.Posts) >= 6 {
					best.ID = fmt.Sprintf("%d-road%d-%d-%d", plan.Seed, road, i, side)
					best.Road = road
					out.Sites = append(out.Sites, best)
				}
			}
		}
	}
	if site := out.fordSite(); site != nil {
		site.Pursuit = a.pursuit(site.Posts[:fordGuards], drives[2][0])
	}
	return out, nil
}
