package main

import (
	"bufio"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// Rebuild an old flat import from a Studio export of the finished cluster.
// Keep the original shader names rather than importing the GLB's preview
// pictures as replacement shaders. Only the terrain colour is a local page.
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
	for _, p := range g.Meshes[0].Primitives {
		path := g.Materials[p.Material].Name
		name := path[strings.LastIndex(path, "\\")+1:]
		if name == "waterfall" || name == "temple_pool_water" {
			name += "!"
		}
		n := g.Accessors[p.Indices].Count
		fmt.Println(name, n/3)
		for j := 0; j < n; j += 3 {
			m.face(name, [3]corner{g.vertex(p, j), g.vertex(p, j+1), g.vertex(p, j+2)})
		}
	}
	if err = m.Flush(); err != nil {
		panic(err)
	}
	if err = f.Close(); err != nil {
		panic(err)
	}
	fmt.Println("triangles", m.count/3)
}
