package main

import (
	"fmt"
	"image"
	"image/draw"
	"image/png"
	"math"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
)

// h2 is the disc reader: a map's tags, a shader's stages and a bitmap's
// pictures, as the game reads them. What it says is kept under `dir`.
type h2 struct {
	bin, disc, dir, name string
}

func (h h2) ask(args ...string) (string, error) {
	out, err := exec.Command(h.bin, append(args, "--disc", h.disc)...).CombinedOutput()
	if err != nil {
		return "", fmt.Errorf("h2 %s: %v: %s", strings.Join(args, " "), err, out)
	}
	return string(out), nil
}

// named is the tags of `group` by their datums.
func (h h2) named(group string) (map[uint32]string, error) {
	text, err := h.ask("tags", h.name, group)
	if err != nil {
		return nil, err
	}
	out := map[uint32]string{}
	for _, line := range strings.Split(text, "\n") {
		if f := strings.Fields(line); len(f) >= 5 && strings.HasPrefix(f[0], "0x") {
			if n, err := strconv.ParseUint(f[0], 0, 32); err == nil {
				out[uint32(n)] = f[len(f)-1]
			}
		}
	}
	return out, nil
}

func (h h2) picture(tag string) (*image.NRGBA, error) {
	dir := filepath.Join(h.dir, "pictures", strings.ReplaceAll(tag, `\`, "_"))
	got, _ := filepath.Glob(filepath.Join(dir, "*.png"))
	if len(got) == 0 {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return nil, err
		}
		if _, err := h.ask("bitmap", h.name, tag, "--out", dir); err != nil {
			return nil, err
		}
		got, _ = filepath.Glob(filepath.Join(dir, "*.png"))
	}
	if len(got) == 0 {
		return nil, fmt.Errorf("no picture of %s", tag)
	}
	return readPNG(got[0])
}

func readPNG(path string) (*image.NRGBA, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	p, err := png.Decode(f)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	if n, ok := p.(*image.NRGBA); ok {
		return n, nil
	}
	n := image.NewNRGBA(p.Bounds())
	draw.Draw(n, n.Bounds(), p, p.Bounds().Min, draw.Src)
	return n, nil
}

// stage is one texture of a sky shader's pass: its picture, how its
// coordinates come from the part's, and whether they repeat.
type stage struct {
	from   *image.NRGBA
	tag    string
	x, y   [4]float64
	repeat bool
}

func (s stage) at(u, v float64) [4]float64 {
	if s.from == nil {
		return [4]float64{1, 1, 1, 1}
	}
	tu, tv := u*s.x[0]+v*s.x[1]+s.x[3], u*s.y[0]+v*s.y[1]+s.y[3]
	b := s.from.Bounds()
	w, h := b.Dx(), b.Dy()
	fx, fy := tu*float64(w)-0.5, tv*float64(h)-0.5
	x0, y0 := math.Floor(fx), math.Floor(fy)
	wx, wy := fx-x0, fy-y0
	wrap := func(i, n int) int {
		if s.repeat {
			return ((i % n) + n) % n
		}
		return min(max(i, 0), n-1)
	}
	var out [4]float64
	for i := 0; i < 4; i++ {
		x, y := wrap(int(x0)+i&1, w), wrap(int(y0)+i>>1, h)
		k := (1 - wx + float64(i&1)*(2*wx-1)) * (1 - wy + float64(i>>1)*(2*wy-1))
		p := s.from.Pix[y*s.from.Stride+x*4:]
		for c := range out {
			out[c] += k * float64(p[c]) / 255
		}
	}
	return out
}

// paint is a sky shader as the bench draws it: what it adds to the sky and
// how much of the sky behind it hides.
type paint struct {
	name   string
	clouds bool // a cloud template: a mask times a tile
	stages [4]stage
	adds   bool
}

var (
	reTemplate = regexp.MustCompile(`template\s+\S*\\(\S+)`)
	reStage    = regexp.MustCompile(`stage (\d): (\S+)`)
	reSampler  = regexp.MustCompile(`sampler (\d): address (\d)`)
	reConstant = regexp.MustCompile(`c\[(2[0-5])\] = \[([^\]]+)\]`)
	reBlend    = regexp.MustCompile(`DESTBLEND=(0x\w+)`)
)

func (h h2) shader(name string) (paint, error) {
	p := paint{name: name}
	text, err := h.ask("shader", h.name, name)
	if err != nil {
		return p, err
	}
	if m := reTemplate.FindStringSubmatch(text); m != nil {
		p.clouds = strings.Contains(m[1], "clouds") || strings.Contains(m[1], "plus_two")
	}
	if m := reBlend.FindStringSubmatch(text); m != nil {
		p.adds = m[1] == "0x1"
	}
	for i := range p.stages {
		p.stages[i].x, p.stages[i].y = [4]float64{1}, [4]float64{0, 1}
	}
	for _, m := range reSampler.FindAllStringSubmatch(text, -1) {
		if i, _ := strconv.Atoi(m[1]); i < 4 {
			p.stages[i].repeat = m[2] == "1"
		}
	}
	for _, m := range reConstant.FindAllStringSubmatch(text, -1) {
		n, _ := strconv.Atoi(m[1])
		var row [4]float64
		for i, s := range strings.Split(m[2], ",") {
			row[i], _ = strconv.ParseFloat(strings.TrimSpace(s), 64)
		}
		if s := &p.stages[(n-20)/2+1]; n%2 == 0 {
			s.x = row
		} else {
			s.y = row
		}
	}
	for _, m := range reStage.FindAllStringSubmatch(text, -1) {
		i, _ := strconv.Atoi(m[1])
		if i > 3 || !strings.Contains(m[2], `\`) || strings.Contains(m[2], "cube_map") {
			continue
		}
		p.stages[i].tag = m[2]
		if p.stages[i].from, err = h.picture(m[2]); err != nil {
			return p, err
		}
	}
	return p, nil
}

// at is the paint at the part's coordinates: its light and its cover.
func (p paint) at(u, v float64) [4]float64 {
	if p.clouds {
		a, b := p.stages[1].at(u, v), p.stages[2].at(u, v)
		cover := a[3] * b[3]
		k := cover
		if p.adds {
			k, cover = 1, 0
		}
		return [4]float64{a[0] * b[0] * k, a[1] * b[1] * k, a[2] * b[2] * k, cover}
	}
	s := p.stages[3]
	if s.from == nil {
		s = p.stages[1]
	}
	a := s.at(u, v)
	cover := a[3]
	if p.adds {
		cover = 0
	}
	return [4]float64{a[0] * a[3], a[1] * a[3], a[2] * a[3], cover}
}

// cube is a picture of every direction, its faces as the game draws them
// (`frame_graph::probe::face_camera`: world z turned). Display values.
type cube struct {
	n   int
	pix [6][][4]float64
}

func newCube(n int) *cube {
	c := &cube{n: n}
	for f := range c.pix {
		c.pix[f] = make([][4]float64, n*n)
	}
	return c
}

// onFace is where world direction `d` falls on face `f`: the face's plane
// coordinates times the depth, and the depth.
func onFace(f int, d vec) vec {
	x, y, z := d[0], d[1], -d[2]
	switch f {
	case 0:
		return vec{-z, -y, x}
	case 1:
		return vec{z, -y, -x}
	case 2:
		return vec{x, z, y}
	case 3:
		return vec{x, -z, -y}
	case 4:
		return vec{x, -y, z}
	}
	return vec{-x, -y, -z}
}

// draw lays `tris` painted by `p` over the cube, seen from its middle.
func (c *cube) draw(tris [][3]vertex, p paint) {
	seen := make([]bool, 6*c.n*c.n)
	for _, t := range tris {
		for f := 0; f < 6; f++ {
			a, b, d := onFace(f, t[0].at), onFace(f, t[1].at), onFace(f, t[2].at)
			if a[2] <= 0 && b[2] <= 0 && d[2] <= 0 {
				continue
			}
			// A point of the face is ka + mb + nd; the three are the rows of
			// the inverse of the corners' matrix.
			ra, rb, rd := cross(b, d), cross(d, a), cross(a, b)
			det := dot(a, ra)
			if math.Abs(det) < 1e-12 {
				continue
			}
			low, high := [2]float64{-1, -1}, [2]float64{1, 1}
			if a[2] > 0 && b[2] > 0 && d[2] > 0 {
				for i := 0; i < 2; i++ {
					u, v, w := a[i]/a[2], b[i]/b[2], d[i]/d[2]
					low[i] = math.Max(-1, math.Min(u, math.Min(v, w)))
					high[i] = math.Min(1, math.Max(u, math.Max(v, w)))
				}
			}
			n := float64(c.n)
			for y := int((low[1] + 1) / 2 * n); y < c.n && float64(y) < (high[1]+1)/2*n; y++ {
				for x := int((low[0] + 1) / 2 * n); x < c.n && float64(x) < (high[0]+1)/2*n; x++ {
					at := vec{2*(float64(x)+0.5)/n - 1, 2*(float64(y)+0.5)/n - 1, 1}
					k, m, l := dot(ra, at)/det, dot(rb, at)/det, dot(rd, at)/det
					i := y*c.n + x
					if k < 0 || m < 0 || l < 0 || seen[f*c.n*c.n+i] {
						continue
					}
					seen[f*c.n*c.n+i] = true
					sum := k + m + l
					got := p.at((k*t[0].u+m*t[1].u+l*t[2].u)/sum, (k*t[0].v+m*t[1].v+l*t[2].v)/sum)
					q := &c.pix[f][i]
					for j := 0; j < 3; j++ {
						q[j] = math.Min(q[j]*(1-got[3])+got[j], 1)
					}
					q[3] = q[3]*(1-got[3]) + got[3]
				}
			}
		}
	}
}

// hide takes from the cube what `tris` painted by `p` hide of it.
func (c *cube) hide(tris [][3]vertex, p paint) {
	if p.adds {
		return
	}
	over := newCube(c.n)
	over.draw(tris, p)
	for f := range c.pix {
		for i := range c.pix[f] {
			for j := range c.pix[f][i] {
				c.pix[f][i][j] *= 1 - over.pix[f][i][3]
			}
		}
	}
}

// at is the cube along `d`, the nearest texel.
func (c *cube) at(d vec) [4]float64 {
	best, face := -1.0, 0
	var on vec
	for f := 0; f < 6; f++ {
		if p := onFace(f, d); p[2] > best {
			best, face, on = p[2], f, p
		}
	}
	at := func(v float64) int { return min(max(int((v/on[2]+1)/2*float64(c.n)), 0), c.n-1) }
	return c.pix[face][at(on[1])*c.n+at(on[0])]
}

// file writes the cube's texels, six faces of RGBA8, for the viewer.
func (c *cube) file(path string) error {
	out := make([]byte, 0, 6*4*c.n*c.n)
	for _, face := range c.pix {
		for _, p := range face {
			for _, v := range p {
				out = append(out, byte(math.Round(255*math.Min(math.Max(v, 0), 1))))
			}
		}
	}
	return os.WriteFile(path, out, 0o644)
}

// small is the cube at `n` texels a face.
func (c *cube) small(n int) *cube {
	k, out := c.n/n, newCube(n)
	for f := range out.pix {
		for y := 0; y < c.n; y++ {
			for x := 0; x < c.n; x++ {
				for j, v := range c.pix[f][y*c.n+x] {
					out.pix[f][y/k*n+x/k][j] += v / float64(k*k)
				}
			}
		}
	}
	return out
}
