package main

import (
	"math"
	"testing"
)

func TestRaCoeffsNormalised(t *testing.T) {
	for _, c := range raCoeffs(160, 0, 1280, 1280) {
		sum := 0.0
		for _, w := range c.w {
			sum += w
		}
		if math.Abs(sum-1) > 1e-9 {
			t.Fatalf("weights sum to %v", sum)
		}
	}
}

func TestRaResizeFlatStaysFlat(t *testing.T) {
	src := raster{40, 30, 3, make([]uint8, 40*30*3)}
	for i := range src.pix {
		src.pix[i] = 200
	}
	out := raFit(src, 16, 9)
	if out.w != 16 || out.h != 9 {
		t.Fatalf("size %dx%d", out.w, out.h)
	}
	for _, v := range out.pix {
		if v != 200 {
			t.Fatalf("flat image changed to %d", v)
		}
	}
}

func TestRaComma(t *testing.T) {
	if got := raComma(8000000); got != "8,000,000" {
		t.Fatal(got)
	}
}
