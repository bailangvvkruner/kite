package serve_test

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/content"
	"github.com/kite-plus/kite/internal/serve"
)

// The studio asks an open item for the files it keeps as soon as the editor is
// on screen, and offers them as links. Those links are the reason this is a
// byte contract: `url` is where the file appears on the site and `link` is what
// goes into the markdown, so an answer that put either one together differently
// would give an author a picture that works in the editor and 404s once the
// site is published.
//
// What a bundle holds is a convention (`internal/build.BundleFiles`): everything
// but sources, hidden files, and the contents of another item's bundle. The
// fixture below holds one of each, because a listing that quietly included the
// sources would look right on a site whose bundles hold only pictures.

func TestTheRustApiListsTheFilesAnItemKeeps(t *testing.T) {
	root := newProject(t, 2)

	// post-00 is a bundle, so it keeps files of its own.
	bundle := filepath.Join(root, "content", "posts", "post-00")
	isles := map[string]string{
		"a.jpg":               "jpeg-bytes",      // first by name
		"b.png":               "\x89PNG\r\n\x1a", // the bytes do not matter, the size does
		"logo.SVG":            "<svg/>",          // the case of an extension is folded
		"notes.md":            "a source",        // rendered, not published
		".hidden.png":         "hidden",          // a hidden file is not published
		"files/report.pdf":    "%PDF-1.4",
		"files/.secret.png":   "hidden",
		"files/deep/pic.webp": "RIFF",
		// Another item, kept inside this folder: its files are its own.
		"aside/index.md":    "---\nid: 01J8KQ2P3R4S5T6V7W8X9YZQ00\ntitle: Aside\nslug: aside\nstatus: published\n---\n\nAside.\n",
		"aside/its-own.png": "theirs",
	}
	for name, data := range isles {
		path := filepath.Join(bundle, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(data), 0o644); err != nil {
			t.Fatal(err)
		}
	}

	s := openSite(t, root)
	ids := map[string]string{}
	page, err := s.Reader.Query(t.Context(), content.Query{})
	if err != nil {
		t.Fatalf("read the index: %v", err)
	}
	for _, item := range page.Items {
		ids[string(item.Kind)+"/"+string(item.Slug)] = string(item.ID)
	}
	post, ok := ids["post/post-00"]
	if !ok {
		t.Fatalf("the index kept no post-00: %v", ids)
	}
	about, ok := ids["page/about"]
	if !ok {
		t.Fatalf("the index kept no about page: %v", ids)
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	// A bundle with files: this is the answer the editor draws.
	got := call(t, fromGo, "GET", "/api/v1/contents/"+post+"/media", nil)
	if got.Code != 200 {
		t.Fatalf("the go side could not list the bundle: %d %s", got.Code, got.Body)
	}
	var list struct {
		Bundle bool `json:"bundle"`
		Items  []struct {
			Name string `json:"name"`
			Path string `json:"path"`
			URL  string `json:"url"`
			Link string `json:"link"`
			Size int    `json:"size"`
			Type string `json:"type"`
		} `json:"items"`
	}
	if err := json.Unmarshal(got.Body.Bytes(), &list); err != nil {
		t.Fatalf("decode %s: %v", got.Body, err)
	}
	if !list.Bundle {
		t.Fatal("a bundle says it keeps files of its own")
	}
	// The order is the walk's: names sorted within a folder, folders in place.
	want := []string{"a.jpg", "b.png", "files/deep/pic.webp", "files/report.pdf", "logo.SVG"}
	var names []string
	for _, file := range list.Items {
		names = append(names, file.Name)
	}
	if len(names) != len(want) {
		t.Fatalf("the bundle lists %v, want %v", names, want)
	}
	for i := range want {
		if names[i] != want[i] {
			t.Fatalf("the bundle lists %v, want %v", names, want)
		}
	}
	first := list.Items[0]
	if first.Path != "content/posts/post-00/a.jpg" {
		t.Fatalf("a file says where its bytes live: %q", first.Path)
	}
	if first.Link != "a.jpg" {
		t.Fatalf("the markdown links a bundled file by its name alone: %q", first.Link)
	}
	if first.URL != "/posts/post-00/a.jpg" {
		t.Fatalf("the file appears beside the page: %q", first.URL)
	}
	if first.Size != len("jpeg-bytes") || first.Type != "image/jpeg" {
		t.Fatalf("a file says its size and kind: %d %q", first.Size, first.Type)
	}
	if list.Items[4].Type != "image/svg+xml" {
		t.Fatalf("an extension is folded before its kind is looked up: %q", list.Items[4].Type)
	}

	sameAnswer(t, fromGo, fromRust, "/api/v1/contents/"+post+"/media")

	// A single file item has no folder of its own, and says so rather than
	// answering an empty list that looks like a bundle nobody has filled yet.
	got = call(t, fromGo, "GET", "/api/v1/contents/"+about+"/media", nil)
	if got.Code != 200 {
		t.Fatalf("the go side could not answer a single file item: %d %s", got.Code, got.Body)
	}
	if body := got.Body.String(); body != "{\"bundle\":false,\"items\":[]}\n" {
		t.Fatalf("a single file item keeps nothing: %s", body)
	}
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents/"+about+"/media")

	// And an id nobody has is refused in the same words as one item is.
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents/01J8KQ2P3R4S5T6V7W8X9YZQ99/media")
}

// A site published under a path links its bundled files under that path too.
// It is its own test because the prefix is the one part of a URL that comes
// from the configuration rather than from the page.
func TestTheRustApiFollowsTheSitesPathInABundledFile(t *testing.T) {
	root := newProjectAt(t, 1, "https://example.github.io/blog/")
	bundle := filepath.Join(root, "content", "posts", "post-00")
	if err := os.WriteFile(filepath.Join(bundle, "river.jpg"), []byte("jpeg"), 0o644); err != nil {
		t.Fatal(err)
	}

	s := openSite(t, root)
	page, err := s.Reader.Query(t.Context(), content.Query{})
	if err != nil || len(page.Items) == 0 {
		t.Fatalf("read the index: %v", err)
	}
	var id string
	for _, item := range page.Items {
		if string(item.Slug) == "post-00" {
			id = string(item.ID)
		}
	}
	if id == "" {
		t.Fatalf("the index kept no post-00: %v", page.Items)
	}

	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	got := call(t, fromGo, "GET", "/api/v1/contents/"+id+"/media", nil)
	if got.Code != 200 {
		t.Fatalf("the go side could not list the bundle: %d %s", got.Code, got.Body)
	}
	if body := got.Body.String(); !strings.Contains(body, `"url":"/blog/posts/post-00/river.jpg"`) {
		t.Fatalf("a bundled file is linked under the site's path: %s", body)
	}
	sameAnswer(t, fromGo, fromRust, "/api/v1/contents/"+id+"/media")
}
