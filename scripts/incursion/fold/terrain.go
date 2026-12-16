package main

import (
	"fmt"
	"math"
	"math/rand/v2"
	"sort"
)

func ramp(a, b, x float64) float64    { t := min(1, max(0, (x-a)/(b-a))); return t * t * (3 - 2*t) }
func mix(a, b, t float64) float64     { return a + (b-a)*t }
func hill(x, y, w, d float64) float64 { return math.Exp(-x*x/(w*w) - y*y/(d*d)) }
func bends(x, y float64) float64 {
	return math.Sin(.083*x+.044*y) + .73*math.Cos(.038*x-.107*y) + .32*math.Sin(.23*x+.19*y) + .18*math.Cos(.43*x-.33*y)
}

// Water levels are shared by the cross sections of the bed and the water.
// Downstream the river cuts across the high shelf before falling 51 m.
func level(x float64) float64 {
	return 6*ramp(-198, -225, x) + 14*ramp(-223, -248, x) + 38*ramp(-247, -285, x) - 5*ramp(-49, 100, x) - 51*ramp(103, 110, x) - 3*ramp(112, 245, x)
}

type channel struct{ y, w float64 }

func river(x float64) channel {
	y := 13 + 11*math.Sin((x+180)/33) + 4*math.Cos(x/18)
	y = mix(y, 4+19*math.Sin((x+26)/21)+4*math.Sin(x/8), ramp(-60, -5, x))
	y = mix(y, 1+4*math.Sin((x-151)/23), ramp(80, 125, x))
	lake := math.Sqrt(max(0, 1-math.Pow((x+121)/81, 2)))
	w := 7.3 + 1.6*math.Sin(x/13) + math.Sin(x/7) + lake*(53+6*math.Cos(x/14)) + 5*ramp(109, 127, x)
	return channel{y, w}
}
func feeds(x float64) (channel, channel) {
	a := ramp(-178, -279, x)
	return channel{3 - 65*a + 6*math.Sin(x/10), 3.7 + .7*math.Sin(x/6)}, channel{34 + 53*a + 7*math.Cos(x/11), 4.1 + .6*math.Cos(x/5)}
}
func relief(x, y float64) float64 {
	n := bends(x, y)
	// Two offset cirques separated by a saddle, with a steep rock band
	// and a second, more distant broken skyline behind the nearer shoulders.
	ridge := 10*math.Cos(x/39) + 14*math.Sin(x/54+y/107)
	d := math.Abs(y-ridge) - 145 + 2.6*n
	k := max(d, -x-222+2*n, x-215+2*n)
	z := 4.7 + 1.15*n + 2.2*math.Sin(y/25-x/35)
	z += 13*hill(x+11, y-88, 41, 38) + 10*hill(x-65, y+57, 31, 29) + 14*hill(x+183, y+85, 40, 28)
	z += 14*ramp(-44, 11, k) + (21+2*n+9*math.Cos(x/24))*ramp(-4, 14, k)
	z += ramp(14, 79, k) * (13 + 3*n + 8*math.Sin(.032*x-.025*y) + 7*math.Cos(.019*y+.011*x))
	for _, p := range [][5]float64{{-234, -138, 52, 49, 85}, {-252, 33, 55, 47, 83}, {-146, 197, 52, 52, 59}, {-39, 225, 59, 46, 87}, {90, -207, 60, 54, 76}, {163, 206, 45, 38, 95}, {235, -91, 48, 53, 72}} {
		z += p[4] * hill(x-p[0], y-p[1], p[2], p[3])
	}
	// Separate cut benches for the uplink and the dormant landing pad.
	for _, p := range [][4]float64{{-79, -93, 13, 35}, {37, 78, 10, 19}} {
		r := math.Hypot(x-p[0], y-p[1])
		z = mix(z, p[2]+.16*n, ramp(p[3]+23, p[3]-3, r))
	}
	// The cantilever touches down on a short spur, not a level ring.
	z += 14 * hill(x+124, y+93, 16, 19)
	return z
}
func height(x, y float64) float64 {
	flow := river(x)
	z := relief(x, y)
	s := level(x)
	d := math.Abs(y - flow.y)
	// Steep inward walls under the conduit sockets, open along the outlet.
	chasm := ramp(99, 110, x)
	lip := 27 + 1.7*bends(x*.62, y*.41)
	z = mix(z, s+3+.6*bends(x, y), chasm*ramp(lip+5, lip-4, d))
	z = mix(z, 2+.4*bends(x, y), ramp(33, 16, math.Abs(x-156))*ramp(27, 34, d)*ramp(68, 45, d))
	cut := d - flow.w
	if x <= -198 {
		a, b := feeds(x)
		cut = min(math.Abs(y-a.y)-a.w, math.Abs(y-b.y)-b.w)
		if x == -198 {
			cut = min(cut, d-flow.w)
		}
	}
	bank := s + min(3.0, cut*.20)
	if cut <= 0 {
		return max(s-6, bank)
	}
	return mix(bank, max(s+.6, z), ramp(1, 28+17*ramp(-180, -245, x), cut))
}

