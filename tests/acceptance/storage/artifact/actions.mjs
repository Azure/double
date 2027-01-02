// Shared by the suites that run GitHub Actions clients: a stand-in for the GitHub service that gives a
// client its signed addresses, and the command line that runs a suite's tests.
import assert from "node:assert";
import { subscribe, unsubscribe } from "node:diagnostics_channel";
import { readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { BLOB_ENDPOINT, signatures } from "./fixture.mjs";

const TIMEOUT = 120_000;

// Starts a service that answers the calls in `answers`, a map of call names to functions, under the
// name `name`, and points the client at it with `token`. Returns the calls it got and `stop`.
export async function startService(name, answers, token) {
  const prefix = `/twirp/github.actions.results.api.v1.${name}/`;
  const calls = [];
  const server = createServer(async (request, response) => {
    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const call = request.url.startsWith(prefix) ? request.url.slice(prefix.length) : "";
      assert.ok(Object.hasOwn(answers, call), `The client made an unknown call: ${request.method} ${request.url}.`);
      calls.push(call);
      const answer = JSON.stringify(await answers[call](JSON.parse(Buffer.concat(chunks).toString())));
      response.writeHead(200, { "Content-Type": "application/json" }).end(answer);
    } catch (error) {
      // The client doesn't retry a 400 answer, and its error holds the message.
      response.writeHead(400, { "Content-Type": "application/json" }).end(JSON.stringify({ msg: error.message }));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  process.env.ACTIONS_RUNTIME_TOKEN = token;
  process.env.ACTIONS_RESULTS_URL = `http://127.0.0.1:${server.address().port}/`;
  return {
    calls,
    stop: () => new Promise((resolve) => {
      server.close(resolve);
      server.closeAllConnections();
    }),
  };
}

// Runs `test` and returns the requests to Blob Storage that got an answer while it ran: the method, the
// `comp` parameter, the length of the request body, and the status and error code of the answer.
export async function storageRequests(test) {
  const requests = [];
  const { port } = new URL(BLOB_ENDPOINT);
  const record = ({ request, response }) => {
    if (new URL(`http://${request.getHeader("host")}`).port !== port) return;
    requests.push({
      method: request.method,
      comp: new URL(request.path, BLOB_ENDPOINT).searchParams.get("comp"),
      length: Number(request.getHeader("content-length") ?? 0),
      status: response.statusCode,
      code: response.headers["x-ms-error-code"],
    });
  };
  subscribe("http.client.response.finish", record);
  try {
    await test();
  } finally {
    unsubscribe("http.client.response.finish", record);
  }
  return requests;
}

// `text` without the signatures this run made, as they are or escaped once or twice. Each is a
// credential of a local account.
function redact(text) {
  for (const signature of signatures) {
    const escaped = encodeURIComponent(signature);
    for (const form of [signature, escaped, encodeURIComponent(escaped)]) text = text.replaceAll(form, "{signature}");
  }
  return text;
}

// The client writes its progress and the signature of each address to the output, as commands for a
// GitHub runner. They are shown, without the signatures and debug messages, only when a test fails. The
// output stays captured after a test, because a client that timed out can still write.
let output = "";
function capture() {
  const print = process.stdout.write.bind(process.stdout);
  process.stdout.write = (text) => {
    output += text;
    return true;
  };
  return print;
}

async function run(tests, id, print) {
  output = "";
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`Timed out after ${TIMEOUT / 1000} seconds.`)), TIMEOUT);
  });
  const result = { id, outcome: "passed", tests: [`run.mjs::${id}`] };
  try {
    await Promise.race([tests[id](), expired]);
  } catch (error) {
    result.outcome = "failed";
    const shown = output.replaceAll(/^::debug::.*\n/gm, "");
    result.detail = redact(`${error.stack ?? error}\n${shown}`).slice(0, 3000);
  } finally {
    clearTimeout(timer);
  }
  print(`${result.outcome === "passed" ? "PASS" : "FAIL"} ${id}${result.detail ? `\n${result.detail}` : ""}\n`);
  return result;
}

async function version(name) {
  const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
  return JSON.parse(await readFile(manifest, "utf8")).version;
}

// Runs the command line for `tests`, a map of scenario IDs to functions. `--results <file>` runs every
// test and writes the results the acceptance check reads, a scenario ID runs that test alone, and
// `--versions <package>...` prints the installed version of each package.
export async function main(tests) {
  const [first, ...rest] = process.argv.slice(2);
  if (first === "--versions") {
    for (const name of rest) console.log(await version(name));
  } else if (first === "--results") {
    const cases = [];
    const print = capture();
    for (const id of Object.keys(tests)) cases.push(await run(tests, id, print));
    await writeFile(rest[0], JSON.stringify({ cases }, null, 2));
    // A test that timed out can leave a request open.
    process.exit(0);
  } else if (Object.hasOwn(tests, first ?? "")) {
    process.exit((await run(tests, first, capture())).outcome === "failed" ? 1 : 0);
  } else {
    console.error(`Name a scenario: ${Object.keys(tests).join(", ")}.`);
    process.exit(2);
  }
}
