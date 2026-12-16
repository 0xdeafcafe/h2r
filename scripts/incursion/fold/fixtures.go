package main

import (
	"encoding/binary"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"sort"
	"strings"
)

// Read just the Studio structure.export GLB schema. No images are used.
type primitive struct {
	Attributes        map[string]int
	Indices, Material int
}
type glb struct {
	Meshes []struct {
		Name       string
		Primitives []primitive
	}
	Materials []struct{ Name string }
	Accessors []struct {
		BufferView, ByteOffset, Count, ComponentType int
		Type                                         string
	}
	BufferViews []struct{ ByteOffset, ByteLength, ByteStride int }
	data        []byte
}

func readExport(path string) *glb {
	b, err := os.ReadFile(path)
	if err != nil {
		panic(err)
	}
	if len(b) < 28 || string(b[:4]) != "glTF" {
		panic("expected Studio GLB")
	}
	n := int(binary.LittleEndian.Uint32(b[12:]))
	if n > len(b)-28 {
		panic("short GLB")
	}
	g := new(glb)
	if err = json.Unmarshal(b[20:20+n], g); err != nil {
		panic(err)
	}
	g.data = b[n+28:]
	return g
}
func (g *glb) element(id, i int, kind string) []byte {
	a := g.Accessors[id]
	v := g.BufferViews[a.BufferView]
	if i < 0 || i >= a.Count || a.Type != kind || v.ByteStride != 0 {
		panic("unexpected Studio accessor")
	}
	stride := 4
	if kind == "VEC3" {
		stride = 12
	} else if kind == "VEC2" {
		stride = 8
	} else if a.ComponentType == 5123 {
		stride = 2
	} else if a.ComponentType != 5125 {
		panic("expected indexed triangles")
	}
	pos := a.ByteOffset + i*stride
	return g.data[v.ByteOffset : v.ByteOffset+v.ByteLength][pos : pos+stride]
}
func number(b []byte) float64 { return float64(math.Float32frombits(binary.LittleEndian.Uint32(b))) }
func (g *glb) vector(id, i int) point {
	b := g.element(id, i, "VEC3")
	return point{number(b), -number(b[8:]), number(b[4:])}
}
func (g *glb) vertex(p primitive, j int) corner {
	b := g.element(p.Indices, j, "SCALAR")
	i := int(binary.LittleEndian.Uint16(b))
	if len(b) == 4 {
		i = int(binary.LittleEndian.Uint32(b))
	}
	a := p.Attributes
	t := g.element(a["TEXCOORD_0"], i, "VEC2")
	return corner{g.vector(a["POSITION"], i), uv{number(t), number(t[4:])}, g.vector(a["NORMAL"], i)}
}

type fixture struct {
	Source, Role        string
	Clusters            []int
	Origin, Destination point
	Shaders             map[string]string
	Faces               int
}

func (m *mesh) fixtures(a30, a50 string) []fixture {
	a, c := readExport(a30), readExport(a50)
	metal := map[string]string{"metal flat generic": "tower_metal_plain", "metal strips narrow ext": "tower_metal_trim", "metal panels generic ext": "tower_metal_dirty", "metal plate floor ext": "ext_tower_floor", "light large bright": "light_bands_ag_white"}
	parts := []fixture{
		{"halo1:a30/0", "beam_emitter", []int{36, 1, 31, 32}, point{22.5, 131.6, 183.2}, point{-79, -93, 9}, metal, 0},
		{"halo1:a30/0", "paired_ravine_conduits", []int{8, 7}, point{-259.08, -164.59, 117.5}, point{156, 26, -57}, map[string]string{"metal strips narrow ext": "tower_metal_trim", "metal panels generic ext": "tower_metal_plain", "tubes ext": "tower_metal_tech_strips", "light large bright": "light_bands_ag_white"}, 0},
		{"halo1:a50/0", "gravity_lift_pad", []int{10}, point{77.4, 74.2, 304.5}, point{37, 78, 9.85}, map[string]string{"c_mothershipd": "cov_storage_metal"}, 0},
	}
	for k := range parts {
		f := &parts[k]
		g := a
		if f.Source == "halo1:a50/0" {
			g = c
		}
		fmt.Fprintln(m, "o", f.Role)
		// Faces on BSP cluster boundaries are present in both draw lists.
		seen := map[[3][3]int]bool{}
		for _, id := range f.Clusters {
			mesh := g.Meshes[id]
			if mesh.Name != fmt.Sprint("cluster_", id) {
				panic("wrong Studio cluster")
			}
			for _, p := range mesh.Primitives {
				path := g.Materials[p.Material].Name
				mat, ok := f.Shaders[path[strings.LastIndex(path, "\\")+1:]]
				if !ok {
					continue
				}
				for j := 0; j < g.Accessors[p.Indices].Count; j += 3 {
					var tri [3]corner
					var key [3][3]int
					keep := true
					for i := range tri {
						v := g.vertex(p, j+i)
						if f.Role == "beam_emitter" && (v.X < 5 || v.Y < 89) {
							keep = false
						}
						// Keep the full couplings and the arch at their shipped
						// scale. Only the straight pipe length changes. Both cut
						// ends must penetrate the opposite rock wall.
						if f.Role == "paired_ravine_conduits" && mat == "tower_metal_tech_strips" {
							v.Y -= 22 * ramp(-164.6, -201.17, v.Y)
						}
						v.point = v.point.sub(f.Origin).add(f.Destination)
						if f.Role == "beam_emitter" {
							// Turn the access ramp towards the north shore.
							v.X, v.Y = f.Destination.X+(v.Y-f.Destination.Y), f.Destination.Y-(v.X-f.Destination.X)
							v.normal.X, v.normal.Y = v.normal.Y, -v.normal.X
						}
						tri[i] = v
						for axis, q := range []float64{v.X, v.Y, v.Z} {
							key[i][axis] = int(math.Round(100 * q))
						}
					}
					sort.Slice(key[:], func(i, j int) bool {
						for axis := range 3 {
							if key[i][axis] != key[j][axis] {
								return key[i][axis] < key[j][axis]
							}
						}
						return false
					})
					if !keep || seen[key] {
						continue
					}
					seen[key] = true
					m.face(mat, tri)
					f.Faces++
				}
			}
		}
		if f.Faces == 0 {
			panic("wrong export for " + f.Role)
		}
	}
	return parts
}
