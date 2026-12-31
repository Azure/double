// Starts a server process, waits for its readiness line, and stops it. Every portal test and script
// that runs a server starts it here, so readiness, the deadline, and cleanup follow one set of rules.
import { spawn } from "node:child_process";
import { appendFileSync } from "node:fs";
import { createInterface } from "node:readline";

// How long a server may take to print its readiness line. The suites run beside other builds on
// shared machines, so this allows for a slow start; a server that never gets ready still fails.
export const DEADLINE = 30_000;

/**
 * Runs `executable` with `args` and resolves with the JSON object of the first line it writes to
 * standard output once that object has `ready: true`. The result's `stop()` ends the process and
 * resolves once it has exited. If the process exits, fails to start, writes anything else first,
 * or writes nothing within `deadline` milliseconds, the process is stopped before the promise
 * rejects. The process gets `env` as its environment, this process's own by default.
 */
export async function supervise(executable, args, { deadline = DEADLINE, env = process.env } = {}) {
  const child = spawn(executable, args, { env, stdio: ["ignore", "pipe", "inherit"] });
  const exited = new Promise((resolve) => child.once("exit", (code, signal) => resolve(code ?? signal)));
  const failed = new Promise((resolve) => child.once("error", resolve));
  const stop = async () => {
    if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
    // A process that never started has no exit to wait for.
    await Promise.race([exited, failed]);
  };
  const lines = createInterface({ input: child.stdout });
  let timer;
  try {
    const line = await Promise.race([
      new Promise((resolve) => lines.once("line", resolve)),
      failed.then((error) => { throw error; }),
      exited.then((code) => { throw new Error(`${executable} exited with ${code} before it was ready`); }),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(`${executable} wasn't ready in ${deadline / 1000} seconds`)), deadline);
      }),
    ]);
    let ready;
    try {
      ready = JSON.parse(line);
    } catch {
      throw new Error(`${executable} reported ${line}`);
    }
    if (ready?.ready !== true) throw new Error(`${executable} reported ${line}`);
    // `cargo xtask screenshots` asks which executables a capture script started.
    if (process.env.AZURE_DOUBLE_STARTS) appendFileSync(process.env.AZURE_DOUBLE_STARTS, `${executable}\n`);
    return { ready, stop };
  } catch (error) {
    await stop();
    throw error;
  } finally {
    clearTimeout(timer);
    lines.close();
    // Keep reading, so a server that writes more never blocks on a full pipe.
    child.stdout.resume();
  }
}
