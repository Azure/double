// Exercise document text and response rendering through a real fault rule.
import assert from "node:assert/strict";
import test from "node:test";
import { PREFIX, openManagement, portalRun, startInstance } from "./harness.mjs";

const set = "azure-double fault set";
const show = "azure-double fault show";
const fields = { name: "users", path: "/v1.0/users", count: "2" };
const unsafe = '{"items":[{"id":9007199254740993}]}';

async function setup(t) {
  const { portal } = await startInstance(t, ["--devops-port", "0"], process.env.AZURE_DOUBLE);
  const url = new URL(`${PREFIX}/faults/users`, portal);
  return { ...await openManagement(t, portal), url };
}

test("a quoted identifier and both safe integer boundaries survive a round trip", async (t) => {
  const { page, url } = await setup(t);
  const body = { items: [{ id: "9007199254740993", bounds: [-9007199254740991, 9007199254740991], fraction: 1.25 }] };
  const result = await portalRun(page, set, { ...fields, body: JSON.stringify(body) });
  assert.equal(result.outcome, "ok", result.text);
  assert.deepEqual((await (await fetch(url)).json()).body, body);
  const shown = await portalRun(page, show, { name: fields.name });
  assert.equal(shown.outcome, "ok", shown.text);
  assert.deepEqual(JSON.parse(shown.value.body), body);
});

test("unsafe nested integers leave the rule unchanged without sending a request", async (t) => {
  const { page, requests, url } = await setup(t);
  const created = await portalRun(page, set, { ...fields, body: '{"id":7}' });
  assert.equal(created.outcome, "ok", created.text);
  const before = await (await fetch(url)).text();
  const sent = requests.length;
  for (const body of [unsafe, '{"id":-9007199254740992}', '{"id":1e400}']) {
    const result = await portalRun(page, set, { ...fields, "if-match": JSON.parse(before).etag, body });
    assert.equal(requests.length, sent, `Unexpected request: ${requests.at(-1).postData()}`);
    assert.equal(result.outcome, "error");
    assert.match(result.text, /integer.*CLI/i);
    assert.equal(await (await fetch(url)).text(), before);
  }
});

test("readback refuses to show a rounded response integer", async (t) => {
  const { page, url } = await setup(t);
  const response = await fetch(url, {
    method: "PUT", headers: { "Content-Type": "application/json" },
    body: `{"path":"/v1.0/users","count":2,"body":${unsafe}}`,
  });
  assert.equal(response.status, 200);
  assert.match(await (await fetch(url)).text(), /9007199254740993/);
  const shown = await portalRun(page, show, { name: fields.name });
  assert.doesNotMatch(shown.text, /9007199254740992/);
  assert.equal(shown.outcome, "error");
  assert.match(shown.text, /integer.*CLI/i);
});

test("an unsafe numeric header is refused without sending or displaying a rounded value", async (t) => {
  const { page, requests } = await setup(t);
  const sent = requests.length;
  const result = await portalRun(page, set, { ...fields, header: '{"x-sample-id":9007199254740993}' });
  assert.equal(requests.length, sent);
  assert.equal(result.outcome, "error");
  assert.doesNotMatch(result.text, /9007199254740992/);
  assert.doesNotMatch(await page.locator(`form[data-command="${set}"]`).innerText(), /9007199254740992/);
  assert.match(result.text, /--header.*text values.*safe integer range/i);
});
