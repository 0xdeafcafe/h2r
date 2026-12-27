// sky-compare draws each stock sky twice from the same places, as the game
// painted it and with clouds with depth in the painting's place, puts the two
// side by side and scores how alike they are
// (docs/engine/native-render/post/clouds.md, "Against the original").
//
//	go run . -disc ISO [-addons ISO] [-out DIR] [-map NAME] ...
//
// It reads the maps from the disc, the layers from content/sky and the WGSL
// from the tree, and draws on `air-view`. The game does not run. The pictures
// are the disc's: they stay on this machine.
package main

import (
	"flag"
	"fmt"
	"image"
	"image/draw"
	"image/jpeg"
	"math"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"time"
)

type options struct {
	repo, disc, addons, h2, viewer, out, shaders, set, view string
	wide, tall                                              int
	seconds                                                 float64
}

func main() {
	home, _ := os.UserHomeDir()
	var o options
	flag.StringVar(&o.repo, "repo", "../..", "the tree the layers and the shaders are read from")
	flag.StringVar(&o.disc, "disc", os.Getenv("H2_DISC"), "the disc image")
	flag.StringVar(&o.addons, "addons", os.Getenv("H2_ADDONS_DISC"), "a map pack's disc image, for its maps too")
	flag.StringVar(&o.h2, "h2", filepath.Join(home, ".cargo/bin/h2"), "the disc reader")
	flag.StringVar(&o.viewer, "viewer", "", "air-view (default: the tree's target/debug/air-view)")
	flag.StringVar(&o.shaders, "shaders", "", "a folder of the clouds' WGSL (default: the tree's)")
	flag.StringVar(&o.out, "out", filepath.Join(os.TempDir(), "sky-compare"), "where the pictures go")
	flag.IntVar(&o.wide, "wide", 960, "a picture's width")
	flag.IntVar(&o.tall, "tall", 540, "a picture's height")
	flag.Float64Var(&o.seconds, "seconds", 0, "how long the clouds have drifted")
	flag.StringVar(&o.set, "set", "", "fields to try over the layer: name=value,...")
	flag.StringVar(&o.view, "view", "", "one view, by its name")
	only := flag.String("map", "", "one map, by its file's stem")
	flag.Parse()
	if o.viewer == "" {
		o.viewer = filepath.Join(o.repo, "target/debug/air-view")
	}
	if err := run(o, *only); err != nil {
		fmt.Fprintln(os.Stderr, "sky-compare:", err)
		os.Exit(1)
	}
}

var (
	reItem   = regexp.MustCompile(`(?s)\[\[item\]\](.*?)(?:\n\s*\n|\z)`)
	reSource = regexp.MustCompile(`source = "(tags/\w+\.clds\.yaml)"`)
	reMaps   = regexp.MustCompile(`maps = \[([^\]]*)\]`)
)

// layers is the `clds` source of each map of the sky package.
func layers(repo string) (map[string]string, error) {
	text, err := os.ReadFile(filepath.Join(repo, "content/sky/package.toml"))
	if err != nil {
		return nil, err
	}
	out := map[string]string{}
	for _, item := range reItem.FindAllStringSubmatch(string(text), -1) {
		source, maps := reSource.FindStringSubmatch(item[1]), reMaps.FindStringSubmatch(item[1])
		if source == nil || maps == nil {
			continue
		}
		for _, name := range strings.Split(maps[1], ",") {
			out[strings.Trim(name, ` "`)] = filepath.Join(repo, "content/sky", source[1])
		}
	}
	return out, nil
}

