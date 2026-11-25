package serve_test

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"net/textproto"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// The two things a person changes about themselves are the last writes on the
// account: the name and address they are shown by, and the picture beside them.
// They are one batch because they share the file they are kept in and the
// answer they give back -- the studio's whole menu, the same document a read
// returns -- and because the picture is the only route in the API that answers
// a range: the Go side hands it to `http.ServeContent`, which is a whole set of
// conditional answers a server that only knows how to send bytes does not give.
//
// The profile is compared by the file it leaves behind as well as by its
// answer, since the two implementations have to be able to read each other's.
// The moment it was written is the one value two saves cannot share.

func TestTheRustApiStoresAProfileAsTheGoSideDoes(t *testing.T) {
	p := newPair(t, 1)

	cases := []struct {
		what, body string
		status     int
		field      string
	}{
		// The two values the form carries.
		{"a name and an address", `{"name":"Ada","email":"ada@example.com"}`, http.StatusOK, ""},
		// Trimmed, because a form field is a text box and a stray space is not a
		// value.
		{"a name and an address with room around them",
			`{"name":"  Ada Lovelace  ","email":" ada@example.com "}`, http.StatusOK, ""},
		// Both optional: a studio with no name shows none.
		{"nothing at all", `{}`, http.StatusOK, ""},
		// A document of nothing, which Go reads as a body with no fields in it.
		{"a document of null", `null`, http.StatusOK, ""},
		// An address with no dot in the domain is one, and so is a domain
		// literal; a second name in it is not, and neither is a domain that is
		// not an address.
		{"an address at a bare host", `{"name":"Ada","email":"ada@example"}`, http.StatusOK, ""},
		{"an address in a literal", `{"name":"Ada","email":"ada@[127.0.0.1]"}`, http.StatusOK, ""},
		{"a display name in the address", `{"name":"Ada","email":"Ada <ada@example.com>"}`,
			http.StatusBadRequest, "email"},
		{"an address whose domain is not one", `{"name":"Ada","email":"ada@[::1]"}`,
			http.StatusBadRequest, "email"},
		{"an address with no at", `{"name":"Ada","email":"ada"}`, http.StatusBadRequest, "email"},
		{"an address with a trailing dot", `{"name":"Ada","email":"ada@example.com."}`,
			http.StatusBadRequest, "email"},
		{"an address with two dots", `{"name":"Ada","email":"ada..lovelace@example.com"}`,
			http.StatusBadRequest, "email"},
		// A name is one line, and at most as long as the narrowest place it is
		// shown in.
		{"a name with a control character in it", `{"name":"Ada\u0007","email":""}`,
			http.StatusBadRequest, "name"},
		{"a name one character too long", `{"name":"` + strings.Repeat("a", 65) + `","email":""}`,
			http.StatusBadRequest, "name"},
		{"a name of exactly the longest", `{"name":"` + strings.Repeat("a", 64) + `","email":""}`,
			http.StatusOK, ""},
		// A field the route does not have is named rather than dropped.
		{"a field nobody knows", `{"name":"Ada","email":"","nickname":"ada"}`,
			http.StatusBadRequest, ""},
		{"two documents in one body", `{"name":"Ada"}{"name":"Grace"}`,
			http.StatusBadRequest, ""},
	}

	for _, one := range cases {
		want, got := sendBoth(t, p, http.MethodPut, "/api/v1/account/profile", one.body)
		if want.Code != one.status {
			t.Fatalf("%s: go answered %d, want %d: %s", one.what, want.Code, one.status, want.Body)
		}
		sameRecorded(t, one.what, want, got)
		if one.field != "" && !strings.Contains(want.Body.String(), `"field":"`+one.field+`"`) {
			t.Fatalf("%s: the refusal does not name %q: %s", one.what, one.field, want.Body)
		}
		// Whether the save was refused or accepted, the two projects have to be
		// holding the same profile afterwards: a refusal that wrote half of one
		// would pass the comparison above and show up at the next read.
		sameProfileOnDisk(t, p, one.what)
	}

	// What the form sent is what the save left: both sides answer with the
	// document a read gives, and it carries the new values.
	want, got := sendBoth(t, p, http.MethodPut, "/api/v1/account/profile",
		`{"name":"Grace Hopper","email":"grace@example.com"}`)
	sameRecorded(t, "the last save", want, got)
	if !strings.Contains(got.Body.String(), `"name":"Grace Hopper","email":"grace@example.com"`) {
		t.Fatalf("the answer does not carry what was saved: %s", got.Body)
	}
	sameAnswer(t, p.fromGo, p.fromRust, "/api/v1/account")
}

