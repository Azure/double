// Starts the real portal and names the browser switches that set each operating system theme.
import { supervise } from "./supervisor.mjs";

// Chromium reads these switches as the operating system's appearance settings, so a page sees the
// same media features it sees when a person changes the setting.
export const themes = {
  light: [],
  dark: ["--force-dark-mode"],
  "high contrast": ["--force-high-contrast"],
};

/**
 * Starts `azure-double portal start` on a free port from the executable named by AZURE_DOUBLE.
 * Resolves with the portal's `url` and a `stop()` that resolves once the server has exited.
 */
export async function startPortal(executable = process.env.AZURE_DOUBLE) {
  if (!executable) throw new Error("set AZURE_DOUBLE to the path of the azure-double executable");
  const { ready, stop } = await supervise(executable, ["portal", "start", "--port", "0", "--output", "json"]);
  return { url: ready.url, stop };
}
