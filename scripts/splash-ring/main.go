// Ring draws a ringworld by ray casting: a band with land, sea and cloud on
// its inside and plated metal on its outside. Everything is made from noise.
package main

import (
	"flag"
	"image"
	"image/color"
	"image/png"
	"math"
	"os"
	"runtime"
	"sync"
)

type V struct{ x, y, z float64 }

func (a V) add(b V) V         { return V{a.x + b.x, a.y + b.y, a.z + b.z} }
func (a V) sub(b V) V         { return V{a.x - b.x, a.y - b.y, a.z - b.z} }
func (a V) mul(k float64) V   { return V{a.x * k, a.y * k, a.z * k} }
func (a V) had(b V) V         { return V{a.x * b.x, a.y * b.y, a.z * b.z} }
func (a V) dot(b V) float64   { return a.x*b.x + a.y*b.y + a.z*b.z }
func (a V) cross(b V) V       { return V{a.y*b.z - a.z*b.y, a.z*b.x - a.x*b.z, a.x*b.y - a.y*b.x} }
func (a V) unit() V           { return a.mul(1 / math.Sqrt(a.dot(a))) }
func mix(a, b V, t float64) V { return a.mul(1 - t).add(b.mul(t)) }
func clamp(x float64) float64 { return math.Max(0, math.Min(1, x)) }
func step(a, b, x float64) float64 {
	t := clamp((x - a) / (b - a))
	return t * t * (3 - 2*t)
}
func hash(x, y, z int) float64 {
	h := uint32(x)*374761393 + uint32(y)*668265263 + uint32(z)*2147483647
	h = (h ^ (h >> 13)) * 1274126177
	h ^= h >> 16
	return float64(h) / 4294967295
}
func noise(p V) float64 {
	fx, fy, fz := math.Floor(p.x), math.Floor(p.y), math.Floor(p.z)
	x, y, z := p.x-fx, p.y-fy, p.z-fz
	u, v, w := x*x*x*(x*(x*6-15)+10), y*y*y*(y*(y*6-15)+10), z*z*z*(z*(z*6-15)+10)
	i, j, k := int(fx), int(fy), int(fz)
	l := func(a, b, t float64) float64 { return a + (b-a)*t }
	return l(l(l(hash(i, j, k), hash(i+1, j, k), u), l(hash(i, j+1, k), hash(i+1, j+1, k), u), v),
		l(l(hash(i, j, k+1), hash(i+1, j, k+1), u), l(hash(i, j+1, k+1), hash(i+1, j+1, k+1), u), v), w)
}
func fbm(p V, n int) float64 {
	s, a, t := 0.0, 0.5, 0.0
	for i := 0; i < n; i++ {
		s += a * noise(p)
		t += a
		a *= 0.52
		p = V{p.x*2.03 + 11.7, p.y*2.03 + 3.1, p.z*2.03 + 7.9}
	}
	return s / t
}

const (
	ri, ro, hw = 1.0, 1.022, 0.085 // inside, outside, half width
)

var sun V

type hit struct {
	t    float64
	p, n V
	kind int // 1 inside, 2 outside, 3 rim
}

func trace(o, d V) hit {
	best := hit{t: 1e9}
	a := d.x*d.x + d.y*d.y
	b := o.x*d.x + o.y*d.y
	for i, r := range []float64{ri, ro} {
		c := o.x*o.x + o.y*o.y - r*r
		q := b*b - a*c
		if q < 0 {
			continue
		}
		q = math.Sqrt(q)
		for _, t := range []float64{(-b - q) / a, (-b + q) / a} {
			if t > 1e-4 && t < best.t {
				p := o.add(d.mul(t))
				if math.Abs(p.z) <= hw {
					n := V{p.x / r, p.y / r, 0}
					if i == 0 {
						n = n.mul(-1)
					}
					best = hit{t, p, n, i + 1}
				}
			}
		}
	}
	for _, z := range []float64{-hw, hw} {
		t := (z - o.z) / d.z
		if t > 1e-4 && t < best.t {
			p := o.add(d.mul(t))
			r := math.Hypot(p.x, p.y)
			if r >= ri && r <= ro {
				best = hit{t, p, V{0, 0, math.Copysign(1, z)}, 3}
			}
		}
	}
	return best
}

// plates is a brightness and a seam for a point on the metal, u along the ring.
func plates(u, v, foot float64) (shade, seam float64) {
	shade, seam = 1, 0
	for _, g := range []struct{ du, dv, k float64 }{{0.21, 0.0567, .20}, {0.047, 0.0142, .20}, {0.0131, 0.0057, .20}, {0.0041, 0.0021, .16}} {
		if foot > g.dv {
			break
		}
		fade := 1 - step(g.dv*.25, g.dv, foot)
		i, j := math.Floor(u/g.du), math.Floor(v/g.dv)
		if hash(int(i), int(j), 9) > .55 {
			i = math.Floor((u + g.du/2) / g.du)
		}
		h := hash(int(i), int(j), int(g.du*1e5))
		shade *= 1 + (h-.5)*2*g.k*fade
		e := math.Min(math.Abs(math.Mod(math.Abs(u), g.du))/g.du, math.Abs(math.Mod(math.Abs(v), g.dv))/g.dv)
		seam = math.Max(seam, (1-step(0, .06+foot/g.dv*.5, e))*fade*g.k*3)
	}
	return
}

