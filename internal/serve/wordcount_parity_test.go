package serve_test

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// The word count is the first route whose request is a document rather than a
// path: the studio posts the draft it is holding, unsaved, and gets back the
// number the page would show. Nothing is stored, so both implementations can be
// asked about the same project one after the other -- what they are answering
// about is the body in the request, not the disk.
//
// The count is the markdown reading of the body (the Go side counts the rendered
// page, which is the same number for a body without the theme's shortcodes in
// it), so the corpus below is the one that asked the same questions of
// `markdown.Skim`: headings, lists, tables, quotes, footnotes, CJK, and a body
// that is long enough to be cut.

// countOf posts a draft and hands back the answer.
func countOf(t *testing.T, h http.Handler, body string) *httptest.ResponseRecorder {
	t.Helper()
	req := httptest.NewRequest(http.MethodPost, "/api/v1/wordcount", strings.NewReader(body))
	req.Header.Set("Content-Type", "application/json")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	return rec
}

// sameCount posts the same draft to both and compares the whole answer.
func sameCount(t *testing.T, fromGo, fromRust http.Handler, body string) {
	t.Helper()
	sameRecorded(t, "POST /api/v1/wordcount "+body, countOf(t, fromGo, body), countOf(t, fromRust, body))
}

// wantsWords is the harness's own check: two implementations that both answered
// zero would agree, and a corpus that never asked about words would not notice.
func wantsWords(t *testing.T, h http.Handler, body string, words int) {
	t.Helper()
	rec := countOf(t, h, body)
	if rec.Code != http.StatusOK {
		t.Fatalf("%s: %d %s", body, rec.Code, rec.Body)
	}
	var counted struct {
		Words int `json:"words"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &counted); err != nil {
		t.Fatalf("%s: %v %s", body, err, rec.Body)
	}
	if counted.Words != words {
		t.Fatalf("%s: go counted %d, the corpus says %d", body, counted.Words, words)
	}
}

func draftBody(body string) string {
	encoded, err := json.Marshal(map[string]string{
		"kind":   "post",
		"title":  "A draft",
		"status": "draft",
		"body":   body,
	})
	if err != nil {
		panic(err)
	}
	return string(encoded)
}

func TestTheRustApiCountsWordsAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, case_ := range []struct {
		body  string
		words int
	}{
		{"One.", 1},
		{"# A heading\n\nTwo words.", 4},
		{"A paragraph.\n\nAnother one.", 4},
		{"- one\n- two\n- three", 3},
		{"| a | b |\n| - | - |\n| c | d |\n| e | f |", 6},
		{"> A quoted line.", 3},
		{"A `code span` and *emphasis* here.", 6},
		{"```\nnot words at all\n```\n\nAfter.", 1},
		{"Word[^1] and more.\n\n[^1]: A footnote.", 5},
		{"Term\n: A definition.", 3},
		{"# 标题\n\n中文内容，七个词。", 9},
		{"Text with <!--more--> an excerpt.", 4},
		{"<!--more-->\n\nEverything after.", 2},
		{"A line\nand another.", 4},
		{"`<b>literal</b>` is code.", 3},
	} {
		wantsWords(t, fromGo, draftBody(case_.body), case_.words)
		sameCount(t, fromGo, fromRust, draftBody(case_.body))
	}
}

// A body out of the project itself: the whole point of the endpoint is that the
// number matches the page the site will render, so a synthetic paragraph alone
// would be the wrong corpus to trust.
func TestTheRustApiCountsARealPageAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 3)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	listed := call(t, fromGo, http.MethodGet, "/api/v1/contents", nil)
	if listed.Code != http.StatusOK {
		t.Fatalf("list the project: %d %s", listed.Code, listed.Body)
	}
	var page struct {
		Items []struct {
			ID   string `json:"id"`
			Body string `json:"body"`
		} `json:"items"`
	}
	if err := json.Unmarshal(listed.Body.Bytes(), &page); err != nil {
		t.Fatalf("read the listing: %v %s", err, listed.Body)
	}
	if len(page.Items) == 0 {
		t.Fatal("the project has no pages to count")
	}

	asked := 0
	for _, item := range page.Items {
		one := call(t, fromGo, http.MethodGet, "/api/v1/contents/"+item.ID, nil)
		if one.Code != http.StatusOK {
			t.Fatalf("%s: %d %s", item.ID, one.Code, one.Body)
		}
		var full struct {
			Body string `json:"body"`
		}
		if err := json.Unmarshal(one.Body.Bytes(), &full); err != nil {
			t.Fatalf("%s: %v %s", item.ID, err, one.Body)
		}
		if strings.TrimSpace(full.Body) == "" {
			continue
		}
		sameCount(t, fromGo, fromRust, draftBody(full.Body))
		asked++
	}
	if asked == 0 {
		t.Fatal("no page had a body to count")
	}
}

// And what neither side will read. A refusal is compared as closely as an
// answer: the status, and the sentence, which is what a client shows an author
// whose editor sent something the server cannot read.
func TestTheRustApiRefusesABadDraftAsTheGoSideDoes(t *testing.T) {
	root := newProject(t, 2)
	rust := rustImpl(t, root)

	fromGo := newServer(t, root, serve.Options{Admin: true}).Handler()
	fromRust := newServer(t, root, serve.Options{Admin: true, APIUpstream: rust}).Handler()

	for _, body := range []string{
		// The shape of the document.
		"",
		"   ",
		"[]",
		"5",
		`"a draft"`,
		"null",
		`{"kind":"post"}{"kind":"post"}`,
		`{"kind":"post"}x`,
		// One field at a time.
		`{"kind":1}`,
		`{"title":[]}`,
		`{"body":{}}`,
		`{"slug":true}`,
		`{"status":1}`,
		`{"locale":1}`,
		`{"aliases":"a"}`,
		`{"aliases":[1]}`,
		`{"taxonomies":"a"}`,
		`{"taxonomies":{"tags":"a"}}`,
		`{"taxonomies":{"tags":[1]}}`,
		`{"meta":[1]}`,
		`{"nope":1}`,
		`{"kind":"post","nope":1}`,
		// The order two faults are reported in.
		`{"title":[],"kind":1}`,
		`{"kind":1,"title":[]}`,
		// And a moment, which has a reader of its own.
		`{"published_at":123}`,
		`{"published_at":"x"}`,
		`{"published_at":""}`,
		`{"published_at":"2026-13-01T00:00:00Z"}`,
		`{"published_at":"2026-02-30T00:00:00Z"}`,
		`{"published_at":"2026-01-02"}`,
		`{"published_at":"2026-01-02T03:04:05"}`,
		`{"published_at":"2026-01-02T03:04:05+11"}`,
		`{"published_at":"2026-01-02T03:04:05Zx"}`,
		`{"published_at":"2026-01-02T24:00:00Z"}`,
	} {
		sameCount(t, fromGo, fromRust, body)
	}

	// A draft that carries a moment is read, and counted: the acceptance above
	// would also pass if both refused every timestamp.
	accepted := []string{
		`{"published_at":"2026-01-02T03:04:05Z","body":"One two."}`,
		`{"published_at":"2026-01-02T03:04:05.123456789Z","body":"One two."}`,
		`{"published_at":"2026-01-02T03:04:05+24:00","body":"One two."}`,
		`{"published_at":null,"body":"One two."}`,
	}
	for _, body := range accepted {
		if rec := countOf(t, fromGo, body); rec.Code != http.StatusOK {
			t.Fatalf("%s: %d %s", body, rec.Code, rec.Body)
		}
		sameCount(t, fromGo, fromRust, body)
	}
}
