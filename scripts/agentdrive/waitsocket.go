package main

import (
	"fmt"
	"os"
	"strconv"
	"strings"
	"time"
)

// wait-socket SOCKET PID: wait up to 120 seconds for SOCKET to be a unix
// socket (h1-boot-sweep.sh waits for a serve to open its agent socket).
// Exit 0 when it exists, 1 when PID exits first or the time runs out.
func runWaitSocket(args []string) int {
	if len(args) != 2 {
		fmt.Fprintln(os.Stderr, "usage: wait-socket SOCKET PID")
		return 2
	}
	pid, err := strconv.Atoi(args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, "wait-socket: bad pid", args[1])
		return 2
	}
	deadline := time.Now().Add(120 * time.Second)
	for time.Now().Before(deadline) {
		if isSocket(args[0]) {
			return 0
		}
		// The serve is a background job of the calling shell, so after it
		// exits it stays a zombie until the shell reaps it: ps says Z.
		if !processRunning(pid) {
			return 1
		}
		time.Sleep(100 * time.Millisecond)
	}
	return 1
}

func isSocket(path string) bool {
	st, err := os.Stat(path)
	return err == nil && st.Mode()&os.ModeSocket != 0
}

func processRunning(pid int) bool {
	out, _, err := runCommand(10*time.Second, "ps", "-o", "stat=", "-p", strconv.Itoa(pid))
	state := strings.TrimSpace(out)
	return err == nil && state != "" && state[0] != 'Z'
}
