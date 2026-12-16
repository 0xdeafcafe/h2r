package main

// Bake the broad colour of the landscape from the same world coordinates on
// every ground part. Studio binds the fine, repeating detail independently.
import (
	"fmt"
	"image"
	"image/draw"
	"image/png"
	"math"
	"os"
	"path/filepath"
	"sync"
)

const span = 640.
const cells = 2048
const pitch = span / cells

type sample struct {
	z, stone, shadow, track, water float32
}
type field []sample

func coord(x float64) int           { return max(0, min(cells-1, int((x+span/2)/pitch))) }
func world(i int) float64           { return (float64(i)+.5)*pitch - span/2 }
func (g field) at(i, j int) *sample { return &g[max(0, min(cells-1, j))*cells+max(0, min(cells-1, i))] }

func (m surfaceMesh) pos(i int) point {
	v := m.Verts[i].Position
	return point{v[0] * metres, v[1] * metres, v[2] * metres}
}

// Rasterize the highest upward-facing triangle and the independent water
// surface. Pack slope, rock and shelter into a continuous field at the joins.
func (m surfaceMesh) raster() field {
	g := make(field, cells*cells)
	for k := range g {
		g[k].z = -500
		g[k].water = -500
		g[k].track = 100
	}
	for _, f := range m.Faces {
		if f.Material > 4 {
			continue
		}
		a, b, c := m.pos(f.Verts[0]), m.pos(f.Verts[1]), m.pos(f.Verts[2])
		u, v := b.sub(a), c.sub(a)
		n := u.cross(v)
		if n.Z <= 1e-8 {
			continue
		}
		steep := ramp(.91, .58, n.unit().Z)
		if f.Material == 2 {
			steep = max(.94, steep)
		}
		for j := coord(min(a.Y, b.Y, c.Y)); j <= coord(max(a.Y, b.Y, c.Y)); j++ {
			for i := coord(min(a.X, b.X, c.X)); i <= coord(max(a.X, b.X, c.X)); i++ {
				w := point{world(i) - a.X, world(j) - a.Y, 0}
				s, t := w.cross(v).Z/n.Z, u.cross(w).Z/n.Z
				if s < 0 || t < 0 || s+t > 1 {
					continue
				}
				z := float32(a.Z + u.Z*s + v.Z*t)
				q := g.at(i, j)
				if f.Material >= 3 {
					q.water = max(q.water, z)
				} else if z > q.z {
					q.z = z
					q.stone = float32(steep)
				}
			}
		}
	}
	return g
}

// Grade-dependent contact shade and material feathering next to ledges.
// Footprints come from the placed objects, including underside overhangs.
func (g field) surround(trees []planting, shrubs []grove) {
	for j := range cells {
		for i := range cells {
			q := g.at(i, j)
			if q.z < -400 {
				continue
			}
			if math.Abs(world(j)) < 145 && math.Abs(world(i)) < 216 {
				d, _ := drive(point{world(i), world(j), 0})
				q.track = float32(d)
			}
			for _, offset := range [][2]int{{0, -1}, {0, 1}, {1, 0}, {-1, 0}, {1, 1}, {1, -1}, {-1, 1}, {-1, -1}} {
				x, y := offset[0], offset[1]
				wall := float32(0)
				for _, r := range []int{3, 9, 23, 53} {
					wall = max(wall, min(1, (g.at(i+x*r, j+y*r).z-q.z)/float32(pitch*float64(r))))
				}
				q.shadow += wall * .083
			}
		}
	}
	canopy := func(p [3]float64, r float64) {
		x, y := p[0]*metres, p[1]*metres
		for j := coord(y - r); j <= coord(y+r); j++ {
			for i := coord(x - r); i <= coord(x+r); i++ {
				d := math.Hypot(world(i)-x, world(j)-y) / r
				q := g.at(i, j)
				q.shadow += float32(.45*ramp(1, 0, d) + .22*ramp(.28, 0, d))
			}
		}
	}
	for _, v := range trees {
		r := 6.
		if isBush(v) {
			r = 2.3
		}
		canopy(v.Position, r)
	}
	for _, v := range shrubs {
		canopy(v.Position, 1.9*v.Scale)
	}
	// Spread the rock and shadow masks across neighbouring grass and sediment.
	tmp := make(field, len(g))
	for _, step := range []int{1, cells, 1, cells} {
		for k, q := range g {
			if k < 5*step || k >= len(g)-5*step {
				tmp[k] = q
				continue
			}
			s, h := float32(0), float32(0)
			for t := -5; t <= 5; t++ {
				other := g[k+t*step]
				s += other.stone
				h += other.shadow
			}
			tmp[k].stone = s / 11
			tmp[k].shadow = h / 11
		}
		for k := range g {
			g[k].stone = tmp[k].stone
			g[k].shadow = tmp[k].shadow
		}
	}
}

