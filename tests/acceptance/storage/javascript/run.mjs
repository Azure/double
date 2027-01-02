// The runner of the ported Azurite tests. `--results <file>` runs every test and writes the results
// the acceptance check reads, a scenario ID runs that test alone, and `--versions <package>...`
// prints the installed version of each package. In a run against Azure, the results also hold the time
// of Azure's first answer, the package versions, and each response's status and error code. Both runs
// write each test's exchanges and the values of the run that they hold.
import assert from "node:assert";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import * as blob from "./blob.mjs";
import * as blocks from "./blocks.mjs";
import { takeExchanges, takeResponses } from "./exchanges.mjs";
import { ACCOUNT, BLOB_ENDPOINT, get, ON_AZURE, QUEUE_ENDPOINT, signatures, waitForAccount } from "./fixture.mjs";
import * as queue from "./queue.mjs";
import * as sas from "./sas.mjs";
import * as table from "./table.mjs";
import * as versions from "./versions.mjs";

const TIMEOUT = 120_000;
const suites = [
  ["blob.mjs", blob.tests, false],
  ["sas.mjs", sas.tests, false],
  ["blocks.mjs", blocks.tests, false],
  ["versions.mjs", versions.tests, false],
  ["queue.mjs", queue.tests, false],
  ["tests/acceptance/storage/javascript/table.mjs", table.tests, true],
];
const scenarios = suites.flatMap(([file, tests, localOnly]) =>
  Object.entries(tests).map(([id, test]) => ({ id, test, localOnly, name: `${file}::${id}` })));

// What the runner prints for a result.
function summary({ id, outcome, detail }) {
  const label = { passed: "PASS", failed: "FAIL", skipped: "SKIP" }[outcome];
  return `${label} ${id}${detail ? `\n${detail}` : ""}`;
}

// What failed in a test that made no signature. On Azure, the account's name is replaced before the text
// is cut, which could leave a part of it.
function detail(error) {
  const text = String(error.stack ?? error);
  return (ON_AZURE ? text.replaceAll(ACCOUNT, "<account>") : text).slice(0, 3000);
}

// What failed in a test that made a signature. Its error can quote an answer that holds the signature in
// any form, so this takes only whole numbers from the error: statuses, lengths, and lines of this suite.
function signedDetail(error) {
  const whole = (value) =>
    [value].flat().map((each) => (Number.isInteger(each) ? each : "a value that isn't shown")).join(", ") || "nothing";
  const failed = error instanceof assert.AssertionError
    ? `An assertion failed. It got ${whole(error.actual)} and expected ${whole(error.expected)}.`
    : `The test failed with ${Number.isInteger(error?.statusCode) ? `status ${error.statusCode}` : "no status"}.`;
  const lines = String(error?.stack).matchAll(/\/(blob|blocks|fixture|run|sas|versions)\.mjs:(\d{1,4}):\d/g);
  const places = Array.from(lines, ([, file, line]) => `${file}.mjs:${line}`).slice(0, 10);
  return `${failed} Lines: ${places.join(", ") || "none"}. The error isn't shown, because it could hold a signature.`;
}

async function run(scenario) {
  if (ON_AZURE && scenario.localOnly) {
    return {
      id: scenario.id, outcome: "skipped", tests: [scenario.name],
      detail: "This case needs a Table listener and accounts provisioned through local Resource Manager.",
    };
  }
  const made = signatures.length;
  const late = new Error(`Timed out after ${TIMEOUT / 1000} seconds.`);
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimeout(() => reject(late), TIMEOUT);
  });
  try {
    await Promise.race([scenario.test(), expired]);
    return { id: scenario.id, outcome: "passed", tests: [scenario.name] };
  } catch (error) {
    const describe = signatures.length > made && error !== late ? signedDetail : detail;
    return { id: scenario.id, outcome: "failed", tests: [scenario.name], detail: describe(error) };
  } finally {
    clearTimeout(timer);
  }
}

async function version(name) {
  const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
  return JSON.parse(await readFile(manifest, "utf8")).version;
}

