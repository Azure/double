// Resolves a path a module asks the host to fetch. A module may read the portal's own JSON API and
// nothing else, so the resolved address must stay on the portal's origin and beneath its `api/`
// folder after the browser has normalized dot segments and percent-encoded dots.

const REFUSED = "A module may call only the portal's /api/ paths.";

export function resolveApiUrl(path, baseURI) {
  if (typeof path !== "string" || !path.startsWith("/api/") || path.includes("\\")) throw new Error(REFUSED);
  const base = new URL(baseURI);
  const root = new URL("./api/", base);
  const url = new URL(`.${path}`, base);
  if (url.origin !== base.origin || !url.pathname.startsWith(root.pathname)) throw new Error(REFUSED);
  return url;
}