func sky(d V) V {
	c := V{.006, .010, .018}
	n := fbm(d.mul(2.2).add(V{4, 1, 9}), 5)
	c = c.add(V{.010, .022, .045}.mul(step(.48, .8, n)))
	for _, s := range []float64{160, 330} {
		q := d.mul(s)
		i, j, k := int(math.Floor(q.x)), int(math.Floor(q.y)), int(math.Floor(q.z))
		h := hash(i, j, k)
		if h > .9965 {
			ctr := V{float64(i) + .5, float64(j) + .5, float64(k) + .5}
			r := q.sub(ctr)
			b := math.Exp(-r.dot(r)*14) * (h - .9965) / .0035
			c = c.add(mix(V{.7, .82, 1}, V{1, .86, .7}, hash(k, i, j)).mul(b * 1.3))
		}
	}
	return c
}

func shade(o, d V, h hit) V {
	p, n := h.p, h.n
	lit := math.Max(0, n.dot(sun))
	j := V{hash(int(p.x*9e4), int(p.y*9e4), 1) - .5, hash(int(p.x*9e4), int(p.y*9e4), 2) - .5, hash(int(p.x*9e4), int(p.y*9e4), 3) - .5}
	if lit > 0 && trace(p.add(n.mul(2e-3)), sun.add(j.mul(.10)).unit()).t < 1e8 {
		lit = 0
	}
	hv := sun.sub(d).unit()
	u := math.Atan2(p.y, p.x)
	foot := h.t * .0009
	air := V{.30, .56, 1.0}
	if h.kind == 1 {
		// Land and sea, long along the ring.
		q := V{p.x * 10, p.y * 10, p.z * 12}
		w := V{fbm(q.add(V{9, 2, 5}), 4), fbm(q.add(V{1, 7, 3}), 4), fbm(q.add(V{5, 5, 1}), 4)}
		g := q.add(w.mul(1.5))
		e := fbm(g, 9)
		e += .05 * step(.62, 1, math.Abs(p.z)/hw)
		sea := .505
		var c V
		spec := 0.0
		if e < sea {
			c = mix(V{.022, .085, .115}, V{.006, .022, .050}, step(0, .035, sea-e))
			spec = 1
		} else {
			k := (e - sea) / .2
			c = mix(V{.30, .27, .17}, V{.07, .125, .045}, step(0, .10, k))
			c = mix(c, V{.17, .14, .085}, step(.30, .62, k+.5*(fbm(q.mul(6), 4)-.5)))
			c = mix(c, V{.72, .75, .78}, step(.70, .95, k))
			eps := .012
			sl := V{fbm(g.add(V{eps, 0, 0}), 9) - e, fbm(g.add(V{0, eps, 0}), 9) - e, fbm(g.add(V{0, 0, eps}), 9) - e}
			n = n.sub(sl.mul(.55 / eps * .5)).unit()
			if lit > 0 {
				lit = math.Max(0, n.dot(sun))
			}
		}
		cl := V{p.x*7 + 3, p.y*7 + 8, p.z * 13}
		cw := V{fbm(cl.mul(1.7), 5), fbm(cl.mul(1.7).add(V{4, 4, 4}), 5), 0}
		cd := step(.50, .80, fbm(cl.add(cw.mul(2.4)), 10)) * .95
		out := c.mul(lit*2.1 + .010)
		if spec > 0 && lit > 0 {
			out = out.add(V{1, .93, .80}.mul(math.Pow(math.Max(0, n.dot(hv)), 90) * 1.6))
		}
		out = mix(out, V{.93, .96, 1}.mul(math.Max(0, h.n.dot(sun))*boolf(lit > 0)*1.25+.016), cd)
		// Air over the ground, thicker at a low look.
		ca := math.Max(.06, -d.dot(h.n))
		th := 1 - math.Exp(-.13/ca)
		day := math.Max(0, h.n.dot(sun)) * boolf(lit > 0)
		return mix(out, air.mul(day*.55+.012), th)
	}
	v := p.z
	if h.kind == 3 {
		v = math.Hypot(p.x, p.y)
	}
	s, seam := plates(u, v, foot)
	base := V{.135, .150, .175}.mul(s * (1 - .75*clamp(seam)) * (.75 + .5*fbm(V{p.x * 9, p.y * 9, p.z * 22}, 5)))
	if h.kind == 3 {
		base = base.mul(1.25)
	}
	sp := math.Pow(math.Max(0, n.dot(hv)), 34) * boolf(lit > 0)
	rim := math.Pow(1-math.Max(0, -d.dot(h.n)), 3)
	fill := math.Max(0, n.dot(V{-.5, -.3, .8}.unit()))
	out := base.mul(lit * 1.5).add(V{1, .95, .88}.mul(sp * .55 * s)).add(base.had(V{.10, .22, .42}).mul(fill*.9 + .10 + rim*.5))
	// Lights in the seams on the dark side.
	if lit < .05 && h.kind == 2 {
		cu, cv := math.Floor(u/.0026), math.Floor(v/.0019)
		if hash(int(cu), int(cv), 77) > .972 && fbm(V{u * 6, v * 30, 2}, 3) > .52 {
			out = out.add(V{.35, .72, 1}.mul(.75))
		}
	}
	return out
}
func boolf(b bool) float64 {
	if b {
		return 1
	}
	return 0
}

