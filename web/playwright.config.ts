import { defineConfig, devices } from "@playwright/test";

/**
 * The studio driven in a browser against a real kite binary, each test on a
 * throwaway site of its own (e2e/site.ts), so tests run in any order and in
 * parallel.
 */
export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/global-setup.ts",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  // S73 measured this on a desktop that was merely busy: 12 passed / 9 failed
  // in parallel, 13 / 8 at four workers, 21 passed with one, and the *known
  // green* binary from the previous session failed 7 in parallel too. The
  // redness was the machine, not the code. A GitHub runner is a 4-core VM
  // that is busy by definition, and without a retry budget a flaky parallel
  // run reports as a broken product. CI gets one retry; local runs keep zero
  // because there a failure should be seen the first time.
  retries: process.env.CI ? 1 : 0,
  reporter: [["list"], ["html", { open: "never" }]],
  expect: { timeout: 10_000 },
  use: {
    // The studio speaks the browser's language, and the tests read English.
    locale: "en-US",
    timezoneId: "UTC",
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: {
        ...devices["Desktop Chrome"],
        // Two flags the browser needs inside a container, and only there.
        //
        // `--no-sandbox` is the one Playwright already passes; it is repeated
        // here because `launchOptions` replaces nothing and somebody reading
        // this file should be able to see every argument in one place.
        //
        // `--disable-gpu` is not a preference. On the arm64 node Chromium dies
        // at launch, before a single page loads:
        //
        //   Received signal 11 SEGV_MAPERR 000000000000
        //   FATAL: gpu_data_manager_impl_private.cc:417] GPU process isn't
        //   usable. Goodbye.
        //   Error: browserType.launch: Target page, context or browser has been
        //   closed
        //
        // Nine times in one run, once per launch attempt, and all 21 tests in
        // that run failed on it -- none of them on an assertion. The amd64 node
        // has no such trouble, which is why the same commit was green there.
        //
        // The GPU process is what is being asked for and what cannot be had:
        // error_code=1002 is the platform refusing a process, and the node has
        // no D-Bus either (`Failed to connect to the bus`), so every graphics
        // path Chromium tries ends in a fallback that also crashes. The suite
        // never needed a GPU -- it reads text and clicks -- so asking for one
        // is the part that is wrong.
        launchOptions: {
          args: ["--no-sandbox", "--disable-gpu", "--disable-software-rasterizer"],
        },
      },
    },
  ],
});
