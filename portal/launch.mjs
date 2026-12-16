// Starts the real portal and names the browser switches that set each operating system theme.
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";

// Chromium reads these switches as the operating system's appearance settings, so a page sees the
// same media features it sees when a person changes the setting.
export const themes = {
  light: [],
  dark: ["--force-dark-mode"],
  "high contrast": ["--force-high-contrast"],
};

/** Starts `azure-double portal start` from the executable named by AZURE_DOUBLE. */
export async function startPortal(executable = process.env.AZURE_DOUBLE) {
  if (!executable) throw new Error("set AZURE_DOUBLE to the path of the azure-double executable");
  const child = spawn(executable, ["portal", "start", "--port", "0", "--output", "json"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const exited = new Promise((resolve) => child.once("exit", resolve));
  const lines = createInterface({ input: child.stdout });
  const [line] = await Promise.race([
    new Promise((resolve) => lines.once("line", (text) => resolve([text]))),
    new Promise((resolve, reject) => child.once("error", reject)),
    exited.then((code) => { throw new Error(`azure-double exited with ${code} before it was ready`); }),
  ]);
  lines.close();
  const { url, ready } = JSON.parse(line);
  if (ready !== true) throw new Error(`azure-double reported ${line}`);
  return {
    url,
    async stop() {
      child.kill("SIGTERM");
      return exited;
    },
  };
}