func main() {
	w := flag.Int("w", 1240, "width")
	hh := flag.Int("h", 660, "height")
	ss := flag.Int("ss", 3, "samples a side")
	out := flag.String("o", "ring.png", "picture")
	cx := flag.Float64("cx", 0.70, "ring centre across, 0 to 1")
	cy := flag.Float64("cy", 0.52, "ring centre down")
	dist := flag.Float64("dist", 2.0, "camera distance")
	tilt := flag.Float64("tilt", 17, "look down on the ring, degrees")
	roll := flag.Float64("roll", 24, "roll, degrees")
	fov := flag.Float64("fov", 50, "field of view, degrees")
	sa := flag.Float64("sun", 150, "sun round the ring, degrees")
	se := flag.Float64("sunup", 24, "sun above the ring, degrees")
	her := flag.String("splash", "", "put this picture of Cortana over the -ring and write the splash")
	ring := flag.String("ring", "ring.png", "the ring under her")
	flag.Parse()
	if *her != "" {
		splash(*ring, *her, *out)
		return
	}
	rad := math.Pi / 180
	sun = V{math.Cos(*sa*rad) * math.Cos(*se*rad), math.Sin(*sa*rad) * math.Cos(*se*rad), math.Sin(*se * rad)}
	eye := V{0, -*dist * math.Cos(*tilt*rad), *dist * math.Sin(*tilt*rad)}
	f := eye.mul(-1).unit()
	r := f.cross(V{0, 0, 1}).unit()
	up := r.cross(f)
	cr, sr := math.Cos(*roll*rad), math.Sin(*roll*rad)
	r, up = r.mul(cr).add(up.mul(sr)), up.mul(cr).sub(r.mul(sr))
	k := math.Tan(*fov*rad/2) * 2 / float64(*w)
	buf := make([]V, *w**hh)
	var wg sync.WaitGroup
	rows := make(chan int, *hh)
	for y := 0; y < *hh; y++ {
		rows <- y
	}
	close(rows)
	for c := 0; c < runtime.NumCPU()-2; c++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for y := range rows {
				for x := 0; x < *w; x++ {
					var acc V
					for s := 0; s < *ss**ss; s++ {
						px := (float64(x) + (float64(s%*ss)+.5)/float64(*ss) - *cx*float64(*w)) * k
						py := (float64(y) + (float64(s / *ss)+.5)/float64(*ss) - *cy*float64(*hh)) * k
						d := f.add(r.mul(px)).sub(up.mul(py)).unit()
						h := trace(eye, d)
						var c V
						if h.t < 1e8 {
							c = shade(eye, d, h)
						} else {
							c = sky(d)
						}
						// A thin line of air standing over the inside of the band.
						acc = acc.add(V{math.Min(c.x, 4), math.Min(c.y, 4), math.Min(c.z, 4)})
					}
					buf[y**w+x] = acc.mul(1 / float64(*ss**ss))
				}
			}
		}()
	}
	wg.Wait()
	// Glow: the bright parts, blurred.
	glow := make([]V, len(buf))
	for i, c := range buf {
		l := math.Max(c.x, math.Max(c.y, c.z))
		glow[i] = c.mul(step(.55, 1.6, l))
	}
	sig := float64(*w) / 90
	n := int(sig * 2.5)
	blur := func(src []V, dx, dy int) []V {
		o := make([]V, len(src))
		for y := 0; y < *hh; y++ {
			for x := 0; x < *w; x++ {
				var a V
				t := 0.0
				for i := -n; i <= n; i++ {
					g := math.Exp(-float64(i*i) / (2 * sig * sig))
					t += g
					xx, yy := x+i*dx, y+i*dy
					if xx >= 0 && yy >= 0 && xx < *w && yy < *hh {
						a = a.add(src[yy**w+xx].mul(g))
					}
				}
				o[y**w+x] = a.mul(1 / t)
			}
		}
		return o
	}
	glow = blur(blur(glow, 1, 0), 0, 1)
	img := image.NewRGBA(image.Rect(0, 0, *w, *hh))
	aces := func(x float64) uint8 {
		x *= .82
		v := clamp((x * (2.51*x + .03)) / (x*(2.43*x+.59) + .14))
		return uint8(255*math.Pow(v, 1/2.2) + .5)
	}
	for i, c := range buf {
		c = c.add(glow[i].had(V{.30, .38, .52}))
		img.Set(i%*w, i / *w, color.RGBA{aces(c.x), aces(c.y), aces(c.z), 255})
	}
	fl, err := os.Create(*out)
	if err != nil {
		panic(err)
	}
	png.Encode(fl, img)
	fl.Close()
}
