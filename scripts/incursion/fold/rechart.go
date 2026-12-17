package main

import (
	"bufio"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"strings"
)

// Rebuild an old flat import from a Studio export of the finished cluster.
// Use native shaders rather than preview pictures. Keep stone last so the
// survey's ground, channel and falls keep their material numbers.
func rechart(export, ground, dir string) {
	g := readExport(export)
	if len(g.Meshes) != 1 || g.Meshes[0].Name != "cluster_0" {
		panic("expected a single Fold cluster without collision or portal meshes")
	}
	if err := os.Mkdir(dir, 0755); err != nil {
		panic(err)
	}
	b, err := os.ReadFile(ground)
	if err != nil {
		panic(err)
	}
	if err = os.WriteFile(filepath.Join(dir, "coag_grass.png"), b, 0644); err != nil {
		panic(err)
	}
	if err = os.WriteFile(filepath.Join(dir, "fold.mtl"), []byte("newmtl coag_grass\nmap_Kd coag_grass.png\n"), 0644); err != nil {
		panic(err)
	}
	f, err := os.Create(filepath.Join(dir, "fold.obj"))
	if err != nil {
		panic(err)
	}
	m := &mesh{Writer: bufio.NewWriter(f)}
	fmt.Fprintln(m, "mtllib fold.mtl")
	var shell [][3]corner
	for _, p := range g.Meshes[0].Primitives {
		path := g.Materials[p.Material].Name
		name := path[strings.LastIndex(path, "\\")+1:]
		if name == "stone_walls" {
			panic("expected the original Fold export, already has masonry")
		}
		if name == "waterfall" || name == "temple_pool_water" {
			name += "!"
		}
		n := g.Accessors[p.Indices].Count
		fmt.Println(name, n/3)
		for j := 0; j < n; j += 3 {
			tri := [3]corner{g.vertex(p, j), g.vertex(p, j+1), g.vertex(p, j+2)}
			if name == "waterfall!" {
				tri = cascade(tri)
			}
			if emitterShell(name, tri) && onPlinth(tri) {
				shell = append(shell, masonry(tri))
				continue
			}
			if name == "temple_pool_water!" {
				tri = cascadePool(tri)
				for i, v := range tri {
					tri[i].uv = currentUV(v.point)
				}
			}

			if strings.HasPrefix(name, "tower_metal_") || name == "light_bands_ag_white" {
				for k, v := range tri {
					tri[k].point = fixturePoint(v.point)
				}
			}
			if emitterShell(name, tri) {
				tri = finPanel(tri)
			}
			if name == "tower_metal_plain" && tri[0].X > 100 {
				shell = append(shell, planeUV(tri, 39, .32, .6))
				continue
			}
			m.face(name, tri)
		}
	}
	whitewater(func(tri [3]corner) { m.face("waterfall!", tri) })
	for _, tri := range shell {
		m.face("stone_walls", tri)
	}
	fmt.Println("stone shell", len(shell))
	if err = m.Flush(); err != nil {
		panic(err)
	}
	if err = f.Close(); err != nil {
		panic(err)
	}
	fmt.Println("triangles", m.count/3)
}

func emitterShell(name string, tri [3]corner) bool {
	if name != "tower_metal_plain" && name != "tower_metal_dirty" && name != "stone_walls" {
		return false
	}
	// The conduits and landing pad share these metal tags. Only the
	// emitter occupies the southwest bench.
	for _, v := range tri {
		if v.X >= -28 || v.Y >= -34 {
			return false
		}
	}
	return true
}

// Keep the stone below the top of the plinth. Above it the tall fins use
// their own metal charts, without stretching the dry strip of a wall map.
func onPlinth(tri [3]corner) bool {
	return max(tri[0].Z, tri[1].Z, tri[2].Z) < 25
}

func masonry(tri [3]corner) [3]corner {
	return planeUV(tri, 26.21, .27, .9)
}

func finPanel(tri [3]corner) [3]corner {
	return planeUV(tri, 56, .19, .57)
}

// Flatten onto the actual plane of each hard panel. Pin V to the vertical
// tangent of the wall. Adjacent coplanar triangles share axes and origin.
func planeUV(tri [3]corner, period, u0, v0 float64) [3]corner {
	a := tri[0].point
	n := tri[1].point.sub(a).cross(tri[2].point.sub(a)).unit()
	up := point{Z: 1}
	if math.Abs(n.Z) > .94 {
		up = point{Y: 1}
	}
	u := up.cross(n).unit()
	v := n.cross(u)
	origin := point{-79, -93, 13}
	dot := func(a, b point) float64 { return a.X*b.X + a.Y*b.Y + a.Z*b.Z }
	for i, p := range tri {
		d := p.point.sub(origin)
		tri[i].uv = uv{u0 + dot(d, u)/period, v0 - dot(d, v)/period}
	}
	return tri
}

// Shift the whole face of the receiver forward together with the tube
// ends. Its rear stays keyed into the bank. Extend the footings below
// the measured -54 m and -58 m ground on the two sides.
func fixturePoint(p point) point {
	if p.X > 100 {
		p.Y -= 5.9 * ramp(8.11, 25.99, p.Y) * ramp(40, 29.06, p.Y)
		p.Z -= 6.4 * ramp(-48.67, -54.3, p.Z) * ramp(38, 28, p.Y)
	} else if p.X < -28 && p.Y < -34 {
		h := ramp(38, 96, p.Z)
		// Inset the central spine, narrow its light and cant the high
		// shoulders inwards. A continuous transform keeps joined edges.
		p.Y += (-93 - p.Y) * .38 * ramp(4.5, 2.2, math.Abs(p.Y+93)) * ramp(42, 53, p.Z)
		p.X += (-79 - p.X) * .13 * h
		p.Z -= 6.8 * h
	}
	return p
}

// Anchor both inflows and the outflow in the same field as the lake.
// Break the long rows of repeating highlights without resetting the
// coordinates between reaches. The downstream drop has its own UVs.
func currentUV(p point) uv {
	x, y := p.X, p.Y
	return uv{(x + .23*y + 1.6*math.Sin(.11*y+.04*x) + .7*math.Sin(.24*x-.13*y)) / 11.3,
		(y - .19*x + 2.2*math.Sin(.085*x+.06*y) + .55*math.Cos(.28*y-.11*x)) / 12.8}
}
