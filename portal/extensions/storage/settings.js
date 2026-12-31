import { send } from "../../pages/api.js";

const choices = {
  Standard_LRS: "Locally redundant storage (LRS)",
  Standard_GRS: "Geo-redundant storage (GRS)",
};

export function redundancy(pane, ui, path, record, reload) {
  const { h, tooltip } = ui;
  const { name, sku } = record.account;
  pane.replaceChildren(h("h3", null, "Redundancy"),
    h("p", null, "Choose the replication setting reported by the local account. Azure Double does not copy data to another region."));
  if (!Object.hasOwn(choices, sku.name)) {
    pane.append(h("p", null, `Azure Double cannot change ${sku.name}. Only changes between LRS and GRS are available.`));
    return;
  }
  const hint = "Select local or geo-redundant storage and save to change this account.";
  const alert = h("p", { role: "alert" });
  const status = h("p", { role: "status" });
  const select = h("select", { title: hint, "aria-label": "Replication", onchange: () => {
    save.disabled = select.value === record.account.sku.name;
    status.textContent = "";
  } }, Object.entries(choices).map(([value, label]) => h("option", { value, selected: sku.name === value }, label)));
  const refresh = h("button", { onclick: reload, title: "Discard edits and read the latest settings." }, "Reload");
  const save = h("button", { class: "primary", disabled: true, onclick: async () => {
    select.disabled = save.disabled = refresh.disabled = true;
    alert.textContent = "";
    status.textContent = "Saving replication…";
    try {
      record = await send("PUT", `${path}/${encodeURIComponent(name)}/replication`, { sku: select.value }, record.etag);
      status.textContent = "Replication saved.";
    } catch (error) {
      status.textContent = "";
      alert.textContent = `${error.message} Reload to review the current settings.`;
      save.disabled = false;
    } finally {
      select.disabled = refresh.disabled = false;
      select.focus();
    }
  } }, "Save replication");
  pane.append(h("label", null, "Replication ", select), tooltip(select, hint),
    h("div", { class: "actions" }, save, refresh), status, alert);
}

export function endpoints(pane, ui, account) {
  const { h } = ui;
  const entries = Object.entries(account.properties.primaryEndpoints ?? {});
  pane.replaceChildren(h("h3", null, "Endpoints"),
    h("p", null, "Use these addresses with local clients. Only primary endpoints published by the account appear here."),
    entries.length ? h("dl", null, entries.map(([service, address]) =>
      [h("dt", null, service), h("dd", null, address)])) : h("p", null, "This account publishes no primary endpoints."));
}
