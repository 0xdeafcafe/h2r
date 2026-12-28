package main

import (
	"image"
	"image/draw"
	"image/jpeg"
	"image/png"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

// A shrinker writes the light copies, half the size as JPEG, beside the
// pictures while the run goes on.
type shrinker struct {
	out  string
	jobs chan [2]string
	all  sync.WaitGroup
	have map[string]string
}

func newShrinker(out string) *shrinker {
	s := &shrinker{out: out, jobs: make(chan [2]string, 4096), have: map[string]string{}}
	for range 2 {
		s.all.Add(1)
		go func() {
			defer s.all.Done()
			for j := range s.jobs {
				if err := shrink(j[0], j[1]); err != nil {
					os.Stderr.WriteString("light copy of " + j[0] + ": " + err.Error() + "\n")
				}
			}
		}()
	}
	return s
}

func (s *shrinker) wait() {
	close(s.jobs)
	s.all.Wait()
}

func (s *shrinker) add(file string) string {
	to := strings.TrimSuffix(file, ".png") + ".jpg"
	s.jobs <- [2]string{file, to}
	rel, _ := filepath.Rel(s.out, to)
	return filepath.ToSlash(rel)
}

// drawing puts a light copy of a drawing in OUT once, and names it.
func (s *shrinker) drawing(dir, name string) string {
	if at, ok := s.have[name]; ok {
		return at
	}
	from, at := filepath.Join(dir, name+".png"), ""
	if isFile(from) {
		at = "drawings/" + name + ".jpg"
		os.MkdirAll(filepath.Join(s.out, "drawings"), 0o755)
		if to := filepath.Join(s.out, at); !isFile(to) {
			s.jobs <- [2]string{from, to}
		}
	}
	s.have[name] = at
	return at
}

func shrink(from, to string) error {
	f, err := os.Open(from)
	if err != nil {
		return err
	}
	defer f.Close()
	src, err := png.Decode(f)
	if err != nil {
		return err
	}
	full := image.NewRGBA(image.Rect(0, 0, src.Bounds().Dx(), src.Bounds().Dy()))
	draw.Draw(full, full.Bounds(), src, src.Bounds().Min, draw.Src)
	small := full
	if full.Rect.Dx() > 1600 {
		small = half(full)
	}
	out, err := os.Create(to)
	if err != nil {
		return err
	}
	defer out.Close()
	return jpeg.Encode(out, small, &jpeg.Options{Quality: 82})
}

func half(src *image.RGBA) *image.RGBA {
	w, h := src.Rect.Dx()/2, src.Rect.Dy()/2
	dst := image.NewRGBA(image.Rect(0, 0, w, h))
	for y := range h {
		a, b := src.Pix[2*y*src.Stride:], src.Pix[(2*y+1)*src.Stride:]
		d := dst.Pix[y*dst.Stride:]
		for x := range w * 4 {
			i := x/4*8 + x%4
			d[x] = uint8((int(a[i]) + int(a[i+4]) + int(b[i]) + int(b[i+4]) + 2) / 4)
		}
	}
	return dst
}
