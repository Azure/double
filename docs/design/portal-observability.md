# Portal observability view

This design describes how the [Observability page](../portal.md#observe-services) draws services, requests and resources. The extension interprets listener names and recorded responses. Its lines show where a request arrived and which service it is attributed to, not a trace of internal calls between services.

The design follows [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface) and [Portal extensions](portal-extensions.md). The code lives in [`portal/extensions/observability`](../../portal/extensions/observability).

## What a person sees

- **Boxes.** A service that is loaded and answering is blue with a solid outline. A service that is installed but not loaded is gray with a dashed outline and the words "Not loaded", so color is never the only signal.
- **Lines.** A line runs from **Clients** to the Resource Manager double, and from there to each service on the Resource Manager listener. A line runs from **Clients** straight to each service on any other listener. The graph draws Entra only as a service, so a request reaches it only through its own listener.
- **Unrouted.** A request that no single service can be named for ends at the **Unrouted** box.
- **Dots.** One glowing dot travels the lines for each request, slowed so a person can follow it. It turns green at the receiver for a 1xx to 3xx status, and red for 4xx or 5xx. It pauses, then flows back as the response.
- **Controls.** The view pans by dragging or with the arrow keys, zooms with the wheel, a pinch, the plus and minus keys and the buttons, hides disabled services with a switch, and resets. A box that has resources shows a button that expands it.
- **Trace.** Choosing a dot, or the **Open trace** button on its row in the recent requests table, opens a pane below the header with a title and a **Close** button. It shows the request log entry as JSON and its correlation id. Escape closes it, and focus returns to the dot or row that opened it, or to the canvas when that dot has finished and left. The pane shows only these request log fields: `sequence`, `time`, `host`, `method`, `path`, `status`, `answeredBy`, `service`, `client`, `durationMs` and `correlationId`.
- **Link to a trace.** The page's `sequence` address parameter opens the pane for that request: `index.html#page?provider=observability&id=view&sequence=<n>`. The page reads `GET /api/management/requests?after=<n - 1>&limit=1`. When the log no longer holds the request, the pane says so and shows no trace. Closing the pane, or choosing another trace, removes the parameter. A value that isn't a positive integer opens nothing.
- **Fit.** The graph starts zoomed to fit whole inside the canvas, and fits again when the window resizes, until the person pans or zooms. **Reset view** fits it again. The canvas is sized to the window so the graph is on screen without scrolling at 1280 by 800 and at 1920 by 1080.
- **Menu.** The page is the **Observability** item under a **Monitoring** heading in the portal's left menu.
- **Text.** Under the graph, the page explains what it shows, what blue and gray mean and what the dot colors mean. The portal's test-double notice stays above it.

## Data seam

The view reads the [management operation list](../management.md) at `GET /api/management` when the page opens. If the listing fails, the page shows a message and tries again on the next poll. It keeps the first successful listing until the page closes. It reads tenants and the Activity Log only when the instance declares the corresponding `GET` operations. The page retries a failed tenant read without interrupting the request list.

| Need | Source | Code |
| --- | --- | --- |
| Services, loaded or not | `GET /api/status`, `providers.running` (blue) and `providers.notStarted` (gray) | [`registry.rs`](../../crates/azure-double-provider/src/registry.rs) |
| Which service a request reached | `service` on the request log entry; else `hosts` on each running service, the listeners it serves | [Request log](../management.md#request-log), [provider registry](../../crates/azure-double-provider/src/registry.rs) |
| Requests | `GET /api/management/requests?after=<last sequence>&limit=500`, polled once a second; each entry carries its `sequence`, and its `correlationId` when the response had one | [Management API](../management.md#request-log) |
| Raw trace | The entry as the list gave it. When the pane opens, one `GET /api/management/requests?after=<sequence - 1>&limit=1` says whether the log still holds it; if not, the pane says so | [Management API](../management.md#request-log) |
| Resources | `GET /api/management/monitor/activity-log?after=`: a successful write adds a resource, a successful delete removes it, and the id supplies subscription, resource group, type and name. A delete answered `202 Accepted` comes from the request log instead, as [Deleted resources](#deleted-resources) describes | [Monitor](../providers/monitor/README.md) |
| Tenants | `GET /api/management/tenants` | [Management](../management.md) |

A provider installed later, or a resource type nobody planned for, appears with no change to the view, because boxes come from the status report and resources come from resource ids. The browser tests register a provider the page has never heard of and a resource type that no code names.

### Attribution

A request log entry carries the listener that received the request and, when a service's route matches it, that `service`, even if a fault rule answered first. A dot ends at the running service that the entry names, or else at the only running service on its listener, or else at **Unrouted**, such as when no running service serves that listener or several share it. The recorded status alone sets the dot's color, green below 400 and red otherwise. Requests on the portal's own listener get no dot, so the view's polling never draws itself.

A Resource Manager request goes through the Resource Manager box on its way. A request on any other listener, including one the view has no name for, goes straight from **Clients**. The view never picks a service without that evidence. A service named `clients`, `arm` or `unrouted` gets the node id `service:<name>`, so it never collides with the view's own boxes.

The view matches `properties.requestSequence` in the Activity Log to `sequence` in the request log. If a write arrives before the request list reaches that number, the page reads the event again on the next poll. The page finds the resource's service from the matching request in the same way. Without that request, it uses the only running service on the Resource Manager listener, because the Activity Log records Resource Manager writes. When neither identifies one, the resource stays on the Resource Manager box. Only a successful `write` adds a resource.

### Deleted resources

A successful `delete` in the Activity Log removes its resource and the resources under it. The Activity Log leaves out a delete answered `202 Accepted`, so the page takes that from the request log: after such a delete, a `GET` or `HEAD` of the resource that its service's route answers with 404 removes the resource and the resources under it. A later successful `PUT` or `PATCH` ends the wait. The page sends no such read itself, so a resource that no client reads after its delete stays in the view.

### Clients

The request log keeps no user agent, so the graph draws every caller as one **Clients** node. The trace shows the `client` label when the log has one.

### Scope levels

The subscription and resource group levels, and the tenant level, show only where more than one exists. Resources are grouped under a resource group heading when there is more than one group. Tenants render as scope nodes when there is more than one. Management groups have no source in the server, so that level never shows.

## Timing

[`timing.js`](../../portal/extensions/observability/timing.js) is the one place for the slow-down factor, the minimum and maximum duration of a leg, the pause at the receiver and the float-in time.

## Reusable canvas

[`graph.js`](../../portal/extensions/observability/graph.js) is a hand-built SVG canvas with no library and no dependency. `createGraph(root, options)` appends an SVG canvas to `root` and returns `setModel`, `send`, `toggle`, `setHideDisabled`, `zoom`, `reset`, `setReducedMotion`, `view`, `liveDots` and `destroy`. `setModel` takes nodes (`id`, `label`, `kind`, `state`, `column`, optional `resources`) and edges (`from`, `to`). `send` takes a dot (`id`, `path`, `ok`, optional `duration`, `data`). `options` carries `label`, `reducedMotion`, `onDot`, `onNode` and `onToggle`, which report what a person chooses. A line leaves a box at the middle of its right edge and enters the next at the middle of its left edge, so a dot never sits on a box's text. A line that would cross a box it skips (a client call to a service passes the Resource Manager column) runs round above every box, and a dot passing through the Resource Manager box goes under it, so no dot or line crosses a box's lettering in either direction, collapsed or expanded (`hopOf` and `routeOf`, tested without a browser). It reads no portal global, so another page can use it with its own model. [`model.js`](../../portal/extensions/observability/model.js) turns the server's reports into that model and is the only part that knows what a provider report looks like.

## Motion and access

- Under reduced motion no dot moves. Each dot rests at its receiver in its result color and stays until it is replaced, and resources appear without floating. The table keeps the 12 most recent requests. The page matches events against the full batch before retaining up to 200 requests between polls. It excludes portal traffic and drops entries that the Activity Log cursor has passed.
- Every dot, node toggle and control is reachable and operable from the keyboard. The canvas is a named group.
- Light and dark themes use the portal's color tokens. Blue and gray outlines, and the green and red dots, measure at least 3:1 against the surface. Labels measure at least 4.5:1. The browser tests measure these and run axe on both themes.

## Where it lives

The extension is browser code under `portal/extensions/observability`: a page and the header action. The request log's provider declares both through `Provider::portal`, in [`observability.rs`](../../crates/azure-double/src/observability.rs), because the page is a picture of that log. The request log is part of the platform core, so every running service selection includes the page.

## Core changes

| Change | Limitation it removes | Impact | Containment | Tests |
| --- | --- | --- | --- | --- |
| The [request log's provider](../../crates/azure-double/src/requests.rs) declares the page and the header action | No service draws the whole instance | Every portal page shows **Observe services** in its header and **Monitoring** > **Observability** in its navigation | The declaration uses the [portal extension](portal-extensions.md) API and adds no route, operation or listener | [Portal server tests](../../crates/azure-double/tests/portal.rs), [keyboard order](../../portal/tests/browser.test.mjs) |
| The [command audit](../../portal/tests/management/management.test.mjs) follows the portal navigation, including extension pages | An idle network does not establish that a live page has drawn its controls | The audit sends a request to the example service and waits for its **Open trace** button on each fresh load | Only Observability uses this readiness check | `every_portal_action_has_a_command` |

## What the view cannot show

- **Aborted requests.** The request log records a request only when its answer is ready. The view cannot show a disconnect that leaves no entry.
- **Management groups.** The [tenant list](../management-reference.md) supplies tenants, not management groups. Each tenant node uses `tenant:<tenant>` as its ID and `displayName` as its label, or the tenant ID if the display name is empty.
- **Subscriptions and resource groups.** They come from the resource ids in Activity Log writes, so a subscription or group that has had no write shows nothing.
- **Clients.** The graph draws every caller as one **Clients** box. The trace shows the `client` label when the log has one.
- **Some deletes.** A resource deleted with a `202 Accepted` answer stays until a client's read of it answers 404.
- **Older traffic.** The ring holds 1000 requests. A trace the log has dropped says so and shows the copy the page read.
- **Reads and refused writes.** The Activity Log projects only accepted writes and deletes, so a read or a write that failed adds no resource.

## Checks

- `portal/extensions/tests/observability-graph.test.mjs`: layout, zoom around the pointer, the dot's journey, and the single timing object.
- `portal/extensions/tests/observability-model.test.mjs`: blue and gray services, dot paths and colors, resource ids from any provider, and the levels that show.
- `portal/extensions/tests/observability.test.mjs`: the header button, the explanation, hide disabled, a new provider, dots turning green and red, the trace blade by pointer and keyboard, floating resources, levels, pan and zoom, reduced motion, axe and contrast in both themes.
- `portal/extensions/tests/observability-executable.test.mjs`: the same page against the built example executable.
- [Management browser tests](../../portal/tests/management/management.test.mjs): selecting only the example service, retrying a failed operation listing and opening a live trace without requesting tenants or the Activity Log.
