package main

import (
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"strings"
)

// A map file on the disc, or beside it: enough of one to read a sky model's
// triangles (docs/formats/map/map-format.md). Everything else is asked of
// `h2`, which reads the same tags the game does.
type mapFile struct {
	at     io.ReaderAt
	base   uint32 // the first tag's address
	meta   int64  // where that is in the file
	index  []byte
	shared func(which uint32) (*mapFile, error)
}

var le = binary.LittleEndian

func read(r io.ReaderAt, at int64, n int) ([]byte, error) {
	b := make([]byte, n)
	_, err := r.ReadAt(b, at)
	return b, err
}

// disc is an Xbox disc image: its files by their lower-case paths.
type disc struct {
	path  string
	image *os.File
	files map[string]*io.SectionReader
	game  *disc
}

func openDisc(path string) (*disc, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	d := &disc{path: path, image: f, files: map[string]*io.SectionReader{}}
	for _, start := range []int64{0, 0x18300000, 0xfd90000, 0x2080000} {
		h, err := read(f, start+0x10000, 32)
		if err != nil || string(h[:20]) != "MICROSOFT*XBOX*MEDIA" {
			continue
		}
		return d, d.walk(start, "", le.Uint32(h[20:]), le.Uint32(h[24:]))
	}
	return nil, fmt.Errorf("%s is no Xbox disc image", path)
}

func (d *disc) walk(start int64, dir string, sector, size uint32) error {
	if size == 0 {
		return nil
	}
	table, err := read(d.image, start+int64(sector)*2048, int(size))
	if err != nil {
		return err
	}
	var visit func(at int, depth int) error
	visit = func(at, depth int) error {
		if at+14 > len(table) || depth > 64 {
			return nil
		}
		e := table[at:]
		left, right := le.Uint16(e), le.Uint16(e[2:])
		if left == 0xffff {
			return nil
		}
		n := int(e[13])
		if at+14+n > len(table) {
			return nil
		}
		name := dir + strings.ToLower(string(e[14:14+n]))
		where, length := le.Uint32(e[4:]), le.Uint32(e[8:])
		if e[12]&0x10 != 0 {
			if err := d.walk(start, name+"/", where, length); err != nil {
				return err
			}
		} else {
			d.files[name] = io.NewSectionReader(d.image, start+int64(where)*2048, int64(length))
		}
		for _, next := range []uint16{left, right} {
			if next != 0 {
				if err := visit(int(next)*4, depth+1); err != nil {
					return err
				}
			}
		}
		return nil
	}
	return visit(0, 0)
}

// find is where on the disc the map called `name` is, "" for none: with the
// game's own, or with the add-ons a map pack's disc keeps in folders of
// their own.
func (d *disc) find(name string) string {
	if own := "maps/" + name + ".map"; d.files[own] != nil {
		return own
	}
	for path := range d.files {
		if strings.HasSuffix(path, "/"+name+".map") {
			return path
		}
	}
	return ""
}

// lay copies the map called `name` and the maps it shares tags with into `dir`
// and returns its path: `h2` reads an add-on as a file with the game's own
// beside it, not on the map pack's disc.
func (d *disc) lay(name, dir string) (string, error) {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	copies := map[string]*io.SectionReader{name: d.files[d.find(name)]}
	for _, shared := range []string{"mainmenu", "shared", "single_player_shared"} {
		copies[shared] = d.game.files[d.game.find(shared)]
	}
	for stem, from := range copies {
		to := filepath.Join(dir, stem+".map")
		if had, err := os.Stat(to); err == nil && from != nil && had.Size() == from.Size() {
			continue
		}
		if from == nil {
			return "", fmt.Errorf("no map %s on the disc", stem)
		}
		f, err := os.Create(to)
		if err != nil {
			return "", err
		}
		_, err = io.Copy(f, io.NewSectionReader(from, 0, from.Size()))
		if err = errors.Join(err, f.Close()); err != nil {
			return "", err
		}
	}
	return filepath.Join(dir, name+".map"), nil
}

