package serve_test

// PUT and DELETE /api/v1/contents/{id}/media/{name}: a file of an item's bundle
// replaced where it is, and one taken out of it.
//
// A replacement is the one write that keeps a name: every link an author already
// put in the markdown has to go on reaching the new bytes, so the name on the
// wire is a lookup in the bundle rather than a choice, and the file the client
// uploaded brings only its bytes. What is compared below is that both sides
// answer the same listing entry and leave the same bytes on disk.
//
// A delete is the opposite: nothing on the wire but the name, and a name that
// climbs out of the bundle or reaches into another item's is refused in Go's own
// words.

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The ids newProject writes: post-00 is a bundle, and the about page is kept as
// a single file.
const (
	postID  = "01J8KQ2P3R4S5T6V7W8X9YZ000"
	aboutID = "01J8KQ2P3R4S5T6V7W8X9YZ900"
)

// mediaAt is the address of one file of a bundle, with its path within the
// bundle escaped into one segment the way the studio sends it.
func mediaAt(id, name string) string {
	return "/api/v1/contents/" + id + "/media/" + url.PathEscape(name)
}

// one is a form to be sent, or nothing for a request with no body.
type one struct {
	form  upload
	given bool
}

func withForm(form upload) one { return one{form: form, given: true} }

// sendMedia sends one request to one side, unchanged: the form is built once,
// so both sides read the same bytes.
func sendMedia(t *testing.T, h http.Handler, method, target string, body one) *httptest.ResponseRecorder {
	t.Helper()
	var reader *bytes.Reader
	if body.given {
		reader = bytes.NewReader(body.form.body)
	} else {
		reader = bytes.NewReader(nil)
	}
	req := httptest.NewRequest(method, target, reader)
	if body.given {
		req.Header.Set("Content-Type", body.form.contentType)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// bothMedia sends one request to both sides and compares the answers.
func bothMedia(t *testing.T, p *pair, what, method, target string, body one) *httptest.ResponseRecorder {
	t.Helper()
	want := sendMedia(t, p.fromGo, method, target, body)
	got := sendMedia(t, p.fromRust, method, target, body)
	sameRecorded(t, what, want, got)
	return want
}

// errorSaid is the message of a refusal, decoded: the body escapes its quotes,
// so a sentence with a name in it cannot be compared on the raw bytes.
func errorSaid(t *testing.T, res *httptest.ResponseRecorder) string {
	t.Helper()
	var body struct {
		Error struct {
			Message string `json:"message"`
		} `json:"error"`
	}
	if err := json.Unmarshal(res.Body.Bytes(), &body); err != nil {
		t.Fatalf("the refusal is not an error body: %v\n%s", err, res.Body)
	}
	return body.Error.Message
}

// mediaFilesIn is every file an item's bundle keeps, by its path within the
// bundle: what a replacement or a delete is compared on.
func mediaFilesIn(t *testing.T, root, dir string) map[string]string {
	t.Helper()
	out := map[string]string{}
	bundle := filepath.Join(root, filepath.FromSlash(dir))
	err := filepath.WalkDir(bundle, func(path string, entry os.DirEntry, err error) error {
		if err != nil {
			if os.IsNotExist(err) {
				return nil
			}
			return err
		}
		if entry.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(bundle, path)
		if err != nil {
			return err
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		out[filepath.ToSlash(rel)] = string(data)
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	return out
}

// seedBundle is a post with the files the two writes act on: a picture at the
// top of its bundle, one in a folder, a hidden file, and another item's bundle
// inside the same folder.
func seedBundle(t *testing.T, root string) {
	t.Helper()
	writeFile(t, root, "content/posts/post-00/river.jpg", "a picture")
	writeFile(t, root, "content/posts/post-00/images/map.png", "a map")
	writeFile(t, root, "content/posts/post-00/.DS_Store", "junk")
	writeFile(t, root, "content/posts/post-00/aside/index.md",
		"---\nid: 01J8KQ2P3R4S5T6V7W8X9YZQ01\ntitle: Aside\nslug: aside\nstatus: published\n---\n\nAside.\n")
	writeFile(t, root, "content/posts/post-00/aside/its-own.png", "theirs")
}

// TestTheRustApiReplacesAFileWhereItIs is the picture an author picks again
// from the editor: the file keeps the name every link already has, in a folder
// of the bundle too, and the uploaded file's own name is not stored.
func TestTheRustApiReplacesAFileWhereItIs(t *testing.T) {
	p := newPairLike(t, 1, seedBundle)
	const dir = "content/posts/post-00"

	answer := bothMedia(t, p, "PUT images/map.png", http.MethodPut,
		mediaAt(postID, "images/map.png"), withForm(fileForm(t, "new-map.png", []byte("a newer map"))))
	if answer.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusOK, answer.Body)
	}

	// The answer describes the file that is there, not the one that was sent.
	var stored struct {
		Name string `json:"name"`
		Path string `json:"path"`
		URL  string `json:"url"`
		Link string `json:"link"`
		Size int    `json:"size"`
		Type string `json:"type"`
	}
	if err := json.Unmarshal(answer.Body.Bytes(), &stored); err != nil {
		t.Fatalf("decode %s: %v", answer.Body, err)
	}
	if stored.Name != "images/map.png" || stored.Link != "images/map.png" {
		t.Fatalf("the name the file had is the name it keeps: %+v", stored)
	}
	if stored.Path != dir+"/images/map.png" {
		t.Fatalf("the file keeps its place: %+v", stored)
	}
	if stored.URL != "/posts/post-00/images/map.png" {
		t.Fatalf("the file appears where it did: %+v", stored)
	}
	if stored.Size != len("a newer map") || stored.Type != "image/png" {
		t.Fatalf("the answer says how big the new bytes are: %+v", stored)
	}

	// And what each side left on disk is the same bundle, byte for byte.
	fromGo, fromRust := mediaFilesIn(t, p.goRoot, dir), mediaFilesIn(t, p.rustRoot, dir)
	if len(fromGo) != len(fromRust) {
		t.Fatalf("the bundles hold %d and %d files: %v, %v", len(fromGo), len(fromRust), fromGo, fromRust)
	}
	for name, held := range fromGo {
		if other, ok := fromRust[name]; !ok || other != held {
			t.Fatalf("%s differs: %q, %q", name, held, other)
		}
	}
	if _, ok := fromRust["new-map.png"]; ok {
		t.Fatal("the uploaded name was written as a second file")
	}
	if fromRust["images/map.png"] != "a newer map" {
		t.Fatalf("images/map.png holds %q", fromRust["images/map.png"])
	}

	// An extension of the same kind is the same kind: a `.jpeg` may replace a
	// `.jpg`, because a browser takes both for one type of file.
	answer = bothMedia(t, p, "PUT river.jpg with a jpeg", http.MethodPut,
		mediaAt(postID, "river.jpg"), withForm(fileForm(t, "IMG_0001.JPEG", []byte("jpeg bytes"))))
	if answer.Code != http.StatusOK {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusOK, answer.Body)
	}

	// Both sides list the same bundle afterwards, which is what the editor
	// draws.
	sameAnswer(t, p.fromGo, p.fromRust, "/api/v1/contents/"+postID+"/media")
}

// TestTheRustApiRefusesAReplacementItCannotMake compares the refusals: a file
// the item does not keep is not one that can be replaced, a replacement of
// another kind would change what a browser takes the file for, and a name that
// is not a file of the bundle at all is refused as one.
func TestTheRustApiRefusesAReplacementItCannotMake(t *testing.T) {
	p := newPairLike(t, 1, seedBundle)

	for _, tc := range []struct {
		what   string
		id     string
		name   string
		sent   string
		status int
		body   string
	}{
		{
			// A replacement that could add a file would be an upload under
			// another name, and its links would answer a URL nobody drew.
			what: "a file the item does not keep", id: postID, name: "missing.jpg", sent: "a.jpg",
			status: http.StatusNotFound, body: "this item keeps no file called missing.jpg",
		},
		{
			// The name stays, and with it what a browser takes the file for.
			what: "a replacement of another kind", id: postID, name: "river.jpg", sent: "river.png",
			status: http.StatusUnsupportedMediaType,
			body:   "a file is replaced by one of its own kind: .jpg",
		},
		{
			// A name is a path within the bundle, and this one climbs out of it:
			// there is no file there to replace.
			what: "a path out of the bundle", id: postID, name: "../escape.png", sent: "escape.png",
			status: http.StatusNotFound, body: "this item keeps no file called ../escape.png",
		},
		{
			// The source is not a file of the bundle, so it is not replaced.
			what: "a source", id: postID, name: "index.md", sent: "index.md",
			status: http.StatusNotFound, body: "this item keeps no file called index.md",
		},
		{
			// Another item's bundle is that item's own business.
			what: "another item's bundle", id: postID, name: "aside/its-own.png", sent: "theirs.png",
			status: http.StatusNotFound, body: "this item keeps no file called aside/its-own.png",
		},
		{
			// A hidden file is not published, so it is not replaced either.
			what: "a hidden file", id: postID, name: ".DS_Store", sent: "other.png",
			status: http.StatusNotFound, body: "this item keeps no file called .DS_Store",
		},
		{
			// A file that is not a bundle keeps nothing, so there is nothing to
			// replace; the site's own files are not reachable from here either.
			what: "a single file item", id: aboutID, name: "river.jpg", sent: "river.jpg",
			status: http.StatusNotFound, body: "this item keeps no file called river.jpg",
		},
		{
			// An id nobody has, said the way the reader says it.
			what: "an item nobody has", id: "01J8KQ2P3R4S5T6V7W8X9YZQ99", name: "river.jpg",
			sent: "river.jpg", status: http.StatusNotFound,
			body: "content: not found: 01J8KQ2P3R4S5T6V7W8X9YZQ99",
		},
	} {
		t.Run(tc.what, func(t *testing.T) {
			answer := bothMedia(t, p, tc.what, http.MethodPut,
				mediaAt(tc.id, tc.name), withForm(fileForm(t, tc.sent, []byte("x"))))
			if answer.Code != tc.status {
				t.Fatalf("status = %d, want %d: %s", answer.Code, tc.status, answer.Body)
			}
			if body := answer.Body.String(); !strings.Contains(body, tc.body) {
				t.Fatalf("the refusal says %s, want %q", body, tc.body)
			}
		})
	}

	// A request with no file at all is refused as an upload is, not as a name.
	answer := bothMedia(t, p, "PUT with no file", http.MethodPut,
		mediaAt(postID, "river.jpg"), withForm(valueForm(t, "not a file")))
	if answer.Code != http.StatusBadRequest {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusBadRequest, answer.Body)
	}
	if body := answer.Body.String(); !strings.Contains(body, `multipart form data under the name \"file\"`) {
		t.Fatalf("the refusal says how to send one: %s", body)
	}

	// Nothing was written by any of them, on either side.
	fromGo, fromRust := mediaFilesIn(t, p.goRoot, "content/posts/post-00"),
		mediaFilesIn(t, p.rustRoot, "content/posts/post-00")
	if len(fromGo) != len(fromRust) {
		t.Fatalf("a refused replacement wrote a file: %d, %d", len(fromGo), len(fromRust))
	}
	for name, held := range fromGo {
		if other, ok := fromRust[name]; !ok || other != held {
			t.Fatalf("%s differs after a refused replacement: %q, %q", name, held, other)
		}
	}
}

// TestTheRustApiRemovesAFileByItsPathInTheBundle is the delete the editor makes
// when an attachment is taken out: the file goes, a name that is not a file of
// the bundle is refused in Go's own words, and a name that is already gone is
// not an error.
func TestTheRustApiRemovesAFileByItsPathInTheBundle(t *testing.T) {
	p := newPairLike(t, 1, seedBundle)
	const dir = "content/posts/post-00"

	// A file in a folder of the bundle, which is what makes the name a path
	// rather than a name.
	answer := bothMedia(t, p, "DELETE images/map.png", http.MethodDelete,
		mediaAt(postID, "images/map.png"), one{})
	if answer.Code != http.StatusNoContent {
		t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusNoContent, answer.Body)
	}

	for _, tc := range []struct{ what, name, said string }{
		// A source is not a file of the bundle, and the store says so in the
		// term the bundle is named by.
		{"a source", "index.md", `content: invalid: media name "index.md"`},
		// Another item's bundle is that item's own business.
		{"another item's bundle", "aside/its-own.png",
			"content: invalid: content/posts/post-00/aside is another item's bundle"},
		// A hidden file is not published, so it is not removed either.
		{"a hidden file", ".DS_Store", `content: invalid: media name ".DS_Store"`},
		// A path that climbs out of the bundle is not a file of it.
		{"a path out of the bundle", "../post-00/index.md",
			`content: invalid: media name "../post-00/index.md"`},
		// A rooted path names no file of a project relative bundle.
		{"a rooted path", "/etc/passwd", `content: invalid: media name "/etc/passwd"`},
	} {
		t.Run(tc.what, func(t *testing.T) {
			answer := bothMedia(t, p, tc.what, http.MethodDelete, mediaAt(postID, tc.name), one{})
			if answer.Code != http.StatusBadRequest {
				t.Fatalf("status = %d, want %d: %s", answer.Code, http.StatusBadRequest, answer.Body)
			}
			if said := errorSaid(t, answer); said != tc.said {
				t.Fatalf("the refusal says %q, want %q", said, tc.said)
			}
		})
	}

	// A name that is already gone is not an error: the caller asked for the file
	// to be gone, and it is.
	answer = bothMedia(t, p, "DELETE a file that is not there", http.MethodDelete,
		mediaAt(postID, "nope.png"), one{})
	if answer.Code != http.StatusNoContent {
		t.Fatalf("a file that is gone: status = %d, want %d", answer.Code, http.StatusNoContent)
	}

	// An item nobody has is missing as a media owner: a delete asks the store,
	// while a replacement asks the reader, and the two sentences differ.
	answer = bothMedia(t, p, "DELETE on an item nobody has", http.MethodDelete,
		mediaAt("01J8KQ2P3R4S5T6V7W8X9YZQ99", "river.jpg"), one{})
	if body := answer.Body.String(); !strings.Contains(body, "media owner 01J8KQ2P3R4S5T6V7W8X9YZQ99") {
		t.Fatalf("the refusal names the owner: %s", body)
	}

	// What is left on disk is the same bundle on both sides, and every name the
	// refusals named is still there.
	fromGo, fromRust := mediaFilesIn(t, p.goRoot, dir), mediaFilesIn(t, p.rustRoot, dir)
	for _, kept := range []string{"index.md", ".DS_Store", "river.jpg",
		"aside/index.md", "aside/its-own.png"} {
		if _, ok := fromGo[kept]; !ok {
			t.Fatalf("the go side removed %s", kept)
		}
		if _, ok := fromRust[kept]; !ok {
			t.Fatalf("the rust side removed %s", kept)
		}
	}
	if _, ok := fromGo["images/map.png"]; ok {
		t.Fatal("the go side kept images/map.png")
	}
	if _, ok := fromRust["images/map.png"]; ok {
		t.Fatal("the rust side kept images/map.png")
	}

	// And the listing the editor draws afterwards is the same.
	sameAnswer(t, p.fromGo, p.fromRust, "/api/v1/contents/"+postID+"/media")
}

