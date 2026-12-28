package main

import (
	"syscall"
	"unsafe"
)

// clone makes to a copy of the folder from in one call, sharing its blocks: a
// tree cp walks for minutes takes seconds.
func clone(from, to string) error {
	a, err := syscall.BytePtrFromString(from)
	if err != nil {
		return err
	}
	b, err := syscall.BytePtrFromString(to)
	if err != nil {
		return err
	}
	const clonefileat, cwd = 462, ^uintptr(1) // AT_FDCWD is -2
	if _, _, no := syscall.Syscall6(clonefileat, cwd, uintptr(unsafe.Pointer(a)), cwd, uintptr(unsafe.Pointer(b)), 0, 0); no != 0 {
		return no
	}
	return nil
}
