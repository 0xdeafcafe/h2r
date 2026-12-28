//go:build !darwin

package main

import (
	"errors"
	"io/fs"
	"time"
)

// clone is for APFS alone; copies.go copies with cp where it fails.
func clone(_, _ string) error { return errors.ErrUnsupported }

func changed(st fs.FileInfo) time.Time { return st.ModTime() }
