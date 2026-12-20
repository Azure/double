// Shows what the running instance started and why, how its services work together, and how to start
// the ones that aren't running. Everything comes from the `providers` field of `GET /api/status`,
// the registry's report that `azure-double service show` also prints.

import { count, empty, h, send, table, uid } from "./api.js";

// A service name, set as the command line writes it.
const name = (service) => h("code", {}, service);

// The path from the service that was asked for to this one, read aloud as "key-vault needs
// directory" and shown with arrows.
function path(names) {
  return h("span", {}, names.flatMap((service, index) => (index === 0 ? [name(service)] : [
    h("span", { "aria-hidden": "true" }, " → "), h("span", { className: "visually-hidden" }, " needs "), name(service),
  ])));
}

// Why a service started, in words: its reason, then what that means for this service. `selected`
// says whether the instance started from a selection, which is so when any service isn't running.
function why(service, selected) {
  if (service.reason === "core") {
    return [h("strong", {}, "Platform core"), h("div", { className: "hint" }, "Part of the platform. It starts with every selection.")];
  }
  if (service.reason === "dependency") {
    const chain = service.path ?? [];
    const needer = chain.length > 1 ? chain[chain.length - 2] : null;
    return [h("strong", {}, needer ? ["Needed by ", name(needer)] : "Needed by another service"),
      h("div", { className: "hint" }, chain.length > 1 ? ["Started because a service you asked for needs it: ", path(chain), "."]
        : "Started because a service you asked for needs it.")];
  }
  if (service.reason === "asked") {
    return [h("strong", {}, "Asked for"), h("div", { className: "hint" },
      "Selected with ", h("code", {}, `--service ${service.name}`), " or AZURE_DOUBLE_SERVICES",
      selected ? "." : ", or started because no service was selected, which starts every service.")];
  }
  return [h("strong", {}, String(service.reason))];
}

const hosts = (list) => (list?.length ? list.flatMap((host, index) => [index ? ", " : null, name(host)])
  : h("span", { className: "hint" }, "No listener of its own"));

function running(services, selected) {
  const section = h("section", { "aria-labelledby": "running-heading" },
    h("h2", { id: "running-heading" }, "Running services"),
    h("p", {}, "Each service this instance runs, what it does, why it started, and the hosts it serves. "
      + "A host name is the endpoint name that azure-double start prints. Some listeners run only when you give their "
      + "port or origin option, and until then their host has no endpoint."));
  section.append(table(`Running services (${services.length})`, ["Service", "What it does", "Why it started", "Hosts"],
    services.map((service) => [name(service.name), service.summary, why(service, selected), hosts(service.hosts)])));
  return section;
}

function integrations(list) {
  const section = h("section", { "aria-labelledby": "integrations-heading" },
    h("h2", { id: "integrations-heading" }, "Integrations"),
    h("p", {}, "Optional connections between running services. A service uses an integration when a running service offers its handle, "
      + "and runs without it otherwise. An integration never starts another service."));
  section.append(list.length === 0
    ? empty("No integrations", "No running service declares an optional integration.")
    : table(`Integrations (${list.length})`, ["Service", "Handle", "Status", "Offered by"], list.map((integration) => [
      name(integration.consumer), name(integration.handle),
      integration.present ? "Present" : "Absent",
      integration.provider ? name(integration.provider) : h("span", { className: "hint" }, "No running service offers it"),
    ])));
  return section;
}

// Copies `text` to the clipboard, or, where the browser refuses, selects it so the person can copy
// it themselves. Returns what happened, in a sentence.
async function copy(text, shown) {
  try {
    await navigator.clipboard.writeText(text);
    return `Copied ${text}.`;
  } catch {
    getSelection().selectAllChildren(shown);
    return `Couldn't reach the clipboard. ${text} is selected; press Ctrl+C to copy it.`;
  }
}

function notStarted(list) {
  const notice = h("p", { role: "status", "aria-live": "polite", className: "hint" });
  const section = h("section", { "aria-labelledby": "not-started-heading" },
    h("h2", { id: "not-started-heading" }, "Services not running"),
    h("p", {}, "Services this build of Azure Double includes that this instance didn't start. For each one, a request to its management operations, "
      + "or to its listener when no running service serves that listener, answers 503 ServiceNotStarted. When a running service serves "
      + "the same listener, a request that no running service handles answers 501 NotImplemented. To add one, stop Azure Double and start it again with its option, together with the ones you use now."));
  if (list.length === 0) {
    section.append(empty("Every service is running", "This instance runs every service this build includes."));
    return section;
  }
  section.append(table(`Services not running (${list.length})`, ["Service", "Option that starts it"], list.map((service) => {
    const option = h("code", { id: uid("option") }, service.start);
    const button = h("button", {
      type: "button", "aria-label": `Copy ${service.start}`,
      title: `Copy ${service.start} to add to your azure-double start command`,
      onclick: async () => { notice.textContent = await copy(service.start, option); },
    }, "Copy");
    return [name(service.name), h("td", {}, h("div", { className: "actions" }, option, button))];
  })), notice);
  return section;
}

async function show() {
  const status = document.querySelector("#page-status");
  try {
    const report = (await send("GET", "/api/status"))?.providers;
    if (!report) throw new Error("This instance's status has no service report.");
    const { running: started = [], integrations: links = [], notStarted: absent = [] } = report;
    status.dataset.state = "ready";
    status.textContent = `${count(started.length, "service")} running, ${absent.length} not running.`;
    status.after(running(started, absent.length > 0), integrations(links), notStarted(absent));
  } catch (error) {
    status.dataset.state = "error";
    status.textContent = `Couldn't load the services. ${error.message}`;
  }
}

void show();
