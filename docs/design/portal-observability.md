# Portal observability view

This design separates drawing a request from deciding which services it visits. A page supplies nodes, edges and a path for each request. The canvas needs no service names, portal globals or network access.

## Reusable canvas

Call [`createGraph(root, options)`](../../portal/extensions/observability/graph.js) with a container and an accessible `label`. Call `setModel({ nodes, edges })` to lay out the boxes and lines. Each node has an `id`, `label`, `kind`, `state` and `column`. An edge joins two node IDs, `from` and `to`.

Call `send({ id, path, ok, duration, data })` with the ordered node IDs in `path` and the elapsed milliseconds in `duration`. The dot travels to the receiver, pauses there in the result color and returns. Selecting the dot calls `onDot(data)`. With `reducedMotion` on, the dot rests at the receiver instead.

The canvas fits the boxes into the available space. A person can pan and zoom, then reset the view to fit the graph again. Call `destroy()` when the page closes.

## Timing

[`timing.js`](../../portal/extensions/observability/timing.js) sets the speed for every dot. Each leg takes 40 times the request duration, with a minimum of 1.2 seconds and a maximum of 4 seconds. The pause lasts 0.7 seconds. A 10 ms request therefore stays visible for 3.1 seconds.

The [canvas tests](../../portal/extensions/tests/observability-graph.test.mjs) exercise layout, zoom around the pointer and the steps of a request's journey.
