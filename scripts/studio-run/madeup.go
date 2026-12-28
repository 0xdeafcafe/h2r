package main

import (
	"embed"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// Files the steps open that only a game or a person would leave: a table of
// frames and two recordings. Every number in them is made up.
//
//go:embed made-up
var madeUp embed.FS

// giveFiles writes the made-up files: those of `out` in the out folder, as
// `$O/frames.csv`, and those of `data` in a data folder of the runner's own.
func giveFiles(from, to string) error {
	root := "made-up/" + from
	return fs.WalkDir(madeUp, root, func(path string, d fs.DirEntry, err error) error {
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
}
