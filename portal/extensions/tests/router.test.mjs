// Behavior of the address router, without a browser: it reads and writes only the window object
// it is given, so a small stand-in for the window is enough to follow an address through changes.
//
// Run from the portal folder: node --test extensions/tests/router.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { createRouter } from "../router.js";

/** A window with an address hash, the `hashchange` event, and `history.replaceState`. */
function fakeWindow(hash = "") {
  const listeners = [];
  const win = {
    location: { hash, pathname: "/index.html", search: "" },
    history: {
      replaceState(_state, _title, address) {
        win.location.hash = address.includes("#") ? address.slice(address.indexOf("#")) : "";
      },
    },
    addEventListener(name, listener) { if (name === "hashchange") listeners.push(listener); },
    /** Moves to `next` the way a link does, and tells the router. */
    go(next) { win.location.hash = next; for (const listener of listeners) listener(); },
  };
  return win;
}

/** Records what a route's listener hears: `route:parts` for a state, `null` for a route that ended. */
function recorder() {
  const heard = [];
  return { heard, handler: (state) => heard.push(state ? `${state.route}:${state.parts.join("/")}` : null) };
}

describe("an address that no listener hears", () => {
  test("leaves the route that is open where it is", () => {
    const win = fakeWindow();
    const router = createRouter(win);
    const probe = recorder();
    router.listen("probe", probe.handler);
    router.start();
    win.go("#probe/one");
    win.go("#content");
    assert.deepEqual(probe.heard, ["probe:one"], "the skip link does not end the route");
    assert.equal(router.current?.route, "probe");
  });

  test("waits for a listener that is added later, which then hears it", () => {
    const win = fakeWindow("#probe/one");
    const router = createRouter(win);
    router.start();
    const probe = recorder();
    router.listen("probe", probe.handler);
    assert.deepEqual(probe.heard, ["probe:one"]);
  });

  test("ends the route that was open once a listener claims it", () => {
    const win = fakeWindow();
    const router = createRouter(win);
    const first = recorder();
    router.listen("first", first.handler);
    router.start();
    win.go("#first/a");
    win.go("#second/b");
    assert.deepEqual(first.heard, ["first:a"], "the open route stays while nobody hears the new address");
    const second = recorder();
    router.listen("second", second.handler);
    assert.deepEqual(second.heard, ["second:b"]);
    assert.deepEqual(first.heard, ["first:a", null], "the earlier route ends when the new one is heard");
  });

  test("is heard as it is now by a listener that comes back to a route it left", () => {
    const win = fakeWindow();
    const router = createRouter(win);
    router.start();
    const early = recorder();
    const stop = router.listen("probe", early.handler);
    win.go("#probe/one");
    stop();
    win.go("#probe/two");
    const late = recorder();
    router.listen("probe", late.handler);
    assert.deepEqual(late.heard, ["probe:two"], "the address is probe/two, not the state from before the listener left");
  });
});

describe("a listener that throws", () => {
  test("is skipped, and the route's other listeners and other routes still hear their changes", (t) => {
    t.mock.method(console, "warn", () => {});
    const win = fakeWindow();
    const router = createRouter(win);
    const bug = router.listen("probe", () => { throw new Error("listener bug"); });
    const after = recorder();
    const other = recorder();
    router.listen("probe", after.handler);
    router.listen("other", other.handler);
    router.start();
    win.go("#probe/one");
    win.go("#other/two");
    assert.ok(bug, "listen still returns a way to stop listening");
    assert.deepEqual(after.heard, ["probe:one", null], "the listener after the one that threw hears both changes");
    assert.deepEqual(other.heard, ["other:two"], "another route is heard although the earlier route's listener threw when it ended");
    assert.equal(console.warn.mock.callCount() >= 2, true, "each failure is reported");
  });

  test("a listener added while the route is open and throws does not stop the one that adds it", (t) => {
    t.mock.method(console, "warn", () => {});
    const win = fakeWindow("#probe/one");
    const router = createRouter(win);
    router.listen("probe", recorder().handler);
    router.start();
    assert.doesNotThrow(() => router.listen("probe", () => { throw new Error("listener bug"); }));
  });
});
