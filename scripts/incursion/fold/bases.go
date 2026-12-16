package main

import (
	"fmt"
	"math"
)

// Every coordinate and length is in metres. Heading points out of the
// entrance, counter-clockwise from +X. The rectangle stays level.
type baseSite struct {
	ID, Role, Fixture, Form                  string
	Road                                     int
	Approach, Entrance, Center, Exit, Return point
	Heading, Width, Depth                    float64
	Cut, Fill, ApproachGrade, Score          float64
}

type baseReport struct {
	Seed     int
	Sites    []baseSite
	Rejected map[string]int
	Missing  []string
}

// A brief requests useful space, never a particular transform. The relay
// court reserves the measured plan extent of the b30b:8 study. A compact
// open service stop can work where that full envelope cannot.
type baseBrief struct {
	role, fixture, form            string
	landmark                       point
	road                           int
	reach, width, depth, cut, fill float64
}

var baseBriefs = []baseBrief{
	{"relay_service", "beam_emitter", "archive court", point{-79, -93, 9}, 0, 49, 15, 12.5, 2.4, 1.1},
	{"relay_service", "beam_emitter", "relay kiosk", point{-79, -93, 9}, 0, 49, 9, 5, 2.8, .9},
	{"supply_transfer", "gravity_lift_pad", "receiving apron", point{37, 78, 9.85}, 1, 38, 12, 9, 1.2, .7},
	{"supply_transfer", "gravity_lift_pad", "stores bay", point{37, 78, 9.85}, 1, 38, 9, 5, 2.4, .7},
	{"conduit_maintenance", "paired_ravine_conduits", "inspection terrace", point{156, 26, -57}, 1, 39, 9, 4, 1.6, .7},
}

// The approach to each spent pod stays open. Sampled envelopes carry
// a buffer wider than half the grid diagonal.
func baseReserved(plan scenePlan, p point) bool {
	for _, j := range plan.Jumps {
		x, y := j.local(p)
		if x > -26 && x < 32 && math.Abs(y) < 7.8 {
			return true
		}
	}
	for _, pod := range plan.Pods {
		q := fromWU(pod.Position)
		d, _ := along(plan.Approach, q, p)
		if d < 3.5 || dist(p, q) < 5.2 {
			return true
		}
	}
	return false
}

func (b baseBrief) fit(a aiArea, approach, center point, heading float64) (baseSite, string) {
	frame := runout{center, heading}
	front, side := b.depth/2, b.width/2
	s := baseSite{Role: b.role, Fixture: b.fixture, Form: b.form, Road: b.road, Center: center, Heading: heading, Width: b.width, Depth: b.depth}
	for _, t := range a.scenery {
		x, y := frame.local(fromWU(t.Position))
		if math.Abs(x) < front+1.8 && math.Abs(y) < side+1.8 {
			return s, "scenery"
		}
	}
	s.Entrance = frame.at(front, 0)
	z, _, mat := a.g.floor(s.Entrance)
	if mat < 0 {
		return s, "unsupported"
	}
	s.Center.Z = z
	rear := 0.
	// Check all four edges, corners and floor interior on a <=1m grid.
	nx, ny := int(math.Ceil(b.depth)), int(math.Ceil(b.width))
	for i := 0; i <= nx; i++ {
		for j := 0; j <= ny; j++ {
			p := frame.at(mix(-front, front, float64(i)/float64(nx)), mix(-side, side, float64(j)/float64(ny)))
			if d, _ := drive(p); d < 7 {
				return s, "road"
			}
			if baseReserved(a.plan, p) {
				return s, "reservation"
			}
			h, n, m := a.g.floor(p)
			if m < 0 || m == 2 || n < .72 {
				return s, "unsupported"
			}
			p.Z = min(z, h)
			if a.g.blocked(p) {
				return s, "obstruction"
			}
			s.Cut = max(s.Cut, h-z)
			s.Fill = max(s.Fill, z-h)
			if s.Cut > b.cut || s.Fill > b.fill {
				return s, "earthwork"
			}
			if i == 0 {
				rear += (h - z) / float64(ny+1)
			}
		}
	}
	path, why := a.walk(approach, s.Entrance)
	if why != "" {
		return s, "entrance_" + why
	}
	s.Approach, s.Entrance = path[0], path[len(path)-1]
	for i, p := range path {
		if baseReserved(a.plan, p) {
			return s, "reservation"
		}
		if i > 0 {
			q := path[i-1]
			s.ApproachGrade = max(s.ApproachGrade, math.Abs(p.Z-q.Z)/dist(p, q))
		}
	}
	// Both front corners can serve as the return door. Preserve an
	// independent strip beside the inbound apron all the way to the verge.
	ok := false
	for _, sign := range []float64{-1, 1} {
		end := frame.at(front, sign*(side-.75))
		start := approach.add(end.sub(frame.at(front, 0)))
		escape, why := a.walk(start, end)
		if why != "" {
			continue
		}
		s.Exit = escape[len(escape)-1]
		if math.Abs(s.Exit.Z-z) > .35 {
			continue
		}
		ok = true
		for _, q := range escape {
			if baseReserved(a.plan, q) {
				ok = false
				break
			}
		}
		if ok {
			s.Return = escape[0]
			break
		}
	}
	if !ok {
		return s, "return"
	}
	// Face the arrival and prefer a bank against the back wall. An apron
	// values flat unloading space. An inspection terrace favours the rim.
	s.Score = 100 - dist(center, b.landmark)*.5 - s.Fill*5 - s.Cut*2 - 24*s.ApproachGrade
	x, y := frame.local(approach)
	s.Score -= 10 * math.Abs(math.Atan2(y, x))
	switch b.role {
	case "relay_service":
		s.Score += 7 * rear
	case "supply_transfer":
		s.Score -= 6 * (s.Cut + s.Fill)
	case "conduit_maintenance":
		s.Score -= math.Abs(center.X - b.landmark.X)
	}
	return s, ""
}

