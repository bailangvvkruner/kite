//go:build !windows

package cli

import (
	"os/exec"
	"syscall"
)

// ownProcessGroup asks for a process group of its own, so that stopping the
// server also stops anything it started.
func ownProcessGroup(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
}

// killGroup ends the process and any it started.
//
// The negative pid is the whole process group, which is what Setpgid above
// created, so a server that forked or re-exec'd goes with it.
func killGroup(cmd *exec.Cmd) {
	if cmd.Process == nil {
		return
	}
	_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
}
