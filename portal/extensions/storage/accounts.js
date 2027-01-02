import { PREFIX, send } from "../../pages/api.js";
import { resourceList } from "../resource-list.js";
import { accountView } from "./account.js";

const path = `${PREFIX}/storage/accounts`;

export function mount(root, context) {
  const { ui, page } = context;
  const { h } = ui;
  const body = h("div", { class: "storage-body" });
  root.append(h("link", { rel: "stylesheet", href: new URL("./accounts.css", import.meta.url).href }),
    h("link", { rel: "stylesheet", href: new URL("./detail.css", import.meta.url).href }), body);
  let cleanup;
  function route() {
    cleanup?.();
    body.replaceChildren();
    const account = page.params.get("account");
    page.setHeader({ name: account, type: "Storage account", art: ui.icon("storageStack", { size: 44 }) });
    if (account) accountView(body, context, path, account);
    else cleanup = accounts(body, ui);
  }
  const stop = page.listen(route);
  route();
  return () => { stop(); cleanup?.(); };
}

function accounts(root, ui) {
  const { h } = ui;
  return resourceList(root, ui, {
    glyph: "storage",
    art: "storageStack",
    sort: { Tags: ({ tags }) => Object.entries(tags ?? {}).map(([key, value]) => `${key}: ${value}`).join(", ") },
    title: "Storage accounts",
    plural: "accounts",
    collection: "storage accounts",
    link: ({ name }) => `#page?${new URLSearchParams({ provider: "storage", id: "accounts", account: name })}`,
    empty: "Create an account through Resource Manager to see it here.",
    consequence: "This also deletes their containers, blobs, queues, messages, tables and entities.",
    columns: {
      "Resource group": (account) => account.id.split("/")[4],
      Location: (account) => account.location,
      Kind: (account) => account.kind,
      Replication: (account) => account.sku.name.split("_").at(-1),
      Subscription: (account) => account.id.split("/")[2],
      Tags: ({ tags }) => Object.keys(tags ?? {}).length
        ? Object.entries(tags).map(([name, value]) => h("span", { class: "resource-tag" }, `${name}: ${value}`))
        : "—",
    },
    defaults: ["Resource group", "Location", "Replication", "Tags"],
    async list() {
      const records = await send("GET", path);
      return records.map(({ account, etag }) => ({ ...account, etag }));
    },
    assign({ name, etag, tags }, key, value) {
      const existing = Object.keys(tags ?? {}).find((item) => item.toLowerCase() === key.toLowerCase());
      return send("PUT", `${path}/${encodeURIComponent(name)}/tags`, { tags: { ...tags, [existing ?? key]: value } }, etag);
    },
    remove({ name, etag }) {
      return send("DELETE", `${path}/${encodeURIComponent(name)}`, {}, etag);
    },
  });
}
