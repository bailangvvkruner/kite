package config_test

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"testing"

	"github.com/kite-plus/kite/internal/config"
	"github.com/kite-plus/kite/internal/schema"
)

// kite.yaml is the first thing the Rust implementation can resolve on its own:
// it needs neither the renderer nor the index, and every later slice is stated
// in terms of the values it produces. So the two sides have to agree on the
// whole of it — not only the keys a project wrote, but the ones it left out,
// because the defaults are half of what a site is.
//
// This file owns the Go half of the dump; rust/crates/kite-site owns the other.
// Neither half is a contract a user can depend on. The contract is the site the
// two sides build from it.
func TestTheRustConfigIsTheSameConfig(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN=rust/target/debug/kite-site to compare configurations")
	}

	for _, tc := range []struct {
		name string
		yaml string
		env  map[string]string
	}{
		{
			// Nothing but the marker file: every value in the dump is a default.
			name: "bare",
			yaml: "site:\n  title: A Kite site\n",
		},
		{
			name: "defaults-not-written",
			yaml: "site:\n  title: Bare\ntheme:\n  name: paper\n",
		},
		{
			name: "everything",
			yaml: strings.Join([]string{
				"site:",
				"  title: 风筝",
				"  description: \"A site with 中文 and \\\"quotes\\\"\"",
				"  baseURL: https://example.test/blog/",
				"  language: zh-CN",
				"  author: An Author",
				"  keywords: Go, CMS，静态、Go",
				"  timezone: Asia/Shanghai",
				"  noindex: true",
				"  headHTML: '<script defer src=\"/a.js\"></script>'",
				"  footerHTML: |",
				"    <p>one",
				"    two</p>",
				"  params:",
				"    nested:",
				"      ratio: 1.5",
				"      count: 3",
				"      on: true",
				"      nothing: null",
				"      list: [a, 2, b]",
				"content:",
				"  store: file",
				"  dir: content",
				"  defaultCategory: 笔记",
				"theme:",
				"  name: paper",
				"  settings:",
				"    accent: \"#0af\"",
				"    wide: false",
				"markdown:",
				"  unsafeHTML: true",
				"  typographer: true",
				"  hardWraps: true",
				"  highlightTheme: monokai",
				"build:",
				"  output: dist",
				"  urlStyle: extension",
				"  pageSize: 25",
				"  pagination:",
				"    home: 5",
				"    term: 0",
				"  minify: true",
				"  sitemap: false",
				"  feed: false",
				"  feedLimit: 50",
				"  feedAliases: [index.xml, atom.xml]",
				"  stamp: false",
				"publish:",
				"  publisher: git",
				"  branch: trunk",
				"  commitMessage: 'publish {{ .Title }}'",
				"  ping: [https://a.test/ping, http://b.test:8080/x]",
				"plugins:",
				"  enabled: [seo, open-graph]",
				"  settings:",
				"    seo:",
				"      siteName: A Site",
				"      extra:",
				"        - one",
				"        - two",
				"apps:",
				"  index: https://index.test/kite.json",
				"  key: RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3",
				"menus:",
				"  main:",
				"    - name: Home",
				"      url: /",
				"    - name: Docs",
				"      url: /docs/",
				"      params:",
				"        icon: book",
				"      children:",
				"        - name: Start",
				"          url: /docs/start/",
				"",
			}, "\n"),
		},
		{
			// The file `kite init` writes: whatever the starter says today is the
			// first configuration most projects ever have.
			name: "starter",
			yaml: strings.Join([]string{
				"site:",
				"  title: My Site",
				"  baseURL: http://localhost:1717",
				"  language: en",
				"",
				"content:",
				"  store: file",
				"  dir: content",
				"",
				"build:",
				"  output: public",
				"",
				"publish:",
				"  ping:",
				"    - https://explore.kite.plus/api/v1/ping",
				"",
			}, "\n"),
		},
		{
			// A site's own kinds: everything a declared type adds to the registry
			// is derived from the file, so it belongs in the same comparison.
			name: "declared-types",
			yaml: strings.Join([]string{
				"site:",
				"  title: T",
				"content:",
				"  types:",
				"    - kind: project",
				"      label: Projects",
				"      dir: projects",
				"      route: /work/:slug",
				"      layout: single",
				"      taxonomies: [stack]",
				"      order: weight",
				"      feed: true",
				"      fields:",
				"        - key: summary",
				"          type: text",
				"          label: Summary",
				"          help: One line, in the listing.",
				"          placeholder: What is it?",
				"          required: true",
				"        - key: stars",
				"          type: number",
				"          min: 1",
				"          max: 5",
				"          step: 0.5",
				"          default: 3",
				"        - key: pinned",
				"          type: boolean",
				"          default: false",
				"        - key: level",
				"          type: select",
				"          options:",
				"            - {value: low, label: Low}",
				"            - value: high",
				"              label: High",
				"        - key: links",
				"          type: repeat",
				"          fields:",
				"            - key: url",
				"              type: url",
				"        - key: meta",
				"          type: group",
				"          fields:",
				"            - key: note",
				"              type: string",
				"              showIf:",
				"                pinned: true",
				"        - key: look",
				"          type: section",
				"          label: Look",
				"          preview: post",
				"          fields:",
				"            - key: accent",
				"              type: color",
				"              default: \"#7d5c3c\"",
				"            - key: snippet",
				"              type: code",
				"              language: rust",
				"    - kind: book",
				"      label: Books",
				"",
			}, "\n"),
		},
		{
			// A line of keywords and a list of them read as the same list; the
			// plugins section written as a plain list does too.
			name: "shorthands",
			yaml: "site:\n  title: S\n  keywords: a, b, c\nplugins:\n  - seo\n",
		},
		{
			name: "environment-overrides",
			yaml: "site:\n  title: From File\n  baseURL: https://file.test/\nbuild:\n  pageSize: 7\n",
			env: map[string]string{
				"KITE_SITE_TITLE":     "From Environment",
				"KITE_SITE_BASEURL":   "https://env.test/blog/",
				"KITE_BUILD_PAGESIZE": "33",
				"KITE_THEME":          "env-theme",
			},
		},
	} {
		t.Run(tc.name, func(t *testing.T) {
			root := t.TempDir()
			writeConfig(t, root, tc.yaml)
			clearKiteEnv(t)
			for k, v := range tc.env {
				t.Setenv(k, v)
			}

			cfg, err := config.Load(root)
			if err != nil {
				t.Fatalf("config.Load: %v", err)
			}
			want := dumpConfig(cfg)
			got := rustDump(t, bin, root)
			assertSameConfig(t, want, got)
		})
	}
}

