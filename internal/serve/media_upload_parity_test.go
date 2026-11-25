package serve_test

// POST /api/v1/contents/{id}/media and POST /api/v1/media: a file is uploaded
// as a multipart form and stored either beside its item or among the site's
// own files.
//
// What the answer says is a contract: `path` is where the bytes live, `url` is
// where the file appears on the site, and `link` is what belongs in the
// markdown. A file named twice is not replaced but given a second name, and
// that name has to come out the same on both sides, or an author who uploads
// two pictures called `photo.png` gets a link that reaches only one of them.
//
// What a photo carries is not compared here. The Go side takes the place a
// photo was taken out of it (`internal/render/img`), and that is not ported
// yet, so the files uploaded below are ones with nothing to take out. A real
// photo from a phone is a difference between the two sides until it is; see
// docs/rust/LLM_HANDOFF.md.

import (
	"bytes"
	"encoding/json"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// upload is one request body, built once so that both sides are sent exactly
// the same bytes: a multipart boundary is random, and two forms built apart
// would differ in every line of their framing.
type upload struct {
	contentType string
	body        []byte
}

// fileForm is an upload of one file under the name the studio uses.
func fileForm(t *testing.T, name string, data []byte) upload {
	t.Helper()
	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	part, err := writer.CreateFormFile("file", name)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := part.Write(data); err != nil {
		t.Fatal(err)
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	return upload{contentType: writer.FormDataContentType(), body: body.Bytes()}
}

// valueForm is a form with a field called "file" that is not a file, which is
// what a client that forgot the filename sends.
func valueForm(t *testing.T, value string) upload {
	t.Helper()
	var body bytes.Buffer
	writer := multipart.NewWriter(&body)
	if err := writer.WriteField("file", value); err != nil {
		t.Fatal(err)
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	return upload{contentType: writer.FormDataContentType(), body: body.Bytes()}
}

func postUpload(t *testing.T, h http.Handler, path string, form upload) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, path, bytes.NewReader(form.body))
	req.Header.Set("Content-Type", form.contentType)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// uploadBoth sends one form to both sides and compares the answer and the files
// each one's project kept.
func uploadBoth(t *testing.T, p *pair, path string, form upload, files ...string) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	want := postUpload(t, p.fromGo, path, form)
	got := postUpload(t, p.fromRust, path, form)
	if want.Code != got.Code {
		t.Fatalf("status: go %d, rust %d\n  go:   %s\n  rust: %s",
			want.Code, got.Code, want.Body, got.Body)
	}
	if a, b := want.Body.String(), got.Body.String(); a != b {
		t.Fatalf("body differs\n%s", differ(a, b))
	}
	for _, file := range files {
		fromGo, err := os.ReadFile(filepath.Join(p.goRoot, filepath.FromSlash(file)))
		if err != nil {
			t.Fatalf("the go side wrote no %s: %v", file, err)
		}
		fromRust, err := os.ReadFile(filepath.Join(p.rustRoot, filepath.FromSlash(file)))
		if err != nil {
			t.Fatalf("the rust side wrote no %s: %v", file, err)
		}
		if !bytes.Equal(fromGo, fromRust) {
			t.Fatalf("%s differs\n%s", file, differ(string(fromGo), string(fromRust)))
		}
	}
	return want, got
}

// pngBytes is a file of the kind an author drops into a post. The bytes are not
// a picture: nothing here decodes one, and what is compared is that they arrive
// whole.
func pngBytes() []byte {
	return []byte("\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x00IEND\xaeB`\x82")
}

// TestTheRustApiStoresAFileBesideItsItem is the upload the editor makes when a
// picture is dragged onto a post.
func TestTheRustApiStoresAFileBesideItsItem(t *testing.T) {
	p := newPairLike(t, 1, seedFixture)
	const id = "01J8KQ2P3R4S5T6V7W8X9YZF00"

	want, _ := uploadBoth(t, p, "/api/v1/contents/"+id+"/media",
		fileForm(t, "harbour.png", pngBytes()), "content/posts/fixture/harbour.png")
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	var stored struct {
		Name            string `json:"name"`
		Path            string `json:"path"`
		URL             string `json:"url"`
		Link            string `json:"link"`
		Size            int    `json:"size"`
		Type            string `json:"type"`
		LocationRemoved bool   `json:"location_removed"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &stored); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if stored.Name != "harbour.png" || stored.Path != "content/posts/fixture/harbour.png" {
		t.Fatalf("the file is stored under its own name beside the item: %+v", stored)
	}
	// A bundle publishes its files beside the page, so the markdown links one by
	// name alone and the site serves it under the page's address -- the page's
	// own URL, which is what the item says it is.
	page := getItem(t, p.fromGo, id).URL
	if stored.Link != "harbour.png" || stored.URL != page+"harbour.png" {
		t.Fatalf("a bundled file is linked by name: %+v, page %q", stored, page)
	}
	if stored.Size != len(pngBytes()) || stored.Type != "image/png" {
		t.Fatalf("the answer says how big the file is and what it is: %+v", stored)
	}
	if stored.LocationRemoved {
		t.Fatalf("a picture with no place in it says so: %+v", stored)
	}

	// And the bytes on disk are the bytes that were sent.
	for _, root := range []string{p.goRoot, p.rustRoot} {
		kept, err := os.ReadFile(filepath.Join(root, "content", "posts", "fixture", "harbour.png"))
		if err != nil {
			t.Fatal(err)
		}
		if !bytes.Equal(kept, pngBytes()) {
			t.Fatalf("%s stored other bytes than it was sent", root)
		}
	}

	// A second file of the same name is not written over the first: it takes the
	// next free name, so that the link the author already has still works.
	want, _ = uploadBoth(t, p, "/api/v1/contents/"+id+"/media",
		fileForm(t, "harbour.png", pngBytes()),
		"content/posts/fixture/harbour-2.png")
	if want.Code != http.StatusCreated {
		t.Fatalf("second upload: status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	if err := json.Unmarshal(want.Body.Bytes(), &stored); err != nil {
		t.Fatal(err)
	}
	if stored.Name != "harbour-2.png" || stored.Link != "harbour-2.png" ||
		stored.URL != page+"harbour-2.png" {
		t.Fatalf("a name already taken is suffixed: %+v", stored)
	}

	// Both files are listed afterwards, which is what the editor shows.
	for _, side := range []struct {
		name string
		h    http.Handler
	}{{"go", p.fromGo}, {"rust", p.fromRust}} {
		listed := call(t, side.h, http.MethodGet, "/api/v1/contents/"+id+"/media", nil)
		if listed.Code != http.StatusOK || !strings.Contains(listed.Body.String(), `"harbour-2.png"`) {
			t.Fatalf("%s does not list what it stored: %d %s", side.name, listed.Code, listed.Body)
		}
	}
	sameAnswer(t, p.fromGo, p.fromRust, "/api/v1/contents/"+id+"/media")
}

// TestTheRustApiStoresASitesOwnFile is the upload that belongs to no one item:
// a logo a theme setting names, which is published at the root of the site
// rather than beside a page.
func TestTheRustApiStoresASitesOwnFile(t *testing.T) {
	p := newPairLike(t, 1, nil)

	want, _ := uploadBoth(t, p, "/api/v1/media",
		fileForm(t, "mark.svg", []byte("<svg xmlns='http://www.w3.org/2000/svg'/>")),
		"static/uploads/mark.svg")
	if want.Code != http.StatusCreated {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}
	var stored struct {
		Name string `json:"name"`
		Path string `json:"path"`
		URL  string `json:"url"`
		Link string `json:"link"`
		Type string `json:"type"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &stored); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if stored.Path != "static/uploads/mark.svg" {
		t.Fatalf("a site's own file lives under static/uploads: %+v", stored)
	}
	// static/ is published at the root, so the link drops it.
	if stored.Link != "/uploads/mark.svg" || stored.URL != "/uploads/mark.svg" {
		t.Fatalf("a site's own file is linked at the root: %+v", stored)
	}
	if stored.Type != "image/svg+xml" {
		t.Fatalf("the answer says what the file is: %+v", stored)
	}

	// The site's own folder is shared with the items kept as single files, so a
	// second file of that name is suffixed there too.
	want, _ = uploadBoth(t, p, "/api/v1/media",
		fileForm(t, "mark.svg", []byte("<svg/>")), "static/uploads/mark-2.svg")
	if want.Code != http.StatusCreated {
		t.Fatalf("second upload: status = %d: %s", want.Code, want.Body)
	}
	if err := json.Unmarshal(want.Body.Bytes(), &stored); err != nil {
		t.Fatal(err)
	}
	if stored.Name != "mark-2.svg" || stored.Link != "/uploads/mark-2.svg" {
		t.Fatalf("a name already taken is suffixed: %+v", stored)
	}
}

// TestTheRustApiRefusesAnUploadItCannotStore compares the refusals: a kind the
// site does not host, a form with no file in it, a file too large, and an item
// nobody has.
func TestTheRustApiRefusesAnUploadItCannotStore(t *testing.T) {
	p := newPairLike(t, 1, seedFixture)
	const id = "01J8KQ2P3R4S5T6V7W8X9YZF00"

	// A kind the site will not host: a bundle is published from the site's own
	// origin, so an open list would make it a place to host anything.
	want, _ := uploadBoth(t, p, "/api/v1/contents/"+id+"/media",
		fileForm(t, "setup.exe", []byte("MZ")))
	if want.Code != http.StatusUnsupportedMediaType {
		t.Fatalf("status = %d, want %d: %s", want.Code, http.StatusUnsupportedMediaType, want.Body)
	}
	var refusal struct {
		Error struct {
			Code    string `json:"code"`
			Message string `json:"message"`
			Field   string `json:"field"`
		} `json:"error"`
	}
	if err := json.Unmarshal(want.Body.Bytes(), &refusal); err != nil {
		t.Fatalf("decode %s: %v", want.Body, err)
	}
	if refusal.Error.Field != "file" || refusal.Error.Code != "invalid_request" ||
		!strings.Contains(refusal.Error.Message, ".exe") {
		t.Fatalf("the refusal names the input it refused: %s", want.Body)
	}
	// The extension is folded before it is looked up, so a shouted one is the
	// same kind of file.
	want, _ = uploadBoth(t, p, "/api/v1/contents/"+id+"/media",
		fileForm(t, "shot.JPG", pngBytes()), "content/posts/fixture/shot.JPG")
	if want.Code != http.StatusCreated {
		t.Fatalf("an upper-case extension is the same kind: %d %s", want.Code, want.Body)
	}

	// A form with no file in it at all.
	want, _ = uploadBoth(t, p, "/api/v1/contents/"+id+"/media", valueForm(t, "not a file"))
	if want.Code != http.StatusBadRequest {
		t.Fatalf("no file: status = %d, want %d: %s", want.Code, http.StatusBadRequest, want.Body)
	}
	if !strings.Contains(want.Body.String(), `multipart form data under the name \"file\"`) {
		t.Fatalf("the refusal says how to send one: %s", want.Body)
	}

	// A file over the bound, which is 32 MiB.
	big := make([]byte, 33<<20)
	want, _ = uploadBoth(t, p, "/api/v1/contents/"+id+"/media", fileForm(t, "big.png", big))
	if want.Code != http.StatusRequestEntityTooLarge {
		t.Fatalf("too large: status = %d, want %d: %s",
			want.Code, http.StatusRequestEntityTooLarge, want.Body)
	}
	// And 32 MiB exactly is stored: the bound is the size a file may have.
	atLimit := make([]byte, 32<<20)
	want, _ = uploadBoth(t, p, "/api/v1/contents/"+id+"/media",
		fileForm(t, "at-limit.png", atLimit), "content/posts/fixture/at-limit.png")
	if want.Code != http.StatusCreated {
		t.Fatalf("32 MiB: status = %d, want %d: %s", want.Code, http.StatusCreated, want.Body)
	}

	// An id nobody has.
	want, _ = uploadBoth(t, p, "/api/v1/contents/01J8KQ2P3R4S5T6V7W8X9YZQ99/media",
		fileForm(t, "harbour.png", pngBytes()))
	if want.Code != http.StatusNotFound {
		t.Fatalf("an id nobody has: status = %d, want %d: %s",
			want.Code, http.StatusNotFound, want.Body)
	}
	if !strings.Contains(want.Body.String(), "content: not found") {
		t.Fatalf("the refusal says what was not found: %s", want.Body)
	}
}
