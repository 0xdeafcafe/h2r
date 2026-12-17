package main

import "math"

// Cross-sections already present in valley(). Keep the banks in their
// sockets. The fast centre leaves the lip, runs clear of the cliff and
// turns out into the pool. Anchor from the original profile so a second
// rechart of a saved export cannot add another displacement.
var cascadeRows = [...]struct{ x, reach float64 }{
	{103, 0}, {104, 1.28}, {106, 2.46}, {109, .86}, {110, 1.34},
}

func cascadeAt(row int, across float64) point {
	r := cascadeRows[row]
	c := river(r.x)
	// Unequal forward travel gives the centre two broad folds. The edges
	// are pinned, even where the width of the river changes downstream.
	bow := (1 - across*across) * (1 + .13*math.Sin(7*across+.5))
	return point{r.x + r.reach*bow, c.y + across*(c.w+.35), level(r.x)}
}

func cascadeCorner(v corner, pool bool) corner {
	if v.X < 102.99 || v.X > 111.6 {
		return v
	}
	for i, r := range cascadeRows {
		if pool && i != 0 && i != len(cascadeRows)-1 {
			continue
		}
		if math.Abs(v.Z-level(r.x)) > .005 {
			continue
		}
		c := river(r.x)
		across := (v.Y - c.y) / (c.w + .35)
		col := math.Round((across + 1) * 2.5)
		u := col / 5
		s := 2*u - 1
		if col < 0 || col > 5 || math.Abs(s-across) > .002 {
			continue
		}
		p := cascadeAt(i, s)
		if math.Abs(v.X-r.x) > .005 && math.Abs(v.X-p.X) > .005 {
			continue
		}
		if r.reach != 0 && math.Abs(s) < 1 {
			v.X = p.X
		}

		// Different OBJ corners of one vertex need the same smooth normal,
		// including where the shader changes at the lip and plunge pool.
		before, after := point{X: 1}, point{X: 1}
		if i > 0 {
			before = p.sub(cascadeAt(i-1, s)).unit()
		}
		if i+1 < len(cascadeRows) {
			after = cascadeAt(i+1, s).sub(p).unit()
		}
		cross := cascadeAt(i, min(1, s+.4)).sub(cascadeAt(i, max(-1, s-.4)))
		v.normal = before.add(after).cross(cross).unit()
		if !pool {
			// A single longitudinal chart keeps the waterfall mask from
			// wrapping midway down the 51 m drop. Inset the sampler edges.
			v.uv = uv{.02 + .96*u, .015 + .97*(level(103)-p.Z)/(level(103)-level(110))}
		}
		break
	}
	return v
}

// Apply to waterfall! only. The smaller upstream falls are outside the cut.
func cascade(tri [3]corner) [3]corner {
	for i, v := range tri {
		tri[i] = cascadeCorner(v, false)
	}
	return tri
}

// Apply to temple_pool_water! before computing the local current UVs.
// The two materials share their edge before the whitewater is added.
func cascadePool(tri [3]corner) [3]corner {
	for i, v := range tri {
		tri[i] = cascadeCorner(v, true)
	}
	return tri
}

// Follow the air-water boundary round both corners. Keep the existing
// freshwater underneath so there is still a surface to reflect and pick.
// The froth rises where the jet hits, spreads and sinks through that
// surface at different distances across the channel.
func froth(i int, u, t float64) corner {
	s := 2*u - 1
	p := cascadeAt(i, s)
	v := .985
	band := 1 - s*s
	if i == 0 {
		p.X -= t * (1.3 + band*(.9+.38*math.Sin(11*s)))
		p.Z += band*.08*math.Sin(math.Pi*t) - .055*t*t
		v = .015
	} else {
		angle := 12*s + 1.6*t
		p.X += t * (3.7 + band*(1.9+1.1*math.Sin(9*s)+.57*math.Cos(17*s)))
		p.Y += 1.65 * s * t
		crest := .54*hill(t-.21, 0, .19, 1) + .21*hill(t-.54, 0, .16, 1)
		p.Z += band*math.Min(1, 8*t)*crest*(1+.28*math.Sin(angle)+.17*math.Sin(3*angle)) - .18*t*t
	}
	// Turn into the feathered margin of the bitmap before the mesh
	// crosses the pool. Leave the leading edge on the curtain's chart.
	tex := uv{.02 + .96*u, v}
	if t > 0 {
		fade := ramp(.78+.09*math.Sin(15*s), .09, t)
		tex = uv{.015 + .39*band*fade, .48 + .29*s + .09*t + .02*math.Cos(9*s)}
	}
	return corner{p, tex, point{Z: 1}}
}

func whitewater(emit func([3]corner)) {
	for _, i := range []int{0, len(cascadeRows) - 1} {
		// Three intervals per curtain edge let the fan break up without
		// introducing extra vertices at the join.
		var prev [16]corner
		for k, t := range []float64{.1, .23, .37, .53, .73, 1} {
			var row [16]corner
			for j := range row {
				row[j] = froth(i, float64(j)/15, t)
			}
			face := func(a, b, c corner) {
				if i == 0 {
					b, c = c, b
				}
				emit([3]corner{a, b, c})
			}
			if k == 0 {
				for j := 0; j < 15; j += 3 {
					a, b := froth(i, float64(j)/15, 0), froth(i, float64(j+3)/15, 0)
					face(a, row[j], row[j+1])
					face(a, row[j+1], row[j+2])
					face(a, row[j+2], b)
					face(b, row[j+2], row[j+3])
				}
			} else {
				for j := 1; j < len(row); j++ {
					face(prev[j-1], row[j-1], row[j])
					face(prev[j-1], row[j], prev[j])
				}
			}
			prev = row
		}
	}
}
