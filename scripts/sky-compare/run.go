package main

import (
	"encoding/json"
	"fmt"
	"image"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
)

// layer is a cloud layer: a `clds` tag's fields by the names
// `sky_clouds::SkyClouds::field` gives them.
type layer map[string]float64

var (
	reField = regexp.MustCompile(`^\s+0x\w+ (f32(?:\[\d\])?) (\w+) .*?default=(\S+)`)
	rePart  = regexp.MustCompile(`painted_clouds\[\d+\]\.shader['"]?: *'?shad:([^'\s]+)`)
	reValue = regexp.MustCompile(`^  (\w+): *([^#]+)`)
)

func (l layer) set(name, value string) error {
	parts := strings.Split(strings.Trim(strings.TrimSpace(value), "[]"), ",")
	suffix := []string{""}
	if len(parts) == 2 {
		suffix = []string{".x", ".y"}
	} else if len(parts) == 3 {
		suffix = []string{".r", ".g", ".b"}
	}
	for i, p := range parts {
		v, err := strconv.ParseFloat(strings.TrimSpace(p), 64)
		if err != nil {
			return fmt.Errorf("%s: %w", name, err)
		}
		l[name+suffix[i]] = v
	}
	return nil
}

// readLayer is the layer a source's text sets over the defaults of the tag's
// definition, and the painted shaders it takes the place of.
func readLayer(repo, source string) (layer, []string, error) {
	defs, err := os.ReadFile(filepath.Join(repo, "crates/formats/tag-defs-data/defs/clds.txt"))
	if err != nil {
		return nil, nil, err
	}
	l := layer{}
	for _, line := range strings.Split(string(defs), "\n") {
		if m := reField.FindStringSubmatch(line); m != nil {
			if err := l.set(m[2], m[3]); err != nil {
				return nil, nil, err
			}
		}
	}
	text, err := os.ReadFile(source)
	if err != nil {
		return nil, nil, err
	}
	var painted []string
	for _, line := range strings.Split(string(text), "\n") {
		if m := rePart.FindStringSubmatch(line); m != nil {
			painted = append(painted, m[1])
		} else if m := reValue.FindStringSubmatch(line); m != nil && m[1] != "flags" {
			if err := l.set(m[1], m[2]); err != nil {
				return nil, nil, err
			}
		}
	}
	return l, painted, nil
}

type view struct {
	name       string
	yaw, pitch float64
}

func (l layer) sun() vec { return way(l["sun_azimuth_deg"], l["sun_elevation_deg"]) }

func way(yaw, pitch float64) vec {
	y, p := yaw*math.Pi/180, pitch*math.Pi/180
	return vec{math.Cos(p) * math.Cos(y), math.Cos(p) * math.Sin(y), math.Sin(p)}
}

func luma(c [4]float64) float64 { return 0.2126*c[0] + 0.7152*c[1] + 0.0722*c[2] }

// golden is direction `i` of `n` spread evenly from the zenith down to `low`.
func golden(i, n int, low float64) vec {
	z := 1 - (1-low)*(float64(i)+0.5)/float64(n)
	r, a := math.Sqrt(math.Max(1-z*z, 0)), float64(i)*2.39996323
	return vec{r * math.Cos(a), r * math.Sin(a), z}
}

// skyNumbers is `clouds_sky.wgsl`'s numbers for the clear sky.
func skyNumbers(c *cube, sun vec) []float64 {
	var up, ring vec
	var upW, ringN, peak float64
	for i := 0; i < 512; i++ {
		d := golden(i, 512, -1)
		p := c.at(d)
		light := vec{p[0] * p[0], p[1] * p[1], p[2] * p[2]}
		if d[2] > 0 {
			up, upW = add(up, scale(light, d[2])), upW+d[2]
		}
		if math.Abs(d[2]) < 0.15 {
			ring, ringN = add(ring, light), ringN+1
		}
		if d[2] > -0.05 {
			peak = math.Max(peak, luma(p))
		}
	}
	up, ring = scale(up, 1/upW), scale(ring, 1/ringN)
	return []float64{up[0], up[1], up[2], peak, ring[0], ring[1], ring[2], 1, sun[0], sun[1], sun[2], peak, 1, 1, 1, peak}
}

type camera struct {
	f, rx, ry vec
	clip      []float64
}

func (v view) camera(w, h float64) camera {
	ty := math.Tan(60 * math.Pi / 360)
	tx := ty * w / h
	f := way(v.yaw, v.pitch)
	y := v.yaw * math.Pi / 180
	right := vec{math.Sin(y), -math.Cos(y), 0}
	up := cross(right, f)
	c := camera{f: f, rx: scale(right, tx), ry: scale(up, ty)}
	rows := [4]vec{scale(right, 1/tx), scale(up, 1/ty), f, f}
	for i := 0; i < 3; i++ {
		for _, r := range rows {
			c.clip = append(c.clip, r[i])
		}
	}
	c.clip = append(c.clip, 0, 0, 0, 0)
	return c
}

