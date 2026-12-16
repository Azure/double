import assert from "node:assert/strict";
import { test } from "node:test";
import { resolveApiUrl } from "../api-url.js";

const BASE = "http://127.0.0.1:5000/portal/index.html";

test("a path under /api/ resolves beneath the portal's own api folder, with its query", () => {
  assert.equal(resolveApiUrl("/api/management/mail/addresses", BASE).href, "http://127.0.0.1:5000/portal/api/management/mail/addresses");
  assert.equal(resolveApiUrl("/api/x?limit=5", BASE).search, "?limit=5");
});

test("a path that climbs out of /api/ is refused however the dots are written", () => {
  for (const path of ["/api/../secret", "/api/%2e%2e/secret", "/api/%2E%2E/secret", "/api/x/../../secret", "/api/..\\secret", "/api/.\t./secret"]) {
    assert.throws(() => resolveApiUrl(path, BASE), /only the portal's \/api\/ paths/, path);
  }
});

test("a path outside /api/, another origin, or something that is not a path is refused", () => {
  for (const path of ["/secret", "api/x", "//evil.example/api/x", "https://evil.example/api/x", "/apiary/x", "", 42, undefined, null, {}]) {
    assert.throws(() => resolveApiUrl(path, BASE), /only the portal's \/api\/ paths/, String(path));
  }
});

test("the api folder follows the portal's base, so a portal served under a prefix stays inside it", () => {
  assert.equal(resolveApiUrl("/api/status", "http://127.0.0.1:5000/a/b/index.html").pathname, "/a/b/api/status");
  assert.throws(() => resolveApiUrl("/api/../../status", "http://127.0.0.1:5000/a/b/index.html"), /only the portal's \/api\/ paths/);
});