func (m surfaceMesh) bases(plan scenePlan, saved []planting) (baseReport, error) {
	out := baseReport{Seed: plan.Seed, Sites: []baseSite{}, Missing: []string{}, Rejected: map[string]int{}}
	if err := plan.checkScenery(saved); err != nil {
		return out, err
	}
	g, err := m.aiIndex()
	if err != nil {
		return out, err
	}
	if len(g) == 0 {
		return out, fmt.Errorf("empty base survey")
	}
	a := aiArea{g, plan, saved}
	for k, b := range baseBriefs {
		if len(out.Sites) > 0 && out.Sites[len(out.Sites)-1].Role == b.role {
			continue
		}
		lane := drives[b.road]
		best := baseSite{Score: math.Inf(-1)}
		for i := 1; i < len(lane); i++ {
			u, v := lane[i-1], lane[i]
			road := runout{u, math.Atan2(v.Y-u.Y, v.X-u.X)}
			_, signed := road.local(b.landmark)
			sign := math.Copysign(1, signed)
			for step := 2.; step < dist(u, v); step += 3 {
				approach := road.at(step, sign*3.5)
				for _, setback := range []float64{7.25, 7.75, 8.25, 9, 10, 11, 12, 15, 18, 21, 24, 28, 32, 36} {
					shift := setback + b.depth/2
					center := road.at(step, sign*shift)
					if dist(center, b.landmark) > b.reach {
						continue
					}
					for _, angle := range []float64{0, -.32, .32} {
						heading := road.Heading - sign*math.Pi/2 + angle
						s, why := b.fit(a, approach, center, heading)
						if why != "" {
							out.Rejected[b.role+"/"+why]++
							continue
						}
						s.Score += hash(int(center.X*10), int(center.Y*10), plan.Seed) * 1.5
						if s.Score > best.Score {
							s.ID = fmt.Sprintf("%d-%s-r%d-%d-%.0f-%.2f-%.2f", plan.Seed, b.role, b.road, i, step, shift, angle)
							best = s
						}
					}
				}
			}
		}
		if best.Role != "" {
			out.Sites = append(out.Sites, best)
		} else if k+1 == len(baseBriefs) || baseBriefs[k+1].role != b.role {
			out.Missing = append(out.Missing, b.role)
		}
	}
	return out, nil
}
