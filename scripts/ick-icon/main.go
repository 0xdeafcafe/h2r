// Lay out the local Studio portrait and the ick wordmark on a 1024-unit grid.
// Run render.sh to make the portrait from the owner's disc and export the set.
package main

import (
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/png"
	"math"
	"os"
	"path/filepath"
)

type rgb struct{ r, g, b float64 }

func (a rgb) add(b rgb) rgb       { return rgb{a.r + b.r, a.g + b.g, a.b + b.b} }
func (a rgb) mul(k float64) rgb   { return rgb{a.r * k, a.g * k, a.b * k} }
func mix(a, b rgb, k float64) rgb { return a.mul(1 - k).add(b.mul(k)) }
func clamp(x float64) float64     { return max(0, min(1, x)) }
func byteOf(x float64) uint8      { return uint8(clamp(x/255)*255 + .5) }
func box(x, y, w, h, r float64) float64 {
	x, y = math.Abs(x)-w+r, math.Abs(y)-h+r
	return math.Hypot(max(x, 0), max(y, 0)) + min(0, max(x, y)) - r
}

// Centre by ink bounds, as in the Studio Dock icon.
func inkBounds(im *image.NRGBA) image.Rectangle {
	var ink image.Rectangle
	for y := 0; y < im.Bounds().Dy(); y++ {
		for x := 0; x < im.Bounds().Dx(); x++ {
			if im.NRGBAAt(x, y).A != 0 {
				ink = ink.Union(image.Rect(x, y, x+1, y+1))
			}
		}
	}
	return ink
}

// The pose opens the mouth along a handful of straight mesh edges. Smooth
// both projected contours with a cubic spline before sampling the texture.
// Coordinates refer to the 800-unit front view in render.sh.
type edge struct{ x, top, bottom float64 }

var lips = []edge{
	{273, 474, 465}, {284, 467, 468}, {305, 457, 471}, {334, 457, 470},
	{364, 468, 470}, {403, 478, 478}, {417, 481, 482},
}

func lipOffset(x, y float64) float64 {
	if x <= 284 || x >= 403 || y < 425 || y > 500 {
		return 0
	}
	i := 1
	for x > lips[i+1].x {
		i++
	}
	a, b, c, d := lips[i-1], lips[i], lips[i+1], lips[i+2]
	t := (x - b.x) / (c.x - b.x)
	// Difference between the straight edge and cubic Hermite interpolation.
	delta := func(l, m, n, r float64) float64 {
		u := (n - l) * (c.x - b.x) / (c.x - a.x)
		v := (r - m) * (c.x - b.x) / (d.x - b.x)
		return t * (1 - t) * ((1-t)*(n-m-u) + t*(v-n+m))
	}
	top := delta(a.top, b.top, c.top, d.top)
	bottom := delta(a.bottom, b.bottom, c.bottom, d.bottom) - 2*math.Sin(math.Pi*(x-284)/119)
	lo, hi := b.top+t*(c.top-b.top)-top, b.bottom+t*(c.bottom-b.bottom)-bottom
	w := clamp((y - lo) / max(3, hi-lo))
	return (top*(1-w) + bottom*w) * clamp(1-max(lo-y, y-hi)/25)
}

type portrait struct {
	word       *image.NRGBA
	ink        image.Rectangle
	live       *image.NRGBA
	unlettered bool

	im     *image.NRGBA
	scene  *image.NRGBA
	traces [2]*image.NRGBA
	plasma [3]rgb
	// Integral image of the projection. Alpha counts covered samples.
	area []light
}
type light struct {
	c rgb
	a float64
}

func (l light) add(m light) light { return light{l.c.add(m.c), l.a + m.a} }
func (l light) sub(m light) light { return light{l.c.add(m.c.mul(-1)), l.a - m.a} }

// Evaluate the additive plasma colours of the head material on a plane
// locked to the portrait. The two scrolling traces are frozen for the icon.
func (p *portrait) glow(x, y int) rgb {
	a := float64(p.traces[0].NRGBAAt((x*5/4)%256, (y*5/4)%256).B) / 255
	b := float64(p.traces[1].NRGBAAt(x%256, y%256).B) / 255
	w := max(0, 1-2*math.Abs(b-a))
	w *= w
	k := max(0, 2*w-1)
	k *= k
	base := mix(p.plasma[1], p.plasma[0], k).mul(w)
	k = max(0, 2*k-1)
	k *= k
	k = max(0, 2*k-1)
	k *= k
	return base.add(p.plasma[2].mul(k))
}

