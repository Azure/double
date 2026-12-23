// Lists every service this build of Azure Double includes, grouped under category names from the
// Azure product categories, with the resource types each running service serves and how many of
// each are listed. `?type=` opens one resource type's resources across subscriptions.
// The lists come from `azure-double service list` and `azure-double resource list`, the commands
// the management API answers at `/services` and `/resources`.

import { PREFIX, count, empty, h, send, table, uid } from "./api.js";
import { PAGES, serviceRow, typeLink } from "./links.js";

// The cell that names the service, with the ID the search box opens it by.
function service(listing) {
  const page = Object.hasOwn(PAGES, listing.name) ? PAGES[listing.name] : undefined;
  return h("td", { id: serviceRow(listing.name) }, page ? h("a", { href: `./${page}` }, listing.title) : listing.title);
}

function status(listing) {
  if (listing.running) return h("td", {}, "Running");
  return h("td", {}, "Not running", " ", h("div", { className: "hint" }, "Start with ", h("code", {}, listing.start)));
}

function types(listing) {
  if (!listing.running) return h("td", {}, h("span", { className: "hint" }, "Starts with the service"));
  if (!listing.resourceTypes.length) return h("td", {}, h("span", { className: "hint" }, "None"));
  return h("td", {}, h("ul", { className: "resource-types" }, listing.resourceTypes.map((served) => h("li", {},
    h("a", { href: typeLink(served.type), "aria-label": `${served.type}, ${count(served.count, "resource")}` }, served.type),
    " ", h("span", { className: "badge", "aria-hidden": "true" }, String(served.count))))));
}

// One section for each category, in the order the service list gives them.
function categories(services) {
  const groups = [];
  for (const listing of services) {
    if (groups.at(-1)?.category !== listing.category) groups.push({ category: listing.category, services: [] });
    groups.at(-1).services.push(listing);
  }
  return groups.map((group) => {
    const heading = h("h2", { id: uid("category") }, group.category);
    return h("section", { "aria-labelledby": heading.id }, heading,
      table(`${group.category} services (${group.services.length})`, ["Service", "What it does", "Status", "Resource types"],
        group.services.map((listing) => [service(listing), listing.summary, status(listing), types(listing)]), { hiddenCaption: true }));
  });
}

async function list(state) {
  const services = await send("GET", `${PREFIX}/services`);
  const sections = categories(services);
  state.dataset.state = "ready";
  state.textContent = `${count(services.length, "service")} in ${sections.length} ${sections.length === 1 ? "category" : "categories"}. `
    + `${services.filter((listing) => listing.running).length} running.`;
  state.after(...sections);
  document.getElementById(location.hash.slice(1))?.scrollIntoView();
}

// What the page says about `type` when no running service serves it: the option that starts the
// service that serves it, when `resource list` names one that isn't running.
async function unserved(type) {
  try {
    await send("GET", `${PREFIX}/resources?type=${encodeURIComponent(type)}`);
  } catch (error) {
    if (error.code !== "ServiceNotStarted") throw error;
    return h("div", { className: "empty" }, h("p", { className: "empty-title" }, "Service not running"),
      h("p", {}, `No running service serves ${type}. `,
        ...error.detail.split(/(--service [\w-]+)/).map((part, index) => (index % 2 ? h("code", {}, part) : part))));
  }
  return empty("Unknown resource type", `No running service serves ${type}. Open All services to see the types each running service serves.`);
}

// One resource type's resources, across the subscriptions and resource groups that the inventory lists.
async function resources(state, type) {
  const services = await send("GET", `${PREFIX}/services`);
  const owner = services.find((listing) => listing.resourceTypes.some((served) => served.type.toLowerCase() === type.toLowerCase()));
  const heading = h("h2", { id: uid("type") }, `${type} resources`);
  const back = h("p", {}, h("a", { href: "./all-services.html" }, "All services"));
  const section = h("section", { "aria-labelledby": heading.id }, heading);
  let found = [];
  if (!owner) {
    section.append(await unserved(type));
  } else {
    found = await send("GET", `${PREFIX}/resources?type=${encodeURIComponent(type)}`);
    section.append(h("p", {}, `Served by ${owner.title}. Each ${type} resource in a resource group whose subscription exists and allows reads.`));
    section.append(found.length === 0
      ? empty("No resources listed", `No resources of this type are listed. The list leaves out a resource whose subscription is missing or in a state that disallows reads. Create one through the local Resource Manager in a subscription that allows reads, and it appears here.`)
      : table(`${type} resources (${found.length})`, ["Name", "Resource group", "Location", "Subscription", "Resource ID"],
        found.map((resource) => [resource.name, resource.resourceGroup, resource.location,
          h("code", {}, resource.subscriptionId), h("code", {}, resource.id)]), { hiddenCaption: true }));
  }
  section.append(back);
  state.dataset.state = "ready";
  state.textContent = `${found.length} resources of type ${type}.`.replace(/^1 resources/, "1 resource");
  state.after(section);
}

async function show() {
  const state = document.querySelector("#page-status");
  const type = new URLSearchParams(location.search).get("type");
  try {
    await (type ? resources(state, type) : list(state));
  } catch (error) {
    state.dataset.state = "error";
    state.textContent = `Couldn't load the services. ${error.message}`;
  }
}

void show();
