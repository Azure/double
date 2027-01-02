// The runner of the ported Azurite tests. `--results <file>` runs every test and writes the results
// the acceptance check reads, a scenario ID runs that test alone, and `--versions <package>...`
// prints the installed version of each package. In a run against Azure, the results also hold the time
// of Azure's first answer, the package versions, and each response's status and error code. Both runs
// write each test's exchanges. Reference runs admit only canonical comparison values.
import assert from "node:assert";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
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

// Raw diagnostics are used only before a local run has made any signature.
function detail(error) {
  const text = String(error.stack ?? error);
  return (ON_AZURE ? text.replaceAll(ACCOUNT, "<account>") : text).slice(0, 3000);
}

// Safe diagnostics throughout a reference run or after a local run makes a signature. An error can hold it in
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

async function run(scenario, referenceRun = ON_AZURE) {
  if (ON_AZURE && scenario.localOnly) {
    return {
      id: scenario.id, outcome: "skipped", tests: [scenario.name],
      detail: "This case needs a Table listener and accounts provisioned through local Resource Manager.",
    };
  }
  const late = new Error(`Timed out after ${TIMEOUT / 1000} seconds.`);
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimeout(() => reject(late), TIMEOUT);
  });
  try {
    await Promise.race([scenario.test(), expired]);
    return { id: scenario.id, outcome: "passed", tests: [scenario.name] };
  } catch (error) {
    const describe = referenceRun || signatures.length > 0 ? signedDetail : detail;
    return { id: scenario.id, outcome: "failed", tests: [scenario.name], detail: describe(error) };
  } finally {
    clearTimeout(timer);
  }
}

async function version(name) {
  const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
  return JSON.parse(await readFile(manifest, "utf8")).version;
}

// Decodes common URL, JSON, and HTML escapes for the additional signature check.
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

// Looks for 12-character parts of a signature this run made.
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

let reference;

// The exchanges of the case `id` as a reference results file holds them. The rules replace changing values
// first. The suite makes each request, so a request is kept. An answer can quote a signature in any form, so
// each of its values must be in the committed recording or in `answers`, which declares the values that a
// new case expects. Another value is refused with an error that names its place and doesn't quote it.
async function safeExchanges(id, exchanges, replacements, answers) {
  reference ??= Promise.all(["azure-exchanges.json", "exchange-rules.json", "new-answers.json"].map(async (name) =>
    JSON.parse(await readFile(new URL(name, import.meta.url), "utf8"))));
  const [recording, rules, declared] = await reference;
  const expected = answers ?? declared;
  const examples = Object.values(recording.cases).flat().map(({ response }) => response);
  const normal = (text, bodies = []) => {
    for (const [placeholder, value] of Object.entries(replacements).sort((a, b) => b[1].length - a[1].length)) {
      if (value) text = text.replaceAll(value, placeholder);
    }
    for (const { pattern, placeholder, body } of rules.patterns) {
      if (!body || bodies.some((text) => text.includes(body))) {
        text = text.replace(new RegExp(pattern, "g"), () => placeholder);
      }
    }
    return text;
  };
  return exchanges.map(({ request, response }, index) => {
    const unsafe = (place) => {
      const message = `Exchange ${index + 1} of ${id} can't be recorded safely: the response has ${place}.`;
      throw Object.assign(new Error(message), { code: "UNSAFE_REFERENCE" });
    };
    const answerBody = (text) =>
      examples.some(({ body }) => body === text) || expected.bodies.includes(text) ? text : unsafe("an unexpected body");
    const answerHeader = (name, text) => {
      const values = examples.filter(({ headers }) => Object.hasOwn(headers, name)).map(({ headers }) => headers[name]);
      if (Object.hasOwn(expected.headers, name)) values.push(...expected.headers[name]);
      if (values.length === 0) unsafe("a header that no expected answer has");
      return values.includes(text) ? text : unsafe(`an unexpected value in the header ${name}`);
    };
    if (!Number.isInteger(response.status) || response.status < 100 || response.status > 599) unsafe("an invalid status");
    const bodies = [request, response].map((message) => normal(message.body ??
      `{${message.length} bytes, SHA-256 ${message.digest}}`));
    const message = (side, raw, body) => {
      const headers = {};
      for (const [name, text] of Object.entries(raw.headers)) {
        if (rules.connection.includes(name) || (side === "response" && name === "content-length" &&
          rules.bodiless.includes(response.status))) continue;
        if (rules.redact.includes(name)) headers[name] = "{redacted}";
        else if (name === "content-length" && /^\d{1,16}$/.test(text) && Number.isSafeInteger(Number(text))) {
          headers[name] = String(raw.body !== null && Number(text) === raw.length ? Buffer.byteLength(body) : Number(text));
        } else {
          const changed = normal(text, bodies);
          headers[name] = side === "response" ? answerHeader(name, changed) : changed;
        }
      }
      return { headers, body: side === "response" ? answerBody(body) : body, length: Buffer.byteLength(body) };
    };
    return {
      request: { ...message("request", request, bodies[0]), method: request.method,
        target: normal(request.target) },
      response: { ...message("response", response, bodies[1]), status: response.status },
    };
  });
}

