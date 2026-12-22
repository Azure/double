import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import test from "node:test";
import { startPortal } from "../launch.mjs";

const dist = new URL("../dist/", import.meta.url);
// The one script a page loads that the executable serves from what the providers add to the
// portal, not from the built assets: the host that mounts their additions.
const HOST_SCRIPT = "./extensions/host.js";

test("shell_uses_relative_urls", async () => {
  const files = await readdir(dist);
  const pages = files.filter((name) => name.endsWith(".html"));
  assert.ok(pages.includes("index.html"));
  for (const page of pages) {
    const html = await readFile(new URL(page, dist), "utf8");
    const references = Array.from(html.matchAll(/\b(?:href|src)="([^"]+)"/g), ([, url]) => url);
    assert.ok(references.length > 0);
    for (const ref of references) {
      if (ref.startsWith("#") || ref === HOST_SCRIPT) continue;
      assert.match(ref, /^\.\/[\w.-]+$/);
      assert.ok(files.includes(ref.slice(2)), ref);
    }
  }
  for (const name of files.filter((file) => /\.(?:html|css|js)$/.test(file))) {
    const asset = await readFile(new URL(name, dist), "utf8");
    // Namespace identifiers do not initiate network requests.
    const content = asset.replaceAll(/http:\/\/www\.w3\.org\/(?:1999\/(?:xhtml|xlink)|2000\/svg)/g, "");
    assert.doesNotMatch(content, /https?:\/\//i, name);
  }
});

test("the built assets include third-party notices", async () => {
  assert.equal(await readFile(new URL("notices.txt", dist), "utf8"),
    await readFile(new URL("../../THIRD-PARTY-NOTICES.txt", import.meta.url), "utf8"));
});

// The executable embeds the checked-in build, so a source change without a rebuild ships stale files.
test("portal_serves_the_built_assets", async (t) => {
  const portal = await startPortal();
  t.after(() => portal.stop());
  const files = (await readdir(dist)).sort();
  assert.ok(files.includes("index.html"));
  for (const name of files) {
    const response = await fetch(new URL(name, portal.url));
    assert.equal(response.status, 200, name);
    const served = Buffer.from(await response.arrayBuffer());
    assert.ok(served.equals(await readFile(new URL(name, dist))), `${name} differs from the build; rebuild portal/dist`);
  }
});
