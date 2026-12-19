import assert from "node:assert/strict";
import test from "node:test";
import { launchBrowser, launchBrowserProfile } from "../browser.mjs";

// Records the options each launch receives instead of starting a browser.
function recordingChromium() {
  const calls = [];
  return {
    calls,
    launch: async (options) => calls.push(["launch", options]),
    launchPersistentContext: async (profile, options) => calls.push(["profile", profile, options]),
  };
}

test("PORTAL_BROWSER names the executable and the caller's options are kept", async () => {
  const chromium = recordingChromium();
  const env = { PORTAL_BROWSER: "/opt/browser/msedge" };
  await launchBrowser(chromium, { args: ["--window-size=1920,1080"], headless: true }, env);
  await launchBrowserProfile(chromium, "/profiles/one", { chromiumSandbox: true }, env);
  assert.deepEqual(chromium.calls, [
    ["launch", { args: ["--window-size=1920,1080"], headless: true, executablePath: "/opt/browser/msedge" }],
    ["profile", "/profiles/one", { chromiumSandbox: true, executablePath: "/opt/browser/msedge" }],
  ]);
});

test("without PORTAL_BROWSER the launch falls back to installed Microsoft Edge", async () => {
  const chromium = recordingChromium();
  for (const env of [{}, { PORTAL_BROWSER: "" }]) {
    await launchBrowser(chromium, {}, env);
    await launchBrowserProfile(chromium, "/profiles/two", {}, env);
  }
  const fallback = { channel: "msedge" };
  assert.deepEqual(chromium.calls, [
    ["launch", fallback], ["profile", "/profiles/two", fallback],
    ["launch", fallback], ["profile", "/profiles/two", fallback],
  ]);
});

test("the chosen browser replaces any browser the caller names", async () => {
  const chromium = recordingChromium();
  await launchBrowser(chromium, { executablePath: "/elsewhere", channel: "chrome" }, { PORTAL_BROWSER: "/opt/edge" });
  await launchBrowser(chromium, { executablePath: "/elsewhere" }, {});
  assert.deepEqual(chromium.calls[0][1], { executablePath: "/opt/edge" });
  assert.deepEqual(chromium.calls[1][1], { channel: "msedge" });
});
