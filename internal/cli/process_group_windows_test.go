//go:build windows

package cli

import (
	"os/exec"
	"strconv"
	"syscall"
)

// ownProcessGroup asks for a process group of its own, so that stopping the
// server also stops anything it started.
func ownProcessGroup(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{CreationFlags: syscall.CREATE_NEW_PROCESS_GROUP}
}

// killGroup ends the process and any it started.
//
// Windows has no `kill -- -pgid`, and the console control event that a
// CREATE_NEW_PROCESS_GROUP process group is addressed with does not reach a
// process that has detached from the console anyway -- a `kite serve` that
// has bound a port is still there after its parent is killed, holding the
// port and the site's index.db. taskkill /T walks the tree instead, which is
// what actually stops it.
func killGroup(cmd *exec.Cmd) {
	if cmd.Process == nil {
		return
	}
	kill := exec.Command("taskkill", "/F", "/T", "/PID", strconv.Itoa(cmd.Process.Pid))
	_ = kill.Run()
}
