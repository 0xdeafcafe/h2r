// Command gen draws a round badge: the small program Make's "From code" runs
// (docs/apps/studio/asset-makers.md). The colours and the shape are made up.
package main

import (
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/png"
	"os"
	"path/filepath"
)

const about = `{"output": "png", "params": [
	{"name": "size", "label": "Size", "type": "int", "min": 16, "max": 256, "default": 128},
	{"name": "ring", "label": "Ring", "type": "float", "min": 0, "max": 0.5, "default": 0.2},
	{"name": "dark", "label": "Dark middle", "type": "bool", "default": false}
]}`

func main() {
	var out, params string
	for i, a := range os.Args {
		switch {
		case a == "--describe":
			fmt.Println(about)
			return
		case a == "--out" && i+1 < len(os.Args):
			out = os.Args[i+1]
		case a == "--params" && i+1 < len(os.Args):
			params = os.Args[i+1]
		}
	}
	p := struct {
		Size int
		Ring float64
		Dark bool
	}{Size: 128, Ring: 0.2}
	b, err := os.ReadFile(params)
	if err == nil {
		err = json.Unmarshal(b, &p)
	}
	if err == nil {
		err = draw(filepath.Join(out, "out.png"), p.Size, p.Ring, p.Dark)
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func draw(file string, size int, ring float64, dark bool) error {
	blue, white := color.NRGBA{30, 110, 200, 255}, color.NRGBA{235, 240, 245, 255}
	if dark {
		blue = color.NRGBA{20, 30, 45, 255}
	}
	m := image.NewNRGBA(image.Rect(0, 0, size, size))
	r := float64(size) / 2
	for y := range size {
		for x := range size {
			dx, dy := (float64(x)+0.5-r)/r, (float64(y)+0.5-r)/r
			switch d := dx*dx + dy*dy; {
			case d > 1:
			case d > (1-ring)*(1-ring):
				m.SetNRGBA(x, y, white)
			default:
				m.SetNRGBA(x, y, blue)
			}
		}
	}
	f, err := os.Create(file)
	if err != nil {
		return err
	}
	if err := png.Encode(f, m); err != nil {
		f.Close()
		return err
	}
	return f.Close()
}