// The letters and digits of `text`, in lower case, after every escape is decoded: of a URL, JSON, or HTML,
// one inside another too. A signature reads the same however an answer quotes it.
function plain(text) {
  const character = (digits, base) => {
    const code = parseInt(digits, base);
    return code <= 0x10ffff ? String.fromCodePoint(code) : "";
  };
  for (let before; before !== text;) {
    before = text;
    text = text
      .replace(/\\+u\{([0-9a-f]+)\}/gi, (_, digits) => character(digits, 16))
      .replace(/\\+u([0-9a-f]{4})/gi, (_, digits) => character(digits, 16))
      .replace(/\\+x([0-9a-f]{2})/gi, (_, digits) => character(digits, 16))
      .replace(/\\+[nrt]?/g, "")
      .replace(/%([0-9a-f]{2})/gi, (_, digits) => character(digits, 16))
      .replace(/&#x([0-9a-f]+);?/gi, (_, digits) => character(digits, 16))
      .replace(/&#([0-9]+);?/g, (_, digits) => character(digits, 10))
      .replace(/&amp;/gi, "&")
      .replace(/&(plus|sol|equals);/gi, "");
  }
  return text.replace(/[^a-z0-9]/gi, "").toLowerCase();
}

// Whether `text` holds a signature this run made, or a part of one that is at least 23 letters and digits long.
function holdsSignature(text) {
  const found = plain(text);
  return signatures.some((signature) => plain(signature).match(/.{12}/g).some((part) => found.includes(part)));
}

// The results as text, which never hold the signature of a shared access signature. They keep its other
// fields, so each blob-sas case that passed has a request that shows them. An error here doesn't quote
// what it found.
function serialize(report) {
  const text = JSON.stringify(report, null, 2);
  assert.ok(!holdsSignature(text), "The results hold the signature of a shared access signature, which is a credential.");
  for (const { id, outcome, exchanges = [] } of report.cases) {
    const signed = exchanges.map(({ request }) => new URL(request.target, "http://localhost").searchParams)
      .filter((fields) => fields.has("sig"));
    for (const fields of signed) {
      assert.ok(fields.get("sig") === "{signature}", `A request of ${id} keeps its signature.`);
      assert.ok(["sv", "sr", "sp"].every((name) => fields.get(name)), `A signed request of ${id} lost a field.`);
    }
    const expected = outcome === "passed" && id.startsWith("blob-sas-");
    assert.ok(!expected || signed.length > 0, `${id} passed without a signed request.`);
  }
  return text;
}

// Runs each test, prints its result, and writes the results with what `report` holds already.
async function record(tests, file, report) {
  report = {
    replacements: { "{blob}": BLOB_ENDPOINT, "{queue}": QUEUE_ENDPOINT, "{account}": ACCOUNT }, ...report, cases: [],
  };
  for (const scenario of tests) {
    takeResponses();
    takeExchanges();
    const result = await run(scenario);
    result.exchanges = takeExchanges();
    if (ON_AZURE) {
      result.responses = takeResponses();
      result.detail ??= "The released Storage clients matched the expected result.";
    }
    console.log(summary(result));
    report.cases.push(result);
  }
  await writeFile(file, serialize(report));
}

// A test that fails with a signature in its error shows none of it, in the output or the results, and
// an answer that holds one stops the results from being written, however the server escapes it.
async function checkSignatures() {
  const secret = "c2VjcmV0K29m/2Evc2hhcmVk+2FjY2Vzcw/c2lnbmF0dXJl=";
  const each = (form) => Array.from(secret, (letter) => form(letter.charCodeAt(0))).join("");
  const hex = (code, length) => code.toString(16).padStart(length, "0");
  const percent = each((code) => `%${hex(code, 2)}`);
  const forms = [
    secret, encodeURIComponent(secret), percent, percent.replaceAll("%", "%25"), secret.replaceAll("+", " "),
    secret.replaceAll("/", "\\/"), each((code) => `\\u${hex(code, 4)}`), each((code) => `\\x${hex(code, 2)}`),
    each((code) => `&#x${hex(code, 2)};`), each((code) => `&#${code};`), each((code) => `&#x${hex(code, 2)}`),
    secret.slice(0, 30),
  ];
  const folder = await mkdtemp(join(tmpdir(), "signatures-"));
  const file = join(folder, "results.json");
  const server = createServer((request, response) => {
    const form = forms[request.url.slice(1)];
    response.writeHead(403).end(form ?? "");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const write = process.stdout.write;
  let printed = "";
  process.stdout.write = (text) => {
    printed += text;
    return true;
  };
  try {
    for (const [index, form] of forms.entries()) {
      // The signature is in the error alone, and then in the answer too.
      for (const path of ["none", index]) {
        printed = "";
        const test = async () => {
          signatures.push(secret);
          const { status } = await get(`http://127.0.0.1:${server.address().port}/${path}`);
          assert.strictEqual(status, 200, `The server quoted ${form}.`);
        };
        const written = await record([{ id: "signatures", test, localOnly: false, name: "run.mjs::signatures" }], file)
          .then(() => readFile(file, "utf8"), () => undefined);
        await rm(file, { force: true });
        assert.ok(printed.includes("It got 403 and expected 200. Lines: run.mjs:"), "A failure lost its diagnosis.");
        for (const text of [printed, written ?? ""]) {
          assert.ok(!text.includes(form) && !holdsSignature(text), `Form ${index} of a signature is shown.`);
        }
        assert.ok((written === undefined) === (path === index), `Form ${index} of a signature was handled wrongly.`);
        signatures.pop();
      }
    }
  } finally {
    process.stdout.write = write;
    server.close();
    await rm(folder, { recursive: true });
  }
}

const [first, ...rest] = process.argv.slice(2);
if (first !== "--versions") await checkSignatures();
if (first === "--versions") {
  for (const name of rest) console.log(await version(name));
} else if (first === "--results") {
  const report = {};
  if (ON_AZURE) {
    report.started = await waitForAccount();
    report.versions = {};
    for (const name of ["@azure/storage-blob", "storage-blob-2026-02-06", "@azure/storage-queue"]) report.versions[name] = await version(name);
  }
  await record(scenarios, rest[0], report);
  // A test that timed out can leave a request open.
  process.exit(0);
} else {
  const scenario = scenarios.find((candidate) => candidate.id === first);
  if (!scenario) {
    console.error(`Name a scenario: ${scenarios.map((candidate) => candidate.id).join(", ")}.`);
    process.exit(2);
  }
  const result = await run(scenario);
  console.log(summary(result));
  process.exit(result.outcome === "failed" ? 1 : 0);
}
