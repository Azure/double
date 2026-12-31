// Runs an Azure Double executable, its generated commands, and its portal in a headless browser, so
// a test can make the same change through each and compare what they send and what they leave.
// Set AZURE_DOUBLE_EXAMPLE to the azure-double-example-with-faults executable. portal/browser.mjs
// chooses the browser.

import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer, request as forward } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright-core";
import { launchBrowser } from "../../browser.mjs";
import { supervise } from "../../supervisor.mjs";

export const PREFIX = "/api/management";
// How long a page may take to show what it loads or finish what a control started. The suites run
// beside other builds on shared machines, where 5 seconds proved too short for a first load; a page
// that never settles still fails.
export const WAIT = 15_000;
const binary = process.env.AZURE_DOUBLE_EXAMPLE;
const PORT_OPTIONS = ["--portal-port", "--resource-manager-port", "--authority-port", "--graph-port", "--key-vault-port"];

// Starts an instance on free ports, with any other `start` options in `options`. It stops when the
// test ends, and the test waits for it to exit.
export async function startInstance(t, options = [], executable = binary) {
  assert.ok(executable, "Set AZURE_DOUBLE_EXAMPLE to the azure-double-example-with-faults executable.");
  const { ready, stop } = await supervise(executable,
    ["start", ...PORT_OPTIONS.flatMap((option) => [option, "0"]), ...options, "--output", "json"],
    { env: unseeded() });
  t.after(stop);
  return { portal: ready.endpoints.portal, graph: ready.endpoints.graph, endpoints: ready.endpoints };
}

// This process's environment without AZURE_DOUBLE_SEED, which a developer's shell may set so that
// each `start` imports tenant documents; a seed there would change what the tests see.
function unseeded() {
  const env = { ...process.env };
  delete env.AZURE_DOUBLE_SEED;
  return env;
}

// The words of a command line a page shows, as a POSIX shell splits it: the page quotes a word in
// single quotes, and writes a single quote inside one as '"'"'.
export function commandWords(line) {
  const words = [];
  let word = null;
  for (let index = 0; index < line.length;) {
    const character = line[index];
    if (character === " ") {
      if (word !== null) words.push(word);
      word = null;
      index += 1;
    } else if (character === "'" || character === '"') {
      const end = line.indexOf(character, index + 1);
      assert.ok(end > index, `an unclosed quote in ${line}`);
      word = (word ?? "") + line.slice(index + 1, end);
      index = end + 1;
    } else {
      word = (word ?? "") + character;
      index += 1;
    }
  }
  if (word !== null) words.push(word);
  return words;
}

// Runs the command line a page shows against the portal at `portal`, with each file name the page
// shows replaced by the path `files` maps it to.
export function runShown(line, portal, executable, files = {}) {
  const [program, ...args] = commandWords(line);
  assert.equal(program, "azure-double", line);
  return cli(args.map((word) => files[word] ?? word), portal, executable);
}

// Runs a generated command against the portal at `portal`, and returns its exit code and output.
// `executable` defaults to the example instance's; the directory's commands need AZURE_DOUBLE's.
export function cli(args, portal, executable = binary) {
  return new Promise((resolve) => {
    execFile(executable, [...args, "--portal", portal], { encoding: "utf8" }, (error, stdout, stderr) => {
      resolve({ code: error ? error.code : 0, stdout, stderr });
    });
  });
}

// Reads JSON from the instance over HTTP, as a script does.
export async function getJson(portal, path) {
  const response = await fetch(new URL(path, portal), { headers: { Accept: "application/json" } });
  return { status: response.status, body: await response.json() };
}

// The operations the instance declares.
export async function listing(portal) {
  const { status, body } = await getJson(portal, PREFIX);
  assert.equal(status, 200);
  return body.operations;
}