type grid [][]point

func (g grid) triangles(emit func(a, b, c point)) {
	for i := 1; i < len(g); i++ {
		for j := 1; j < len(g[i]); j++ {
			a, b, c, d := g[i-1][j-1], g[i][j-1], g[i][j], g[i-1][j]
			if math.Abs(a.Z-c.Z) < math.Abs(b.Z-d.Z) {
				emit(a, b, c)
				emit(a, c, d)
			} else {
				emit(a, b, d)
				emit(d, b, c)
			}
		}
	}
}
func (m *mesh) surface(g grid, kind string) {
	fmt.Fprintln(m, "o", kind)
	normals := map[point]point{}
	g.triangles(func(a, b, c point) {
		n := b.sub(a).cross(c.sub(a)).unit()
		for _, p := range []point{a, b, c} {
			normals[p] = normals[p].add(n)
		}
	})
	g.triangles(func(a, b, c point) {
		n := b.sub(a).cross(c.sub(a)).unit()
		mat := "coag_grass"
		size := 5.6
		if kind != "watershed" {
			mat = "temple_pool_water!"
			size = 35
			if n.Z < .72 {
				mat = "waterfall!"
				size = 1
			}
		} else if n.Z < .64 {
			mat = "cliff_walls"
			size = 117
		} else if n.Z < .71 || ((a.Z+b.Z+c.Z)/3 < level((a.X+b.X+c.X)/3)+.28) {
			mat = "granite_mossy"
			size = 21
		}
		var t [3]corner
		for i, p := range []point{a, b, c} {
			u, v := p.X, p.Y
			if mat == "cliff_walls" || mat == "waterfall!" {
				if math.Abs(n.X) > math.Abs(n.Y) {
					u = p.Y
				}
				v = -p.Z*2.35 + u*.063
				if mat == "waterfall!" {
					u = (p.Y-river(p.X).y)/18 + .5
					v = -p.Z / 33
				}
			}
			t[i] = corner{p, uv{u / size, v / size}, normals[p].unit()}
		}
		m.face(mat, t)
	})
}
func (m *mesh) valley() grid {
	var xs []float64
	for x := -302.; x < 272; x += 7 {
		if x < 96 || x > 115 {
			xs = append(xs, x)
		}
	}
	xs = append(xs, -202, -198, -196, -193, -184, 96, 100, 103, 104, 106, 109, 110, 112, 115)
	sort.Float64s(xs)
	var ground, west, east, main grid
	for _, x := range xs {
		stream := river(x)
		a, b := feeds(x)
		var row []point
		band := func(lo, hi float64, count int) {
			for j := range count {
				y := mix(lo, hi, float64(j)/float64(count))
				row = append(row, point{x, y, height(x, y)})
			}
		}
		edge := func(c channel) []point {
			return []point{{x, c.y - c.w - .35, level(x)}, {x, c.y, level(x)}, {x, c.y + c.w + .35, level(x)}}
		}
		if x <= -198 {
			band(-272, a.y-a.w-4, 26)
			band(a.y-a.w-4, a.y-a.w, 1)
			band(a.y-a.w, a.y+a.w, 2)
			band(a.y+a.w, b.y-b.w, 12)
			band(b.y-b.w, b.y+b.w, 2)
			band(b.y+b.w, b.y+b.w+4, 1)
			band(b.y+b.w+4, 272, 26)
			row = append(row, point{x, 272, height(x, 272)})
			west = append(west, edge(a))
			east = append(east, edge(b))
		} else {
			r := stream.w
			for _, sign := range []float64{-1, 1} {
				var side []float64
				for _, q := range []float64{0, .23, .5, .75, 1} {
					side = append(side, r*q)
				}
				for _, q := range []float64{2, 5, 9, 13, 16, 20, 25, 31, 38, 46, 55} {
					side = append(side, r+q)
				}
				for j := 1; j <= 20; j++ {
					side = append(side, mix(r+55, 272-sign*stream.y, float64(j)/20))
				}
				for j, v := range side {
					if sign == 1 && j == 0 {
						continue
					}
					if sign < 0 {
						v = side[len(side)-1-j]
					}
					y := stream.y + sign*v
					row = append(row, point{x, y, height(x, y)})
				}
			}
		}
		// The lake begins on the exact two inflow edges. The intervening
		// strip dies into the stony headland. No overlapping water sheets.
		if x == -198 {
			main = append(main, append(edge(a), edge(b)...))
		} else if x > -198 {
			var e []point
			for j := range 6 {
				e = append(e, point{x, stream.y + (float64(j)*.4-1)*(stream.w+.35), level(x)})
			}
			main = append(main, e)
		}
		ground = append(ground, row)
	}
	m.surface(ground, "watershed")
	m.surface(west, "west_inflow")
	m.surface(east, "east_inflow")
	m.surface(main, "outflow")
	return ground
}