// TestTheRustApiTouchesNothingOfASingleFileItemsFiles: a post kept as a single
// file has no bundle of its own, so a delete names nothing and a replacement
// finds nothing -- and neither is a way to reach the site's own files.
func TestTheRustApiTouchesNothingOfASingleFileItem(t *testing.T) {
	p := newPairLike(t, 1, func(t *testing.T, root string) {
		writeFile(t, root, "static/uploads/logo.png", "the site's own")
	})

	// The name is one the upload route would have written under static/uploads;
	// a delete here is not a way to reach it.
	answer := bothMedia(t, p, "DELETE on a single file item", http.MethodDelete,
		mediaAt(aboutID, "logo.png"), one{})
	if answer.Code != http.StatusNoContent {
		t.Fatalf("status = %d, want %d", answer.Code, http.StatusNoContent)
	}
	for _, root := range []string{p.goRoot, p.rustRoot} {
		if _, err := os.Stat(filepath.Join(root, "static", "uploads", "logo.png")); err != nil {
			t.Fatalf("%s removed the site's own file: %v", root, err)
		}
	}
}

// TestTheRustApiRefusesAMediaWriteOnAReadOnlyServer: like every other write,
// these are refused before they look at an item or a name.
func TestTheRustApiRefusesAMediaWriteOnAReadOnlyServer(t *testing.T) {
	root := newProject(t, 1)
	rust := rustImpl(t, root)
	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, tc := range []struct {
		method string
		body   one
	}{
		{http.MethodPut, withForm(fileForm(t, "river.jpg", []byte("x")))},
		{http.MethodDelete, one{}},
	} {
		want := sendMedia(t, fromGo, tc.method, mediaAt(postID, "river.jpg"), tc.body)
		got := sendMedia(t, fromRust, tc.method, mediaAt(postID, "river.jpg"), tc.body)
		sameRecorded(t, tc.method+" on a read-only server", want, got)
		if want.Code != http.StatusMethodNotAllowed {
			t.Fatalf("%s on a read-only server = %d, want 405: %s", tc.method, want.Code, want.Body)
		}
		if code := errorCode(t, want); code != "read_only" {
			t.Fatalf("%s: code = %q, want read_only", tc.method, code)
		}
	}
}