// open is the map called `name`. An add-on reads what it shares with the
// others from the disc `d.game`.
func (d *disc) open(name string) (*mapFile, error) {
	at := d.files[d.find(name)]
	if at == nil {
		if d.game != nil {
			return d.game.open(name)
		}
		return nil, fmt.Errorf("no map %s on the disc", name)
	}
	h, err := read(at, 0, 0x800)
	if err != nil {
		return nil, err
	}
	index := int64(le.Uint32(h[0x10:]))
	meta := index + int64(le.Uint32(h[0x14:]))
	head, err := read(at, index, 32)
	if err != nil {
		return nil, err
	}
	base := le.Uint32(head) - 0x20
	slots := int(le.Uint32(head[0x18:]))
	tags, err := read(at, index+int64(le.Uint32(head[8:])-base), slots*16)
	if err != nil {
		return nil, err
	}
	m := &mapFile{at: at, base: le.Uint32(tags[8:]), meta: meta, index: tags}
	m.shared = func(which uint32) (*mapFile, error) {
		return d.open([]string{"", "mainmenu", "shared", "single_player_shared"}[which])
	}
	return m, nil
}

// tag is the metadata of the tag `datum`.
func (m *mapFile) tag(datum uint32) ([]byte, error) {
	at := int(datum&0xffff) * 16
	if at+16 > len(m.index) || le.Uint32(m.index[at+4:]) != datum {
		return nil, fmt.Errorf("no tag %#x", datum)
	}
	return m.meta1(le.Uint32(m.index[at+8:]), int(le.Uint32(m.index[at+12:])))
}

func (m *mapFile) meta1(address uint32, n int) ([]byte, error) {
	return read(m.at, m.meta+int64(address-m.base), n)
}

// block is the elements of the tag block at `field` of `record`.
func (m *mapFile) block(record []byte, field, stride int) ([][]byte, error) {
	n, at := int(le.Uint32(record[field:])), le.Uint32(record[field+4:])
	if n == 0 {
		return nil, nil
	}
	if n > 1<<16 {
		return nil, fmt.Errorf("a block of %d", n)
	}
	all, err := m.meta1(at, n*stride)
	if err != nil {
		return nil, err
	}
	out := make([][]byte, n)
	for i := range out {
		out[i] = all[i*stride : (i+1)*stride]
	}
	return out, nil
}

func f32(b []byte, at int) float64 { return float64(math.Float32frombits(le.Uint32(b[at:]))) }

type vec [3]float64

type vertex struct {
	at   vec
	u, v float64
}

// part is what one shader draws of a sky model.
type part struct {
	shader uint32
	tris   [][3]vertex
}

// skyModel reads the parts of the sky model `datum` in the order they are
// drawn (crates/formats/tags/src/model.rs, geometry.rs).
func (m *mapFile) skyModel(datum uint32) ([]part, error) {
	mode, err := m.tag(datum)
	if err != nil {
		return nil, err
	}
	bounds, err := m.block(mode, 0x14, 0x38)
	if err != nil || len(bounds) == 0 {
		return nil, fmt.Errorf("no bounds: %v", err)
	}
	regions, err := m.block(mode, 0x1c, 0x10)
	if err != nil {
		return nil, err
	}
	sections, err := m.block(mode, 0x24, 0x5c)
	if err != nil {
		return nil, err
	}
	nodes, err := m.block(mode, 0x48, 0x60)
	if err != nil {
		return nil, err
	}
	materials, err := m.block(mode, 0x60, 0x20)
	if err != nil {
		return nil, err
	}
	var out []part
	for _, r := range regions {
		perms, err := m.block(r, 8, 0x10)
		if err != nil || len(perms) == 0 {
			continue
		}
		s := int(int16(le.Uint16(perms[0][0xc:])))
		if s < 0 || s >= len(sections) {
			continue
		}
		got, err := m.section(sections[s], bounds[0], nodes, materials)
		if err != nil {
			return nil, err
		}
		out = append(out, got...)
	}
	return out, nil
}