const grid = 1200

func (p *portrait) project() {
	p.area = make([]light, (grid+1)*(grid+1))
	bg := p.im.NRGBAAt(0, 0)
	for y := 0; y < grid; y++ {
		var row light
		for x := 0; x < grid; x++ {
			s, t := float64(x)/1.5, float64(y)/1.5
			src := p.im.NRGBAAt(x*p.im.Bounds().Dx()/grid, int((t+lipOffset(s, t))*float64(p.im.Bounds().Dy())/800))
			// The close shot stops at the neck. Continue into the shoulders
			// from the wider camera at the same pose and frame.
			if t > 593 {
				r := float64(p.scene.Bounds().Dx()) / 880
				u := 435 + (s-375)*.205
				v := 102 + (t-154)*.205
				wider := p.scene.NRGBAAt(int(u*r), int(v*r))
				f := clamp((t - 593) / 26)
				if f == 1 || src == bg {
					src = wider
				} else if wider != bg {
					src.R = byteOf(float64(src.R)*(1-f) + float64(wider.R)*f)
					src.G = byteOf(float64(src.G)*(1-f) + float64(wider.G)*f)
				}
			}
			if src != bg && src.A > 0 {
				// Keep the nose and lip shadows of the lit geometry in the projection.
				lum := float64(src.R)*.67 + float64(src.G)*.33
				low := rgb{18, 19, 57}
				mid := rgb{73, 112, 199}
				hi := rgb{158, 218, 255}
				c := mix(low, mid, clamp((lum-10)/62))
				c = mix(c, hi, clamp((lum-72)/60))
				c = c.add(rgb{65, 32, 3}.mul(clamp((lum - 132) / 56)))
				// The blue iris shares the bright sclera’s green channel.
				// Keep its colour contrast through the ice-blue lighting ramp.
				iris := clamp((float64(src.G) - float64(src.R) - 23) / 65)
				c = mix(c, rgb{26, 67, 101}, .83*iris)
				c = c.add(p.glow(x, y).mul(.36))
				row = row.add(light{c, 1})
			}
			i := (y+1)*(grid+1) + x + 1
			p.area[i] = p.area[i-grid-1].add(row)
		}
	}
}
func (p *portrait) mean(x, y, r int) light {
	x0, x1 := max(0, x-r), min(grid, x+r+1)
	y0, y1 := max(0, y-r), min(grid, y+r+1)
	if x0 >= x1 || y0 >= y1 {
		return light{}
	}
	a := p.area
	l := a[y1*(grid+1)+x1].sub(a[y1*(grid+1)+x0]).sub(a[y0*(grid+1)+x1]).add(a[y0*(grid+1)+x0])
	if l.a > 0 {
		l.c = l.c.mul(1 / l.a)
	}
	l.a /= float64((x1 - x0) * (y1 - y0))
	return l
}

// The two cameras see the same keyed face. Match the clean Studio lighting
// to the game camera at the brow, pupils, nose, mouth and hairline. The
// underlying affine transform accounts for the head tilt. Blend its local
// residuals to keep adjacent features continuous.
type anchor struct{ x, y, u, v float64 }

var landmarks = []anchor{
	{285, 397, 415, 510}, {422, 363, 588, 491},
	{250, 364, 366, 466}, {301, 347, 432, 467}, {389, 323, 548, 438}, {447, 306, 618, 415},
	{328, 443, 454, 594}, {367, 457, 496, 603}, {394, 455, 545, 604},
	{350, 474, 486, 634}, {313, 545, 426, 701}, {341, 520, 460, 686}, {370, 518, 501, 686},
	{453, 535, 604, 718}, {377, 554, 515, 741}, {401, 625, 538, 822},
	{243, 332, 358, 433}, {324, 250, 488, 333}, {410, 227, 588, 315},
	{469, 399, 646, 550}, {486, 475, 679, 606}, {472, 573, 640, 780},
	{251, 467, 367, 590}, {289, 570, 411, 715},
}

func alignedFace(x, y float64) (float64, float64) {
	affine := func(x, y float64) (float64, float64) {
		return 415 + 1.25*(x-285) - .15*(y-397), 510 + .15*(x-285) + 1.26*(y-397)
	}
	u, v := affine(x, y)
	var du, dv, sum float64
	for _, p := range landmarks {
		s, t := affine(p.x, p.y)
		w := 1 / (144 + (x-p.x)*(x-p.x) + (y-p.y)*(y-p.y))
		du += (p.u - s) * w * w
		dv += (p.v - t) * w * w
		sum += w * w
	}
	return (u + du/sum) / 1.5, (v + dv/sum) / 1.5
}

