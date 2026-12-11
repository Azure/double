const assert = require("node:assert/strict");
const http = require("node:http");
const { spawn } = require("node:child_process");
const path = require("node:path");
const test = require("node:test");

const executable = path.resolve(__dirname, "..", "bin", "azure-double.js");

function request(baseUrl, pathname) {
  return new Promise((resolve, reject) => {
    const url = new URL(pathname, baseUrl);
    const req = http.request(url, {
      headers: { authorization: "Bearer local-fake" },
    }, (res) => {
      let body = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => { body += chunk; });
      res.on("end", () => resolve({
        status: res.statusCode,
        body: body ? JSON.parse(body) : null,
      }));
    });
    req.on("error", reject);
    req.end();
  });
}

async function startFake(t) {
  const child = spawn(process.execPath, [executable, "--host", "127.0.0.1", "--port", "0"], {
    cwd: path.resolve(__dirname, ".."),
    stdio: ["ignore", "pipe", "pipe"],
  });
  t.after(() => child.kill());

  const ready = new Promise((resolve, reject) => {
    let stderr = "";
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.on("exit", (code) => reject(new Error(`fake exited before readiness (${code}): ${stderr}`)));
    child.stdout.on("data", (chunk) => {
      const match = String(chunk).match(/Azure Double listening at (http:\/\/[^ \r\n]+)/);
      if (match) resolve(match[1]);
    });
  });

  return { baseUrl: await ready, child };
}

test("Graph MVP exposes /me, users, groups, and memberships through the shipped executable", async (t) => {
  const { baseUrl } = await startFake(t);

  const me = await request(baseUrl, "/v1.0/me");
  assert.equal(me.status, 200);
  assert.equal(me.body.id, "11111111-1111-1111-1111-111111111111");
  assert.equal(me.body.userPrincipalName, "ada@example.com");

  const users = await request(baseUrl, "/v1.0/users");
  assert.equal(users.status, 200);
  assert.deepEqual(users.body.value.map((user) => user.id), [
    "11111111-1111-1111-1111-111111111111",
    "22222222-2222-2222-2222-222222222222",
  ]);

  const oneUser = await request(baseUrl, "/v1.0/users/22222222-2222-2222-2222-222222222222");
  assert.equal(oneUser.status, 200);
  assert.equal(oneUser.body.displayName, "Grace Hopper");

  const groups = await request(baseUrl, "/v1.0/groups");
  assert.equal(groups.status, 200);
  assert.deepEqual(groups.body.value.map((group) => group.id), [
    "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
  ]);

  const members = await request(baseUrl, "/v1.0/groups/aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa/members");
  assert.equal(members.status, 200);
  assert.deepEqual(members.body.value.map((member) => member.id), [
    "11111111-1111-1111-1111-111111111111",
  ]);

  const membership = await request(baseUrl, "/v1.0/users/11111111-1111-1111-1111-111111111111/memberOf");
  assert.equal(membership.status, 200);
  assert.deepEqual(membership.body.value.map((group) => group.id), [
    "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
  ]);
});

test("unsupported Graph operations return a Graph-shaped error", async (t) => {
  const { baseUrl } = await startFake(t);

  const response = await request(baseUrl, "/v1.0/applications");
  assert.equal(response.status, 404);
  assert.equal(response.body.error.code, "unsupportedOperation");
  assert.match(response.body.error.message, /applications/);
});
