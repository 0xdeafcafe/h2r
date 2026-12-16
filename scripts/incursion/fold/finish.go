package main

import (
	"image"
	"math"
	"path/filepath"
)

// A 640 m landscape page has a 31 cm footprint per sample. Downfilter the
// source first so single bright blades and pebbles don't become boulders.
func (t tile) mip(width int) tile {
	for t.Rect.Dx() > width && t.Rect.Dy() > 1 {
		dst := image.NewNRGBA(image.Rect(0, 0, t.Rect.Dx()/2, t.Rect.Dy()/2))
		for j := range dst.Rect.Dy() {
			for i := range dst.Rect.Dx() {
				src, k := t.PixOffset(i*2, j*2), dst.PixOffset(i, j)
				for c := range 4 {
					a, b := src+c, src+c+t.Stride
					dst.Pix[k+c] = byte((int(t.Pix[a]) + int(t.Pix[a+4]) + int(t.Pix[b]) + int(t.Pix[b+4]) + 2) / 4)
				}
			}
		}
		t = tile{dst}
	}
	return t
}

// Estimate sun exposure on the settled ground, for the change from shaded
// moss to dry grass. The Delta sky's sun points to +X, -Y at 35 degrees.
// Sample the terrain horizon at progressively larger intervals. The engine
// still owns direct lighting, normal maps and moving shadows.
func (g field) exposure(i, j int) float64 {
	z := float64(g.at(i, j).z)
	if z < -400 {
		return 0
	}
	h := func(x, y int) float64 { return float64(g.at(x, y).z) }
	dx := (h(i+4, j) - h(i-4, j)) / (8 * pitch)
	dy := (h(i, j+4) - h(i, j-4)) / (8 * pitch)
	ndl := (.574 - .527*dx + .628*dy) / math.Sqrt(1+dx*dx+dy*dy)
	horizon := 0.
	for _, r := range [...]int{9, 14, 21, 31, 44, 61, 83, 111, 148, 191, 244, 308, 385, 477, 587} {
		x, y := i+int(.643*float64(r)), j-int(.766*float64(r))
		if x >= cells || y < 0 {
			break
		}
		horizon = max(horizon, (h(x, y)-z)/(pitch*float64(r)))
	}
	return ramp(-.24, .92, ndl) * ramp(.93, .49, horizon)
}

// Use the original tower's worn metal, block grain and sandstone detail.
// Leave broad faces quiet, keep runoff on the panel variant and darken the
// patterned trim. Subdue the alpha highlight mask on this exposed metal.
func finishTower(root, out string) {
	stone := loadTile(root, "stone_walls2")
	grit := loadTile(root, "stone_walls4")
	for _, name := range []string{"plain", "dirty", "trim"} {
		src := loadTile(root, name)
		low := src.mip(16)
		img := image.NewNRGBA(src.Bounds())
		for j := range img.Rect.Dy() {
			for i := range img.Rect.Dx() {
				u, v := float64(i)/float64(img.Rect.Dx()), float64(j)/float64(img.Rect.Dy())
				c := src.sample(u, v)
				switch name {
				case "trim":
					c = rgb{c.r * .63, c.g * .64, c.b * .68}
				default:
					grain := stone.sample(u, v)
					sand := grit.sample(2*u, 2*v)
					wear := .22
					if name == "dirty" {
						wear = .39
					}
					c = low.sample(u, v).lerp(c, wear).lerp(grain, .12).lerp(sand, .11)
					c = rgb{c.r * 1.03, c.g * .966, c.b * .80}
					if name == "dirty" {
						c = c.gain(.80)
					}
				}
				k := img.PixOffset(i, j)
				img.Pix[k], img.Pix[k+1], img.Pix[k+2], img.Pix[k+3] = byte(min(255, c.r)), byte(min(255, c.g)), byte(min(255, c.b)), 28+src.Pix[k+3]/6
			}
		}
		writeTile(filepath.Join(out, "tower-"+name+".png"), img)
	}
}
