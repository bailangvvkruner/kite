package serve_test

import (
	"fmt"
	"io"
	"net/http"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/serve"
)

// A kind may say it is read by weight rather than by date, which is how a
// documentation folder is ordered: the front matter numbers the pages and the
// numbering decides the listing, and which page is "previous" to which.
//
// The rule is Hugo's, and the Go side's `byWeight`: a page that gives a weight
// comes before one that gives none, smallest first, and two pages that tie are
// ordered by title and then by id so that a site builds the same bytes twice.
// The three parts that can be got wrong are compared here -- the listing, the
// neighbours, and the case where a kind says neither.
func TestTheRustServerReadsAWeightedKindAsTheGoSideDoes(t *testing.T) {
	root := weightedProject(t)
	rust := rustImpl(t, root)
	// The URL names the API root, since that is what a server forwards to it;
	// the pages it draws are beside it, on the same origin.
	origin := strings.TrimSuffix(rust.String(), "/api/v1")
	fromGo := newServer(t, root, serve.Options{}).Handler()

	// The listing, in the order a reader meets the pages.
	want := call(t, fromGo, http.MethodGet, "/docs/", nil)
	if want.Code != http.StatusOK {
		t.Fatalf("the Go side does not list the folder: %d %s", want.Code, want.Body)
	}
	if got := listingOrder(want.Body.String()); !sameSlugs(got, weightedOrder) {
		t.Fatalf("the fixture does not list by weight: %v", got)
	}
	// And the same order from the implementation that is being moved.
	listed := getPage(t, origin+"/docs/")
	if got := listingOrder(listed); !sameSlugs(got, weightedOrder) {
		t.Fatalf("the rust side lists %v, want %v, and answered %s", got, weightedOrder, head(listed))
	}

	// Each page's neighbours: previous is the smaller weight, next the larger,
	// and the ends have one each.
	for _, c := range weightedNeighbours {
		page := getPage(t, origin+"/docs/"+c.slug+"/")
		for _, direction := range []struct{ rel, slug string }{
			{"prev", c.prev},
			{"next", c.next},
		} {
			linked := strings.Contains(page, `rel="`+direction.rel+`" href="/docs/`+direction.slug+`/"`)
			switch {
			case direction.slug == "" && linked:
				t.Fatalf("%s has a %s page and should not", c.slug, direction.rel)
			case direction.slug != "" && !linked:
				t.Fatalf("%s does not say its %s page is %s", c.slug, direction.rel, direction.slug)
			}
		}
	}
}

// A kind that leaves the order out is a blog: newest first, and read from the
// oldest. The same fixture with nothing but the order removed proves the
// default did not come along with the feature.
func TestAKindWithoutAnOrderStaysABlog(t *testing.T) {
	root := weightedProject(t)
	writeFile(t, root, "kite.yaml", strings.Replace(weightedConfig, "  order: weight\n", "", 1))
	rust := rustImpl(t, root)
	origin := strings.TrimSuffix(rust.String(), "/api/v1")
	fromGo := newServer(t, root, serve.Options{}).Handler()

	want := call(t, fromGo, http.MethodGet, "/docs/", nil)
	if want.Code != http.StatusOK {
		t.Fatalf("the Go side does not list the folder: %d %s", want.Code, want.Body)
	}
	newest := listingOrder(want.Body.String())
	if sameSlugs(newest, weightedOrder) {
		t.Fatalf("the unweighted fixture lists by weight anyway: %v", newest)
	}
	listed := getPage(t, origin+"/docs/")
	if got := listingOrder(listed); !sameSlugs(got, newest) {
		t.Fatalf("the rust side lists %v, the Go side %v, and answered %s", got, newest, head(listed))
	}
}

// The order the weight fixture reads in, smallest first, and the page that
// gives no weight after all of them.
var weightedOrder = []string{"bravo", "delta", "alpha", "charlie"}

// Where each page sits between its neighbours.
var weightedNeighbours = []struct {
	slug, prev, next string
}{
	{"bravo", "", "delta"},
	{"delta", "bravo", "alpha"},
	{"alpha", "delta", "charlie"},
	{"charlie", "alpha", ""},
}

const weightedConfig = `site:
  title: Order Probe
  description: Which page comes first.
  baseURL: https://example.com
  language: en
content:
  types:
    - kind: doc
      dir: docs
      order: weight
`

// weightedProject is a site whose one kind is ordered by weight, with a page
// of each interesting shape: the smallest weight, a middle one, a larger one,
// and a page that gives no weight at all.
func weightedProject(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	writeFile(t, root, "kite.yaml", weightedConfig)
	pages := []struct {
		slug, title string
		day         int
		extra       string
	}{
		{"alpha", "Alpha", 1, "weight: 20\n"},
		{"bravo", "Bravo", 2, "weight: 5\n"},
		{"charlie", "Charlie", 3, ""},
		{"delta", "Delta", 4, "weight: 10\n"},
	}
	for i, page := range pages {
		body := fmt.Sprintf(`---
id: 01J8KQ2P3R4S5T6V7W8X9ZA%02d
title: %s
slug: %s
status: published
published_at: 2026-01-%02dT00:00:00Z
%s---

# %s

%s.
`, i, page.title, page.slug, page.day, page.extra, page.title, page.title)
		writeFile(t, root, filepath.ToSlash(filepath.Join("content", "docs", page.slug+".md")), body)
	}
	return root
}

// getPage asks one address and reads the whole answer.
func getPage(t *testing.T, url string) string {
	t.Helper()
	answer, err := http.Get(url)
	if err != nil {
		t.Fatalf("ask %s: %v", url, err)
	}
	defer answer.Body.Close()
	body, err := io.ReadAll(answer.Body)
	if err != nil {
		t.Fatalf("read %s: %v", url, err)
	}
	return string(body)
}

// listingOrder is the slugs a list page links to, in the order they first
// appear: a page that links an item twice -- its title and its "read more" --
// still names one item.
func listingOrder(page string) []string {
	found := regexp.MustCompile(`href="/docs/([a-z]+)/"`).FindAllStringSubmatch(page, -1)
	seen := make(map[string]bool, len(found))
	order := make([]string, 0, len(found))
	for _, match := range found {
		if seen[match[1]] {
			continue
		}
		seen[match[1]] = true
		order = append(order, match[1])
	}
	return order
}

func sameSlugs(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// head is the opening of an answer, for telling one wrong page from another.
func head(page string) string {
	if len(page) > 600 {
		return page[:600]
	}
	return page
}
