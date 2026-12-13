// Address-bar routes for the portal's overlays. A route is the first part of the address's hash:
// `#resource?id=...` is the route `resource`, and `#messages/alex@contoso.example/3` is the route
// `messages` with the parts `["alex@contoso.example", "3"]`.
//
// A listener hears the route's state when the route becomes active or changes, and `null` when
// another address replaces it. Clearing a route removes the hash without adding a history entry.
//
// An address that no listener hears, such as the skip link's `#content`, is not a route. It leaves
// the active route where it is, so an in-page link never closes what the person has open. The
// address waits: a listener added later for that route hears it then.
//
// A listener that throws is reported and skipped, so one listener's bug stops neither the others
// nor the routes the portal itself follows.

function decode(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** Parses an address hash into `{ route, parts, params }`, or null when it names no route. */
export function parseHash(hash) {
  const text = hash.startsWith("#") ? hash.slice(1) : hash;
  if (!text) return null;
  const query = text.indexOf("?");
  const path = query < 0 ? text : text.slice(0, query);
  const params = new URLSearchParams(query < 0 ? "" : text.slice(query + 1));
  const [route, ...parts] = path.split("/").map(decode);
  return route ? { route, parts, params } : null;
}

export function createRouter(win = window) {
  const listeners = new Map();
  let active = null;
  let waiting = null;

  const fire = (route, state) => {
    for (const handler of [...(listeners.get(route) ?? [])]) {
      try {
        handler(state);
      } catch (error) {
        console.warn(`A listener for the route ${route} failed.`, error);
      }
    }
  };

  const dispatch = () => {
    const next = parseHash(win.location.hash);
    waiting = null;
    if (next && !listeners.get(next.route)?.size) {
      waiting = next;
      return;
    }
    const previous = active;
    active = next;
    if (previous && (!active || active.route !== previous.route)) fire(previous.route, null);
    if (active) fire(active.route, active);
  };

  return {
    /** Starts listening to the address; fires the current route's listeners. */
    start() {
      win.addEventListener("hashchange", dispatch);
      dispatch();
    },
    /** Calls `handler` with the route's state now, if it is active, and whenever it changes. */
    listen(route, handler) {
      if (!listeners.has(route)) listeners.set(route, new Set());
      listeners.get(route).add(handler);
      if (waiting?.route === route) {
        dispatch();
      } else if (active?.route === route) {
        try {
          handler(active);
        } catch (error) {
          console.warn(`A listener for the route ${route} failed.`, error);
        }
      }
      return () => listeners.get(route)?.delete(handler);
    },
    /** Moves to `hash`, such as `#messages/alex@contoso.example`. */
    navigate(hash) {
      const target = hash.startsWith("#") ? hash : `#${hash}`;
      if (win.location.hash === target) dispatch();
      else win.location.hash = target;
    },
    /** Removes the route from the address, when it is the active one, without a history entry. */
    clear(route) {
      if (active?.route !== route) return;
      win.history.replaceState(null, "", win.location.pathname + win.location.search);
      active = null;
      waiting = null;
      fire(route, null);
    },
    /**
     * Rewrites the address to `hash` without a history entry and without calling listeners. The
     * caller already shows this state; the address only has to point at it, so a copied link or a
     * reload comes back to the same place.
     */
    replace(hash) {
      const target = hash.startsWith("#") ? hash : `#${hash}`;
      win.history.replaceState(null, "", win.location.pathname + win.location.search + target);
      active = parseHash(target);
      waiting = null;
    },
    get current() {
      return active;
    },
  };
}
