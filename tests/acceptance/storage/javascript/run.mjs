// The runner of the ported Azurite tests. `--results <file>` runs every test and writes the results
// the acceptance check reads, a scenario ID runs that test alone, and `--versions <package>...`
// prints the installed version of each package. In a run against Azure, the results also hold the time
// of Azure's first answer, the package versions, and each response's status and error code. Both runs
// write each test's exchanges and the values of the run that they hold.
import { readFile, writeFile } from "node:fs/promises";
import * as blob from "./blob.mjs";
import { takeExchanges, takeResponses } from "./exchanges.mjs";
import { ACCOUNT, BLOB_ENDPOINT, ON_AZURE, QUEUE_ENDPOINT, waitForAccount } from "./fixture.mjs";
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

// What failed. On Azure, the account's name is replaced before the text is cut, which could leave a part of it.
function detail(error) {
  const text = String(error.stack ?? error);
  return (ON_AZURE ? text.replaceAll(ACCOUNT, "<account>") : text).slice(0, 3000);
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
    return { id: scenario.id, outcome: "failed", tests: [scenario.name], detail: detail(error) };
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
  const report = {
    replacements: { "{blob}": BLOB_ENDPOINT, "{queue}": QUEUE_ENDPOINT, "{account}": ACCOUNT },
    cases: [],
  };
  if (ON_AZURE) {
    report.started = await waitForAccount();
    report.versions = {};
    for (const name of ["@azure/storage-blob", "@azure/storage-queue"]) report.versions[name] = await version(name);
  }
  for (const scenario of scenarios) {
    takeResponses();
    takeExchanges();
    const result = await run(scenario);
    result.exchanges = takeExchanges();
    if (ON_AZURE) {
      result.responses = takeResponses();
      result.detail ??= "The released Storage clients matched the expected result.";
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