// sameProfileOnDisk compares the stored profile on both sides, with the moment
// it was written left out: two saves one after the other cannot share one, so
// the shape of a moment is compared on its own instead.
func sameProfileOnDisk(t *testing.T, p *pair, what string) {
	t.Helper()
	fromGo, fromRust := storedProfileOf(t, p.goRoot), storedProfileOf(t, p.rustRoot)
	if fromGo == "" && fromRust == "" {
		return
	}
	// One shape, whichever implementation wrote it: a UTC moment, with the
	// fraction of a second left off when it is zero.
	moment := regexp.MustCompile(`"updated_at": "(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z)"`)
	for _, one := range []struct{ side, text string }{{"go", fromGo}, {"rust", fromRust}} {
		if !moment.MatchString(one.text) {
			t.Fatalf("%s: the moment the %s side wrote is not one: %s", what, one.side, one.text)
		}
	}
	blank := regexp.MustCompile(`"updated_at": "[^"]*"`)
	if a, b := blank.ReplaceAllString(fromGo, `"updated_at": "moment"`),
		blank.ReplaceAllString(fromRust, `"updated_at": "moment"`); a != b {
		t.Fatalf("%s: the stored profiles differ\n  go:\n%s\n  rust:\n%s", what, a, b)
	}
}

// storedProfileOf reads the profile file as it was written, or nothing when no
// save has written one yet.
func storedProfileOf(t *testing.T, root string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, ".kite", "secrets", "profile.json"))
	if os.IsNotExist(err) {
		return ""
	}
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func TestTheRustApiStoresAPictureAsTheGoSideDoes(t *testing.T) {
	p := newPair(t, 1)

	// One picture of each kind a browser shows without running anything, and
	// the two that are refused: SVG, which can carry script, and a file that is
	// not a picture at all.
	pictures := []struct {
		what     string
		data     []byte
		status   int
		problem  string
		filename string
	}{
		{"a PNG", aPNG(), http.StatusOK, "", "a.png"},
		{"a JPEG", []byte{0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 'J', 'F', 'I', 'F'},
			http.StatusOK, "", "a.jpg"},
		{"a GIF", []byte("GIF89a\x01\x00\x01\x00\x00\x00\x00;"), http.StatusOK, "", "a.gif"},
		{"a WebP", append([]byte("RIFF\x24\x00\x00\x00WEBPVP8 "), make([]byte, 16)...),
			http.StatusOK, "", "a.webp"},
		{"an SVG", []byte(`<svg xmlns="http://www.w3.org/2000/svg"><script/></svg>`),
			http.StatusUnsupportedMediaType, "a picture has to be PNG, JPEG, GIF or WebP", "a.svg"},
		{"a text file", []byte("not a picture"), http.StatusUnsupportedMediaType,
			"a picture has to be PNG, JPEG, GIF or WebP", "a.txt"},
	}

	for _, one := range pictures {
		body, contentType := uploadBody(t, "file", one.filename, one.data)
		want, got := sendMultipart(t, p, http.MethodPut, "/api/v1/account/avatar", contentType, body)
		if want.Code != one.status {
			t.Fatalf("%s: go answered %d, want %d: %s", one.what, want.Code, one.status, want.Body)
		}
		sameRecorded(t, one.what, want, got)
		if one.problem != "" && !strings.Contains(want.Body.String(), one.problem) {
			t.Fatalf("%s: the refusal does not say %q: %s", one.what, one.problem, want.Body)
		}
		// The bytes are the contract: a picture stored differently would be
		// served under a different type by the same rule.
		sameAvatarOnDisk(t, p, one.what)
		if one.status != http.StatusOK {
			continue
		}
		if !strings.Contains(want.Body.String(), `"avatar":"/api/v1/account/avatar?v=`) {
			t.Fatalf("%s: the answer offers no picture: %s", one.what, want.Body)
		}
		// And the picture itself, named by what it holds: the same address, the
		// same type, the same bytes.
		samePictureAnswer(t, one.what, pictureOf(t, p.fromGo, nil), pictureOf(t, p.fromRust, nil))
	}

	// A part named something else is not the picture, and neither is a form
	// field that happens to be called `file`: the file is what is missing, and
	// the answer names the field the form has to use.
	for _, one := range []struct{ what, name, filename string }{
		{"a part under another name", "avatar", "a.png"},
		{"a field instead of a file", "file", ""},
	} {
		body, contentType := uploadBody(t, one.name, one.filename, aPNG())
		want, got := sendMultipart(t, p, http.MethodPut, "/api/v1/account/avatar", contentType, body)
		if want.Code != http.StatusBadRequest {
			t.Fatalf("%s: go answered %d: %s", one.what, want.Code, want.Body)
		}
		sameRecorded(t, one.what, want, got)
		if !strings.Contains(want.Body.String(), `"field":"file"`) {
			t.Fatalf("%s: the refusal does not name the file: %s", one.what, want.Body)
		}
	}

	// A body that is not a form at all is the same refusal, since the picture
	// the form had to carry is what is missing.
	want, got := sendBothAs(t, p, http.MethodPut, "/api/v1/account/avatar",
		"application/json", `{"file":"a.png"}`)
	if want.Code != http.StatusBadRequest {
		t.Fatalf("a body that is not a form was answered %d: %s", want.Code, want.Body)
	}
	sameRecorded(t, "a body that is not a form", want, got)

	// One picture of the largest size there may be, and then one byte more. The
	// large one is what the conditional answers are asked about, because a range
	// of a large picture is what a browser actually asks for.
	picture := append(aPNG(), make([]byte, (1<<20)-len(aPNG()))...)
	body, contentType := uploadBody(t, "file", "big.png", picture)
	want, got = sendMultipart(t, p, http.MethodPut, "/api/v1/account/avatar", contentType, body)
	if want.Code != http.StatusOK {
		t.Fatalf("a picture of the largest size was answered %d: %s", want.Code, want.Body)
	}
	sameRecorded(t, "a picture of the largest size", want, got)
	sameAvatarOnDisk(t, p, "a picture of the largest size")

	// One byte over, and then a body over the limit before the picture is even
	// looked at: both are refused the same way, and neither takes the working
	// picture away.
	for _, one := range []struct {
		what string
		data []byte
	}{
		{"a picture one byte too large", append(picture, 0)},
		{"a body larger than a whole form may be", append(aPNG(), make([]byte, (1<<20)+(1<<16))...)},
	} {
		body, contentType := uploadBody(t, "file", "big.png", one.data)
		want, got := sendMultipart(t, p, http.MethodPut, "/api/v1/account/avatar", contentType, body)
		if want.Code != http.StatusRequestEntityTooLarge {
			t.Fatalf("%s: go answered %d: %s", one.what, want.Code, want.Body)
		}
		sameRecorded(t, one.what, want, got)
		if !strings.Contains(want.Body.String(), "the picture is too large") {
			t.Fatalf("%s: the refusal does not say so: %s", one.what, want.Body)
		}
		sameAvatarOnDisk(t, p, one.what)
	}

	// The picture as it is served, which is the part of this route that is not a
	// plain read: the whole of it, a range of it, and the answers to the names a
	// caller already holds.
	etag := `"` + versionOf(picture) + `"`
	rangeCases := []struct {
		what    string
		headers map[string]string
		status  int
	}{
		{"the whole picture", nil, http.StatusOK},
		{"the first four bytes", map[string]string{"Range": "bytes=0-3"}, http.StatusPartialContent},
		{"the last four bytes", map[string]string{"Range": "bytes=-4"}, http.StatusPartialContent},
		{"a range past the end", map[string]string{"Range": "bytes=8-99"}, http.StatusPartialContent},
		{"a range that starts past the end",
			map[string]string{"Range": fmt.Sprintf("bytes=%d-", len(picture))},
			http.StatusRequestedRangeNotSatisfiable},
		{"a range that runs backwards", map[string]string{"Range": "bytes=5-1"},
			http.StatusRequestedRangeNotSatisfiable},
		{"a range in something other than bytes", map[string]string{"Range": "items=0-1"},
			http.StatusRequestedRangeNotSatisfiable},
		{"a name the caller already holds", map[string]string{"If-None-Match": etag},
			http.StatusNotModified},
		{"a weak name the caller already holds", map[string]string{"If-None-Match": "W/" + etag},
			http.StatusNotModified},
		{"a name the picture does not have", map[string]string{"If-None-Match": `"nope"`},
			http.StatusOK},
		{"a demand for a name it does not have", map[string]string{"If-Match": `"nope"`},
			http.StatusPreconditionFailed},
		{"a demand for the name it has", map[string]string{"If-Match": etag}, http.StatusOK},
		{"a range of the picture the caller was told about",
			map[string]string{"Range": "bytes=0-3", "If-Range": etag}, http.StatusPartialContent},
		{"a range of a picture the caller was not told about",
			map[string]string{"Range": "bytes=0-3", "If-Range": `"nope"`}, http.StatusOK},
	}

	for _, one := range rangeCases {
		want := pictureOf(t, p.fromGo, one.headers)
		got := pictureOf(t, p.fromRust, one.headers)
		if want.Code != one.status {
			t.Fatalf("%s: go answered %d, want %d: %s", one.what, want.Code, one.status, want.Body)
		}
		samePictureAnswer(t, one.what, want, got)
	}

	// A range is the bytes at that offset and nothing else: an answer that said
	// 206 and sent the whole picture would pass a comparison of the status.
	ranged := pictureOf(t, p.fromRust, map[string]string{"Range": "bytes=1-3"})
	if body := ranged.Body.Bytes(); !bytes.Equal(body, picture[1:4]) {
		t.Fatalf("a range from 1 to 3 is %q, want %q", body, picture[1:4])
	}
	if got := ranged.Header().Get("Content-Range"); got != fmt.Sprintf("bytes 1-3/%d", len(picture)) {
		t.Fatalf("a range from 1 to 3 is labelled %q", got)
	}
	if got := ranged.Header().Get("Accept-Ranges"); got != "bytes" {
		t.Fatalf("a rangeable picture is accepted as %q", got)
	}

	// Two ranges in one request are not spliced here: the Go side answers them
	// with a boundary it picks at random, which no two servers can agree on, and
	// nothing a browser does asks for two. Recorded as the one thing this route
	// answers differently, and the whole picture is what it sends instead.
	want = pictureOf(t, p.fromGo, map[string]string{"Range": "bytes=0-1,4-5"})
	got = pictureOf(t, p.fromRust, map[string]string{"Range": "bytes=0-1,4-5"})
	if want.Code != http.StatusPartialContent || got.Code != http.StatusOK {
		t.Fatalf("two ranges were answered %d by go and %d by rust", want.Code, got.Code)
	}
	if !bytes.Equal(got.Body.Bytes(), picture) {
		t.Fatalf("two ranges were answered with %d bytes, want the whole picture", got.Body.Len())
	}

	// And the picture taken away: the studio's answer, both projects on disk,
	// and the address that stops working.
	want, got = sendBoth(t, p, http.MethodDelete, "/api/v1/account/avatar", "")
	sameRecorded(t, "the picture taken away", want, got)
	if strings.Contains(want.Body.String(), `"avatar"`) {
		t.Fatalf("a taken-away picture is still offered: %s", want.Body)
	}
	sameAvatarOnDisk(t, p, "the picture taken away")
	if gone := pictureOf(t, p.fromRust, nil); gone.Code != http.StatusNotFound {
		t.Fatalf("a taken-away picture answered %d: %s", gone.Code, gone.Body)
	}
	// Taking away what is not there is the state that was asked for.
	want, got = sendBoth(t, p, http.MethodDelete, "/api/v1/account/avatar", "")
	sameRecorded(t, "the picture taken away twice", want, got)
}

