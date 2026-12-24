// The runner of the ported Azurite tests. `--results <file>` runs every test and writes the results
// the acceptance check reads, a scenario ID runs that test alone, and `--versions <package>...`
// prints the installed version of each package.
import { readFile, writeFile } from "node:fs/promises";
import * as blob from "./blob.mjs";
import * as queue from "./queue.mjs";

const TIMEOUT = 120_000;
const suites = { "blob.mjs": blob.tests, "queue.mjs": queue.tests };
const scenarios = Object.entries(suites).flatMap(([file, tests]) =>
  Object.entries(tests).map(([id, test]) => ({ id, test, name: `${file}::${id}` })));

async function run(scenario) {
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`Timed out after ${TIMEOUT / 1000} seconds.`)), TIMEOUT);
  });
  try {
    await Promise.race([scenario.test(), expired]);
    return { id: scenario.id, outcome: "passed", tests: [scenario.name] };
  } catch (error) {
    return { id: scenario.id, outcome: "failed", tests: [scenario.name], detail: String(error.stack ?? error).slice(0, 3000) };
  } finally {
    clearTimeout(timer);
  }
}

const [first, ...rest] = process.argv.slice(2);
if (first === "--versions") {
  for (const name of rest) {
    const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
    console.log(JSON.parse(await readFile(manifest, "utf8")).version);
  }
} else if (first === "--results") {
  const cases = [];
  for (const scenario of scenarios) {
    const result = await run(scenario);
    console.log(`${result.outcome === "passed" ? "PASS" : "FAIL"} ${result.id}${result.detail ? `\n${result.detail}` : ""}`);
    cases.push(result);
  }
  await writeFile(rest[0], JSON.stringify({ cases }, null, 2));
  // A test that timed out can leave a request open.
  process.exit(0);
} else {
  const scenario = scenarios.find((candidate) => candidate.id === first);
  if (!scenario) {
    console.error(`Name a scenario: ${scenarios.map((candidate) => candidate.id).join(", ")}.`);
    process.exit(2);
  }
  const result = await run(scenario);
  console.log(`${result.outcome === "passed" ? "PASS" : "FAIL"} ${result.id}${result.detail ? `\n${result.detail}` : ""}`);
  process.exit(result.outcome === "passed" ? 0 : 1);
}
