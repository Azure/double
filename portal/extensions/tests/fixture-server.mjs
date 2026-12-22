// A small server that stands in for the Azure Double portal in the extension tests.
//
// It serves the built portal pages, each of which loads the extension host's script as the shell
// does (a test that asks for no host gets the pages without that line); the built extension
// assets under `portal/extensions/dist`; the built provider modules under
// `portal/extensions/modules`; test-only provider modules under `tests/providers`; and the JSON the
// portal reads: the extension descriptor, the runtime status, the management operations, and
// whatever extra routes a test hands in. It records every request so a test can check what a
// page asked for.

import { createReadStream, readdirSync } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, normalize, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const portalDist = resolve(here, "../../dist");
const extensionDist = resolve(here, "../dist");
const extensionModules = resolve(here, "../modules");
const providers = resolve(here, "providers");
const providerFolders = new Set(readdirSync(providers));

// The address the fixture binds to: the loopback interface, so nothing outside the machine can
// reach it. Every URL a test uses comes from the origin the server reports once it listens.
export const BIND_ADDRESS = "127.0.0.1";

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
};

export const HOST_SCRIPT = '<script src="./extensions/host.js" defer></script>';

function inside(root, relative) {
  const path = resolve(root, normalize(relative));
  return path === root || path.startsWith(root + sep) ? path : null;
}

async function file(response, root, relative, transform) {
  const path = inside(root, relative);
  const info = path && (await stat(path).catch(() => null));
  if (!info?.isFile()) return false;
  const type = TYPES[extname(path)] ?? "application/octet-stream";
  if (transform) {
    response.writeHead(200, { "content-type": type });
    response.end(transform(await readFile(path, "utf8")));
  } else {
    response.writeHead(200, { "content-type": type });
    createReadStream(path).pipe(response);
  }
  return true;
}

/**
 * Starts the server on a free port. `options.descriptor` is the extension descriptor (or a
 * function that returns one); `options.routes` maps "METHOD /path" to `(request, url, body) =>
 * [status, json]`. Returns `{ origin, requests, stop }`.
 */
export async function startFixture({ descriptor = { extensions: [] }, routes = {}, hostScript = true } = {}) {
  const requests = [];
  const server = createServer(async (request, response) => {
    const url = new URL(request.url, "http://fixture.invalid");
    requests.push({ method: request.method, path: url.pathname, search: url.search });
    const json = (status, body) => {
      response.writeHead(status, { "content-type": "application/json; charset=utf-8" });
      response.end(body === undefined ? "" : JSON.stringify(body));
    };
    try {
      let body = "";
      for await (const chunk of request) body += chunk;
      const route = routes[`${request.method} ${url.pathname}`] ?? Object.entries(routes).find(([key]) => {
        const [method, pattern] = key.split(" ");
        return method === request.method && pattern.includes("*") && url.pathname.startsWith(pattern.slice(0, pattern.indexOf("*")));
      })?.[1];
      if (route) {
        const [status, payload] = await route(request, url, body ? JSON.parse(body) : undefined);
        return json(status, payload);
      }
      if (url.pathname === "/favicon.ico") {
        response.writeHead(204);
        return response.end();
      }
      if (url.pathname === "/api/portal/extensions") {
        return json(200, typeof descriptor === "function" ? descriptor() : descriptor);
      }
      if (url.pathname === "/api/status") {
        return json(200, { status: "ready", version: "0.1.0", portal: { status: "running", address: `http://${request.headers.host}` }, capabilities: ["management", "directory"] });
      }
      if (url.pathname === "/api/management") return json(200, { operations: [] });
      if (url.pathname.startsWith("/api/")) return json(404, { error: "not found" });
      if (url.pathname.startsWith("/extensions/")) {
        const relative = decodeURIComponent(url.pathname.slice("/extensions/".length));
        if (providerFolders.has(relative.split("/")[0])) {
          if (await file(response, providers, relative)) return undefined;
        }
        if (await file(response, extensionDist, relative)) return undefined;
        if (await file(response, extensionModules, relative)) return undefined;
        response.writeHead(404, { "content-type": "text/plain" });
        return response.end("not found");
      }
      const page = url.pathname === "/" ? "index.html" : decodeURIComponent(url.pathname.slice(1));
      const served = await file(response, portalDist, page, page.endsWith(".html") && !hostScript
        ? (html) => html.replace(`  ${HOST_SCRIPT}\n`, "")
        : undefined);
      if (served) return undefined;
      response.writeHead(404, { "content-type": "text/plain" });
      return response.end("not found");
    } catch (error) {
      response.writeHead(500, { "content-type": "text/plain" });
      return response.end(String(error));
    }
  });
  await new Promise((done) => server.listen(0, BIND_ADDRESS, done));
  const { port } = server.address();
  return {
    origin: `http://${BIND_ADDRESS}:${port}`,
    requests,
    stop: () => new Promise((done) => { server.closeAllConnections(); server.close(done); }),
  };
}
