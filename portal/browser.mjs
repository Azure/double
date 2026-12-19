// Chooses and starts the browser for every portal check and script. PORTAL_BROWSER names the
// browser's executable. When it's unset, Playwright starts Microsoft Edge from its standard
// install location, so a machine with Edge installed needs no setup. The portal check image
// sets PORTAL_BROWSER to the Edge build that portal/Containerfile.test pins.
//
// Callers pass Playwright's `chromium` from their own playwright-core, so a check outside
// `portal` doesn't need the portal's packages.

/** The Playwright launch options that choose the browser `env` names. */
export function browserChoice(env = process.env) {
  return env.PORTAL_BROWSER ? { executablePath: env.PORTAL_BROWSER } : { channel: "msedge" };
}

/** Launches the chosen browser with `options`, such as `args` or `headless`. */
export function launchBrowser(chromium, options = {}, env = process.env) {
  return chromium.launch(withChoice(options, env));
}

/** Launches the chosen browser with the user data directory `profile` and `options`. */
export function launchBrowserProfile(chromium, profile, options = {}, env = process.env) {
  return chromium.launchPersistentContext(profile, withChoice(options, env));
}

// The caller's options with the chosen browser in place of any browser they name.
function withChoice({ executablePath, channel, ...options }, env) {
  return { ...options, ...browserChoice(env) };
}
