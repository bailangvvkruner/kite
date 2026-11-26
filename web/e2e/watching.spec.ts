import { mkdir, readdir, rm } from "node:fs/promises";
import path from "node:path";

import { expect, test } from "./fixtures";

/**
 * The studio is a view of the index, and the index is a view of the files. These
 * three tests are the seam between them: a file that appears, changes or goes
 * away while the server is running has to reach the listing without a restart.
 *
 * They matter more than they look. Every other test in this directory writes
 * through the API, so the file and the index move together and a server that
 * never rebuilt its index would still pass them -- the listing would simply be
 * the one the server started with. Writing outside the API is what an author
 * does with an editor, a `git pull` or a second machine, and it is the only path
 * that exercises the reconcile behind the watcher.
 *
 * The page is asked again by loading it again. A list page is drawn once from
 * one answer and nothing in it polls -- a studio that reloaded itself under an
 * author's hands would be the wrong kind of help -- so the question "did the
 * index move" is asked the way a person asks it: open the page and look at what
 * the server says now. The server is the same process throughout, which is the
 * whole point: no restart, no cache to clear.
 */

const NOW = new Date().toISOString().replace(/\.\d+Z$/, "Z");

/** post is the file of a post nobody else has written yet. */
function post(id: string, title: string, date = NOW): string {
  return [
    "---",
    `id: ${id}`,
    `title: ${title}`,
    `date: ${date}`,
    "status: published",
    "---",
    "",
    `The body of ${title}, written outside the studio.`,
    "",
  ].join("\n");
}

/** items reads the count the listing shows, as the number it is. */
async function items(page: import("@playwright/test").Page): Promise<number> {
  const label = page.getByText(/^\d+ items$/);
  await expect(label).toBeVisible();
  return Number((await label.textContent())?.split(" ")[0]);
}

/**
 * waitForIndex waits for the watcher to finish the pass a change started, by
 * asking for the page until it says what the change meant.
 *
 * The watcher collects events for a moment before building, so a page asked
 * again the instant a file lands can be answered by the index from before it --
 * not wrong, just early. A person reading the list takes a second look; the
 * test does the same thing.
 */
async function waitForIndex(
  page: import("@playwright/test").Page,
  settled: () => Promise<void>,
) {
  await expect(async () => {
    await page.reload();
    await settled();
  }).toPass({ timeout: 20_000 });
}

test("a post written to disk appears in the listing without a restart", async ({ page, site }) => {
  await page.goto("/admin/content/post");
  const before = await items(page);
  // The count on screen is the count on disk: nothing is filtered out of a post
  // listing but drafts, and the fixture includes them.
  expect(await readdir(path.join(site.root, "content/posts"))).toHaveLength(before);

  // An editor, a `git pull`, another machine: none of them go through the API,
  // and all of them are how a post arrives in a project being served. The date
  // is in the future so the post sorts first and is on the page being looked at.
  await mkdir(path.join(site.root, "content/posts/written-outside"), { recursive: true });
  await site.write(
    "content/posts/written-outside/index.md",
    post("01K2AAAAAAAAAAAAAAAAAAAAAA01", "Written outside", "2099-01-01T00:00:00Z"),
  );

  // The watcher settles first and then re-reads the tree, so by the time the
  // page is asked again this is one build and one reconcile, not a race against
  // the keystroke that caused it.
  await waitForIndex(page, () => expect(page.getByText(`${before + 1} items`)).toBeVisible());
  await expect(page.getByRole("link", { name: "Written outside" })).toBeVisible();
});

test("a post edited on disk changes in the listing without a restart", async ({ page, site }) => {
  // The newest post, so that it is on the first page of the listing.
  const one = site.posts["garden-note-24"];
  await page.goto("/admin/content/post");
  await expect(page.getByRole("link", { name: "Garden note 24", exact: true })).toBeVisible();

  await site.edit(one, (text) => text.replace(/^title: .*$/m, "title: Garden note twenty-four"));

  await waitForIndex(page, () =>
    expect(page.getByRole("link", { name: "Garden note twenty-four" })).toBeVisible(),
  );
  await expect(page.getByRole("link", { name: "Garden note 24", exact: true })).toBeHidden();
});

test("a post deleted on disk leaves the listing without a restart", async ({ page, site }) => {
  await page.goto("/admin/content/post");
  const before = await items(page);
  await expect(page.getByRole("link", { name: "Garden note 24", exact: true })).toBeVisible();

  await rm(path.join(site.root, "content/posts/garden-note-24"), { recursive: true, force: true });

  await waitForIndex(page, () => expect(page.getByText(`${before - 1} items`)).toBeVisible());
  await expect(page.getByRole("link", { name: "Garden note 24", exact: true })).toBeHidden();
});