func smooth(x float64) float64        { x = clamp(x); return x * x * (3 - 2*x) }
func spot(x, y, w, h float64) float64 { return math.Exp(-x*x/(w*w) - y*y/(h*h)) }

// Retain the game pass on the hair and collar. On the face, use
// the clean light pass to separate expression detail from emissive traces.
func (p *portrait) relight(x, y float64, game rgb) rgb {
	t := clamp((game.r*.54 + game.g*.46 - 7) / 88)
	c := mix(rgb{10, 15, 39}, rgb{103, 167, 244}, t)
	c = mix(c, game, .34)
	if p.im == nil || x < 185 || x > 530 || y < 165 || y > 690 {
		return c
	}
	u, v := alignedFace(x, y)
	s := p.im.NRGBAAt(int(u*3.2), int((v+lipOffset(u, v))*3.2))
	if s == p.im.NRGBAAt(0, 0) {
		return c
	}
	mask := smooth((x-210)/56) * smooth((510-x)/54) * smooth((y-190)/68) * smooth((668-y)/58)
	r, g := float64(s.R), float64(s.G)
	l := r*.71 + g*.29
	key := mix(rgb{12, 19, 54}, rgb{58, 110, 184}, clamp((l-17)/49))
	key = mix(key, rgb{164, 224, 255}, clamp((l-66)/62))
	key = mix(key, rgb{231, 252, 255}, clamp((l-128)/65))
	iris := clamp((g - r - 18) / 66)
	key = mix(key, rgb{12, 44, 82}, iris*.97)
	// A narrow reflection of the key light in both irises.
	spec := spot(u-274, v-338, 2.1, 2.1) + spot(u-389, v-324, 2.5, 2.5)
	key = key.add(rgb{210, 237, 255}.mul(spec))
	// The dark seam between the teeth and cheek exaggerates the coarse
	// triangular edge of the opening. Diffuse the light across the gap.
	if u > 282 && u < 400 && v > 451 && v < 481 {
		t := (u - 282) / 118
		middle := 467 + 10*t - 8*math.Sin(t*math.Pi)
		width := 7.4 * math.Sin(math.Pi*math.Pow(t, .78))
		edge := smooth((width - math.Abs(v-middle) + 2) / 4)
		key = mix(key, rgb{161, 206, 244}, edge*.49)
	}
	traces := clamp((game.b - game.r*1.6 - 40) / 85)
	key = key.add(rgb{44, 73, 125}.mul(traces * .22))
	return mix(c, key, .91*mask)
}

func (p *portrait) projectLive() {
	p.area = make([]light, (grid+1)*(grid+1))
	for y := 0; y < grid; y++ {
		var row light
		for x := 0; x < grid; x++ {
			s := p.live.NRGBAAt(x*2048/grid, y*2048/grid)
			c := rgb{float64(s.R), float64(s.G), float64(s.B)}
			if s.A > 0 {
				// The extracted hologram is 78% opaque in the interior.
				a := clamp(float64(s.A) / (255 * .78))
				c = p.relight(float64(x)*1024/grid, float64(y)*1024/grid, c)
				row = row.add(light{c.mul(a), a})
			}
			i := (y+1)*(grid+1) + x + 1
			p.area[i] = p.area[i-grid-1].add(row)
		}
	}
}

// Interpolate the softened silhouette separately from the texture. Otherwise
// the enlarged top of the hair steps along the projection grid.
func (p *portrait) silhouette(x, y int) float64 {
	return p.mean(x, y, 20).a*.28 + p.mean(x, y, 45).a*.72
}

