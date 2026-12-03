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
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
