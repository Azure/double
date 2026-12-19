import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { getJson, PREFIX, startInstance } from "./harness.mjs";
import { browserIn } from "./pages.mjs";

const fixtures = new URL("../../../tests/clients/azure-devops/", import.meta.url);
const binary = process.env.AZURE_DOUBLE ?? fileURLToPath(new URL(
  `../../../target/debug/azure-double${process.platform === "win32" ? ".exe" : ""}`, import.meta.url,
));

const organization = "fabrikam";
const json = { "content-type": "application/json" };
const packageFile = new URL("fixtures/review-tab.vsix", fixtures);

function startDevOps(t) {
  return startInstance(t, ["--devops-port", "0"], binary);
}

async function createProject(devOps) {
  const authorization = "Bearer azure-double-local";
  const queued = await fetch(new URL(`${organization}/_apis/projects?api-version=7.1`, devOps), {
    method: "POST", headers: { ...json, authorization }, body: JSON.stringify({
      name: "Portal Reviews",
      capabilities: {
        versioncontrol: { sourceControlType: "Git" },
        processTemplate: { templateTypeId: "6b724908-ef14-45cf-84f8-768b5384da45" },
      },
    }),
  });
  assert.equal(queued.status, 202);
  const operation = await fetch(`${(await queued.json()).url}?api-version=7.1`, { headers: { authorization } });
  assert.equal(operation.status, 200);
  return (await operation.json()).resultUrl.resultUrl.split("/").at(-1);
}

async function reviewScenario() {
  return JSON.parse(await readFile(new URL("review-scenario.json", fixtures), "utf8"));
}

async function rejectConditionThenRetry(portal, path, input, readBack, initial) {
  const url = new URL(path, portal);
  const body = JSON.stringify(input);
  const post = (headers) => fetch(url, { method: "POST", headers, body });
  const rejected = await post({ ...json, "If-Match": "*" });
  assert.equal(rejected.status, 400, path);
  const { error } = await rejected.json();
  assert.equal(error.code, "InvalidInput", path);
  assert.match(error.message, /keeps no versions, so it takes no If-Match\. Send the request without it\./, path);
  assert.deepEqual(await readBack(), initial, `${path}: rejection changed state`);

  const retried = await post(json);
  assert.equal(retried.status, 200, path);
  return retried.json();
}

test("DevOps scenario import rejects If-Match without creating a fixture", async (t) => {
  const { portal, endpoints: { devOps } } = await startDevOps(t);
  const projectId = await createProject(devOps);
  const scenario = await reviewScenario();
  const { actor, repository, pullRequest } = scenario;
  const path = `${PREFIX}/devops/scenarios/${organization}/${projectId}`;
  const readBack = () => getJson(portal, `${path}/${repository.id}/${pullRequest.pullRequestId}`);
  const initial = await readBack();
  assert.equal(initial.status, 404);
  assert.equal(initial.body.error.code, "NotFound");

  const imported = await rejectConditionThenRetry(portal, path, { scenario }, readBack, initial);
  assert.equal(imported.projectId, projectId);
  assert.equal(imported.repositoryId, repository.id);
  assert.equal(imported.pullRequestId, pullRequest.pullRequestId);
  const shown = await readBack();
  assert.equal(shown.status, 200);
  assert.deepEqual(shown.body.scenario, {
    actor,
    repository,
    pullRequest: {
      ...pullRequest,
      reviewers: pullRequest.reviewers.map((reviewer) => ({
        isFlagged: false, isContainer: false, ...reviewer,
      })),
    },
  });
});

test("DevOps extension install rejects If-Match without installing a package", async (t) => {
  const { portal } = await startDevOps(t);
  const path = `${PREFIX}/devops/extensions/${organization}`;
  const readBack = () => getJson(portal, path);
  const initial = await readBack();
  assert.deepEqual(initial, { status: 200, body: [] });

  const base64 = (await readFile(packageFile)).toString("base64");
  const installed = await rejectConditionThenRetry(portal, path, { package: { base64 } }, readBack, initial);
  assert.equal(installed.displayName, "Synthetic Review");
  assert.equal(installed.version, "1.0.0");
  assert.equal(installed.tabName, "Fixture tab");
  assert.deepEqual(await readBack(), { status: 200, body: [installed] });
});

test("the DevOps portal opens a local PR and runs the uploaded synthetic tab", { timeout: 60000 }, async (t) => {
  const { portal, endpoints: { devOps } } = await startDevOps(t);
  const projectId = await createProject(devOps);
  const scenario = await reviewScenario();
  const seeded = await fetch(new URL(`${PREFIX}/devops/scenarios/${organization}/${projectId}`, portal), {
    method: "POST", headers: json, body: JSON.stringify({ scenario }),
  });
  assert.equal(seeded.status, 200);

  const context = await browserIn(t);
  const origins = new Set([new URL(portal).origin, new URL(devOps).origin]);
  const outbound = [];
  await context.route("**/*", (route) => {
    const url = route.request().url();
    if (origins.has(new URL(url).origin)) return route.continue();
    outbound.push(url);
    return route.abort();
  });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(new URL("devops.html", portal).href);
  await page.getByLabel("Organization", { exact: true }).fill(organization);
  await page.getByLabel("Project ID", { exact: true }).fill(projectId);
  await page.getByLabel("Repository ID", { exact: true }).fill(scenario.repository.id);
  await page.getByLabel("Pull request number", { exact: true }).fill(String(scenario.pullRequest.pullRequestId));
  await page.getByRole("button", { name: "Open pull request" }).click();
  await page.getByRole("heading", { name: "Improve the release checklist - #42" }).waitFor();
  await page.getByText("Avery Green - Vote 10", { exact: true }).waitFor();
  assert.equal(await page.getByRole("tab", { name: "Fixture tab" }).count(), 0);

  await page.getByLabel("VSIX package").setInputFiles(fileURLToPath(packageFile));
  await page.getByRole("button", { name: "Install extension" }).click();
  await page.getByText("Synthetic Review 1.0.0 installed locally.", { exact: true }).waitFor();
  const tab = page.getByRole("tab", { name: "Fixture tab" });
  await tab.click();
  assert.equal(await tab.getAttribute("aria-selected"), "true");
  const frame = page.frameLocator('iframe[title="Synthetic Review"]');
  await frame.getByText("The fixture script ran.", { exact: true }).waitFor();
  assert.equal(await frame.locator("html").evaluate(() => location.origin), new URL(devOps).origin);

  await page.reload();
  await tab.click();
  await frame.getByText("The fixture script ran.", { exact: true }).waitFor();
  assert.deepEqual(outbound, []);
  assert.deepEqual(errors, []);
});