// The crown extends above the plate. Fade out the collar under the type.
func (p *portrait) cairo(x, y float64, small bool) (rgb, float64) {
	scale, top := .638, 45.
	if p.unlettered {
		scale, top = .75, 52
	}
	if small {
		scale, top = .79, 74
	}
	u := ((x-512)/(scale*1.075) + 818) * grid / 2048
	v := ((y-top)/scale + 309) * grid / 2048
	sx, sy := int(u), int(v)
	fine := p.mean(sx, sy, 1)
	soft := p.mean(sx, sy, 20)
	wide := p.mean(sx, sy, 45)
	d := soft.a*.28 + wide.a*.72
	if d > .32 && d < .62 {
		dx, dy := u-float64(sx), v-float64(sy)
		d = (d*(1-dx)+p.silhouette(sx+1, sy)*dx)*(1-dy) + (p.silhouette(sx, sy+1)*(1-dx)+p.silhouette(sx+1, sy+1)*dx)*dy
	}
	a := clamp((d-.465)*10 + .5)
	if a == 0 {
		return rgb{}, 0
	}
	c := soft.c
	if fine.a > 0 {
		c = mix(soft.c, fine.c, .87*smooth(fine.a))
	}
	c = c.add(rgb{113, 197, 255}.mul((1 - wide.a) * 1.18)).add(wide.c.mul(.07))
	a *= .96
	if !small {
		a *= 1 + .041*clamp((180-y)/80)
		if p.unlettered {
			a *= 1 - .64*smooth((y-704)/240)
		} else {
			a *= 1 - smooth((y-593)/248)
		}
	}
	return c, a
}

func (p *portrait) sample(x, y float64, small, transparent bool) (rgb, float64) {
	scale, top := 1.28, 54.
	if small {
		scale, top = 1.82, 29
	}
	u := int(((x-512)/scale + 375) * grid / 800)
	v := int(((y-top)/scale + 154) * grid / 800)
	plate := box(x-512, y-512, 412, 412, 185)
	if plate > 0 && (p.live == nil && small || p.live != nil && y >= 100 && !transparent) {
		return rgb{}, 0
	}
	a := 1.
	if transparent || plate > 0 {
		a = 0
	}
	bg, ink := rgb{25, 26, 29}, rgb{236, 236, 236}
	if p.live != nil {
		bg, ink = rgb{15, 17, 22}, rgb{228, 234, 241}
		bg = bg.add(rgb{18, 22, 29}.mul(spot(x-500, y-300, 415, 395)))
		bg = bg.add(rgb{14, 17, 21}.mul(clamp(1 + plate/3)))
		c, alpha := p.cairo(x, y, small)
		if transparent {
			alpha *= 1 - smooth((y-840)/180)
			alpha *= smooth(math.Min(x, 1024-x) / 90)
		}
		if a == 0 {
			bg, a = c, alpha
		} else {
			bg = mix(bg, c, alpha)
		}
	} else if v > 166 && v < grid {
		soft := p.mean(u, v, 23)
		bloom := p.mean(u, v, 43)
		coverage := clamp((soft.a*.35+bloom.a*.65-.46)*9 + .5)
		if !small {
			coverage *= clamp((780 - y - .00048*(x-512)*(x-512)) / 105)
		}
		if coverage > 0 {
			fine := p.mean(u, v, 2)
			if v > 460 && v < 536 && u > 360 && u < 655 {
				fine = p.mean(u, v, 1)
			} else if v > 640 && v < 755 && u > 398 && u < 625 {
				fine = p.mean(u, v, 3)
			}
			c := soft.c
			if fine.a > 0 {
				c = mix(fine.c, c, .18+.24*clamp((370-float64(v))/120))
			}
			c = c.add(rgb{44, 68, 128}.mul(1 - bloom.a)).add(bloom.c.mul(.058))
			// Preserve the additive hologram's translucency on the dark tile
			// and in the standalone cutout, particularly around the edges.
			opacity := (.72 + .22*clamp(c.g/140)) * (1 - .22*clamp((float64(v)-790)/240))
			// Ease to solid at the top edge of the tile so a light desktop
			// cannot draw a line across the hair.
			if !transparent {
				opacity += (1 - opacity) * clamp((158-y)/58)
			}
			coverage *= opacity
			if a == 0 {
				bg = c
				a = coverage
			} else {
				bg = mix(bg, c, coverage)
			}
		}
	}
	if !p.unlettered && !small && y > 750 && y < 890 && x > 380 && x < 640 {
		k := float64(p.ink.Dx()) / 174
		center := p.ink.Min.Add(p.ink.Max)
		alpha := float64(p.word.NRGBAAt(int((x-512)*k+float64(center.X)/2), int((y-819)*k+float64(center.Y)/2)).A) / 255
		if alpha > 0 {
			a = alpha + a*(1-alpha)
			bg = mix(bg, ink, alpha/a)
		}
	}
	return bg, a
}

