import assert from "node:assert/strict";
import { test } from "node:test";
import coreTypes from "azure-devops-node-api/interfaces/CoreInterfaces.js";
import operationTypes from "azure-devops-node-api/interfaces/common/OperationsInterfaces.js";
import { client, marker, start } from "./scenario-client.js";

const guid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
const capabilities = {
  versioncontrol: { sourceControlType: "Git" },
  processTemplate: { templateTypeId: "6b724908-ef14-45cf-84f8-768b5384da45" },
};

async function create(core, endpoint, name, description) {
  const reference = await core.queueCreateProject({
    name, description, visibility: coreTypes.ProjectVisibility.Private,
    capabilities,
  });
  assert.match(reference.id, guid);
  assert.equal(reference.status, operationTypes.OperationStatus.Queued);
  assert.equal(new URL(reference.url).origin, new URL(endpoint).origin);

  // This SDK release has no generated operations API. Use its published REST client.
  const result = await core.rest.get(`${reference.url}?api-version=7.1`);
  assert.equal(result.statusCode, 200);
  assert.equal(result.result.id, reference.id);
  assert.equal(result.result.status, "succeeded");
  const projectUrl = new URL(result.result.resultUrl.resultUrl);
  assert.equal(projectUrl.origin, new URL(endpoint).origin);
  const id = projectUrl.pathname.split("/").at(-1);
  assert.match(id, guid);
  const project = await core.getProject(id, true);
  assert.equal(project.id, id);
  assert.equal(project.name, name);
  assert.equal(project.description, description);
  assert.equal(project.visibility, coreTypes.ProjectVisibility.Private);
  assert.equal(project.state, "wellFormed");
  assert.equal(project.capabilities.versioncontrol.sourceControlType, "Git");
  assert.equal(new URL(project.url).origin, new URL(endpoint).origin);
  return { reference, project };
}

test("the released client creates distinct projects and retrieves their own state", { timeout: 20000 }, async (t) => {
  const endpoints = await start(t);
  const core = await client(endpoints.devOps).getCoreApi();
  const first = await create(core, endpoints.devOps, "Review Sandbox", "Review integration");
  const wire = await core.rest.create(
    new URL("fabrikam/_apis/projects?api-version=7.1", endpoints.devOps).href,
    { name: "Wire Status", capabilities },
  );
  assert.equal(wire.statusCode, 202);
  assert.equal(wire.result.status, "queued");
  const second = await create(core, endpoints.devOps, "Release Checks", "Release integration");
  assert.notEqual(first.project.id, second.project.id);
  assert.notEqual(first.reference.id, second.reference.id);
  const again = await core.getProject(first.project.id, true);
  assert.deepEqual(again, first.project);
  const withoutCapabilities = await core.getProject(first.project.id);
  assert.equal(Object.hasOwn(withoutCapabilities, "capabilities"), false);
  await assert.rejects(core.getProject(first.project.id, true, true), { statusCode: 501 });

  const other = await client(endpoints.devOps, "contoso").getCoreApi();
  assert.equal(await other.getProject(first.project.id), null);
  const missingProject = await other.rest.get(
    new URL(`contoso/_apis/projects/${first.project.id}?api-version=7.1`, endpoints.devOps).href,
  );
  assert.equal(missingProject.statusCode, 404);
  const missingOperation = await other.rest.get(
    new URL(`contoso/_apis/operations/${first.reference.id}?api-version=7.1`, endpoints.devOps).href,
  );
  assert.equal(missingOperation.statusCode, 404);
  const sameName = await create(other, endpoints.devOps, first.project.name, "Another organization");
  assert.notEqual(sameName.project.id, first.project.id);
});

