package main

import (
	"embed"
	"image"
	"image/color"
	"image/png"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// Files the steps open that only a game or a person would leave: a table of
// frames, a camera's movement, a program that draws a badge, a skill for the
// assistant and two recordings. Every number in them is made up.
//
//go:embed made-up
var madeUp embed.FS

// giveFiles writes the made-up files: those of `out` in the out folder, as
// `$O/frames.csv`, with a picture beside them, and those of `data` in a data
// folder of the runner's own, with a film and a picture of a match (match.go).
func giveFiles(from, to string) error {
	root := "made-up/" + from
	err := fs.WalkDir(madeUp, root, func(path string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return err
		}
		b, err := madeUp.ReadFile(path)
		if err != nil {
			return err
		}
		at := filepath.Join(to, filepath.FromSlash(strings.TrimPrefix(path, root+"/")))
		if err := os.MkdirAll(filepath.Dir(at), 0o755); err != nil {
			return err
		}
		return os.WriteFile(at, b, 0o644)
	})
	if err != nil {
		return err
	}
	if from == "data" {
		return giveMatch(to)
	}
	f, err := os.Create(filepath.Join(to, "any.png"))
	if err != nil {
		return err
	}
	if err := paint(f); err != nil {
		f.Close()
		return err
	}
	return f.Close()
}

// paint draws any.png, orange with two pale bands. A picture in the
// repository would be a Git LFS pointer to whoever builds without LFS.
func paint(w io.Writer) error {
	const side = 256
	m := image.NewNRGBA(image.Rect(0, 0, side, side))
	for y := range side {
		for x := range side {
			c := color.NRGBA{200, 100, 30, 255}
			if x/32 == 2 || x/32 == 5 {
				c = color.NRGBA{225, 225, 210, 255}
			}
			c.R -= uint8(y / 8)
			m.SetNRGBA(x, y, c)
		}
	}
	return png.Encode(w, m)
}