func (m *mapFile) section(s, bounds []byte, nodes, materials [][]byte) ([]part, error) {
	info := s[0x38:]
	pointer, whole := le.Uint32(info), int(le.Uint32(info[4:]))
	if pointer == math.MaxUint32 || whole == 0 {
		return nil, nil
	}
	from := m
	if which := pointer >> 30; which != 0 {
		var err error
		if from, err = m.shared(which); err != nil {
			return nil, err
		}
	}
	raw, err := read(from.at, int64(pointer&0x3fffffff), whole)
	if err != nil {
		return nil, err
	}
	area := raw[8+int(le.Uint32(info[8:])):]
	resources, err := m.block(info, 0x10, 0x10)
	if err != nil {
		return nil, err
	}
	var parts, strip, kinds []byte
	streams := map[int][]byte{}
	for _, r := range resources {
		at := le.Uint32(r[12:])
		if at == math.MaxUint32 {
			continue
		}
		data := area[at : at+le.Uint32(r[8:])]
		switch field := le.Uint16(r[4:]); {
		case r[0] == 0 && field == 0:
			parts = data
		case r[0] == 0 && field == 0x20:
			strip = data
		case r[0] == 0 && field == 0x38:
			kinds = data
		case r[0] == 2:
			streams[int(le.Uint16(r[6:]))] = data
		}
	}
	var points []vertex
	grow := func(n int) {
		if len(points) < n {
			points = append(points, make([]vertex, n-len(points))...)
		}
	}
	spread := func(b []byte, at int, bound int) float64 {
		v := math.Max(float64(int16(le.Uint16(b[at:])))/32767, -1)
		low, high := f32(bounds, bound), f32(bounds, bound+4)
		return (v+1)*0.5*(high-low) + low
	}
	for i := 0; i*0x20 < len(kinds); i++ {
		kind, stride, data := kinds[i*0x20], int(kinds[i*0x20+1]), streams[i]
		if stride == 0 {
			continue
		}
		for n := 0; (n+1)*stride <= len(data); n++ {
			b := data[n*stride:]
			switch kind {
			case 1:
				grow(n + 1)
				points[n].at = vec{f32(b, 0), f32(b, 4), f32(b, 8)}
			case 2, 4, 6, 8, 0xa:
				grow(n + 1)
				points[n].at = vec{spread(b, 0, 0), spread(b, 2, 8), spread(b, 4, 16)}
			case 0x18:
				grow(n + 1)
				points[n].u, points[n].v = f32(b, 0), f32(b, 4)
			case 0x19:
				grow(n + 1)
				points[n].u, points[n].v = spread(b, 0, 0x18), spread(b, 2, 0x20)
			}
		}
	}
	if node := int(int16(le.Uint16(s[0x2c:]))); node >= 0 && node < len(nodes) {
		for i := range points {
			points[i].at = posed(nodes, node, points[i].at)
		}
	}
	var out []part
	for i := 0; (i+1)*0x48 <= len(parts); i++ {
		p := parts[i*0x48:]
		flags, material := le.Uint16(p[2:]), int(le.Uint16(p[4:]))
		first, count := int(le.Uint16(p[6:])), int(le.Uint16(p[8:]))
		if material >= len(materials) || count == 0 {
			continue
		}
		got := part{shader: le.Uint32(materials[material][12:])}
		index := func(k int) vertex { return points[le.Uint16(strip[(first+k)*2:])] }
		step := 1
		if flags&8 != 0 {
			step = 3
		}
		for k := 0; k+2 < count; k += step {
			a, b, c := le.Uint16(strip[(first+k)*2:]), le.Uint16(strip[(first+k+1)*2:]), le.Uint16(strip[(first+k+2)*2:])
			if a != b && b != c && a != c {
				got.tris = append(got.tris, [3]vertex{index(k), index(k + 1), index(k + 2)})
			}
		}
		out = append(out, got)
	}
	return out, nil
}

// posed is `p` in the model's space by its node's rest pose.
func posed(nodes [][]byte, node int, p vec) vec {
	for hops := 0; node >= 0 && node < len(nodes) && hops < 64; hops++ {
		n := nodes[node]
		q := [4]float64{f32(n, 0x18), f32(n, 0x1c), f32(n, 0x20), f32(n, 0x24)}
		u := vec{q[0], q[1], q[2]}
		t := scale(cross(u, p), 2)
		p = add(add(p, scale(t, q[3])), cross(u, t))
		p = add(p, vec{f32(n, 0xc), f32(n, 0x10), f32(n, 0x14)})
		node = int(int16(le.Uint16(n[4:])))
	}
	return p
}

func add(a, b vec) vec           { return vec{a[0] + b[0], a[1] + b[1], a[2] + b[2]} }
func scale(a vec, k float64) vec { return vec{a[0] * k, a[1] * k, a[2] * k} }
func dot(a, b vec) float64       { return a[0]*b[0] + a[1]*b[1] + a[2]*b[2] }
func cross(a, b vec) vec {
	return vec{a[1]*b[2] - a[2]*b[1], a[2]*b[0] - a[0]*b[2], a[0]*b[1] - a[1]*b[0]}
}
func unit(a vec) vec { return scale(a, 1/math.Max(math.Sqrt(dot(a, a)), 1e-12)) }
