import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { test } from "node:test";
import { promisify } from "node:util";
import { chromium } from "playwright-core";
import yauzl from "yauzl";
import { binary, client, createProject, createReviewWorkflow, instant, marker, start } from "./scenario-client.js";

const authorization = `Bearer ${marker}`;
const fixture = JSON.parse(await readFile(new URL("review-scenario.json", import.meta.url), "utf8"));
const repositoryId = fixture.repository.id;
const reviewerIds = fixture.pullRequest.reviewers.map(({ id }) => id);

async function seed(portal, organization, projectId, scenario) {
  const response = await fetch(new URL(`api/management/devops/scenarios/${organization}/${projectId}`, portal), {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ scenario }),
  });
  assert.equal(response.status, 200, await response.text());
}

function originalAssets(archive) {
  return new Promise((resolve, reject) => {
    yauzl.open(archive, { lazyEntries: true }, (error, zip) => {
      if (error) return reject(error);
      const assets = new Map();
      const wanted = new Set(["dist/reviewers.html", "dist/reviewers.js", "dist/reviewers.css"]);
      const fail = (why) => { zip.close(); reject(why); };
      zip.on("error", fail);
      zip.on("end", () => {
        try { assert.equal(assets.size, wanted.size, "the genuine package includes the original HTML, JS and CSS"); resolve(assets); }
        catch (why) { reject(why); }
      });
      zip.on("entry", (entry) => {
        if (!wanted.has(entry.fileName)) return zip.readEntry();
        if (entry.uncompressedSize > 4 * 1024 * 1024) return fail(new Error("An original asset exceeds the local VSIX limit."));
        zip.openReadStream(entry, (why, stream) => {
          if (why) return fail(why);
          const chunks = [];
          stream.on("data", (chunk) => chunks.push(chunk));
          stream.on("error", fail);
          stream.on("end", () => { assets.set(entry.fileName, Buffer.concat(chunks)); zip.readEntry(); });
        });
      });
      zip.readEntry();
    });
  });
}