func (c camera) ray(x, y, w, h float64) vec {
	return unit(add(c.f, add(scale(c.rx, 2*(x+0.5)/w-1), scale(c.ry, 1-2*(y+0.5)/h))))
}

// block is the march's uniforms (`clouds::Params`) for frame `frame` of
// `seconds`.
func (l layer) block(c camera, w, h, half float64, frame int, seconds float64) []float64 {
	sun, held := l.sun(), 1.0
	if frame == 0 {
		held = 0
	}
	sine := func(name string) float64 { return math.Sin(l[name] * math.Pi / 180) }
	p := []float64{
		0, 0, 0, l["curl"],
		c.f[0], c.f[1], c.f[2], l["stretch"],
		c.rx[0], c.rx[1], c.rx[2], math.Atan2(l["wind.y"], l["wind.x"]),
		c.ry[0], c.ry[1], c.ry[2], l["style"],
		0, 0, w, h,
		math.Ceil(w / half), math.Ceil(h / half), w, h,
		1e6, l["sky_depth"], l["max_distance"], float64(frame),
		l["altitude"], l["altitude"] + l["thickness"], l["coverage"], l["density"],
		1 / l["shape_size"], 1 / l["detail_size"], 1 / l["weather_size"], l["detail"],
		l["offset.x"] + l["wind.x"]*seconds, l["offset.y"] + l["wind.y"]*seconds, 0.18, held,
		sun[0], sun[1], sun[2], sine("horizon_fade_deg"),
		l["sun_tint.r"] * l["sun_strength"], l["sun_tint.g"] * l["sun_strength"], l["sun_tint.b"] * l["sun_strength"], l["cloud_type"],
		l["ambient.r"], l["ambient.g"], l["ambient.b"], l["ambient_bottom"],
		half, 0.01 + 0.04*l["style"], math.Min(l["thickness"]/28, 0.5/l["density"]), l["deck"],
		0, l["side"], 0, l["sun_strength"],
		l["edge"], l["streak"], l["thin"], l["edge_size"],
		l["powder"], l["multi"], l["bounce"], l["silver"],
		l["sky_strength"], l["softness"], l["contrast"], l["paint"],
		l["cirrus"], l["cirrus_altitude"], 1 / l["cirrus_size"], l["cirrus_stretch"],
	}
	for i, tone := range []string{"shadow_tone", "mid_tone", "lit_tone"} {
		p = append(p, l[tone+".r"], l[tone+".g"], l[tone+".b"], float64(1-min(i, 1)))
	}
	p = append(p, c.clip...)
	p = append(p, make([]float64, 8)...)
	return append(p, 1, 1, 1, sun[0], 1, 1, 1, sun[1], 1, 1, 1, 1)
}

const blockFloats = 31 * 4

type object = map[string]any