func run(o options, only string) error {
	sources, err := layers(o.repo)
	if err != nil {
		return err
	}
	d, err := openDisc(o.disc)
	if err != nil {
		return err
	}
	discs := []*disc{d}
	if o.addons != "" {
		more, err := openDisc(o.addons)
		if err != nil {
			return err
		}
		more.game = d
		discs = append(discs, more)
	}
	on := map[string]*disc{}
	var names []string
	for name := range sources {
		for _, one := range discs {
			if one.find(name) != "" && on[name] == nil && (only == "" || only == name) {
				names, on[name] = append(names, name), one
			}
		}
	}
	if len(names) == 0 {
		return fmt.Errorf("no map to draw")
	}
	sort.Strings(names)
	var all []score
	for _, name := range names {
		began := time.Now()
		got, err := compare(o, on[name], name, sources[name])
		if err != nil {
			return fmt.Errorf("%s: %w", name, err)
		}
		all = append(all, got...)
		fmt.Printf("%s: %d views in %.0f s\n", name, len(got), time.Since(began).Seconds())
	}
	table(all)
	return nil
}

// compare draws every sky of the map that has a painted cloud its layer takes
// the place of.
func compare(o options, d *disc, name, source string) ([]score, error) {
	l, painted, err := readLayer(o.repo, source)
	if err != nil {
		return nil, err
	}
	for _, one := range strings.Split(o.set, ",") {
		if field, value, ok := strings.Cut(one, "="); ok {
			if err := l.set(field, value); err != nil {
				return nil, err
			}
		}
	}
	m, err := d.open(name)
	if err != nil {
		return nil, err
	}
	dir := filepath.Join(o.out, "work")
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	h := h2{o.h2, d.path, o.out, name}
	if d.game != nil {
		h.disc = d.game.path
		if h.name, err = d.lay(name, filepath.Join(o.out, "maps")); err != nil {
			return nil, err
		}
	}
	models, err := h.named("mode")
	if err != nil {
		return nil, err
	}
	shaders, err := h.named("shad")
	if err != nil {
		return nil, err
	}
	var out []score
	var datums []uint32
	for datum, tag := range models {
		if strings.Contains(tag, `\skies\`) {
			datums = append(datums, datum)
		}
	}
	sort.Slice(datums, func(i, j int) bool { return datums[i] < datums[j] })
	for _, datum := range datums {
		parts, err := m.skyModel(datum)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", models[datum], err)
		}
		taken := func(p part) bool {
			for _, name := range painted {
				if name == shaders[p.shader] {
					return true
				}
			}
			return false
		}
		has := false
		for _, p := range parts {
			has = has || taken(p)
		}
		if !has {
			continue
		}
		whole, clear, clouds := newCube(512), newCube(512), newCube(512)
		for _, p := range parts {
			s, err := h.shader(shaders[p.shader])
			if err != nil {
				return nil, err
			}
			whole.draw(p.tris, s)
			if taken(p) {
				clouds.draw(p.tris, s)
				wind := drift(p.tris, s, m.periods(p.shader), l["altitude"])
				fmt.Printf("%s: %s drifts by [%.1f, %.1f] at the layer's height, the layer by [%.1f, %.1f]\n", name, shaders[p.shader], wind[0], wind[1], l["wind.x"], l["wind.y"])
				continue
			}
			clear.draw(p.tris, s)
			// What is painted over the clouds hides them there too.
			clouds.hide(p.tris, s)
		}
		// The march reads what the painted sky has that the clear one, seen
		// through the clouds, has not (`clouds_paint.wgsl`).
		for f := range clouds.pix {
			for i := range clouds.pix[f] {
				p := &clouds.pix[f][i]
				for k := 0; k < 3; k++ {
					p[k] = math.Max(whole.pix[f][i][k]-clear.pix[f][i][k]*(1-p[3]), 0)
				}
			}
		}
		sun := l["sun_azimuth_deg"]
		sky := models[datum][strings.LastIndex(models[datum], `\`)+1:]
		behind := clear.small(32)
		numbers := skyNumbers(behind, l.sun())
		var rows []pair
		for _, v := range []view{{"up", sun, 75}, {"to the sun", sun, 22}, {"from the sun", sun + 180, 22}, {"horizon", sun + 90, 10}} {
			if o.view != "" && o.view != v.name {
				continue
			}
			picture, march, err := shoot(o, dir, l, v, clear, clouds, behind, numbers)
			if err != nil {
				return nil, err
			}
			size, open := picture.Bounds(), make([]bool, o.wide*o.tall)
			was, bare := image.NewNRGBA(size), image.NewNRGBA(size)
			c := v.camera(float64(o.wide), float64(o.tall))
			for i := range open {
				ray := c.ray(float64(i%o.wide), float64(i/o.wide), float64(o.wide), float64(o.tall))
				open[i] = ray[2] >= 0.03
				for _, one := range []struct {
					to   *image.NRGBA
					from *cube
				}{{was, whole}, {bare, clear}} {
					q := one.from.at(ray)
					for k := 0; k < 3; k++ {
						one.to.Pix[i*4+k] = byte(255*q[k] + 0.5)
					}
					one.to.Pix[i*4+3] = 255
				}
			}
			s := judge(o, bare, was, picture, open)
			s.name, s.view, s.march = name+" "+sky, v.name, march
			out, rows = append(out, s), append(rows, pair{was, picture})
		}
		if err := sheet(filepath.Join(o.out, name+"."+sky+".jpg"), rows); err != nil {
			return nil, err
		}
	}
	return out, nil
}

type pair struct{ painted, depth image.Image }

// sheet puts the views under each other, the painted sky on the left.
func sheet(path string, rows []pair) error {
	const gap = 6
	w, h := rows[0].painted.Bounds().Dx(), rows[0].painted.Bounds().Dy()
	im := image.NewNRGBA(image.Rect(0, 0, 2*w+gap, len(rows)*(h+gap)))
	for i, r := range rows {
		draw.Draw(im, image.Rect(0, i*(h+gap), w, i*(h+gap)+h), r.painted, image.Point{}, draw.Src)
		draw.Draw(im, image.Rect(w+gap, i*(h+gap), 2*w+gap, i*(h+gap)+h), r.depth, image.Point{}, draw.Src)
	}
	f, err := os.Create(path)
	if err != nil {
		return err
	}
	defer f.Close()
	return jpeg.Encode(f, im, &jpeg.Options{Quality: 92})
}

// score is how far a view with depth is from the painted one. 0 is alike but
// for contrast and softness, whose 1 is alike.
type score struct {
	name, view, march string
	cover             float64 // the share of a region that is cloud: the worst region's difference
	mean              float64 // the same over the view
	colour            float64 // the worst region's mean colour, the largest channel's difference, of 255
	contrast          float64 // the spread of the light over the painted one's
	soft              float64 // how wide a cloud's edge is over the painted one's
}

const across, down = 6, 4

// judge scores the view `is` against the painted `was`. What is cloud in each
// is what differs from `clear`, the sky with no cloud: the eye has no more to
// go by. `sky` is false below the horizon.
func judge(o options, clear, was, is *image.NRGBA, sky []bool) score {
	var s score
	veils := [2][]float64{veil(clear, was, sky), veil(clear, is, sky)}
	usual, n := 0.0, 0.0
	for _, v := range veils[0] {
		if v > 0.02 {
			usual, n = usual+v, n+1
		}
	}
	usual /= math.Max(n, 1)
	var both [2]float64
	seen := 0.0
	for r := 0; r < across*down; r++ {
		var share [2]float64
		var colour [2]vec
		n := 0.0
		for y := r / across * o.tall / down; y < (r/across+1)*o.tall/down; y++ {
			for x := r % across * o.wide / across; x < (r%across+1)*o.wide/across; x++ {
				i := y*o.wide + x
				if !sky[i] {
					continue
				}
				n++
				for k, p := range []*image.NRGBA{was, is} {
					if veils[k][i] > 0.4*usual {
						share[k]++
					}
					colour[k] = add(colour[k], vec{float64(p.Pix[i*4]), float64(p.Pix[i*4+1]), float64(p.Pix[i*4+2])})
				}
			}
		}
		if n < float64(o.wide*o.tall/across/down)/4 {
			continue
		}
		s.cover = math.Max(s.cover, math.Abs(share[0]-share[1])/n)
		for k := 0; k < 3; k++ {
			s.colour = math.Max(s.colour, math.Abs(colour[0][k]-colour[1][k])/n)
		}
		both[0], both[1], seen = both[0]+share[0], both[1]+share[1], seen+n
	}
	s.mean = math.Abs(both[0]-both[1]) / math.Max(seen, 1)
	s.contrast = spread(o, is, veils[1]) / math.Max(spread(o, was, veils[0]), 1e-3)
	s.soft = width(o, veils[1], usual) / math.Max(width(o, veils[0], usual), 1e-3)
	return s
}

// veil is how much each pixel of `p` differs from the clear sky's, its largest
// channel, 0 to 1; -1 below the horizon.
func veil(clear, p *image.NRGBA, sky []bool) []float64 {
	out := make([]float64, len(sky))
	for i := range out {
		if !sky[i] {
			out[i] = -1
			continue
		}
		for k := 0; k < 3; k++ {
			out[i] = math.Max(out[i], math.Abs(float64(p.Pix[i*4+k])-float64(clear.Pix[i*4+k]))/255)
		}
	}
	return out
}

// spread is how the light varies within a region, the mean of the regions'.
func spread(o options, p *image.NRGBA, cover []float64) float64 {
	total, regions := 0.0, 0.0
	for r := 0; r < across*down; r++ {
		var sum, square, n float64
		for y := r / across * o.tall / down; y < (r/across+1)*o.tall/down; y++ {
			for x := r % across * o.wide / across; x < (r%across+1)*o.wide/across; x++ {
				i := y*o.wide + x
				if cover[i] < 0.02 {
					continue
				}
				l := 0.2126*float64(p.Pix[i*4]) + 0.7152*float64(p.Pix[i*4+1]) + 0.0722*float64(p.Pix[i*4+2])
				sum, square, n = sum+l, square+l*l, n+1
			}
		}
		if n > 500 {
			total, regions = total+math.Sqrt(math.Max(square/n-sum*sum/n/n, 0)), regions+1
		}
	}
	return total / math.Max(regions, 1)
}

// width is how many pixels a cloud's edge takes, from clear to a usual cloud.
func width(o options, cover []float64, usual float64) float64 {
	sum, n := 0.0, 0.0
	for y := 2; y < o.tall-2; y++ {
		for x := 2; x < o.wide-2; x++ {
			i := y*o.wide + x
			c := cover[i] / usual
			if c < 0.2 || c > 0.8 || cover[i-2] < 0 || cover[i+2] < 0 || cover[i-2*o.wide] < 0 || cover[i+2*o.wide] < 0 {
				continue
			}
			sum += math.Hypot(cover[i+2]-cover[i-2], cover[i+2*o.wide]-cover[i-2*o.wide]) / 4 / usual
			n++
		}
	}
	if sum == 0 {
		return 0
	}
	return n / sum
}

// table prints the views, the least alike first.
func table(all []score) {
	bad := func(s score) float64 {
		return s.cover/0.25 + s.colour/20 + math.Abs(math.Log(math.Max(s.contrast, 0.05)))
	}
	sort.SliceStable(all, func(i, j int) bool { return bad(all[i]) > bad(all[j]) })
	fmt.Printf("\n%-34s %-13s %7s %7s %7s %9s %7s %8s\n", "sky", "view", "cover", "worst", "colour", "contrast", "edges", "march ms")
	for _, s := range all {
		fmt.Printf("%-34s %-13s %6.0f%% %6.0f%% %7.0f %8.2fx %6.2fx %8s\n", s.name, s.view, 100*s.mean, 100*s.cover, s.colour, s.contrast, s.soft, s.march)
	}
}
