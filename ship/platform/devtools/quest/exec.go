// Package quest holds the host-side Quest checks: the launch report, the
// package verifier and the transfer verifier. The h2quest-tools command wraps
// them, and the portable Quest kit carries its prebuilt binary.
package quest

import (
	"bytes"
	"context"
	"errors"
	"os/exec"
	"time"
)

// Exit is a failure the user should read: its message goes to stderr and the
// command exits 1.
type Exit string

func (e Exit) Error() string { return string(e) }

// ErrTimeout is returned by an Exec when a command outlives its timeout.
var ErrTimeout = errors.New("command timed out")

// Result is a finished command.
type Result struct {
	Stdout, Stderr string
	Code           int
}

// Exec runs args with a timeout. With discard set the output is dropped.
type Exec func(args []string, timeout time.Duration, discard bool) (Result, error)

// SystemExec runs a real command.
func SystemExec(args []string, timeout time.Duration, discard bool) (Result, error) {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	cmd := exec.CommandContext(ctx, args[0], args[1:]...)
	cmd.WaitDelay = time.Second
	var out, errOut bytes.Buffer
	if !discard {
		cmd.Stdout, cmd.Stderr = &out, &errOut
	}
	err := cmd.Run()
	if ctx.Err() == context.DeadlineExceeded {
		return Result{}, ErrTimeout
	}
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		code := exit.ExitCode()
		if code <= 0 {
			code = 1
		}
		return Result{out.String(), errOut.String(), code}, nil
	}
	if err != nil {
		return Result{}, err
	}
	return Result{Stdout: out.String(), Stderr: errOut.String()}, nil
}