// A file the Go side refuses must be refused, and vice versa: an implementation
// that accepts what the other rejects is one whose site is built from a
// configuration nobody validated. The wording of the error is not compared —
// that is a message, not a resolved value.
func TestTheRustConfigRefusesWhatGoRefuses(t *testing.T) {
	bin := os.Getenv("KITE_RUST_SITE_BIN")
	if bin == "" {
		t.Skip("set KITE_RUST_SITE_BIN=rust/target/debug/kite-site to compare configurations")
	}

	for _, tc := range []struct{ name, yaml string }{
		{"no-title-is-fine", "site:\n  title: ok\n"},
		{"url-style", "site:\n  title: t\nbuild:\n  urlStyle: pretty\n"},
		{"store", "site:\n  title: t\ncontent:\n  store: remote\n"},
		{"language", "site:\n  title: t\n  language: english\n"},
		{"output-escapes", "site:\n  title: t\nbuild:\n  output: ../out\n"},
		{"feed-alias-html", "site:\n  title: t\nbuild:\n  feedAliases: [index.html]\n"},
		{"feed-alias-twice", "site:\n  title: t\nbuild:\n  feedAliases: [a.xml, a.xml]\n"},
		{"feed-alias-mine", "site:\n  title: t\nbuild:\n  feedAliases: [rss.xml]\n"},
		{"ping-scheme", "site:\n  title: t\npublish:\n  ping: [ftp://a.test/]\n"},
		{"ping-twice", "site:\n  title: t\npublish:\n  ping: [https://a.test/, https://a.test/]\n"},
		{"pagination-kind", "site:\n  title: t\nbuild:\n  pagination:\n    archive: 5\n"},
		{"pagination-negative", "site:\n  title: t\nbuild:\n  pagination:\n    home: -1\n"},
		{"menu-name", "site:\n  title: t\nmenus:\n  Main:\n    - name: a\n      url: /\n"},
		{"menu-no-name", "site:\n  title: t\nmenus:\n  main:\n    - url: /\n"},
		{"menu-no-target", "site:\n  title: t\nmenus:\n  main:\n    - name: a\n"},
		{"plugin-id", "site:\n  title: t\nplugins:\n  enabled: [Seo]\n"},
		{"plugin-twice", "site:\n  title: t\nplugins:\n  enabled: [seo, seo]\n"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			root := t.TempDir()
			writeConfig(t, root, tc.yaml)
			clearKiteEnv(t)

			_, err := config.Load(root)
			cmd := exec.Command(bin, "config", root)
			out, rustErr := cmd.Output()

			switch {
			case err == nil && rustErr == nil:
				return
			case err != nil && rustErr != nil:
				// Both refused. The message is theirs to word.
				if len(out) != 0 {
					t.Fatalf("a refused configuration printed a dump anyway:\n%s", out)
				}
			case err == nil:
				t.Fatalf("go accepted, rust refused: %v", rustErr)
			default:
				t.Fatalf("go refused (%v), rust accepted:\n%s", err, out)
			}
		})
	}
}

