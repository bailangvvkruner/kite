package cli

// `kite apps search` and `kite apps outdated` answer about an index that lives
// on the network, so each test here gets its own signed index on a listener:
// both binaries are compared against the *same* app data, signed with the same
// key, and what is compared is what each of them makes of it.
//
// The key is generated per test. A test that used Kite's own key would prove
// nothing about which key was used, since the point of the signature is that a
// foreign index is refused.

import (
	"crypto/rand"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"aead.dev/minisign"

	"github.com/kite-plus/kite/internal/apps"
)

// appsServer serves one signed index listing the theme `paper` at each version
// named, and returns its address and the key that signs it.
func appsServer(t *testing.T, versions ...string) (url, key string) {
	t.Helper()

	pub, priv, err := minisign.GenerateKey(rand.Reader)
	if err != nil {
		t.Fatalf("generate a key: %v", err)
	}

	var releases []*apps.Release
	for _, version := range versions {
		releases = append(releases, &apps.Release{Version: version, API: "kite/v1"})
	}

	index := apps.Index{
		Format: apps.Format,
		Apps: []*apps.App{{
			Kind:     "theme",
			ID:       "paper",
			Official: true,
			Repo:     "someone/paper",
			Title:    map[string]string{"en": "Paper", "zh-CN": "纸张"},
			Description: map[string]string{
				"en": "A theme that prints a site like a newspaper page.",
			},
			Versions: releases,
		}},
	}
	data, err := json.Marshal(index)
	if err != nil {
		t.Fatalf("marshal the index: %v", err)
	}
	sig := minisign.Sign(priv, data)

	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasSuffix(r.URL.Path, ".minisig") {
			_, _ = w.Write(sig)
			return
		}
		_, _ = w.Write(data)
	}))
	t.Cleanup(server.Close)

	return server.URL + "/index.json", pub.String()
}

// appsProject is a site that reads the index at `url`, with `installed` as the
// version of the theme on disk -- or no theme when it is empty.
func appsProject(t *testing.T, url, installed string) string {
	t.Helper()

	root := t.TempDir()
	putFile(t, root, "kite.yaml",
		"site:\n  title: Apps\n  baseURL: https://example.com\n  language: en\n"+
			"apps:\n  index: "+url+"\n")

	if installed != "" {
		putFile(t, root, "themes/paper/kite-theme.json",
			"{\"name\":\"paper\",\"version\":\""+installed+
				"\",\"api\":\"kite/v1\",\"homepage\":\"https://github.com/someone/paper\"}\n")
	}
	return root
}

func TestAppsSearchParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)
	url, key := appsServer(t, "1.0.0", "1.1.0")

	cases := []struct {
		name string
		args []string
	}{
		{"search", []string{"apps", "search"}},
		{"search with a word", []string{"apps", "search", "paper"}},
		{"search with a word it has not got", []string{"apps", "search", "zzz"}},
		{"search, as json", []string{"apps", "search", "-j"}},
	}

	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			setAppsKey(t, key)
			root := appsProject(t, url, "")

			got := runInProject(t, rustBin, root, c.args...)
			want := runInProject(t, goBin, root, c.args...)

			if got.exit != want.exit {
				t.Errorf("exit: rust %d, go %d\nrust: %s\ngo: %s",
					got.exit, want.exit, got.stderr, want.stderr)
			}
			// The index is on a listener whose port differs per test, and the
			// report says which source it read: the port is the test's, not a
			// difference between the two binaries.
			if a, b := withoutAddress(got.stdout, url), withoutAddress(want.stdout, url); a != b {
				t.Errorf("stdout\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
			if a, b := withoutAddress(got.stderr, url), withoutAddress(want.stderr, url); a != b {
				t.Errorf("stderr\n--- go ---\n%s\n--- rust ---\n%s", b, a)
			}
		})
	}
}

func TestAppsOutdatedParity(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	// A theme pinned to version 1.0.0 while 1.1.0 is what the index offers: the
	// one case `outdated` is for.
	url, key := appsServer(t, "1.0.0", "1.1.0")

	for _, json := range []bool{false, true} {
		setAppsKey(t, key)
		root := appsProject(t, url, "1.0.0")

		args := []string{"apps", "outdated"}
		if json {
			args = append(args, "-j")
		}
		got := runInProject(t, rustBin, root, args...)
		want := runInProject(t, goBin, root, args...)

		if got.exit != want.exit {
			t.Errorf("json=%v exit: rust %d, go %d\nrust: %s\ngo: %s",
				json, got.exit, want.exit, got.stderr, want.stderr)
		}
		if a, b := withoutAddress(got.stdout, url), withoutAddress(want.stdout, url); a != b {
			t.Errorf("json=%v stdout\n--- go ---\n%s\n--- rust ---\n%s", json, b, a)
		}
	}
}

// TestAppsRefusesAnotherKeysIndex is the signature doing its job: an index
// signed by something other than the key the site names is not read, and both
// binaries say so.
func TestAppsRefusesAnotherKeysIndex(t *testing.T) {
	goBin, rustBin := bothBinaries(t)

	url, _ := appsServer(t, "1.0.0")
	// Kite's own key, which did not sign this index.
	const kiteKey = "RWS7FFNcKsshXtrnjri11Qk9W6KWQxa1E+bPNr08Bm4vjNbjqyq+FEEt"

	root := t.TempDir()
	putFile(t, root, "kite.yaml",
		"site:\n  title: Apps\n  baseURL: https://example.com\n  language: en\n"+
			"apps:\n  index: "+url+"\n  key: "+kiteKey+"\n")

	got := runInProject(t, rustBin, root, "apps", "search")
	want := runInProject(t, goBin, root, "apps", "search")

	if got.exit != want.exit {
		t.Errorf("exit: rust %d, go %d", got.exit, want.exit)
	}
	if a, b := withoutAddress(got.stdout, url), withoutAddress(want.stdout, url); a != b {
		t.Errorf("stdout\n--- go ---\n%s\n--- rust ---\n%s", b, a)
	}
	if a, b := withoutAddress(got.stderr, url), withoutAddress(want.stderr, url); a != b {
		t.Errorf("stderr\n--- go ---\n%s\n--- rust ---\n%s", b, a)
	}
}

// setAppsKey names the index test each binary should trust, so that neither
// reaches for the network to read Kite's own one.
func setAppsKey(t *testing.T, key string) {
	t.Helper()
	t.Setenv("KITE_APPS_KEY", key)
}

// withoutAddress takes a test listener's address out of an answer: two runs
// listen on two ports, and a port is not a fact about the binaries.
func withoutAddress(text, url string) string {
	host := url
	if at := strings.Index(url[len("http://"):], "/"); at >= 0 {
		host = url[:len("http://")+at]
	}
	return strings.ReplaceAll(text, host, "<listener>")
}
