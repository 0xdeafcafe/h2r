package main

import "math"

// periods is how long the shader `datum` takes to slide its tile by one, in
// seconds each way; 0 where it stands or only sways. A cloud shader's first
// two animated properties are its tile's place, each a function of the time
// over the property's period (crates/formats/tags/src/shader.rs,
// `AnimatedProperty`).
func (m *mapFile) periods(datum uint32) (out [2]float64) {
	const steady = 2 // the function that goes once from 0 to 1
	shad, err := m.tag(datum)
	if err != nil {
		return
	}
	made, err := m.block(shad, 0x20, 0x7c)
	if err != nil || len(made) == 0 {
		return
	}
	properties, err := m.block(made[0], 0x3c, 0x14)
	if err != nil || len(properties) < 2 {
		return
	}
	for i := range out {
		p := properties[i]
		n := int(le.Uint32(p[12:]))
		if n < 12 || n > 256 || le.Uint32(p) != 0 {
			continue
		}
		if f, err := m.meta1(le.Uint32(p[16:]), n); err == nil && f[0] == steady && f32(f, 4) != f32(f, 8) {
			out[i] = f32(p, 8) / (f32(f, 8) - f32(f, 4))
		}
	}
	return
}

// drift is the wind of a layer `height` units up whose clouds go over the
// zenith as the painted tile does.
func drift(tris [][3]vertex, p paint, periods [2]float64, height float64) (wind [2]float64) {
	for _, t := range tris {
		a, b, c := t[0], t[1], t[2]
		if a.at[2] <= 0 || b.at[2] <= 0 || c.at[2] <= 0 {
			continue
		}
		// Where the corners stand on a plane one unit up.
		on := func(v vertex) [2]float64 { return [2]float64{v.at[0] / v.at[2], v.at[1] / v.at[2]} }
		pa, pb, pc := on(a), on(b), on(c)
		x1, y1, x2, y2 := pb[0]-pa[0], pb[1]-pa[1], pc[0]-pa[0], pc[1]-pa[1]
		area := x1*y2 - x2*y1
		if math.Abs(area) < 1e-9 {
			continue
		}
		k, l := (pa[1]*x2-pa[0]*y2)/area, (pa[0]*y1-pa[1]*x1)/area
		if k < 0 || l < 0 || k+l > 1 {
			continue
		}
		tile := func(v vertex) [2]float64 {
			s := p.stages[2]
			return [2]float64{v.u*s.x[0] + v.v*s.x[1], v.u*s.y[0] + v.v*s.y[1]}
		}
		ta, tb, tc := tile(a), tile(b), tile(c)
		u1, v1, u2, v2 := tb[0]-ta[0], tb[1]-ta[1], tc[0]-ta[0], tc[1]-ta[1]
		// The tile's coordinates by the plane's, and how fast they go.
		ux, uy := (u1*y2-u2*y1)/area, (u2*x1-u1*x2)/area
		vx, vy := (v1*y2-v2*y1)/area, (v2*x1-v1*x2)/area
		turn := ux*vy - uy*vx
		var rate [2]float64
		for i, s := range periods {
			if s != 0 {
				rate[i] = 1 / s
			}
		}
		if math.Abs(turn) < 1e-9 {
			return
		}
		return [2]float64{-height * (rate[0]*vy - rate[1]*uy) / turn, -height * (rate[1]*ux - rate[0]*vx) / turn}
	}
	return
}
