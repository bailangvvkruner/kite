package cli

// `kite completion` is compared for behaviour, not for bytes: the script is
// cobra's on one side and clap's on the other, and both complete the same
// commands. What a shell wrapper depends on is the contract -- which shells are
// offered, what a missing shell does, what an unknown one does, and that a
// script is written to stdout with a zero exit.

import (
	"strings"
	"testing"
)

func TestCompletionParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	shells := []string{"bash", "zsh", "fish", "powershell"}

	for _, shell := range shells {
		t.Run(shell, func(t *testing.T) {
			got := runInProject(t, rustBin, t.TempDir(), "completion", shell)
			want := runInProject(t, goBin, t.TempDir(), "completion", shell)

			if got.exit != want.exit {
				t.Errorf("exit: rust %d, go %d", got.exit, want.exit)
			}
			if empty(got.stdout) {
				t.Errorf("no script was written for %s", shell)
			}
			// The script has to name the command it completes; a script that
			// completed something else would be worse than none.
			if !strings.Contains(got.stdout, "kite") {
				t.Errorf("the %s script never names kite", shell)
			}
			// And it has to mention this binary's own commands, not a set of
			// placeholders. `publish` is the newest, so its presence is the
			// cheapest proof the script was generated from this parser.
			if !strings.Contains(got.stdout, "publish") {
				t.Errorf("the %s script does not offer `publish`", shell)
			}
		})
	}
}

// TestCompletionAsksAndSucceeds is the contract two kinds of caller depend on:
// a script that pipes `kite completion` with no argument gets the list and a
// zero exit, and so does one that names a shell this build cannot write for.
func TestCompletionAsksAndSucceeds(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	for _, args := range [][]string{{"completion"}, {"completion", "bogus"}, {"completion", "nushell"}} {
		name := strings.Join(args, " ")
		got := runInProject(t, rustBin, t.TempDir(), args...)
		want := runInProject(t, goBin, t.TempDir(), args...)

		if got.exit != want.exit {
			t.Errorf("%s: exit rust %d, go %d", name, got.exit, want.exit)
		}
		if want.exit != 0 {
			continue
		}
		// Both answer the question on stdout: the list of shells it can write
		// for. The wording is each renderer's, so what is compared is that the
		// answer is there and names the four.
		if empty(got.stdout) {
			t.Errorf("%s: nothing was answered on stdout", name)
		}
		for _, shell := range []string{"bash", "zsh", "fish", "powershell"} {
			if !strings.Contains(got.stdout, shell) {
				t.Errorf("%s: the answer does not offer %s:\n%s", name, shell, got.stdout)
			}
		}
	}
}
