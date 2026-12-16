package main

import (
	"image"
	"image/color"
	"testing"
)

func TestTerrainSampleFootprint(t *testing.T) {
	src := image.NewNRGBA(image.Rect(0, 0, 8, 8))
	for j := range 8 {
		for i := range 8 {
			src.SetNRGBA(i, j, color.NRGBA{uint8(255 * ((i + j) % 2)), 44, 118, 255})
		}
	}
	out := (tile{src}).mip(2)
	if out.Rect.Dx() != 2 || out.Rect.Dy() != 2 {
		t.Fatal(out.Rect)
	}
	for _, x := range []float64{-.1, .1, .51, 1.1} {
		if got := out.sample(x, 0); got != (rgb{128, 44, 118}) {
			t.Fatal("unstable ground sample", got)
		}
	}
}
func TestExposureDirection(t *testing.T) {
	g := make(field, cells*cells)
	i, j := cells/2, cells/2
	lit := g.exposure(i, j)
	g.at(i-9, j+10).z = 8
	if lit <= 0 || g.exposure(i, j) != lit {
		t.Fatal("ridge behind the sun affected exposure")
	}
	g.at(i+9, j-10).z = 8
	if g.exposure(i, j) != 0 {
		t.Fatal("sun penetrated the ridge")
	}
}