test("unsupported versions, fields, credentials and routes fail without creating state", { timeout: 20000 }, async (t) => {
  const endpoints = await start(t);
  const url = new URL("fabrikam/_apis/projects", endpoints.devOps);
  const request = (body, version = "7.1", authorization = `Bearer ${marker}`) => fetch(
    `${url}?api-version=${version}`, {
      method: "POST",
      headers: { authorization, "content-type": "application/json" },
      body: JSON.stringify(body),
    },
  );
  const valid = { name: "Rejected", capabilities };
  assert.equal((await request(valid, "7.2")).status, 501);
  assert.equal((await request({ ...valid, unexpected: true })).status, 501);
  assert.equal((await request(valid, "7.1", "Bearer not-the-local-marker")).status, 401);
  const core = await client(endpoints.devOps).getCoreApi();
  await create(core, endpoints.devOps, "Rejected", "Rejected writes left no project");
  assert.equal((await fetch(new URL("fabrikam/_apis/git/repositories", endpoints.devOps))).status, 501);
});

test("discovery allows missing versions but rejects unsupported explicit versions", { timeout: 20000 }, async (t) => {
  const { devOps } = await start(t);
  for (const resource of ["Location", "core", "git"]) {
    const url = new URL(`fabrikam/_apis/${resource}`, devOps);
    for (const [query, accept, expected] of [
      ["", "application/json", 200],
      ["?api-version=7.1", "application/json", 200],
      ["", "application/json;api-version=7.1", 200],
      ["?api-version=7.2", "application/json", 501],
      ["", "application/json;api-version=7.2", 501],
      ["?api-version=7.1", "application/json;api-version=7.2", 501],
      ["?api-version", "application/json", 501],
    ]) {
      const response = await fetch(`${url}${query}`, {
        method: "OPTIONS", headers: { authorization: `Bearer ${marker}`, accept },
      });
      assert.equal(response.status, expected, `${resource}${query}: ${accept}`);
      const body = await response.json();
      if (expected === 200) assert.ok(body.value.length > 0);
      else assert.equal(body.typeKey, "AzureDoubleUnsupported");
    }
  }
  const resourceAreas = await fetch(new URL("fabrikam/_apis/resourceAreas", devOps), {
    headers: { authorization: `Bearer ${marker}` },
  });
  assert.equal(resourceAreas.status, 501, "only OPTIONS discovery permits a missing version");
});

test("valueless plugin and history query parameters are rejected", { timeout: 20000 }, async (t) => {
  const endpoints = await start(t);
  const core = await client(endpoints.devOps).getCoreApi();
  const { project, reference } = await create(core, endpoints.devOps, "Query Options", "Query rejection");
  const paths = [
    `fabrikam/_apis/operations/${reference.id}?api-version=7.1&pluginId`,
    `fabrikam/_apis/projects/${project.id}?api-version=7.1&includeHistory`,
  ];
  const statuses = await Promise.all(paths.map(async (path) => {
    const response = await fetch(new URL(path, endpoints.devOps), {
      headers: { authorization: `Bearer ${marker}` },
    });
    return response.status;
  }));
  assert.deepEqual(statuses, [501, 501]);
});

test("overlapping creates preserve every project and fresh instances share no state", { timeout: 20000 }, async (t) => {
  const endpoints = await start(t);
  const core = await client(endpoints.devOps).getCoreApi();
  const results = await Promise.all(Array.from({ length: 8 }, (_, index) =>
    create(core, endpoints.devOps, `Review ${index}`, `Parallel project ${index}`)));
  assert.equal(new Set(results.map(({ project }) => project.id)).size, results.length);
  for (const { project } of results) {
    assert.deepEqual(await core.getProject(project.id, true), project);
  }
  const fresh = await start(t);
  const other = await client(fresh.devOps).getCoreApi();
  assert.equal(await other.getProject(results[0].project.id), null);
  const missing = await other.rest.get(
    new URL(`fabrikam/_apis/projects/${results[0].project.id}?api-version=7.1`, fresh.devOps).href,
  );
  assert.equal(missing.statusCode, 404);
});
