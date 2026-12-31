// The one place that decides how fast a request travels on screen. A request takes a few
// milliseconds, so the view slows it down until a person can follow it. Change a number here and
// every dot, in every page that uses the graph, changes with it.

export const TIMING = Object.freeze({
  // A request's real duration is multiplied by this to get the time its dot takes to reach the
  // receiver, and the same time to come back.
  slowFactor: 40,
  // Whatever the real duration, each leg takes at least this long, so a fast request is visible.
  minLegMs: 1200,
  // Each leg takes at most this long, so a slow request does not hold a dot on screen.
  maxLegMs: 4000,
  // How long the dot rests at the receiver, in its result color, before it flows back.
  pauseMs: 700,
  // How long a new resource takes to float into its service.
  floatMs: 900,
});

/** The time one leg of a request's dot takes, from the request's real duration in milliseconds. */
export function legMs(durationMs, timing = TIMING) {
  const wanted = (Number.isFinite(durationMs) ? durationMs : 0) * timing.slowFactor;
  return Math.min(timing.maxLegMs, Math.max(timing.minLegMs, wanted));
}

/** The whole life of a dot: out, pause, back. */
export function lifeMs(durationMs, timing = TIMING) {
  return 2 * legMs(durationMs, timing) + timing.pauseMs;
}
