// Where the capture scripts write their pictures: docs/images, or the folder that
// PORTAL_SCREENSHOT_DIR names, so a test can run a script without changing the documentation.
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const images = resolve(process.env.PORTAL_SCREENSHOT_DIR
  || fileURLToPath(new URL("../../docs/images/", import.meta.url)));
export const image = (name) => join(images, name);
