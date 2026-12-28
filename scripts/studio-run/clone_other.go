//go:build !darwin

package main

import "errors"

// clone is for APFS alone; run.go copies with cp where it fails.
func clone(_, _ string) error { return errors.ErrUnsupported }