type rgb struct{ r, g, b float64 }

func (a rgb) lerp(b rgb, t float64) rgb {
	return rgb{mix(a.r, b.r, t), mix(a.g, b.g, t), mix(a.b, b.b, t)}
}
func (a rgb) gain(k float64) rgb { return rgb{a.r * k, a.g * k, a.b * k} }

type tile struct{ *image.NRGBA }

func loadTile(root, base string) tile {
	file, err := os.Open(filepath.Join(root, base+".png"))
	if err != nil {
		panic(err)
	}
	defer file.Close()
	src, err := png.Decode(file)
	if err != nil {
		panic(err)
	}
	t := image.NewNRGBA(src.Bounds())
	draw.Draw(t, t.Rect, src, image.Point{}, draw.Src)
	return tile{t}
}
func (t tile) sample(u, v float64) rgb {
	i := int((u - math.Floor(u)) * float64(t.Rect.Dx()))
	j := int((v - math.Floor(v)) * float64(t.Rect.Dy()))
	k := t.PixOffset(i, j)
	return rgb{float64(t.Pix[k]), float64(t.Pix[k+1]), float64(t.Pix[k+2])}
}

func hash(x, y, seed int) float64 {
	v := uint32(x)*0x1f1f1f1f + uint32(y)*0x5bb1d9e7 + uint32(seed)*0x9e3779b9
	v ^= v >> 16
	v *= 0x7feb352d
	v ^= v >> 15
	v *= 0x846ca68b
	v ^= v >> 16
	return float64(v)/2147483648. - 1
}
func noise(x, y float64, seed int) float64 {
	i, j := int(math.Floor(x)), int(math.Floor(y))
	u, v := ramp(0, 1, x-float64(i)), ramp(0, 1, y-float64(j))
	return mix(mix(hash(i, j, seed), hash(i+1, j, seed), u), mix(hash(i, j+1, seed), hash(i+1, j+1, seed), u), v)
}

type soils struct{ grass, loam, granite, rock, grit tile }

func (s soils) albedo(x, y float64, q *sample, seed int, sun float64) rgb {
	a := noise(x/39, y/39, seed) + .55*noise(x/15, y/15, seed+1)
	b := noise(x/5.5, y/5.5, seed+2) + .55*noise(x/2.1, y/2.1, seed)
	grain := noise(x/.76, y/.76, seed+3) + .5*noise(x/.34, y/.34, seed+1)
	u, v := x+2.2*a+.42*b, y-1.6*a+.31*b
	grass := s.grass.sample((u+.3*v)/13, (v-.3*u)/13).lerp(s.grass.sample((v+.7*u)/7, (.7*v-u)/7), .38+.18*b)
	loam := s.loam.sample((x-.72*y)/9, (y+.72*x)/9)
	grit := s.grit.sample(u/4.2, v/4.2)
	rock := s.granite.sample((u+.58*v)/24, (v-.58*u)/24).lerp(s.rock.sample((v+.6*u)/9, (.6*v-u)/9), .64+.15*b)
	// Cool sheltered meadows, warm exposed turf and a broken layer of soil.
	shelter := float64(q.shadow)
	shade := ramp(-1, 1, a+.38*b+shelter)
	grass = rgb{grass.r * (.76 + .25*sun - .07*shade), grass.g * (.82 + .20*sun), grass.b * (.78 + .075*shade)}
	stain := ramp(.18, 1.5, b+.51*grain+.27*a+shelter)
	turf := grass.lerp(loam, .12+.35*stain+.16*(1-sun))
	// Paired scuffs disappear on less travelled shoulders and in the water.
	d := float64(q.track)
	wear := ramp(4.6, 1.2, d+.55*b+.28*grain) * (.59 + .12*a + .06*grain)
	wear += .22 * ramp(.89, .18, math.Abs(d-1.23+.16*b))
	trail := s.rock.sample(u/6.4, v/6.4).lerp(grit, .39)
	turf = turf.lerp(trail, wear)
	// Elevation above the water plane follows actual embankments. The
	// margins vary in width with shelter, local curvature and exposure.
	dz := float64(q.z) - level(x)
	if q.water > -400 {
		dz = float64(q.z - q.water)
	}
	beach := ramp(1.48, .20, dz+.34*b+.19*grain+.14*a)
	wet := ramp(.44, -.06, dz+.09*grain)
	sand := grit.lerp(rock, .14+.43*ramp(-.42, 1, b+.6*grain))
	sand = sand.gain(1.02 - .27*wet)
	c := turf.lerp(sand, beach)
	stone := ramp(.035, .67, float64(q.stone)+.12*b+.075*grain+.1*shelter)
	c = c.lerp(rock, stone)
	return c.gain((1 + .10*a + .044*b + .019*grain) * max(.33, 1-.81*shelter))
}

