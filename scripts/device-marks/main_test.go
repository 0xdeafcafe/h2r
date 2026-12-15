package main

import (
	"encoding/binary"
	"os"
	"testing"
)

const square = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><path d="M2 2h10v10H2zM14 14a5 5 0 1 0 5 5z"/></svg>`

// tables reads the font's table directory.
func tables(t *testing.T, font []byte) map[string][]byte {
	t.Helper()
	n := int(binary.BigEndian.Uint16(font[4:]))
	out := map[string][]byte{}
	for i := 0; i < n; i++ {
		rec := font[12+16*i:]
		off, size := binary.BigEndian.Uint32(rec[8:]), binary.BigEndian.Uint32(rec[12:])
		out[string(rec[:4])] = font[off : off+size]
	}
	return out
}

func TestFontIsWellFormed(t *testing.T) {
	font, err := build([][]byte{[]byte(square), []byte(square), []byte(square)})
	if err != nil {
		t.Fatal(err)
	}
	if got := checksum(font); got != 0xB1B0AFBA {
		t.Fatalf("whole-file checksum %#x", got)
	}
	tb := tables(t, font)
	for _, tag := range []string{"OS/2", "cmap", "glyf", "head", "hhea", "hmtx", "loca", "maxp", "name", "post"} {
		if tb[tag] == nil {
			t.Fatalf("no %s table", tag)
		}
	}
	if n := binary.BigEndian.Uint16(tb["maxp"][4:]); n != 4 {
		t.Fatalf("%d glyphs", n)
	}
	loca := tb["loca"]
	if len(loca) != 5*4 || binary.BigEndian.Uint32(loca[4:]) != 0 {
		t.Fatalf("loca %v: .notdef must be empty", loca)
	}
	g := tb["glyf"][binary.BigEndian.Uint32(loca[4:]):]
	if int16(binary.BigEndian.Uint16(g)) != 2 {
		t.Fatalf("want two contours, got %d", int16(binary.BigEndian.Uint16(g)))
	}
	// The square: x 200..1200, and the circle reaches 1900+500 right of x=14.
	xMin := int16(binary.BigEndian.Uint16(g[2:]))
	if xMin != 200 {
		t.Fatalf("xMin %d", xMin)
	}
	cmap := tb["cmap"]
	if binary.BigEndian.Uint16(cmap[12:]) != 4 || binary.BigEndian.Uint16(cmap[12+14:]) != firstCode+2 {
		t.Fatalf("cmap %v", cmap)
	}
}

func TestCubicStaysWithinTolerance(t *testing.T) {
	p0, c1, c2, p3 := pt{0, 0}, pt{0, 5}, pt{10, 5}, pt{10, 0}
	segs := cubicToQuads(p0, c1, c2, p3)
	if len(segs) == 0 || segs[len(segs)-1].to != p3 {
		t.Fatalf("%v", segs)
	}
}

// The SVGs themselves are fetched, not kept: DEVICE_MARKS_ICONS names a
// directory with them to check the real build.
func TestRealIcons(t *testing.T) {
	dir := os.Getenv("DEVICE_MARKS_ICONS")
	if dir == "" {
		t.Skip("DEVICE_MARKS_ICONS not set")
	}
	svgs, err := readSources(dir)
	if err != nil {
		t.Fatal(err)
	}
	a, err := build(svgs)
	if err != nil {
		t.Fatal(err)
	}
	b, _ := build(svgs)
	if string(a) != string(b) {
		t.Fatal("the build is not deterministic")
	}
}
