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
	word *image.NRGBA
	ink  image.Rectangle
	live *image.NRGBA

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

// Average only covered pixels so the cream doesn't bleed into the edges.
func (p *portrait) projectLive() {
	p.area = make([]light, (grid+1)*(grid+1))
	for y := 0; y < grid; y++ {
		var row light
		for x := 0; x < grid; x++ {
			s := p.live.NRGBAAt(x*2048/grid, y*2048/grid)
			a := float64(s.A) / 255
			c := rgb{float64(s.R), float64(s.G), float64(s.B)}
			row = row.add(light{c.mul(a), a})
			i := (y+1)*(grid+1) + x + 1
			p.area[i] = p.area[i-grid-1].add(row)
		}
	}
}

// Frame the isolated game pass with a rounded bust crop. The crown extends
// above the plate. Keep it opaque at the crossing for a continuous silhouette.
func (p *portrait) cairo(x, y float64, small bool) (rgb, float64) {
	scale, top := .49, 42.
	if small {
		scale, top = .79, 74
	}
	sx := int(((x-512)/scale + 921) * grid / 2048)
	sy := int(((y-top)/scale + 309) * grid / 2048)
	fine := p.mean(sx, sy, 1)
	soft := p.mean(sx, sy, 12)
	a := clamp((soft.a - .38) * 10)
	if a == 0 {
		return rgb{}, 0
	}
	// Lift the face's midtones and keep the luminous glyphs below clipping.
	c := soft.c
	if fine.a > 0 {
		c = mix(soft.c, fine.c, .61)
	}
	l := clamp((c.r*.55 + c.g*.45 - 17) / 74)
	tint := mix(rgb{13, 16, 54}, rgb{141, 214, 255}, l)
	c = mix(tint, c, .28).add(rgb{12, 19, 45}.mul(clamp((c.b - 130) / 90)))
	a *= .93
	if !small {
		a *= 1 + .075*clamp((180-y)/80)
		a *= clamp((724 - y - .00059*(x-512)*(x-512)) / 2)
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
	if small && plate > 0 {
		return rgb{}, 0
	}
	a := 1.
	if transparent || plate > 0 {
		a = 0
	}
	bg, ink := rgb{25, 26, 29}, rgb{236, 236, 236}
	if p.live != nil {
		bg, ink = rgb{249, 242, 224}, rgb{24, 29, 60}
		c, alpha := p.cairo(x, y, small)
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
	if !small && y > 750 && y < 890 && x > 380 && x < 640 {
		k := float64(p.ink.Dx()) / 212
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

func run(dir, live string) error {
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
		p.projectLive()
	} else if err = p.studio(dir); err != nil {
		return err
	}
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
	if len(os.Args) < 2 || len(os.Args) > 3 {
		fmt.Fprintln(os.Stderr, "usage: go run main.go <portrait directory> [transparent Cairo render]")
		os.Exit(2)
	}
	var live string
	if len(os.Args) == 3 {
		live = os.Args[2]
	}
	if err := run(os.Args[1], live); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