// sameAvatarOnDisk compares the stored picture byte for byte, or its absence.
func sameAvatarOnDisk(t *testing.T, p *pair, what string) {
	t.Helper()
	fromGo, fromRust := storedAvatarOf(t, p.goRoot), storedAvatarOf(t, p.rustRoot)
	if !bytes.Equal(fromGo, fromRust) {
		t.Fatalf("%s: the stored pictures differ: go %d bytes, rust %d bytes",
			what, len(fromGo), len(fromRust))
	}
}

// storedAvatarOf reads the stored picture, or nothing when there is none.
func storedAvatarOf(t *testing.T, root string) []byte {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(root, ".kite", "secrets", "avatar"))
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		t.Fatal(err)
	}
	return data
}

// versionOf names a picture the way both sides name it: twelve hex characters of
// its digest, which is what the address in the studio's menu carries.
func versionOf(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:6])
}

// samePictureAnswer compares two answers about a picture: the status, the type,
// the name it is held under, the range it is answered as, and the bytes.
//
// The length is compared only where a body was sent: Go answers a 304, a 412 and
// a 416 with a length it deleted, while the same answer coming through the port
// behind the front carries the one its server put on the wire.
func samePictureAnswer(t *testing.T, what string, want, got *httptest.ResponseRecorder) {
	t.Helper()
	if want.Code != got.Code {
		t.Fatalf("%s: status: go %d, rust %d\n  go:   %s\n  rust: %s",
			what, want.Code, got.Code, want.Body, got.Body)
	}
	for _, header := range []string{
		"Content-Type", "Cache-Control", "ETag", "Accept-Ranges", "Content-Range",
		"X-Content-Type-Options", "Content-Security-Policy",
	} {
		if a, b := want.Header().Get(header), got.Header().Get(header); a != b {
			t.Fatalf("%s: %s: go %q, rust %q", what, header, a, b)
		}
	}
	if a, b := want.Body.String(), got.Body.String(); a != b {
		t.Fatalf("%s: body differs\n%s", what, differ(a, b))
	}
	if want.Code == http.StatusOK || want.Code == http.StatusPartialContent {
		if a, b := want.Header().Get("Content-Length"), got.Header().Get("Content-Length"); a != b {
			t.Fatalf("%s: Content-Length: go %q, rust %q", what, a, b)
		}
	}
}

