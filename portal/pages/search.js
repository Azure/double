// The search box at the top of every page. It finds the services, resource types and resources
// whose name or ID holds what a person types, with `azure-double resource search`, the command the
// management API answers at `/search`, and shows them in groups, as the Azure portal's global
// search does. The arrow keys move through the results, Enter opens one, and Escape closes them,
// then clears the box.

import { PREFIX, count, h, send, uid } from "./api.js";
import { serviceLink, typeLink } from "./links.js";

const LIMIT = 5;
const WAIT_MS = 150;
const GROUPS = [
  ["service", "Services", (match) => serviceLink(match.id)],
  ["resourceType", "Resource types", (match) => typeLink(match.id)],
  ["resource", "Resources", (match) => typeLink(match.detail)],
];

const input = document.querySelector("#cloud-search");
const results = document.querySelector("#cloud-search-results");
const status = document.querySelector("#cloud-search-status");
let sent = 0;
let timer;

const options = () => [...results.querySelectorAll("[role=option]")];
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

function option(match, href) {
  return h("div", {
    id: uid("cloud-search-option"), role: "option", "aria-selected": "false", className: "cloud-search-option",
    "data-href": href, onmousedown: (event) => event.preventDefault(), onclick: () => location.assign(href),
  }, h("span", { className: "cloud-search-name" }, match.name), " ", h("span", { className: "hint" }, match.detail));
}

function show(query, found) {
  results.replaceChildren();
  results.dataset.query = query;
  const groups = GROUPS.map(([kind, name, link]) => {
    const matches = found.filter((match) => match.kind === kind);
    if (!matches.length) return null;
    const total = matches[0].total;
    const label = h("div", { id: uid("cloud-search-group"), className: "cloud-search-group" },
      matches.length < total ? `${name} (${matches.length} of ${total})` : name);
    return h("div", { role: "group", "aria-labelledby": label.id }, label, matches.map((match) => option(match, link(match))));
  }).filter(Boolean);
  if (groups.length) {
    const total = found.filter((match, index) => index === 0 || match.kind !== found[index - 1].kind)
      .reduce((sum, match) => sum + match.total, 0);
    results.append(h("div", { role: "listbox", id: "cloud-search-list", "aria-label": "Search results" }, groups));
    input.setAttribute("aria-expanded", "true");
    status.textContent = `${count(total, "result")}.`;
  } else {
    results.append(h("p", { className: "cloud-search-empty" }, `No results for "${query}". `
      + "Search matches the names and IDs of services, resource types, and resources."));
    input.setAttribute("aria-expanded", "false");
    status.textContent = "No results.";
  }
  input.removeAttribute("aria-activedescendant");
  results.hidden = false;
}

async function search() {
  const query = input.value.trim();
  const mine = (sent += 1);
  if (!query) {
    close();
    status.textContent = "";
    return;
  }
  let found;
  try {
    found = await send("GET", `${PREFIX}/search?query=${encodeURIComponent(query)}&limit=${LIMIT}`);
  } catch (error) {
    if (mine !== sent) return;
    results.replaceChildren(h("p", { className: "cloud-search-empty" }, `Couldn't search. ${error.message}`));
    results.dataset.query = query;
    results.hidden = false;
    input.setAttribute("aria-expanded", "false");
    status.textContent = "Couldn't search.";
    return;
  }
  // A later keystroke has sent a newer search, whose answer replaces this one.
  if (mine !== sent) return;
  show(query, found);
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
  if (input.value.trim() && results.dataset.query === input.value.trim() && results.childElementCount) {
    results.hidden = false;
    if (results.querySelector("[role=listbox]")) input.setAttribute("aria-expanded", "true");
  }
});

input.addEventListener("blur", close);