// Supersample the lettering and plate on a common grid for every representation.
func (p *portrait) render(n int, transparent bool) *image.NRGBA {
	out := image.NewNRGBA(image.Rect(0, 0, n, n))
	steps := 2048 / n
	for y := 0; y < n; y++ {
		for x := 0; x < n; x++ {
			var sum rgb
			var alpha float64
			for j := 0; j < steps; j++ {
				for i := 0; i < steps; i++ {
					c, a := p.sample((float64(x*steps+i)+.5)/2, (float64(y*steps+j)+.5)/2, n <= 32, transparent)
					sum = sum.add(c.mul(a))
					alpha += a
				}
			}
			if alpha > 0 {
				c := sum.mul(1 / alpha)
				out.SetNRGBA(x, y, color.NRGBA{byteOf(c.r), byteOf(c.g), byteOf(c.b), byteOf(alpha * 255 / float64(steps*steps))})
			}
		}
	}
	return out
}

func save(path string, im image.Image) error {
	f, err := os.Create(path)
	if err != nil {
		return err
	}
	if err = png.Encode(f, im); err != nil {
		f.Close()
		return err
	}
	return f.Close()
}

func load(path string) (*image.NRGBA, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	im, err := png.Decode(f)
	if err != nil {
		return nil, err
	}
	src, ok := im.(*image.NRGBA)
	if !ok {
		return nil, fmt.Errorf("expected RGBA PNG at %s, got %T", path, im)
	}
	return src, nil
}

func (p *portrait) studio(dir string) error {
	var err error
	if p.im, err = load(filepath.Join(dir, "portrait.png")); err != nil {
		return err
	}
	if p.scene, err = load(filepath.Join(dir, "scene.png")); err != nil {
		return err
	}
	for i, n := range []string{"trace_a", "trace_b"} {
		if p.traces[i], err = load(filepath.Join(dir, "source", n+".png")); err != nil {
			return err
		}
	}
	data, err := os.ReadFile(filepath.Join(dir, "source", "plasma.json"))
	if err != nil {
		return err
	}
	var colors [3]uint32
	if err = json.Unmarshal(data, &colors); err != nil {
		return err
	}
	for i, c := range colors {
		p.plasma[i] = rgb{float64(c >> 16 & 255), float64(c >> 8 & 255), float64(c & 255)}
	}
	p.project()
	return nil
}

func run(dir, live, clean string) error {
	var p portrait
	var err error
	if p.word, err = load(filepath.Join(dir, "source", "word.png")); err != nil {
		return err
	}
	p.ink = inkBounds(p.word)
	if p.ink.Empty() {
		return fmt.Errorf("empty ick wordmark")
	}
	if live != "" {
		if p.live, err = load(live); err != nil {
			return err
		}
		if p.live.Bounds() != image.Rect(0, 0, 2048, 2048) || p.live.Opaque() {
			return fmt.Errorf("expected a 2048px transparent Cairo portrait")
		}
		if clean != "" {
			if p.im, err = load(clean); err != nil {
				return err
			}
			if p.im.Bounds() != image.Rect(0, 0, 2560, 2560) {
				return fmt.Errorf("expected a 2560px Studio portrait")
			}
		}
		p.projectLive()
	} else if err = p.studio(dir); err != nil {
		return err
	}
	if err := p.export(dir); err != nil {
		return err
	}
	if p.live != nil {
		p.unlettered = true
		return p.export(filepath.Join(dir, "portrait-only"))
	}
	return nil
}

func (p *portrait) export(dir string) error {
	set := filepath.Join(dir, "ick.iconset")
	if err := os.MkdirAll(set, 0755); err != nil {
		return err
	}
	for _, n := range []int{1024, 512, 256, 128, 64, 32, 16} {
		icon := p.render(n, false)
		if n == 1024 {
			if err := save(filepath.Join(dir, "logo.png"), icon); err != nil {
				return err
			}
		}
		for _, factor := range []int{1, 2} {
			pt := n / factor
			if pt == 8 || pt == 64 || pt == 1024 {
				continue
			}
			suffix := ""
			if factor == 2 {
				suffix = "@2x"
			}
			if err := save(filepath.Join(set, fmt.Sprintf("icon_%dx%d%s.png", pt, pt, suffix)), icon); err != nil {
				return err
			}
		}
	}
	return save(filepath.Join(dir, "ick-transparent.png"), p.render(1024, true))
}

func main() {
	if len(os.Args) < 2 || len(os.Args) > 4 {
		fmt.Fprintln(os.Stderr, "usage: go run main.go <portrait directory> [transparent Cairo render [Studio portrait]]")
		os.Exit(2)
	}
	var live, clean string
	if len(os.Args) >= 3 {
		live = os.Args[2]
	}
	if len(os.Args) == 4 {
		clean = os.Args[3]
	}
	if err := run(os.Args[1], live, clean); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
