package serve_test

import (
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// linking is a project connected to the remote it was given, which is where a
// question about GitHub starts from.
func linking(remote string) func(t *testing.T, root string) {
	return func(t *testing.T, root string) {
		t.Helper()
		committed(t, root)
		gitIn(t, root, "remote", "set-url", "origin", remote)
	}
}

// tokenFile is where the studio keeps the token a connect saved, relative to
// the project root.
const tokenFile = ".kite/secrets/github.json"

// savedToken is a token file as a connect writes it: the token, and who it
// belongs to as GitHub said.
const savedToken = `{
  "version": 1,
  "token": "github_pat_test",
  "login": "ada",
  "id": 42,
  "name": "Ada Lovelace",
  "updated_at": "2026-01-01T00:00:00Z"
}
`

// withToken is a project connected to a repository with a token saved beside it.
func withToken(t *testing.T, root string) {
	t.Helper()
	linking("https://github.com/kite-plus/site.git")(t, root)
	writeFile(t, root, tokenFile, savedToken)
}

// linked asks both servers how the project is linked and compares the answers,
// handing back what each said.
func linked(t *testing.T, p *pair, method string) (want, got string) {
	t.Helper()

	fromGo := call(t, p.fromGo, method, "/api/v1/github", nil)
	fromRust := call(t, p.fromRust, method, "/api/v1/github", nil)
	sameRecorded(t, method+" /api/v1/github", fromGo, fromRust)
	return fromGo.Body.String(), fromRust.Body.String()
}

// stateOf reads an answer about the link.
type stateOf struct {
	Token       string `json:"token"`
	Login       string `json:"login"`
	Repo        string `json:"repo"`
	Remote      string `json:"remote"`
	NewTokenURL string `json:"new_token_url"`
}

// askedLink decodes an answer, since an answer both sides agree on can still be
// the wrong one.
func askedLink(t *testing.T, body string) stateOf {
	t.Helper()
	var state stateOf
	if err := json.Unmarshal([]byte(body), &state); err != nil {
		t.Fatalf("decode %s: %v", body, err)
	}
	return state
}

// TestTheRustApiReadsTheGitHubRepositoryOutOfTheRemote is the ordinary question
// the publish panel opens with, asked of every address git hands people: which
// repository does this site go to. An address on another host names none, and
// saying nothing about where it goes is the answer, not an error.
func TestTheRustApiReadsTheGitHubRepositoryOutOfTheRemote(t *testing.T) {
	cases := []struct {
		remote string
		repo   string
	}{
		{"https://github.com/kite-plus/site.git", "kite-plus/site"},
		{"https://github.com/kite-plus/site", "kite-plus/site"},
		{"https://github.com:443/kite-plus/site.git", "kite-plus/site"},
		{"git@github.com:kite-plus/site.git", "kite-plus/site"},
		{"ssh://git@github.com/kite-plus/site.git", "kite-plus/site"},
		{"ssh://git@ssh.github.com:443/kite-plus/site", "kite-plus/site"},
		{"https://github.com/kite-plus", ""},
		{"https://github.com/kite-plus/site/sub", ""},
		{"https://gitlab.com/kite-plus/site.git", ""},
		{"git@gitlab.com:kite-plus/site.git", ""},
		{"/srv/git/site.git", ""},
	}

	for _, c := range cases {
		t.Run(c.remote, func(t *testing.T) {
			p := newPairLike(t, 2, linking(c.remote))
			_, body := linked(t, p, http.MethodGet)
			state := askedLink(t, body)

			if state.Repo != c.repo {
				t.Fatalf("repo = %q, want %q: %s", state.Repo, c.repo, body)
			}
			// The remote's name is only worth reporting beside a repository:
			// "origin" on its own says nothing about where a publish would go.
			wantRemote := ""
			if c.repo != "" {
				wantRemote = "origin"
			}
			if state.Remote != wantRemote {
				t.Fatalf("remote = %q, want %q: %s", state.Remote, wantRemote, body)
			}
			if state.Token != "" || state.Login != "" {
				t.Fatalf("token, login = %q, %q, want none: %s", state.Token, state.Login, body)
			}
			// The form is always there to open, repository or not.
			if !strings.HasPrefix(state.NewTokenURL,
				"https://github.com/settings/personal-access-tokens/new?") {
				t.Fatalf("new_token_url = %q", state.NewTokenURL)
			}
			want := "name=Kite"
			if c.repo != "" {
				want = "name=Kite+kite-plus%2Fsite"
			}
			if !strings.Contains(state.NewTokenURL, want) {
				t.Fatalf("new_token_url = %q, want it to carry %q", state.NewTokenURL, want)
			}
		})
	}
}

// TestTheRustApiSaysNothingAboutARepositoryThereIsNoneOf is a project nobody has
// pushed anywhere: the answer is about a form, not about a failure.
func TestTheRustApiSaysNothingAboutARepositoryThereIsNoneOf(t *testing.T) {
	p := newPair(t, 2)
	_, body := linked(t, p, http.MethodGet)

	state := askedLink(t, body)
	if state.Repo != "" || state.Remote != "" {
		t.Fatalf("repo, remote = %q, %q, want none: %s", state.Repo, state.Remote, body)
	}
	if !strings.Contains(state.NewTokenURL, "name=Kite&") {
		t.Fatalf("new_token_url = %q, want the form with no repository named", state.NewTokenURL)
	}
}

// TestTheRustApiForgetsTheGitHubTokenItSaved is the disconnect: the file goes,
// and the answer is the link as it now stands rather than a confirmation. Asking
// twice is not an error, because a browser that lost the first answer must be
// able to ask again.
func TestTheRustApiForgetsTheGitHubTokenItSaved(t *testing.T) {
	p := newPairLike(t, 2, withToken)

	_, before := linked(t, p, http.MethodGet)
	state := askedLink(t, before)
	if state.Token != "saved" || state.Login != "ada" {
		t.Fatalf("token, login = %q, %q, want saved by ada: %s", state.Token, state.Login, before)
	}
	if state.Repo != "kite-plus/site" {
		t.Fatalf("repo = %q: %s", state.Repo, before)
	}

	// The token itself is never in an answer, in either direction.
	if strings.Contains(before, "github_pat_test") {
		t.Fatalf("the answer carries the token: %s", before)
	}

	for round := range 2 {
		_, after := linked(t, p, http.MethodDelete)
		gone := askedLink(t, after)
		if gone.Token != "" || gone.Login != "" {
			t.Fatalf("round %d: token, login = %q, %q, want none: %s",
				round, gone.Token, gone.Login, after)
		}
		// The repository is a fact about the remote, and forgetting a token
		// does not change where the site is published.
		if gone.Repo != "kite-plus/site" {
			t.Fatalf("round %d: repo = %q, want it unchanged: %s", round, gone.Repo, after)
		}
		for _, root := range []string{p.goRoot, p.rustRoot} {
			if _, err := os.Stat(filepath.Join(root, filepath.FromSlash(tokenFile))); !os.IsNotExist(err) {
				t.Fatalf("round %d: %s still has the token file: %v", round, root, err)
			}
		}
	}
}

// TestTheRustApiTakesTheGitHubTokenFromTheEnvironment is a container's way of
// being given a token: it wins over the file, and cannot be taken away from the
// studio, which is what the answer says after a disconnect.
func TestTheRustApiTakesTheGitHubTokenFromTheEnvironment(t *testing.T) {
	// Set before the servers start: the Rust side is a child process, and reads
	// the environment it was started with.
	t.Setenv("KITE_GITHUB_TOKEN", "  github_pat_env  ")

	p := newPairLike(t, 2, withToken)
	_, before := linked(t, p, http.MethodGet)
	state := askedLink(t, before)
	if state.Token != "environment" {
		t.Fatalf("token = %q, want environment: %s", state.Token, before)
	}
	if strings.Contains(before, "github_pat_env") {
		t.Fatalf("the answer carries the token: %s", before)
	}

	// A token the environment gave is not this project's to forget.
	_, after := linked(t, p, http.MethodDelete)
	if still := askedLink(t, after); still.Token != "environment" {
		t.Fatalf("token = %q after forgetting, want environment: %s", still.Token, after)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, filepath.FromSlash(tokenFile))); !os.IsNotExist(err) {
			t.Fatalf("%s still has the token file: %v", root, err)
		}
	}
}