func writeConfig(t *testing.T, root, text string) {
	t.Helper()
	if err := os.WriteFile(filepath.Join(root, config.Name), []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

// clearKiteEnv unsets the variables config.Load lets an environment override. An
// empty value is not an override on either side, which is what setting them to
// "" relies on.
func clearKiteEnv(t *testing.T) {
	t.Helper()
	for _, key := range []string{
		"KITE_SITE_TITLE", "KITE_SITE_BASEURL", "KITE_SITE_LANGUAGE", "KITE_THEME",
		"KITE_BUILD_OUTPUT", "KITE_BUILD_URLSTYLE", "KITE_BUILD_PAGESIZE",
		"KITE_APPS_URL", "KITE_APPS_KEY",
	} {
		t.Setenv(key, "")
	}
}

func rustDump(t *testing.T, bin, root string) string {
	t.Helper()
	out, err := exec.Command(bin, "config", root).Output()
	if err != nil {
		t.Fatalf("%s config %s: %v", filepath.Base(bin), root, err)
	}
	return string(out)
}

func assertSameConfig(t *testing.T, want, got string) {
	t.Helper()
	if got == want {
		return
	}
	wantLines, gotLines := strings.Split(want, "\n"), strings.Split(got, "\n")
	for i := 0; i < len(wantLines) || i < len(gotLines); i++ {
		var w, g string
		if i < len(wantLines) {
			w = wantLines[i]
		}
		if i < len(gotLines) {
			g = gotLines[i]
		}
		if w != g {
			t.Fatalf("dumps differ at line %d\n  go:   %q\n  rust: %q", i+1, w, g)
		}
	}
	t.Fatalf("dumps differ in length: go %d bytes, rust %d bytes", len(want), len(got))
}

// dumpConfig renders the resolved configuration in the shape the Rust side does:
// one sorted `path token` line per value, defaults included.
func dumpConfig(c *config.Config) string {
	var lines []string
	add := func(path, token string) { lines = append(lines, path+" "+token) }
	str := func(path, v string) { add(path, encodeConfigText(v)) }

	str("apps.index", c.Apps.Index)
	str("apps.key", c.Apps.Key)

	add("build.feed", encodeConfigBool(c.Build.Feed))
	for i, alias := range c.Build.FeedAliases {
		str(fmt.Sprintf("build.feedAliases[%d]", i), alias)
	}
	add("build.feedLimit", "i"+strconv.Itoa(c.Build.FeedLimit))
	add("build.minify", encodeConfigBool(c.Build.Minify))
	str("build.output", c.Build.Output)
	add("build.pageSize", "i"+strconv.Itoa(c.Build.PageSize))
	for kind, size := range c.Build.Pagination {
		add("build.pagination."+kind, "i"+strconv.Itoa(size))
	}
	add("build.sitemap", encodeConfigBool(c.Build.Sitemap))
	add("build.stamp", encodeConfigBool(c.Build.Stamp))
	str("build.urlStyle", c.Build.URLStyle)

	str("content.dir", c.Content.Dir)
	str("content.store", c.Content.Store)
	if c.Content.DefaultCategory == nil {
		add("content.defaultCategory", "~")
	} else {
		str("content.defaultCategory", *c.Content.DefaultCategory)
	}
	for i, declared := range c.Content.Types {
		at := fmt.Sprintf("content.types[%d]", i)
		str(at+".dir", declared.Dir)
		add(at+".feed", encodeConfigBool(declared.Feed))
		str(at+".kind", declared.Kind)
		str(at+".label", declared.Label)
		str(at+".layout", declared.Layout)
		str(at+".order", declared.Order)
		str(at+".route", declared.Route)
		for j, term := range declared.Taxonomies {
			str(fmt.Sprintf("%s.taxonomies[%d]", at, j), term)
		}
		dumpSchema(&lines, at+".fields", declared.Fields)
	}

	add("markdown.hardWraps", encodeConfigBool(c.Markdown.HardWraps))
	str("markdown.highlightTheme", c.Markdown.HighlightTheme)
	add("markdown.typographer", encodeConfigBool(c.Markdown.Typographer))
	add("markdown.unsafeHTML", encodeConfigBool(c.Markdown.UnsafeHTML))

	for _, name := range sortedKeys(c.Menus) {
		dumpMenu(&lines, "menus."+name, c.Menus[name])
	}

	for i, id := range c.Plugins.Enabled {
		str(fmt.Sprintf("plugins.enabled[%d]", i), id)
	}
	for _, id := range sortedKeys(c.Plugins.Settings) {
		dumpAnyMap(&lines, "plugins.settings."+id, c.Plugins.Settings[id])
	}

	str("publish.branch", c.Publish.Branch)
	str("publish.commitMessage", c.Publish.Message)
	for i, endpoint := range c.Publish.Ping {
		str(fmt.Sprintf("publish.ping[%d]", i), endpoint)
	}
	str("publish.publisher", c.Publish.Publisher)

	str("site.author", c.Site.Author)
	str("site.baseURL", c.Site.BaseURL)
	str("site.description", c.Site.Description)
	str("site.footerHTML", c.Site.FooterHTML)
	str("site.headHTML", c.Site.HeadHTML)
	for i, word := range c.Site.Keywords {
		str(fmt.Sprintf("site.keywords[%d]", i), word)
	}
	str("site.language", c.Site.Language)
	add("site.noindex", encodeConfigBool(c.Site.NoIndex))
	dumpAnyMap(&lines, "site.params", c.Site.Params)
	str("site.timezone", c.Site.Timezone)
	str("site.title", c.Site.Title)

	str("theme.name", c.Theme.Name)
	dumpAnyMap(&lines, "theme.settings", c.Theme.Settings)

	sort.Strings(lines)
	return "kite-site-config v2\n" + strings.Join(lines, "\n") + "\n"
}

// dumpSchema renders a field schema, nested ones included, in the shape the Rust
// side does. A schema stays an ordered list: the studio draws its form in this
// order, so a map of keys would lose the half of the contract a form is.
func dumpSchema(lines *[]string, path string, s schema.Schema) {
	add := func(path, token string) { *lines = append(*lines, path+" "+token) }
	str := func(path, v string) { add(path, encodeConfigText(v)) }
	for i, f := range s {
		at := fmt.Sprintf("%s[%d]", path, i)
		str(at+".key", f.Key)
		str(at+".type", string(f.Type))
		str(at+".label", f.Label)
		str(at+".help", f.Help)
		if f.Default == nil {
			add(at+".default", "~")
		} else {
			dumpAny(lines, at+".default", f.Default)
		}
		add(at+".required", encodeConfigBool(f.Required))
		str(at+".placeholder", f.Placeholder)
		for j, o := range f.Options {
			str(fmt.Sprintf("%s.options[%d].value", at, j), o.Value)
			str(fmt.Sprintf("%s.options[%d].label", at, j), o.Label)
		}
		// A bound prints as present or absent: its digits are Go's float format,
		// which the Rust side does not reproduce (see dumpAny).
		for name, bound := range map[string]*float64{"min": f.Min, "max": f.Max, "step": f.Step} {
			if bound == nil {
				add(at+"."+name, "~")
				continue
			}
			add(at+"."+name, "f*")
		}
		str(at+".language", f.Language)
		str(at+".preview", f.Preview)
		dumpAnyMap(lines, at+".showIf", f.ShowIf)
		dumpSchema(lines, at+".fields", f.Fields)
	}
}

func dumpMenu(lines *[]string, path string, entries []config.MenuEntry) {
	for i, e := range entries {
		at := fmt.Sprintf("%s[%d]", path, i)
		*lines = append(*lines, at+".name "+encodeConfigText(e.Name))
		*lines = append(*lines, at+".url "+encodeConfigText(e.URL))
		dumpAnyMap(lines, at+".params", e.Params)
		dumpMenu(lines, at+".children", e.Children)
	}
}

func dumpAnyMap(lines *[]string, path string, values map[string]any) {
	for _, key := range sortedKeys(values) {
		dumpAny(lines, path+"."+key, values[key])
	}
}

func dumpAny(lines *[]string, path string, v any) {
	add := func(token string) { *lines = append(*lines, path+" "+token) }
	switch x := v.(type) {
	case nil:
		add("~")
	case bool:
		add(encodeConfigBool(x))
	case int:
		add("i" + strconv.Itoa(x))
	case int64:
		add("i" + strconv.FormatInt(x, 10))
	case uint64:
		add("i" + strconv.FormatUint(x, 10))
	case float64:
		// A float's own text is strconv's; the Rust side cannot reproduce it
		// without reimplementing it, so both say only that one is there.
		add("f*")
	case string:
		add(encodeConfigText(x))
	case []any:
		for i, item := range x {
			dumpAny(lines, fmt.Sprintf("%s[%d]", path, i), item)
		}
	case map[string]any:
		for _, key := range sortedKeys(x) {
			dumpAny(lines, path+"."+key, x[key])
		}
	default:
		add("?" + fmt.Sprintf("%T", v))
	}
}

func sortedKeys[V any](m map[string]V) []string {
	keys := make([]string, 0, len(m))
	for key := range m {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	return keys
}

func encodeConfigBool(b bool) string {
	if b {
		return "true"
	}
	return "false"
}

// encodeConfigText mirrors quoted() in rust/crates/kite-site/src/dump.rs.
func encodeConfigText(s string) string {
	var b strings.Builder
	b.WriteString(`s"`)
	for _, r := range s {
		switch {
		case r == '\\':
			b.WriteString(`\\`)
		case r == '"':
			b.WriteString(`\"`)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\r':
			b.WriteString(`\r`)
		case r == '\t':
			b.WriteString(`\t`)
		case r < 0x20 || r == 0x7f:
			fmt.Fprintf(&b, `\x%02x`, r)
		default:
			b.WriteRune(r)
		}
	}
	b.WriteString(`"`)
	return b.String()
}