func (g field) bake(root, out string, side, seed int) {
	s := soils{loadTile(root, "grass").mip(32), loadTile(root, "ground_moss_a").mip(32), loadTile(root, "granite_mossy").mip(64), loadTile(root, "coag_rocks").mip(32), loadTile(root, "sand").mip(16)}
	img := image.NewNRGBA(image.Rect(0, 0, side, side))
	var wg sync.WaitGroup
	const workers = 6
	for worker := range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			byteOf := func(x float64) uint8 { return uint8(min(255, max(0, x+.5))) }
			for j := worker; j < side; j += workers {
				y := (float64(j)+.5)*span/float64(side) - span*.5
				for i := range side {
					x := (float64(i)+.5)*span/float64(side) - span*.5
					q := g.at(coord(x), coord(y))
					c := s.albedo(x, y, q, seed, g.exposure(coord(x), coord(y)))
					k := img.PixOffset(i, j)
					img.Pix[k], img.Pix[k+1], img.Pix[k+2], img.Pix[k+3] = byteOf(c.r), byteOf(c.g), byteOf(c.b), 255
				}
			}
		}()
	}
	wg.Wait()
	writeTile(out, img)
	fmt.Println("Terrain albedo", side, seed, out)
}

// Keep the ledges on a repeating 4:1 sheet. Use the same stone as their
// skirts. Integer repeats keep all three source textures periodic.
func bakeWall(root, out string) {
	cliff, granite, rocks := loadTile(root, "cliff"), loadTile(root, "granite_mossy"), loadTile(root, "coag_rocks")
	img := image.NewNRGBA(image.Rect(0, 0, 1024, 256))
	for j := range 256 {
		for i := range 1024 {
			u, v := float64(i)/1024, float64(j)/256
			c := granite.sample(4*u, v).lerp(rocks.sample(8*u, 2*v), .46).lerp(cliff.sample(u, v), .19).gain(.82)
			k := img.PixOffset(i, j)
			img.Pix[k], img.Pix[k+1], img.Pix[k+2], img.Pix[k+3] = uint8(c.r), uint8(c.g), uint8(c.b), 255
		}
	}
	writeTile(out, img)
}

func writeTile(out string, img image.Image) {
	f, err := os.Create(out)
	if err != nil {
		panic(err)
	}
	enc := png.Encoder{CompressionLevel: png.BestSpeed}
	if err = enc.Encode(f, img); err != nil {
		panic(err)
	}
	if err = f.Close(); err != nil {
		panic(err)
	}
}

// Expose the soil around the buried pod tips and across each jump approach.
func (g field) scars(plan scenePlan) {
	for _, o := range plan.Pods {
		p := fromWU(o.Position)
		for j := coord(p.Y - 6); j <= coord(p.Y+6); j++ {
			for i := coord(p.X - 6); i <= coord(p.X+6); i++ {
				d := dist(p, point{world(i), world(j), 0})
				q := g.at(i, j)
				q.shadow += float32(.84 * ramp(4.4, 1, d))
				q.stone += float32(.88 * ramp(4.3, 1.3, d))
			}
		}
	}
	for _, r := range plan.Jumps {
		for j := coord(r.Lip.Y - 30); j <= coord(r.Lip.Y+30); j++ {
			for i := coord(r.Lip.X - 30); i <= coord(r.Lip.X+30); i++ {
				x, y := r.local(point{world(i), world(j), 0})
				q := g.at(i, j)
				q.track = min(q.track, float32(math.Abs(y)+7*ramp(14, 26, math.Abs(x))))
			}
		}
	}
}
