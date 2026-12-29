// The runner of the ported Azurite tests. `--results <file>` runs every test and writes the results
// the acceptance check reads, a scenario ID runs that test alone, and `--versions <package>...`
// prints the installed version of each package. In a run against Azure, the results also hold the time
// of Azure's first answer, the package versions, and each response's status and error code.
import { readFile, writeFile } from "node:fs/promises";
import * as blob from "./blob.mjs";
import { ACCOUNT, ON_AZURE, takeResponses, waitForAccount } from "./fixture.mjs";
import * as queue from "./queue.mjs";
import * as table from "./table.mjs";

const TIMEOUT = 120_000;
const suites = [
  ["blob.mjs", blob.tests, false],
  ["queue.mjs", queue.tests, false],
  ["tests/acceptance/storage/javascript/table.mjs", table.tests, true],
];
const scenarios = suites.flatMap(([file, tests, localOnly]) =>
  Object.entries(tests).map(([id, test]) => ({ id, test, localOnly, name: `${file}::${id}` })));

function show({ id, outcome, detail }) {
  const label = { passed: "PASS", failed: "FAIL", skipped: "SKIP" }[outcome];
  console.log(`${label} ${id}${detail ? `\n${detail}` : ""}`);
}

async function run(scenario) {
  if (ON_AZURE && scenario.localOnly) {
    return {
      id: scenario.id, outcome: "skipped", tests: [scenario.name],
      detail: "This case needs a Table listener and accounts provisioned through local Resource Manager.",
    };
  }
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

async function version(name) {
  const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
  return JSON.parse(await readFile(manifest, "utf8")).version;
}

const [first, ...rest] = process.argv.slice(2);
if (first === "--versions") {
  for (const name of rest) console.log(await version(name));
} else if (first === "--results") {
  const report = { cases: [] };
  if (ON_AZURE) {
    report.started = await waitForAccount();
    report.versions = {};
    for (const name of ["@azure/storage-blob", "@azure/storage-queue"]) report.versions[name] = await version(name);
  }
  for (const scenario of scenarios) {
    takeResponses();
    const result = await run(scenario);
    if (ON_AZURE) {
      result.responses = takeResponses();
      result.detail = (result.detail ?? "The released Storage clients matched the expected result.").replaceAll(ACCOUNT, "<account>");
    }
    show(result);
    report.cases.push(result);
  }
  await writeFile(rest[0], JSON.stringify(report, null, 2));
  // A test that timed out can leave a request open.
  process.exit(0);
} else {
  const scenario = scenarios.find((candidate) => candidate.id === first);
  if (!scenario) {
    console.error(`Name a scenario: ${scenarios.map((candidate) => candidate.id).join(", ")}.`);
    process.exit(2);
  }
  const result = await run(scenario);
  show(result);
  process.exit(result.outcome === "failed" ? 1 : 0);
}
