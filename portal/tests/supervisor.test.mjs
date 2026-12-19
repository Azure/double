// Checks that the supervisor every portal test and script starts its server with waits for the
// readiness line, holds to its deadline, and leaves no process behind.
import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { supervise } from "../supervisor.mjs";

// A stand-in server: Node running `body`, which first writes its process ID to the file named by
// its first argument and stays running until it is stopped.
async function server(t, body) {
  const directory = await mkdtemp(join(tmpdir(), "portal-supervisor-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const file = join(directory, "pid");
  const script = `require("node:fs").writeFileSync(process.argv[1], String(process.pid)); setInterval(() => {}, 1000); ${body}`;
  return { args: ["-e", script, file], pid: async () => Number(await readFile(file, "utf8")) };
}

function running(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === "EPERM";
  }
}

test("resolves with the readiness line the server prints after a delay, and stop waits for exit", async (t) => {
  const { args, pid } = await server(t,
    `setTimeout(() => console.log(JSON.stringify({ ready: true, url: "http://127.0.0.1:1/" })), 300);`);
  const started = Date.now();
  const { ready, stop } = await supervise(process.execPath, args);
  assert.ok(Date.now() - started >= 300, "resolved before the server printed its readiness line");
  assert.deepEqual(ready, { ready: true, url: "http://127.0.0.1:1/" });
  const id = await pid();
  assert.ok(running(id));
  await stop();
  assert.equal(running(id), false, "stop resolved while the server was still running");
  await stop();
});

test("rejects and stops the server when it prints nothing before the deadline", async (t) => {
  const { args, pid } = await server(t, "");
  const started = Date.now();
  await assert.rejects(supervise(process.execPath, args, { deadline: 500 }), /wasn't ready in 0.5 seconds/);
  assert.ok(Date.now() - started < 10_000);
  assert.equal(running(await pid()), false, "the server outlived its deadline");
});

test("rejects and stops the server when its first line doesn't report ready", async (t) => {
  const { args, pid } = await server(t, `console.log(JSON.stringify({ ready: false }));`);
  await assert.rejects(supervise(process.execPath, args), /reported \{"ready":false\}/);
  assert.equal(running(await pid()), false);
});

test("rejects and stops the server when its first line isn't JSON", async (t) => {
  const { args, pid } = await server(t, `console.log("listening");`);
  await assert.rejects(supervise(process.execPath, args), /reported listening/);
  assert.equal(running(await pid()), false);
});

test("rejects with the exit code when the server exits before it is ready", async () => {
  await assert.rejects(supervise(process.execPath, ["-e", "process.exit(3)"]), /exited with 3 before it was ready/);
});

test("rejects when the executable can't start", async () => {
  await assert.rejects(supervise(join(tmpdir(), "no-such-azure-double"), []), { code: "ENOENT" });
});

test("starts the server with the environment it is given", async (t) => {
  const { args } = await server(t,
    `console.log(JSON.stringify({ ready: true, seed: process.env.AZURE_DOUBLE_SEED ?? null, kept: process.env.SUPERVISOR_KEPT }));`);
  const { ready, stop } = await supervise(process.execPath, args, { env: { SUPERVISOR_KEPT: "yes" } });
  t.after(stop);
  assert.deepEqual(ready, { ready: true, seed: null, kept: "yes" });
});
