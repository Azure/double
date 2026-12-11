import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import test from "node:test";

const dist = new URL("../dist/", import.meta.url);

test("the built portal uses document-relative links and local assets", async () => {
  const files = await readdir(dist);
  for (const page of ["index.html", "about.html"]) {
    const html = await readFile(new URL(page, dist), "utf8");
    const references = Array.from(html.matchAll(/\b(?:href|src)="([^"]+)"/g), ([, url]) => url);
    assert.ok(references.length > 0);
    for (const ref of references) {
      if (ref.startsWith("#")) continue;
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