// Forwards requests to `target` and records each one, so a test sees what a command sends.
export async function recordingProxy(t, target) {
  const destination = new URL(target);
  const requests = [];
  const server = createServer((incoming, outgoing) => {
    const chunks = [];
    incoming.on("data", (chunk) => chunks.push(chunk));
    incoming.on("end", () => {
      const body = Buffer.concat(chunks);
      requests.push({ method: incoming.method, url: incoming.url, headers: incoming.headers, body: body.toString("utf8") });
      const headers = { ...incoming.headers, host: destination.host };
      const sent = forward({ host: destination.hostname, port: destination.port, method: incoming.method, path: incoming.url, headers }, (answer) => {
        outgoing.writeHead(answer.statusCode, answer.headers);
        answer.pipe(outgoing);
      });
      sent.on("error", (error) => outgoing.writeHead(502).end(String(error)));
      sent.end(body);
    });
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => { server.closeAllConnections(); server.close(); });
  return { url: `http://127.0.0.1:${server.address().port}/`, requests };
}

// Launches the headless browser. It closes when the test ends.
export async function launch(t) {
  const browser = await launchBrowser(chromium);
  t.after(() => browser.close());
  return browser.newContext({ serviceWorkers: "block" });
}

// Opens the portal's Management page and records each management request the page sends.
export async function openManagement(t, portal, context) {
  const page = await (context ?? await launch(t)).newPage();
  page.setDefaultTimeout(WAIT);
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  t.after(() => assert.deepEqual(failures, []));
  const requests = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.pathname.startsWith(`${PREFIX}/`)) requests.push(request);
  });
  await page.goto(new URL("management.html", portal).href);
  await page.waitForFunction(() => document.querySelector("#operations-summary")?.dataset.state === "ready");
  return { page, requests };
}

// Fills the form for `command` with `inputs`, keyed by input name, runs it, and returns what the
// page shows: the outcome, the result text, and the result read back as JSON. A document field is
// a text area that holds the JSON; its file picker only fills the text area. A boolean field is a
// list, and its value picks the option.
export async function portalRun(page, command, inputs) {
  const form = page.locator(`form[data-command="${command}"]`);
  for (const field of await form.locator("input:not([type=file]), textarea").all()) await field.fill("");
  for (const [name, value] of Object.entries(inputs)) {
    const field = form.locator(`[name="${name}"]`);
    if (await field.evaluate((element) => element.tagName === "SELECT")) await field.selectOption(value);
    else await field.fill(value);
  }
  const result = form.locator("[role=status]");
  await form.locator("button[type=submit]").click();
  await page.waitForFunction((region) => region.getAttribute("aria-busy") === "false" && region.dataset.outcome,
    await result.elementHandle());
  return result.evaluate((region) => {
    const cells = (row, selector) => [...row.querySelectorAll(selector)].map((cell) => cell.textContent);
    let value = null;
    const table = region.querySelector("table");
    const list = region.querySelector("dl");
    if (table) {
      const names = cells(table.tHead.rows[0], "th");
      value = [...table.tBodies[0].rows].map((row) =>
        Object.fromEntries(cells(row, "td").map((text, index) => [names[index], text])));
    } else if (list) {
      value = Object.fromEntries([...list.querySelectorAll("dt")].map((term) => [term.textContent, term.nextElementSibling.textContent]));
    }
    return { outcome: region.dataset.outcome, text: region.innerText.trim(), value };
  });
}

// The command-line arguments that run `command` with the form inputs `inputs`. A document field's
// JSON goes in a file named by `files`, which writes the text and returns the path.
export function commandArgs(operations, command, inputs, files) {
  const operation = operations.find((candidate) => candidate.command === command);
  assert.ok(operation, command);
  const options = Object.entries(inputs).flatMap(([name, value]) => {
    if (name === "if-match") return ["--if-match", value];
    const input = operation.input.find((candidate) => candidate.name === name);
    assert.ok(input, `${command} has no input ${name}`);
    if (input.kind === "object") {
      assert.ok(files, `${command} needs a file for ${name}`);
      return [input.option, files(name, value)];
    }
    return [input.option, value];
  });
  return [...command.split(" ").slice(1), ...options];
}