// shoot draws `l` over the clear sky `clear`, placed and coloured by the
// painting `painted` (512 and 32 texels a face), as the game's passes draw
// it, and gives the picture and its cover at each pixel.
func shoot(o options, dir string, l layer, v view, clear, painted, behind *cube, numbers []float64) (*image.NRGBA, string, error) {
	w, h := float64(o.wide), float64(o.tall)
	const half = 2.0
	hw, hh := math.Ceil(w/half), math.Ceil(h/half)
	qw, qh := math.Ceil(hw/2), math.Ceil(hh/2)
	c := v.camera(w, h)
	at := func(name string) string { return filepath.Join(dir, name) }
	back := make([]byte, 0, o.wide*o.tall*4)
	for y := 0; y < o.tall; y++ {
		for x := 0; x < o.wide; x++ {
			for _, q := range clear.at(c.ray(float64(x), float64(y), w, h)) {
				back = append(back, byte(255*min(q, 1)+0.5))
			}
		}
	}
	if err := os.WriteFile(at("back.raw"), back, 0o644); err != nil {
		return nil, "", err
	}
	src := filepath.Join(o.repo, "crates/engine/native-render/src")
	if o.shaders != "" {
		src = o.shaders
	}
	b := func(n string, i int) []any { return []any{n, i} }
	var passes []object
	once := func(entry, module string, size []int, group ...any) {
		passes = append(passes, object{"label": entry, "module": module, "entry": entry, "once": true, "dispatch": size, "groups": []any{group}})
	}
	once("cs_shape", "make", []int{32, 32, 32}, b("shape:0*", 0))
	once("cs_detail", "make", []int{16, 16, 16}, b("detail:0*", 1))
	once("cs_weather", "make", []int{32, 32, 1}, b("weather*", 2))
	for _, t := range []struct {
		n          string
		size, mips int
	}{{"shape", 128, 8}, {"detail", 64, 7}} {
		for i := 1; i < t.mips; i++ {
			d := (t.size>>i + 3) / 4
			once("cs_down", "make", []int{d, d, d}, b(fmt.Sprintf("%s:%d", t.n, i-1), 3), b(fmt.Sprintf("%s:%d*", t.n, i), 4))
		}
	}
	for _, t := range []struct {
		n          string
		size, mips int
	}{{"cube", 32, 6}, {"painting", 512, 10}} {
		for i := 1; i < t.mips; i++ {
			d := (t.size>>i + 7) / 8
			for f := 0; f < 6; f++ {
				once("cs_halve", "bench", []int{d, d, 1}, b(fmt.Sprintf("%s:%d:%d", t.n, i-1, f), 0), b(fmt.Sprintf("%s:%d:%d*", t.n, i, f), 1))
			}
		}
	}
	passes = append(passes,
		object{"label": "back", "module": "bench", "entry": "fs_back", "scene": true, "targets": []string{"out"}, "depth": "depth", "groups": []any{[]any{b("back", 0)}}})
	inputs := []any{b("params", 0), b("repeat", 1), b("linear", 2), b("shape", 3), b("detail", 4), b("weather", 5), b("depth", 6), b("stats", 7), b("cube", 8), b("painting", 9)}
	draw := func(label, entry string, targets []string, four [4]string, blend string) {
		p := object{"label": label, "module": "clouds", "entry": entry, "targets": targets,
			"groups": []any{inputs, []any{b(four[0], 0), b(four[1], 1), b(four[2], 2), b(four[3], 3)}}}
		if blend != "" {
			p["blend"] = blend
		}
		passes = append(passes, p)
	}
	draw("march", "fs_march", []string{"march", "front"}, [4]string{"out", "hist^", "hist%", "shafts"}, "")
	draw("resolve", "fs_resolve", []string{"hist%"}, [4]string{"march", "hist^", "front", "shafts"}, "")
	draw("composite", "fs_composite", []string{"out"}, [4]string{"hist%", "hist^", "front", "shafts"}, "over")
	const frames = 16
	var list []object
	for i := 0; i < frames; i++ {
		write := object{"params": l.block(c, w, h, half, i, o.seconds+float64(i)/60)}
		f := object{"write": write}
		if i == 0 {
			write["stats"] = numbers
		}
		if i == frames-1 {
			f["save"] = object{"out": at("out.png")}
		}
		list = append(list, f)
	}
	tex := func(f string, size ...float64) object { return object{"size": size, "format": f} }
	stored := func(t object, mips int, file string) object {
		t["storage"], t["mips"] = true, mips
		if file != "" {
			t["cube"], t["file"] = true, at(file)
		}
		return t
	}
	flat := tex("rgba8unorm", w, h)
	flat["file"] = at("back.raw")
	doc := object{
		"textures": object{"back": flat, "out": tex("rgba8unorm", w, h), "depth": tex("depth32float", w, h),
			"march": tex("rgba16float", qw, qh), "front": tex("r32float", qw, qh), "shafts": tex("r16float", qw, qh), "hist0": tex("rgba16float", hw, hh), "hist1": tex("rgba16float", hw, hh),
			"cube": stored(tex("rgba8unorm", 32, 32), 6, "cube.raw"), "painting": stored(tex("rgba8unorm", 512, 512), 10, "painting.raw"),
			"shape": stored(tex("rgba8unorm", 128, 128, 128), 8, ""), "detail": stored(tex("rgba8unorm", 64, 64, 64), 7, ""), "weather": stored(tex("rgba8unorm", 256, 256), 1, "")},
		"buffers": object{"params": object{"bytes": blockFloats * 4}, "stats": object{"bytes": 64}},
		"modules": object{"make": []string{filepath.Join(src, "clouds_noise.wgsl"), filepath.Join(src, "clouds_make.wgsl")}, "clouds": []string{filepath.Join(src, "clouds_noise.wgsl"), filepath.Join(src, "clouds.wgsl")},
			"bench": []string{filepath.Join(o.repo, "scripts/sky-compare/bench.wgsl")}},
		"passes": passes, "frames": list,
	}
	if err := painted.file(at("painting.raw")); err != nil {
		return nil, "", err
	}
	if err := behind.file(at("cube.raw")); err != nil {
		return nil, "", err
	}
	text, err := json.Marshal(doc)
	if err != nil {
		return nil, "", err
	}
	if err := os.WriteFile(at("run.json"), text, 0o644); err != nil {
		return nil, "", err
	}
	said, err := exec.Command(o.viewer, at("run.json")).CombinedOutput()
	if err != nil {
		return nil, "", fmt.Errorf("%s: %v: %s", o.viewer, err, said)
	}
	out, err := readPNG(at("out.png"))
	if err != nil {
		return nil, "", err
	}
	march := ""
	for _, line := range strings.Split(string(said), "\n") {
		if f := strings.Fields(line); len(f) > 2 && f[0] == "march" {
			march = f[1]
		}
	}
	return out, march, nil
}
