import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { PREFIX, startInstance } from "./harness.mjs";
import { browserIn } from "./pages.mjs";

const fixtures = new URL("../../../tests/clients/azure-devops/", import.meta.url);
const binary = process.env.AZURE_DOUBLE ?? fileURLToPath(new URL(
  `../../../target/debug/azure-double${process.platform === "win32" ? ".exe" : ""}`, import.meta.url,
));

test("the DevOps portal opens a local PR and runs the uploaded synthetic tab", { timeout: 60000 }, async (t) => {
  const { portal, endpoints: { devOps } } = await startInstance(t, ["--devops-port", "0"], binary);
  const organization = "fabrikam";
  const json = { "content-type": "application/json" };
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
  const projectId = (await operation.json()).resultUrl.resultUrl.split("/").at(-1);
  const scenario = JSON.parse(await readFile(new URL("review-scenario.json", fixtures), "utf8"));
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

  await page.getByLabel("VSIX package").setInputFiles(fileURLToPath(new URL("fixtures/review-tab.vsix", fixtures)));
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
