package main

import (
	"image"
	"image/color"
	"image/draw"
	"image/png"
	"math"
	"os"
)

// The splash at two pixels a point, and where she stands on it.
const (
	splashW, splashH = 1240, 660
	herSide          = 800
	herX, herY       = 456, -68
	herGlow          = 28.0 // the standard deviation of the light round her
)

func read(path string) *image.RGBA {
	f, err := os.Open(path)
	if err != nil {
		panic(err)
	}
	defer f.Close()
	from, err := png.Decode(f)
	if err != nil {
		panic(err)
	}
	out := image.NewRGBA(image.Rect(0, 0, from.Bounds().Dx(), from.Bounds().Dy()))
	draw.Draw(out, out.Bounds(), from, from.Bounds().Min, draw.Src)
	return out
}

// px is a premultiplied colour, 0 to 1.
type px [4]float64

func (a px) over(b px) px {
	for i := range a {
		a[i] += b[i] * (1 - a[3])
	}
	return a
}

func tint(r, g, b, alpha float64) px {
	return px{r / 255 * alpha, g / 255 * alpha, b / 255 * alpha, alpha}
}

// shrink is from as a square of side pixels, each the mean of what it covers.
func shrink(from *image.RGBA, side int) []px {
	const n = 4
	out := make([]px, side*side)
	k := float64(from.Bounds().Dx()) / float64(side)
	at := func(x, y int) color.RGBA {
		m := from.Bounds().Dx() - 1
		return from.RGBAAt(max(0, min(m, x)), max(0, min(m, y)))
	}
	for i := range out {
		for s := range n * n {
			x := (float64(i%side)+(float64(s%n)+.5)/n)*k - .5
			y := (float64(i/side)+(float64(s/n)+.5)/n)*k - .5
			fx, fy := math.Floor(x), math.Floor(y)
			for c := range 4 {
				dx, dy := c&1, c>>1
				w := math.Abs(1-float64(dx)-(x-fx)) * math.Abs(1-float64(dy)-(y-fy)) / (n * n * 255)
				p := at(int(fx)+dx, int(fy)+dy)
				for j, v := range [4]uint8{p.R, p.G, p.B, p.A} {
					out[i][j] += float64(v) * w
				}
			}
		}
	}
	return out
}

// spread blurs a w by h sheet of alphas along dx, dy.
func spread(src []float64, w, h, dx, dy int, sig float64) []float64 {
	n := int(sig * 3)
	out := make([]float64, len(src))
	for y := range h {
		for x := range w {
			a, t := 0.0, 0.0
			for i := -n; i <= n; i++ {
				g := math.Exp(-float64(i*i) / (2 * sig * sig))
				t += g
				if xx, yy := x+i*dx, y+i*dy; xx >= 0 && yy >= 0 && xx < w && yy < h {
					a += src[yy*w+xx] * g
				}
			}
			out[y*w+x] = a / t
		}
	}
	return out
}

// splash puts Cortana and the light round her over the ring, and darkens
// the foot, where Studio writes what it is doing.
func splash(ring, her, out string) {
	ground := read(ring)
	if ground.Bounds().Dx() != splashW || ground.Bounds().Dy() != splashH {
		panic("the ring is not 1240 by 660")
	}
	face := shrink(read(her), herSide)
	alpha := make([]float64, splashW*splashH)
	put := make([]px, splashW*splashH)
	for y := range splashH {
		for x := range splashW {
			hx, hy := x-herX, y-herY
			if hx >= 0 && hy >= 0 && hx < herSide && hy < herSide {
				put[y*splashW+x] = face[hy*herSide+hx]
				alpha[y*splashW+x] = put[y*splashW+x][3]
			}
		}
	}
	alpha = spread(spread(alpha, splashW, splashH, 1, 0, herGlow), splashW, splashH, 0, 1, herGlow)
	img := image.NewRGBA(ground.Bounds())
	for y := range splashH {
		for x := range splashW {
			i := y*splashW + x
			g := ground.RGBAAt(x, y)
			c := tint(float64(g.R), float64(g.G), float64(g.B), 1)
			// A pool of blue behind her.
			d := math.Hypot((float64(x)-881)/359, (float64(y)-330)/330)
			c = tint(47, 127, 208, .4*clamp(1-d)).over(c)
			c = tint(63, 156, 240, .533*alpha[i]).over(c)
			c = put[i].over(c)
			c = tint(11, 16, 23, clamp((float64(y)-(splashH-180))/180)).over(c)
			// A grain finer than a step, so the light has no bands.
			grain := hash(x, y, 5) - .5
			b := func(v float64) uint8 { return uint8(clamp(v+grain/255)*255 + .5) }
			img.SetRGBA(x, y, color.RGBA{b(c[0]), b(c[1]), b(c[2]), 255})
		}
	}
	f, err := os.Create(out)
	if err != nil {
		panic(err)
	}
	defer f.Close()
	if err := png.Encode(f, img); err != nil {
		panic(err)
	}
}
