// The search box at the top of every page. It finds the services, resource types, resources,
// resource groups, subscriptions, users, groups and applications whose name or ID holds what a
// person types, with `azure-double resource search`, the command the management API answers at
// `/search`, and shows them in groups, in the order the API ranks them. A directory object opens
// in its tenant on the Directory page, and a resource group opens the subscription that holds it.
// When search providers are installed, it then shows one group for each scope they answer, from
// the extension registry's `runSearch`, which ranks and limits them the same way. The arrow keys
// move through the results, Enter opens one, and Escape closes them, then clears the box.

import { runSearch } from "../extensions/registry.js";
import { PREFIX, count, h, send, uid } from "./api.js";
import { directoryLink, serviceLink, typeLink } from "./links.js";

// The most results each group shows, for the API's groups and the providers' alike.
const LIMIT = 8;
const WAIT_MS = 150;
const GROUPS = [
  ["service", "Services", (match) => serviceLink(match.id)],
  ["resourceType", "Resource types", (match) => typeLink(match.id)],
  ["resource", "Resources", (match) => typeLink(match.detail)],
  ["resourceGroup", "Resource groups", (match) => directoryLink(match.tenant, "subscriptions", match.id.split("/")[2])],
  ["subscription", "Subscriptions", (match) => directoryLink(match.tenant, "subscriptions", match.id.split("/")[2])],
  ["user", "Users", (match) => directoryLink(match.tenant, "users", match.id)],
  ["group", "Groups", (match) => directoryLink(match.tenant, "groups", match.id)],
  ["application", "Applications", (match) => directoryLink(match.tenant, "applications", match.id)],
];

const input = document.querySelector("#cloud-search");
const results = document.querySelector("#cloud-search-results");
const list = document.querySelector("#cloud-search-list");
const message = document.querySelector("#cloud-search-message");
const status = document.querySelector("#cloud-search-status");
let sent = 0;
let timer;

const options = () => [...list.querySelectorAll("[role=option]")];
const current = () => document.getElementById(input.getAttribute("aria-activedescendant") ?? "");

function close() {
  results.hidden = true;
  input.setAttribute("aria-expanded", "false");
  input.removeAttribute("aria-activedescendant");
}

function activate(option) {
  current()?.setAttribute("aria-selected", "false");
  option.setAttribute("aria-selected", "true");
  input.setAttribute("aria-activedescendant", option.id);
  option.scrollIntoView({ block: "nearest" });
}

function option(name, detail, href) {
  return h("div", {
    id: uid("cloud-search-option"), role: "option", "aria-selected": "false", className: "cloud-search-option",
    "data-href": href, onmousedown: (event) => event.preventDefault(), onclick: () => location.assign(href),
  }, h("span", { className: "cloud-search-name" }, name), " ", h("span", { className: "hint" }, detail));
}

// One group of results, headed by its name and, when it holds more than it shows, how many.
function group(name, shown, total) {
  const label = h("div", { id: uid("cloud-search-group"), className: "cloud-search-group" },
    shown.length < total ? `${name} (${shown.length} of ${total})` : name);
  return h("div", { role: "group", "aria-labelledby": label.id }, label, shown);
}

// What the box shows for one query, which `show` draws again as each part arrives: the API's
// matches, or the reason it couldn't search, and the providers' groups. With `keep`, the option a
// person moved to stays active.
function show({ query, found, failed, extra }, keep = false) {
  const groups = [];
  let total = 0;
  for (const [kind, name, link] of GROUPS) {
    const matches = (found ?? []).filter((match) => match.kind === kind);
    if (!matches.length) continue;
    total += matches[0].total;
    groups.push(group(name, matches.map((match) => option(match.name, match.detail, link(match))), matches[0].total));
  }
  for (const { scope, total: held, results: shown } of extra) {
    total += held;
    groups.push(group(scope, shown.map((result) => option(result.title, result.subtitle, result.href)), held));
  }
  // The built-in groups come first, so the option a person moved to keeps its place.
  const at = keep ? options().indexOf(current()) : -1;
  list.replaceChildren(...groups);
  list.hidden = !groups.length;
  results.dataset.query = query;
  if (failed) message.textContent = `Couldn't search. ${failed.message}`;
  else message.textContent = groups.length ? "" : `No results for "${query}". `
    + "Search matches the names and IDs of services, resource types, resources, resource groups, subscriptions, users, groups, and applications.";
  message.hidden = !message.textContent;
  // Results a person closed stay closed when the providers' groups arrive.
  if (!keep) results.hidden = false;
  input.setAttribute("aria-expanded", String(groups.length > 0 && !results.hidden));
  input.removeAttribute("aria-activedescendant");
  if (at >= 0 && options()[at]) activate(options()[at]);
  status.textContent = failed && !groups.length ? "Couldn't search." : groups.length ? `${count(total, "result")}.` : "No results.";
}

// The groups the installed search providers answer with, or none when no provider is installed.
// A provider that fails or is too slow is left out, and the others still answer.
async function providerGroups(query) {
  const host = window.portalExtensions;
  if (!host?.started) return [];
  await host.started;
  if (!host.registry || !host.loadModule) return [];
  const { groups, errors } = await runSearch(host.registry, query, { load: host.loadModule, limit: LIMIT });
  for (const error of errors) console.warn(`The search provider ${error.provider}/${error.id} gave no results. ${error.message}`);
  return groups;
}

async function search() {
  const query = input.value.trim();
  const mine = (sent += 1);
  if (!query) {
    close();
    status.textContent = "";
    return;
  }
  const state = { query, found: null, failed: null, extra: [] };
  const extra = providerGroups(query).catch((error) => {
    console.warn("The search providers gave no results.", error);
    return [];
  });
  results.dataset.providers = "waiting";
  try {
    state.found = await send("GET", `${PREFIX}/search?query=${encodeURIComponent(query)}&limit=${LIMIT}`);
  } catch (error) {
    state.failed = error;
  }
  // A later keystroke has sent a newer search, whose answer replaces this one.
  if (mine !== sent) return;
  show(state);
  state.extra = await extra;
  if (mine !== sent) return;
  if (state.extra.length) show(state, true);
  results.dataset.providers = "done";
}

function move(step) {
  const all = options();
  if (results.hidden || !all.length) return;
  const at = all.indexOf(current());
  const next = at < 0 ? (step > 0 ? 0 : all.length - 1) : (at + step + all.length) % all.length;
  activate(all[next]);
}

input.addEventListener("input", () => {
  clearTimeout(timer);
  timer = setTimeout(search, WAIT_MS);
});

input.addEventListener("keydown", (event) => {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    move(event.key === "ArrowDown" ? 1 : -1);
  } else if (event.key === "Enter") {
    const option = current();
    if (!option) return;
    event.preventDefault();
    location.assign(option.dataset.href);
  } else if (event.key === "Escape") {
    // The browser clears a search box on Escape; the first Escape only closes the results.
    event.preventDefault();
    if (!results.hidden) {
      close();
    } else if (input.value) {
      input.value = "";
      sent += 1;
      status.textContent = "";
    }
  }
});

input.addEventListener("focus", () => {
  if (input.value.trim() && results.dataset.query === input.value.trim() && (!list.hidden || !message.hidden)) {
    results.hidden = false;
    if (!list.hidden) input.setAttribute("aria-expanded", "true");
  }
});

input.addEventListener("blur", close);
