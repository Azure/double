// Lists every service this build of Azure Double includes, grouped under category names from the
// Azure product categories, whether this instance runs each one, and the option that starts it
// when it doesn't. The list comes from `azure-double service list`, the command the management API
// answers at `/services`.

import { PREFIX, count, h, send, table, uid } from "./api.js";

// The services that have a portal page of their own.
const PAGES = { directory: "directory.html", faults: "faults.html", devops: "devops.html" };

function service(listing) {
  const page = Object.hasOwn(PAGES, listing.name) ? PAGES[listing.name] : undefined;
  return h("td", {}, page ? h("a", { href: `./${page}` }, listing.title) : listing.title);
}

function status(listing) {
  if (listing.running) return h("td", {}, "Running");
  return h("td", {}, "Not running", " ", h("div", { className: "hint" }, "Start with ", h("code", {}, listing.start)));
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
      table(`${group.category} services (${group.services.length})`, ["Service", "What it does", "Status"],
        group.services.map((listing) => [service(listing), listing.summary, status(listing)]), { hiddenCaption: true }));
  });
}

async function list(state) {
  const services = await send("GET", `${PREFIX}/services`);
  const sections = categories(services);
  state.dataset.state = "ready";
  state.textContent = `${count(services.length, "service")} in ${sections.length} ${sections.length === 1 ? "category" : "categories"}. `
    + `${services.filter((listing) => listing.running).length} running.`;
  state.after(...sections);
}

async function show() {
  const state = document.querySelector("#page-status");
  try {
    await list(state);
  } catch (error) {
    state.dataset.state = "error";
    state.textContent = `Couldn't load the services. ${error.message}`;
  }
}

void show();