// TestTheRustApiIgnoresATokenFileItCannotRead is a file somebody edited by hand:
// a project with no usable token is a project with no token, not a server that
// answers 500 to every question about its link.
func TestTheRustApiIgnoresATokenFileItCannotRead(t *testing.T) {
	p := newPairLike(t, 2, func(t *testing.T, root string) {
		t.Helper()
		linking("https://github.com/kite-plus/site.git")(t, root)
		writeFile(t, root, tokenFile, `{"token": 12}`)
	})

	_, body := linked(t, p, http.MethodGet)
	if state := askedLink(t, body); state.Token != "" || state.Login != "" {
		t.Fatalf("token, login = %q, %q, want none: %s", state.Token, state.Login, body)
	}
}

// TestTheRustApiSaysWhenAProjectDoesNotPublishWithGit is a site configured to
// publish some other way: there is no link to GitHub to report, and the studio
// is told that rather than shown an empty form.
func TestTheRustApiSaysWhenAProjectDoesNotPublishWithGit(t *testing.T) {
	p := newPairLike(t, 2, func(t *testing.T, root string) {
		t.Helper()
		withToken(t, root)
		config := string(readFile(t, filepath.Join(root, "kite.yaml")))
		writeFile(t, root, "kite.yaml", config+"publish:\n  publisher: none\n")
	})

	for _, method := range []string{http.MethodGet, http.MethodDelete} {
		_, body := linked(t, p, method)
		if !strings.Contains(body, `"code":"read_only"`) ||
			!strings.Contains(body, "this project does not publish with git") {
			t.Fatalf("%s: %s", method, body)
		}
		// Nothing was forgotten: the refusal is about the project, not about
		// the request.
		for _, root := range []string{p.goRoot, p.rustRoot} {
			kept := string(readFile(t, filepath.Join(root, filepath.FromSlash(tokenFile))))
			if kept != savedToken {
				t.Fatalf("%s: the token file changed:\n%s", method, kept)
			}
		}
	}
}

// TestTheRustApiWillNotForgetATokenOnAReadOnlyServer is the other refusal a
// disconnect can meet, and it is not "read only": a server started to look at a
// project has no publisher at all, so it has no link to report and none to
// forget. The token file stays where it is.
func TestTheRustApiWillNotForgetATokenOnAReadOnlyServer(t *testing.T) {
	root := newProject(t, 2)
	withToken(t, root)

	rust := rustImplWriting(t, root, false)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, method := range []string{http.MethodGet, http.MethodDelete} {
		sameAnswerWith(t, fromGo, fromRust, method, "/api/v1/github", "")
	}

	// Both say the same thing, and it says something: a project that publishes
	// with git, read by a server that cannot write to it, has no link here.
	if body := call(t, fromRust, http.MethodDelete, "/api/v1/github", nil).Body.String();
		!strings.Contains(body, "this project does not publish with git") {
		t.Fatalf("a disconnect on a read-only server is not refused: %s", body)
	}
	if kept := string(readFile(t, filepath.Join(root, filepath.FromSlash(tokenFile)))); kept != savedToken {
		t.Fatalf("the token file changed:\n%s", kept)
	}
}
