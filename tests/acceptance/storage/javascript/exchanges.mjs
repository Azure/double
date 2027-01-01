// Records each exchange of the running test: one request a Storage client sent and the response to
// it. Node reports each request and response, so the clients run unchanged. It keeps no Authorization
// value, and no signature of a shared access signature. The acceptance check and the run against Azure
// replace the other values that a recording mustn't hold.
import { createHash } from "node:crypto";
import { subscribe } from "node:diagnostics_channel";

let exchanges = [];
let responses = [];
const sent = new WeakMap();

// A message's headers, its body's length in bytes, and its body as text. A body that isn't UTF-8 is
// null, with the SHA-256 of its bytes.
function message(headers, chunks) {
  const body = Buffer.concat(chunks);
  const named = {};
  for (const [name, value] of Object.entries(headers)) {
    named[name] = name.toLowerCase() === "authorization" ? "" : [value].flat().join(", ");
  }
  let text;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(body);
  } catch {
    text = null;
  }
  const recorded = { headers: named, length: body.length, body: text };
  if (text === null) recorded.digest = createHash("sha256").update(body).digest("hex").toUpperCase();
  return recorded;
}

// The bytes that pass through `method` of `stream`, which still does what it did.
function copy(stream, method, chunks) {
  const original = stream[method];
  stream[method] = function (chunk, encoding, ...rest) {
    if (typeof chunk === "string") chunks.push(Buffer.from(chunk, typeof encoding === "string" ? encoding : "utf8"));
    else if (chunk instanceof Uint8Array) chunks.push(Buffer.from(chunk));
    return original.call(this, chunk, encoding, ...rest);
  };
}

subscribe("http.client.request.created", ({ request }) => {
  const chunks = [];
  copy(request, "write", chunks);
  copy(request, "end", chunks);
  // The exchange takes its place when the client makes the request, so exchanges are in the order sent.
  const exchange = {};
  exchanges.push(exchange);
  sent.set(request, { chunks, exchange });
});

subscribe("http.client.response.finish", ({ request, response }) => {
  const code = response.headers["x-ms-error-code"];
  responses.push(`${request.method} ${response.statusCode}${code ? ` ${code}` : ""}`);
  const { chunks, exchange } = sent.get(request) ?? {};
  if (!exchange) return;
  // A path-style address has the account before the target. An Azure address has it in the host.
  // The fixture accepts only 127.0.0.1 as the host of a path-style address.
  const [, account] = /^\/([a-z0-9]{3,24})(?=[/?]|$)/.exec(request.path) ?? [];
  const style = request.host === "127.0.0.1" && account ? account.length + 1 : 0;
  const asked = message(request.getHeaders(), chunks);
  asked.method = request.method;
  asked.target = request.path.slice(style).replace(/([?&]sig=)[^&]*/g, "$1{signature}") || "/";
  if (asked.target.startsWith("?")) asked.target = `/${asked.target}`;
  const received = [];
  copy(response, "push", received);
  exchange.request = asked;
  response.once("end", () => {
    const answer = message(response.headers, received);
    answer.status = response.statusCode;
    exchange.response = answer;
  });
});

// The method, status, and error code of each response since the last call.
export function takeResponses() {
  const taken = responses;
  responses = [];
  return taken;
}

// The exchanges since the last call. One whose response the client didn't read to its end is left out.
export function takeExchanges() {
  const taken = exchanges.filter((exchange) => exchange.response);
  exchanges = [];
  return taken;
}