// Runs each test, prints its result, and writes the results with what `report` holds already.
async function record(tests, file, report, referenceRun = ON_AZURE, answers = undefined) {
  report = {
    replacements: { "{blob}": BLOB_ENDPOINT, "{queue}": QUEUE_ENDPOINT, "{account}": ACCOUNT }, ...report, cases: [],
  };
  for (const scenario of tests) {
    takeResponses();
    takeExchanges();
    const result = await run(scenario, referenceRun);
    result.exchanges = takeExchanges();
    if (referenceRun) {
      takeResponses();
      result.detail ??= "The released Storage clients matched the expected result.";
    }
    console.log(summary(result));
    report.cases.push(result);
  }
  if (referenceRun) {
    for (const result of report.cases) {
      result.exchanges = await safeExchanges(result.id, result.exchanges, report.replacements, answers);
      result.responses = result.exchanges.map(({ request, response }) =>
        `${request.method} ${response.status}${response.headers["x-ms-error-code"] ? ` ${response.headers["x-ms-error-code"]}` : ""}`);
    }
    report.replacements = {};
  }
  await writeFile(file, serialize(report));
}

// A case that no recording holds is recorded when its new answer is declared. Any part of the answer that
// isn't declared stops the results from being written, and the error names its place and not its text.
async function checkNewAnswer(file, test, send) {
  const text = "<Example>An answer that no recording holds</Example>";
  const declared = { headers: { "x-ms-example": ["new"] }, bodies: [text] };
  const attempt = async (headers, answer, answers) => {
    send({ status: 201, answer, headers });
    await rm(file, { force: true });
    await record([{ id: "blob-sas-new", test, name: "sas.mjs::blob-sas-new" }], file, {}, true, answers);
  };
  await attempt({ "x-ms-example": "new" }, text, declared);
  const [{ request, response }] = JSON.parse(await readFile(file, "utf8")).cases[0].exchanges;
  const target = "/container{unique}/blob{unique}?comp=new&sv=2026-10-06&sr=b&sp=w&sig={signature}";
  assert.strictEqual(request.target, target);
  assert.strictEqual(response.status, 201);
  assert.strictEqual(response.body, text);
  assert.strictEqual(response.headers["x-ms-example"], "new");
  const [recording] = await reference;
  const saved = Object.values(recording.cases).flat();
  assert.ok(!saved.some((each) => each.request.target === target || each.response.body === text),
    "The recording holds the exchange that stands for a new one.");
  for (const [headers, answer, answers, place] of [
    [{ "x-ms-example": "new" }, "unchecked", declared, "an unexpected body"],
    [{ "x-ms-example": "unchecked" }, text, declared, "an unexpected value in the header x-ms-example"],
    [{ "x-ms-unchecked": "new" }, text, declared, "a header that no expected answer has"],
    [{ "x-ms-example": "new" }, text, { headers: declared.headers, bodies: [] }, "an unexpected body"],
    [{ "x-ms-example": "new" }, text, { headers: {}, bodies: [text] }, "a header that no expected answer has"],
  ]) {
    await assert.rejects(attempt(headers, answer, answers), {
      code: "UNSAFE_REFERENCE",
      message: `Exchange 1 of blob-sas-new can't be recorded safely: the response has ${place}.`,
    });
    await assert.rejects(stat(file), { code: "ENOENT" });
  }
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
    secret.slice(0, 30), each((code) => `&bsol;u${hex(code, 4)}`),
    Array.from(secret, (letter) => `<span>${letter}</span>`).join(""),
  ];
  const folder = await mkdtemp(join(tmpdir(), "signatures-"));
  const file = join(folder, "results.json");
  let answer = "";
  let status = 403;
  let headers = {};
  const server = createServer((request, response) => {
    response.writeHead(status, headers).end(answer);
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
        answer = path === index ? form : "";
        const test = async () => {
          signatures.push(secret);
          const { status } = await get(`http://127.0.0.1:${server.address().port}/container000000000000000000?restype=container`);
          assert.strictEqual(status, 200, `The server quoted ${form}.`);
        };
        const recording = record([{ id: "signatures", test, localOnly: false, name: "run.mjs::signatures" }], file, {}, true);
        let written;
        if (path === index) {
          await assert.rejects(recording, (error) =>
            error.code === "UNSAFE_REFERENCE" || (error instanceof assert.AssertionError &&
              error.message === "The results hold the signature of a shared access signature, which is a credential."));
          await assert.rejects(stat(file), { code: "ENOENT" });
        } else {
          await recording;
          written = await readFile(file, "utf8");
        }
        assert.ok(printed.includes("It got 403 and expected 200. Lines: run.mjs:"), "A failure lost its diagnosis.");
        for (const text of [printed, written ?? ""]) {
          assert.ok(!text.includes(form) && !holdsSignature(text), `Form ${index} of a signature is shown.`);
        }
        assert.ok((written === undefined) === (path === index), `Form ${index} of a signature was handled wrongly.`);
        signatures.pop();
        await rm(file, { force: true });
      }
    }
    signatures.push(secret);
    printed = "";
    answer = secret;
    const test = async () => {
      const { body } = await get(`http://127.0.0.1:${server.address().port}/container000000000000000000?restype=container`);
      assert.fail(body);
    };
    const result = await run({ id: "later", test, name: "run.mjs::later" });
    console.log(summary(result));
    assert.ok(!printed.includes(secret) && !holdsSignature(printed), "A later case shows an earlier signature.");
    signatures.pop();
    status = 200;
    answer = "Hello World";
    headers = { "x-ms-version": "2026-10-06" };
    const signed = async () => {
      signatures.push(secret);
      const { body } = await get(`http://127.0.0.1:${server.address().port}/container000000000000000000/blob000000000000000000` +
        `?sv=2026-10-06&se=2027-01-02T09:00:00Z&sr=b&sp=r&sig=${encodeURIComponent(secret)}`);
      assert.strictEqual(body, "Hello World");
    };
    await record([{ id: "blob-sas-read", test: signed, name: "sas.mjs::blob-sas-read" }], file, {}, true);
    const saved = JSON.parse(await readFile(file, "utf8")).cases[0].exchanges[0];
    assert.strictEqual(saved.response.body, "Hello World");
    assert.strictEqual(saved.response.headers["x-ms-version"], "2026-10-06");
    const fields = new URL(saved.request.target, "http://localhost").searchParams;
    assert.strictEqual(fields.get("sig"), "{signature}");
    assert.deepStrictEqual(["sv", "sr", "sp"].map((name) => fields.get(name)), ["2026-10-06", "b", "r"]);
    signatures.pop();
    await checkNewAnswer(file, async () => {
      signatures.push(secret);
      await get(`http://127.0.0.1:${server.address().port}/container000000000000000000/blob000000000000000000` +
        `?comp=new&sv=2026-10-06&sr=b&sp=w&sig=${encodeURIComponent(secret)}`);
    }, (sent) => ({ status, answer, headers } = sent));
    signatures.length = 0;
    const [recording] = await reference;
    for (const [id, exchanges] of Object.entries(recording.cases)) {
      const safe = await safeExchanges(id, exchanges, {});
      for (const exchange of safe) {
        delete exchange.request.length;
        delete exchange.response.length;
      }
      assert.deepStrictEqual(safe, exchanges, "Safe recording changes existing comparison fields.");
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
} else if (first === "--check-signatures") {
  console.log("Signature checks passed.");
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