async function setup(t, { importFixture = false } = {}) {
  const organization = "fabrikam";
  const { portal, devOps } = await start(t);
  const api = client(devOps, organization);
  const core = await api.getCoreApi();
  const projectId = await createProject(core, "Review Sandbox");
  let review;
  if (importFixture) {
    await seed(portal, organization, projectId, fixture);
    review = { ...fixture.pullRequest, repository: fixture.repository, createdBy: fixture.actor };
  } else {
    review = await createReviewWorkflow(api, projectId, fixture);
  }
  const { pullRequestId, repository: { id }, createdBy: actor } = review;
  const root = new URL(`${organization}/${projectId}/_apis/git/repositories/${id}/pullRequests/${pullRequestId}`, devOps);
  const request = (suffix = "", method = "GET", body, query = "api-version=7.1") =>
    fetch(`${root}${suffix}?${query}`, {
      method, headers: { authorization, "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  return { portal, devOps, projectId, organization, request, core, root, api, actor, repositoryId: id, pullRequestId };
}

test("reviewer writes are stateful, scoped and reject invalid batches without partial mutation", { timeout: 30000 }, async (t) => {
  const { request, devOps, portal, projectId, core } = await setup(t, { importFixture: true });
  const before = await (await request()).json();
  assert.equal(before.repository.id, repositoryId);
  assert.deepEqual(before.reviewers.map((reviewer) => reviewer.vote), [10, -5, 0]);
  assert.equal((await request("/reviewers", "PATCH", [{ id: reviewerIds[0] }, { id: "missing" }])).status, 404);
  assert.deepEqual(await (await request()).json(), before);
  assert.equal((await request("/reviewers", "PATCH", [{ id: reviewerIds[0], vote: 10 }])).status, 501);
  assert.equal((await request("/reviewers", "PATCH", [{ id: reviewerIds[0] }, { id: reviewerIds[1] }])).status, 200);
  const created = await request("/threads", "POST", {
    comments: [{ parentCommentId: 0, commentType: "text", content: `@<${reviewerIds[0]}> Please review this pull request again.` }],
    status: "closed",
  });
  assert.equal(created.status, 200);
  const thread = await created.json();
  assert.equal(thread.status, "closed");
  assert.equal(thread.comments[0].author.displayName, fixture.actor.displayName);
  assert.equal(thread.comments[0].publishedDate, "2030-01-02T03:04:05Z");
  await Promise.all(reviewerIds.slice(0, 2).map(async (id) => {
    assert.equal((await request(`/reviewers/${id}`, "PATCH", { isFlagged: true })).status, 200);
  }));
  const after = await (await request()).json();
  assert.deepEqual(after.reviewers.map(({ vote, isFlagged }) => [vote, isFlagged]), [[0, true], [0, true], [0, false]]);
  assert.deepEqual((await (await request("/threads")).json()).value, [thread]);
  assert.equal((await request("", "GET", undefined, "api-version=7.2")).status, 501);
  assert.equal((await fetch(new URL(`contoso/${projectId}/_apis/git/repositories/${repositoryId}/pullRequests/42?api-version=7.1`, devOps), {
    headers: { authorization },
  })).status, 404);
  assert.equal((await fetch(new URL(`fabrikam/${projectId}/_apis/git/repositories/${repositoryId}/pullRequests/42?api-version=7.1`, devOps))).status, 401);
  const otherProject = await createProject(core, "Independent reviews");
  for (const [project, repository, number] of [
    [otherProject, repositoryId, 42],
    [projectId, "20000000-0000-4000-8000-000000000002", 42],
    [projectId, repositoryId, 43],
  ]) {
    const scenario = structuredClone(fixture);
    scenario.repository.id = repository;
    scenario.pullRequest.pullRequestId = number;
    await seed(portal, "fabrikam", project, scenario);
    const url = new URL(`fabrikam/${project}/_apis/git/repositories/${repository}/pullRequests/${number}`, devOps);
    const untouched = await (await fetch(`${url}?api-version=7.1`, { headers: { authorization } })).json();
    assert.deepEqual(untouched.reviewers.map(({ vote }) => vote), [10, -5, 0]);
    const threads = await (await fetch(`${url}/threads?api-version=7.1`, { headers: { authorization } })).json();
    assert.deepEqual(threads.value, []);
  }
  assert.deepEqual(await (await request()).json(), after, "other fixtures never overwrite the changed PR");
});

test("the genuine VSIX installs and its unchanged SDK and reviewer UI save the full workflow", { timeout: 90000 }, async (t) => {
  const archive = process.env.ADO_EXTENSION_VSIX;
  assert.ok(archive, "Set ADO_EXTENSION_VSIX to the genuine locally packaged Request Review VSIX.");
  const originals = await originalAssets(archive);
  const {
    portal, devOps, projectId, organization, request, root: prUrl, api, actor, repositoryId: actualRepositoryId, pullRequestId,
  } = await setup(t);
  const prepared = await (await request()).json();
  const git = await api.getGitApi();
  assert.ok(await git.getRepository(prepared.repository.id, projectId),
    "the browser's pull request must belong to a real SDK-created repository, not an imported fixture");
  assert.notEqual(prepared.repository.id, fixture.repository.id);
  assert.equal(prepared.createdBy.displayName, "Local Author");
  const source = await git.getCommit(prepared.lastMergeSourceCommit.commitId, prepared.repository.id, projectId);
  assert.deepEqual(source.parents, [prepared.lastMergeTargetCommit.commitId], "the feature branch contains an actual new commit");
  const target = await git.getCommit(prepared.lastMergeTargetCommit.commitId, prepared.repository.id, projectId);
  assert.notEqual(source.treeId, target.treeId, "the feature commit changes repository files");
  const packageBody = JSON.stringify({ package: { base64: (await readFile(archive)).toString("base64") } });
  const temporary = await mkdtemp(join(tmpdir(), "azure-double-vsix-"));
  t.after(() => rm(temporary, { recursive: true, force: true }));
  const packageFile = join(temporary, "package.json");
  await writeFile(packageFile, JSON.stringify(JSON.parse(packageBody).package));
  const beforeInstall = await fetch(new URL(`api/management/devops/extensions/${organization}`, portal), {
    method: "POST", headers: { "content-type": "application/json", origin: "https://example.com" },
    body: packageBody,
  });
  assert.equal(beforeInstall.status, 403, "another origin cannot install executable extension assets");
  const invalid = await fetch(new URL(`api/management/devops/extensions/${organization}`, portal), {
    method: "POST", headers: { "content-type": "application/json" },
    body: JSON.stringify({ package: { base64: Buffer.from("not a VSIX").toString("base64") } }),
  });
  assert.equal(invalid.status, 400);
  const browser = await chromium.launch({ executablePath: process.env.PORTAL_BROWSER });
  t.after(() => browser.close());
  const directory = process.env.ADO_DEMO_VIDEO_DIR;
  if (directory) await mkdir(directory, { recursive: true });
  const context = await browser.newContext({
    viewport: { width: 1280, height: 840 }, colorScheme: "light", locale: "en-US", timezoneId: "UTC",
    serviceWorkers: "block",
    ...(directory ? { recordVideo: { dir: directory, size: { width: 1280, height: 840 } } } : {}),
  });
  t.after(() => context.close());
  const localOrigins = new Set([new URL(portal).origin, new URL(devOps).origin]);
  const outbound = [];
  await context.route("**/*", async (route) => {
    if (localOrigins.has(new URL(route.request().url()).origin)) await route.continue();
    else { outbound.push(route.request().url()); await route.abort(); }
  });
  const page = await context.newPage();
  page.setDefaultTimeout(15000);
  const failures = [];
  const writes = [];
  page.on("pageerror", (error) => failures.push(error.message));
  page.on("console", (message) => { if (message.type() === "error") failures.push(message.text()); });
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.origin === prUrl.origin && url.pathname.startsWith(prUrl.pathname)
        && ["POST", "PATCH"].includes(request.method())) {
      writes.push({ method: request.method(), suffix: url.pathname.slice(prUrl.pathname.length), body: request.postDataJSON() });
    }
  });
  const url = new URL("devops.html", portal);
  url.search = new URLSearchParams({ organization, projectId, repositoryId: actualRepositoryId, pullRequestId }).toString();
  await page.goto(url.href);
  await page.getByRole("button", { name: "Install extension", exact: true }).waitFor();
  if (directory) await page.waitForTimeout(1000);
  await page.getByLabel("VSIX package").setInputFiles(archive);
  if (directory) await page.screenshot({ path: join(directory, "install.png") });
  const installation = page.waitForResponse((response) =>
    response.request().method() === "POST" && new URL(response.url()).pathname === `/api/management/devops/extensions/${organization}`);
  await page.getByRole("button", { name: "Install extension", exact: true }).click();
  const installed = await (await installation).json();
  assert.equal(installed.publisherId, "dblock");
  assert.equal(installed.extensionId, "request-review");
  assert.equal(installed.version, "0.1.1");
  for (const [path, original] of originals) {
    const asset = await fetch(new URL(path, installed.baseUri));
    assert.equal(asset.status, 200);
    assert.deepEqual(Buffer.from(await asset.arrayBuffer()), original, `${path} is served byte-for-byte, never patched`);
  }
  await page.getByText("Request Review 0.1.1 installed locally.", { exact: true }).waitFor();
  if (directory) await page.waitForTimeout(1500);
  await page.getByRole("tab", { name: "Reviewers", exact: true }).click();
  const frame = page.frameLocator('iframe[title="Request Review"]');
  await frame.getByRole("button", { name: "Re-request from all who voted", exact: true }).waitFor();
  assert.equal(await frame.getByRole("alert").count(), 0);
  assert.equal(await frame.locator("html").evaluate(() => location.origin), new URL(devOps).origin);
  assert.equal(await frame.locator("html").evaluate(() => window._AzureDevOpsSDKVersion), 5);
  if (directory) await page.screenshot({ path: join(directory, "reviewers.png") });
  if (directory) await page.waitForTimeout(2000);
  await frame.getByRole("button", { name: "Re-request from all who voted", exact: true }).click();
  await frame.getByRole("status").filter({ hasText: "Review re-requested from Avery Green and Casey Reed." }).waitFor();
  assert.equal(await frame.getByText(`Review requested by ${actor.displayName}`).count(), 2);
  if (directory) await page.screenshot({ path: join(directory, "requested.png") });
  if (directory) await page.waitForTimeout(2500);
  const saved = await (await request()).json();
  assert.deepEqual(saved.reviewers.map(({ vote, isFlagged }) => [vote, isFlagged]), [[0, true], [0, true], [0, false]]);
  const threads = (await (await request("/threads")).json()).value;
  assert.equal(threads.length, 1);
  assert.equal(threads[0].status, "closed");
  assert.equal(threads[0].comments[0].author.id, actor.id);
  assert.equal(threads[0].comments[0].publishedDate, instant);
  const sdkSaved = await git.getPullRequest(actualRepositoryId, pullRequestId, projectId);
  assert.deepEqual(sdkSaved.reviewers.map(({ vote, isFlagged }) => [vote, isFlagged]),
    saved.reviewers.map(({ vote, isFlagged }) => [vote, isFlagged]), "SDK reads see the extension's saved changes");
  assert.equal(threads[0].comments[0].content,
    `@<${reviewerIds[0]}> @<${reviewerIds[1]}> Please review this pull request again.`);
  assert.deepEqual(writes.slice(0, 2), [
    { method: "PATCH", suffix: "/reviewers", body: reviewerIds.slice(0, 2).map((id) => ({ id })) },
    { method: "POST", suffix: "/threads", body: {
      comments: [{ parentCommentId: 0, commentType: "text", content: threads[0].comments[0].content }], status: "closed",
    } },
  ], "the unchanged extension resets votes before posting its one comment");
  assert.deepEqual(writes.slice(2).sort((a, b) => a.suffix.localeCompare(b.suffix)),
    reviewerIds.slice(0, 2).map((id) => ({ method: "PATCH", suffix: `/reviewers/${id}`, body: { isFlagged: true } })),
    "flags are sent only after the comment");
  await page.reload();
  await page.getByRole("tab", { name: "Reviewers", exact: true }).click();
  await frame.getByRole("button", { name: "Request again from Avery Green", exact: true }).waitFor();
  assert.equal(await frame.getByText(`Review requested by ${actor.displayName}`).count(), 2);
  assert.equal(await frame.getByRole("alert").count(), 0);
  if (directory) await page.waitForTimeout(2500);
  const duplicate = await fetch(new URL(`api/management/devops/extensions/${organization}`, portal), {
    method: "POST", headers: { "content-type": "application/json" }, body: packageBody,
  });
  assert.equal(duplicate.status, 409);
  const otherAsset = installed.uri.replace(`/${organization}/`, "/contoso/");
  assert.equal((await fetch(otherAsset)).status, 404, "installation is organization-scoped");
  const command = await promisify(execFile)(binary, [
    "devops", "extension", "install", "--organization", "contoso", "--package", packageFile,
    "--portal", portal, "--output", "json",
  ]);
  assert.equal(JSON.parse(command.stdout).version, "0.1.1");
  const asset = await fetch(otherAsset);
  assert.equal(asset.status, 200);
  assert.match(asset.headers.get("content-security-policy"), /connect-src 'self'/);
  assert.deepEqual(outbound, [], "the browser never contacted Azure, Marketplace, or an external asset host");
  assert.deepEqual(failures, []);
  await context.close();
  if (directory) console.log(`Recorded verified extension demo: ${await page.video().path()}`);
});