type grove struct {
	Palette  int        `json:"palette"`
	Position [3]float64 `json:"position"`
	Scale    float64    `json:"scale"`
	Yaw      float64    `json:"yaw"`
}

func (g grid) groves() []grove {
	rng := rand.New(rand.NewPCG(73, 116))
	var trees []grove
	for _, center := range [][2]float64{{-170, -57}, {-204, 70}, {-113, 108}, {-30, 93}, {-5, -65}, {34, -36}, {91, 65}, {99, -95}, {151, 90}, {169, -91}, {-156, -82}, {-49, 65}, {-19, -29}, {-134, 95}, {-186, -31}, {-14, -98}, {42, 119}, {-138, -46}} {
		for j := range 32 {
			x, y := center[0]+rng.NormFloat64()*15, center[1]+rng.NormFloat64()*11
			z := math.Inf(-1)
			g.triangles(func(a, b, c point) {
				if x < min(a.X, b.X, c.X) || x > max(a.X, b.X, c.X) || y < min(a.Y, b.Y, c.Y) || y > max(a.Y, b.Y, c.Y) {
					return
				}
				v, w := b.sub(a), c.sub(a)
				p := point{x - a.X, y - a.Y, 0}
				n := v.cross(w)
				s, t := p.cross(w).Z/n.Z, v.cross(p).Z/n.Z
				if s >= 0 && t >= 0 && s+t <= 1 && n.unit().Z > .88 {
					z = a.Z + s*v.Z + t*w.Z
				}
			})
			if z < level(x)+1 || z > 32 || math.Hypot(x+79, y+93) < 41 || math.Hypot(x-37, y-78) < 23 {
				continue
			}
			clear := true
			gap := 5.8
			if j > 21 {
				gap = 2.7
			}
			for _, q := range trees {
				if math.Hypot(x-q.Position[0]*3.048, y-q.Position[1]*3.048) < gap {
					clear = false
					break
				}
			}
			if clear {
				palette := []int{11, 15, 11, 10, 15, 11}[j%6]
				scale := .56 + .51*rng.Float64()
				if j > 21 {
					palette = 22
					scale *= 1.35
				}
				trees = append(trees, grove{palette, [3]float64{x / 3.048, y / 3.048, (z - .18) / 3.048}, scale, rng.Float64() * 6.28})
			}
		}
	}
	return trees
}
