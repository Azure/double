# Portal observability view

This design describes a portal extension that draws services as boxes and requests as moving dots. The [browser fixture](../../portal/extensions/tests/fixture-server.mjs) loads the extension and adds **Observe services** to the header. The controls below describe that fixture, not the built executable.

The design follows [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface) and [Portal extensions](portal-extensions.md). The code lives in [`portal/extensions/observability`](../../portal/extensions/observability).

## What a person sees

- **Boxes.** A service that is loaded and answering is blue with a solid outline. A service that is installed but not loaded is gray with a dashed outline and the words "Not loaded", so color is never the only signal.
- **Lines.** Clients connect to the Resource Manager double and to the Entra double. The Resource Manager double connects to the Entra double. The Entra double connects to every service.
- **Dots.** One glowing dot travels the lines for each request, slowed so a person can follow it. It turns green at the receiver for a 1xx to 3xx status, and red for 4xx, 5xx or a connection that ended. It pauses, then flows back as the response.
- **Controls.** The view pans by dragging or with the arrow keys, zooms with the wheel, a pinch, the plus and minus keys and the buttons, hides disabled services with a switch, and resets. A box that has resources shows a button that expands it.
- **Trace.** Choosing a dot, or the **Open trace** button on its row in the recent requests table, opens a pane below the header with a title and a **Close** button. It shows the request log entry as JSON and its correlation id. Escape closes it, and focus returns to the dot or row that opened it, or to the canvas when that dot has finished and left. The pane shows only the fields the request log records (`sequence`, `time`, `host`, `method`, `path`, `status`, `answeredBy`, `durationMs`, `correlationId`); a request without a status shows as aborted.
- **Fit.** The graph starts zoomed to fit whole inside the canvas, and fits again when the window resizes, until the person pans or zooms. **Reset view** fits it again. The canvas is sized to the window so the graph is on screen without scrolling at 1280 by 800 and at 1920 by 1080.
- **Menu.** The page is the **Observability** item under a **Monitoring** heading in the portal's left menu.
- **Text.** Under the graph, the page explains what it shows, what blue and gray mean and what the dot colors mean. The portal's banner, which says Azure Double is experimental and not for production use, stays above it.

## Data seam

The view reads routes that exist. It has no provider-specific code.

| Need | Source | Code |
| --- | --- | --- |
| Services, loaded or not | `GET /api/status`, `providers.running` (blue) and `providers.notStarted` (gray) | [`registry.rs`](../../crates/azure-double-provider/src/registry.rs) |
| Which requests a service answered | `hosts` on each running service, the listeners it serves | same file; the field is the one addition to the server |
| Requests | `GET /api/management/requests?after=<last sequence>&limit=500`, polled once a second; each entry carries its `sequence`, and its `correlationId` when the response had one | [Management API](../management.md#request-log) |
| Raw trace | The entry as the list gave it. When the pane opens, one `GET /api/management/requests?after=<sequence - 1>&limit=1` says whether the log still holds it; if not, the pane says so | [Management API](../management.md#request-log) |
| Resources | `GET /api/management/monitor/activity-log?after=`: a successful write adds a resource, a delete removes it, and the id supplies subscription, resource group, type and name | [Monitor](../providers/monitor/README.md) |
| Tenants | `GET /api/management/tenants` | [Management](../management.md) |

A provider installed later, or a resource type nobody planned for, appears with no change to the view, because boxes come from the status report and resources come from resource ids. The browser tests register a provider the page has never heard of and a resource type that no code names.

### Attribution

Request log entries carry the listener that received the request, not the service that answered. A request ends at a service box only when exactly one running service serves that listener. When several services share a listener, the dot ends at the hub. Requests on the portal's own listener get no dot, so the view's polling never draws itself.

### Clients

The request log keeps no user agent, so every caller is one generic **Clients** node.

### Scope levels

The subscription and resource group levels, and the tenant level, show only where more than one exists. Resources are grouped under a resource group heading when there is more than one group. Tenants render as scope nodes when there is more than one. Management groups have no source in the server, so that level never shows.

## Timing

[`timing.js`](../../portal/extensions/observability/timing.js) is the one place for the slow-down factor, the minimum and maximum duration of a leg, the pause at the receiver and the float-in time.

## Reusable canvas

[`graph.js`](../../portal/extensions/observability/graph.js) is a hand-built SVG canvas with no library and no dependency. `createGraph(root, options)` appends an SVG canvas to `root` and returns `setModel`, `send`, `toggle`, `setHideDisabled`, `zoom`, `reset`, `setReducedMotion`, `view`, `liveDots` and `destroy`. `setModel` takes nodes (`id`, `label`, `kind`, `state`, `column`, optional `resources`) and edges (`from`, `to`). `send` takes a dot (`id`, `path`, `ok`, optional `duration`, `data`). `options` carries `label`, `reducedMotion`, `onDot`, `onNode` and `onToggle`, which report what a person chooses. A line leaves a box at the middle of its right edge and enters the next at the middle of its left edge, so a dot never sits on a box's text. It reads no portal global, so another page can use it with its own model. [`model.js`](../../portal/extensions/observability/model.js) turns the server's reports into that model and is the only part that knows what a provider report looks like.

## Motion and access

- Under reduced motion no dot moves. Each dot rests at its receiver in its result color and stays until it is replaced, and resources appear without floating. The recent requests table keeps the newest 12. New rows are added at the top and old ones leave, so a row a person is on stays in place. The page remembers at most 200 monitor entries, none from the portal listener, and drops each one once the Activity Log has passed it.
- Every dot, node toggle and control is reachable and operable from the keyboard. The canvas is a named group.
- Light and dark themes use the portal's color tokens. Blue and gray outlines, and the green and red dots, measure at least 3:1 against the surface. Labels measure at least 4.5:1. The browser tests measure these and run axe on both themes.

## Where it lives

The [module declaration](../../portal/extensions/observability/module.json) lists the page and header action. The page reads the service report, request log and Activity Log instead of depending on one service's implementation.

## Browser integration

| Input | How the page uses it | Test |
| --- | --- | --- |
| [Built modules](../../portal/extensions/modules/observability) | The host loads `action.js` for the header and `view.js` for the page | Run `npm run check:extensions-dist` from `portal` to compare both files with a clean build |
| [Extension host](portal-extension-host.md) | The fixture serves the descriptor and loads the host script in the shell | `portal/extensions/tests/observability.test.mjs` opens the page through the header action |
| `hosts` in `/api/status` | The page matches a request's listener to the running services that declare it | `the_report_names_the_listeners_each_running_service_serves` in `crates/azure-double-provider/tests/registry.rs` |

## Checks

- `portal/extensions/tests/observability-graph.test.mjs`: layout, zoom around the pointer, the dot's journey, and the single timing object.
- `portal/extensions/tests/observability-model.test.mjs`: blue and gray services, dot paths and colors, resource ids from any provider, and the levels that show.
- `portal/extensions/tests/observability.test.mjs`: the header button, the explanation, hide disabled, a new provider, dots turning green and red, the trace blade by pointer and keyboard, floating resources, levels, pan and zoom, reduced motion, axe and contrast in both themes.