// pictureOf asks one side for the picture with the headers a browser would send.
func pictureOf(t *testing.T, h http.Handler, headers map[string]string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodGet, "/api/v1/account/avatar", nil)
	for name, value := range headers {
		req.Header.Set(name, value)
	}
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// sendBoth sends one JSON request to both sides and hands back what each
// answered.
func sendBoth(t *testing.T, p *pair, method, path, body string) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	return sendBothAs(t, p, method, path, "application/json", body)
}

// sendBothAs is sendBoth with the type of the body chosen by the case.
func sendBothAs(
	t *testing.T, p *pair, method, path, contentType, body string,
) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	return recorded(t, p.fromGo, method, path, contentType, body),
		recorded(t, p.fromRust, method, path, contentType, body)
}

// sendMultipart sends one form of bytes to both sides, unchanged: a boundary is
// part of the body it describes, so the same bytes are what both are asked.
func sendMultipart(
	t *testing.T, p *pair, method, path, contentType string, body []byte,
) (*httptest.ResponseRecorder, *httptest.ResponseRecorder) {
	t.Helper()
	send := func(h http.Handler) *httptest.ResponseRecorder {
		req := httptest.NewRequest(method, path, bytes.NewReader(body))
		req.Header.Set("Content-Type", contentType)
		rec := httptest.NewRecorder()
		h.ServeHTTP(rec, req)
		return rec
	}
	return send(p.fromGo), send(p.fromRust)
}

// recorded sends one request with a body of text.
func recorded(t *testing.T, h http.Handler, method, path, contentType, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(method, path, strings.NewReader(body))
	req.Header.Set("Content-Type", contentType)
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// uploadBody writes one file part the way a browser writes it: one part, under
// the name the route reads, with the file name the picker supplied.
func uploadBody(t *testing.T, name, filename string, data []byte) ([]byte, string) {
	t.Helper()
	var body bytes.Buffer
	form := multipart.NewWriter(&body)
	headers := textproto.MIMEHeader{}
	disposition := fmt.Sprintf(`form-data; name=%q`, name)
	if filename != "" {
		disposition += fmt.Sprintf(`; filename=%q`, filename)
	}
	headers.Set("Content-Disposition", disposition)
	part, err := form.CreatePart(headers)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := part.Write(data); err != nil {
		t.Fatal(err)
	}
	if err := form.Close(); err != nil {
		t.Fatal(err)
	}
	return body.Bytes(), form.FormDataContentType()
}
