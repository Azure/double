// Lists the subscriptions that the client built by the JavaScript snippet of `azure-double cloud
// settings` reads, with no setting other than the printed ones and the application's own
// service principal in the environment. The test writes the printed snippet into printed.mjs,
// after the imports it needs, so the program runs only in the test's directory. Node.js reports
// each HTTP request the client and its credential start, and the program prints the hosts they
// went to last, also when the client fails, so a run shows where the credential asked about the
// authority.
import { subscribe } from "node:diagnostics_channel";

const hosts = new Set();
subscribe("http.client.request.start", ({ request }) => {
  hosts.add(request.host);
});

try {
  const { client } = await import("./printed.mjs");
  for await (const subscription of client.subscriptions.list()) {
    console.log(`subscription: ${subscription.subscriptionId}`);
  }
} finally {
  console.log(`hosts: ${[...hosts].sort().join(", ")}`);
}