// Writes each document field's JSON to its own file in a directory removed when the test ends.
export async function documentFiles(t) {
  const directory = await mkdtemp(join(tmpdir(), "portal-management-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  let count = 0;
  return (name, text) => {
    count += 1;
    const path = join(directory, `${count}-${name}.json`);
    writeFileSync(path, text);
    return path;
  };
}

// The parts of a request that decide what it does. The path keeps its query string.
export function requestShape({ method, url, headers, body }) {
  const header = (name) => headers[name] ?? null;
  const target = new URL(url, "http://127.0.0.1/");
  return {
    method,
    path: target.pathname + target.search,
    accept: header("accept"),
    contentType: header("content-type"),
    ifMatch: header("if-match"),
    body: body ? JSON.parse(body) : null,
  };
}

// Reads a request the browser sent, with every header it sent.
export async function browserRequest(request) {
  return { method: request.method(), url: request.url(), headers: await request.allHeaders(), body: request.postData() ?? "" };
}

// Matches a request path against a declared operation's path template.
export function matchesTemplate(template, path) {
  const expected = template.split("/");
  const actual = path.split("/");
  return expected.length === actual.length &&
    expected.every((segment, index) => /^\{\w+\}$/.test(segment) ? actual[index] !== "" : segment === actual[index]);
}

// Clicks each control of the page at `url` on a fresh load, after filling every text box, and
// checks that each request the click sends, other than a read of the page's own files, is a
// declared operation with a command. `prepare`, when given, runs before each load, so a click
// that changes the state, such as a delete, doesn't change what the next load shows. A live page
// can signal readiness with its populated controls instead of a lull in network traffic.
export async function audit(context, url, operations, { prepare, ready } = {}) {
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const target = new URL(url);
  const file = (target.pathname.split("/").pop() || "index.html") + target.hash;
  const controls = "button, input[type=submit], input[type=button], [role=button], fluent-button, fluent-switch";
  const load = async () => {
    await prepare?.();
    // Navigating to the same fragment can reuse the document and the previous control's state.
    if (target.hash && page.url() !== "about:blank") await page.goto("about:blank");
    await page.goto(url);
    if (ready) await ready(page);
    else await page.waitForLoadState("networkidle");
  };
  await load();
  const count = await page.locator(controls).count();
  const findings = [];
  const requests = [];
  let changes = 0;
  for (let index = 0; index < count; index += 1) {
    await load();
    for (const field of await page.locator("input[type=text], input:not([type])").all()) {
      if ((await field.getAttribute("name")) !== "if-match") await field.fill("audit");
    }
    const control = page.locator(controls).nth(index);
    const label = await control.evaluate((element) => (element.innerText || element.value || element.getAttribute("aria-label") || "").trim());
    // A request is answered once its response arrives: the browser reports no finish for a
    // response body that the page never reads.
    const sent = [];
    const open = new Set();
    const started = (request) => { open.add(request); sent.push(request); };
    const ended = (request) => { open.delete(request); };
    const answered = (response) => ended(response.request());
    page.on("request", started);
    page.on("response", answered);
    page.on("requestfailed", ended);
    await control.click();
    await page.waitForTimeout(100);
    await page.waitForFunction(() => !document.querySelector("[aria-busy=true]"));
    for (const deadline = Date.now() + WAIT; open.size > 0; await page.waitForTimeout(20)) {
      const waiting = [...open].map((request) => `${request.method()} ${new URL(request.url()).pathname}`);
      assert.ok(Date.now() < deadline, `${file}: the control "${label}" sent ${waiting.join(", ")}, which got no answer in ${WAIT / 1000} seconds`);
    }
    page.off("request", started);
    page.off("response", answered);
    page.off("requestfailed", ended);
    for (const request of sent) {
      const method = request.method();
      const address = new URL(request.url());
      const path = address.pathname;
      const reads = method === "GET" && !path.startsWith(`${PREFIX}/`);
      if (reads) continue;
      if (method !== "GET") changes += 1;
      const operation = operations.find((candidate) =>
        candidate.method === method && matchesTemplate(candidate.path, path));
      if (!operation?.command) {
        findings.push(`${file}: the control "${label}" sent ${method} ${path}, which no operation declares, so no command makes the same change`);
      } else {
        requests.push({ command: operation.command, query: address.searchParams });
      }
    }
  }
  await page.close();
  return { findings, changes, requests };
}
