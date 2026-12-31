import { send } from "../../pages/api.js";

export function entities(pane, { page, ui }, path, account, table) {
  const { h, icon, tooltip, uniqueId } = ui;
  const scope = { accountVersion: page.params.get("accountVersion"), tableVersion: page.params.get("tableVersion") };
  const route = `${path}/${encodeURIComponent(account)}/tables/${encodeURIComponent(table)}/entity`;
  const back = h("button", { onclick: () => page.set({ table: null, tableVersion: null, accountVersion: null }) },
    icon("back"), "All tables");
  const status = h("p", { role: "status" });
  const alert = h("p", { role: "alert" });
  const results = h("div", null);
  const hint = "Enter up to 1,024 characters. Do not use slash, backslash, #, ? or control characters.";
  const key = (label) => h("input", { "aria-label": label, title: hint, autocomplete: "off", oninput: reset });
  const partition = key("Partition key");
  const row = key("Row key");
  const find = h("button", { class: "primary", onclick: search }, "Find entity");
  const add = h("button", { onclick: () => edit() }, "Add entity");
  const keys = () => ({ ...scope, partition: partition.value, row: row.value });
  pane.replaceChildren(back, h("h3", null, table),
    h("p", null, "Enter both keys to find an entity or add one. Azure Double does not list all entities in a table."),
    h("div", { class: "entity-keys" },
      h("div", null, h("label", null, "Partition key", partition), tooltip(partition, hint)),
      h("div", null, h("label", null, "Row key", row), tooltip(row, hint))),
    h("div", { class: "actions" }, find, add), status, alert, results);

  function reset() {
    results.replaceChildren();
    status.textContent = alert.textContent = "";
  }

  async function search() {
    reset();
    partition.disabled = row.disabled = find.disabled = add.disabled = true;
    status.textContent = "Finding entity…";
    try {
      show(await send("GET", `${route}?${new URLSearchParams(keys())}`));
    } catch (error) {
      alert.textContent = error.message;
      status.textContent = "";
    } finally {
      partition.disabled = row.disabled = find.disabled = add.disabled = false;
      find.focus();
    }
  }

  function show(record) {
    alert.textContent = "";
    status.textContent = "Entity found.";
    const header = ["Property", "Type", "Value"].map((label) => h("th", { scope: "col" }, label));
    const rows = Object.entries(record.entity).map(([name, value]) => h("tr", null,
      h("th", { scope: "row" }, name), h("td", null, typeof value === "boolean" ? "Boolean" : "String"),
      h("td", { class: "message-text" }, String(value))));
    results.replaceChildren(h("div", { class: "scroll", role: "region", tabindex: "0", "aria-label": "Entity" },
      h("table", { "aria-label": "Entity" }, h("thead", null, h("tr", null, header)), h("tbody", null, rows))),
    h("button", { onclick: () => edit(record) }, icon("trash"), "Delete entity"));
  }

  function edit(record) {
    const target = keys();
    const id = uniqueId("entity");
    const draft = [];
    const fields = h("div", null);
    const problem = h("p", { role: "alert" });
    const append = h("button", { onclick: () => {
      draft.push({ name: "", type: "String", value: "" });
      draw();
      fields.lastChild.querySelector("input").focus();
    } }, "Add property");
    const cancel = h("button", { onclick: () => dialog.close() }, "Cancel");
    const submit = h("button", { class: "primary", onclick: save }, record ? "Delete" : "Insert");
    const dialog = h("dialog", { class: "entity-editor", "aria-labelledby": id, onclose: () => dialog.remove() },
      h("h3", { id }, record ? "Delete entity?" : "Add entity"),
      h("p", null, `Partition key: “${target.partition}” · Row key: “${target.row}”`),
      record ? h("p", null, "This permanently deletes the entity and all its properties.") : [
        h("p", null, "Add string or Boolean properties. Inserting never replaces an existing entity."),
        fields, append,
      ], problem, h("div", { class: "actions" }, cancel, submit));

    function draw() {
      fields.replaceChildren(...draft.map((entry, index) => {
        const field = (label, hint, options) => {
          const name = label.toLowerCase();
          const props = { "aria-label": `Property ${name} ${index + 1}`, title: hint, oninput: (event) => {
            entry[name] = event.target.value;
            if (name === "type") {
              entry.value = entry.type === "Boolean" ? "false" : "";
              draw();
              fields.children[index].querySelector("select").focus();
            }
          } };
          const input = options
            ? h("select", props, options.map((v) => h("option", { selected: v === entry[name] }, v)))
            : h("input", { ...props, value: entry[name] });
          return h("div", null, h("label", null, label, input), tooltip(input, hint));
        };
        return h("div", { class: "entity-property" },
          field("Name", "Use a unique property name, not a key or a system field."),
          field("Type", "Choose String for text or Boolean for true or false.", ["String", "Boolean"]),
          field("Value", "Enter the property value.", entry.type === "Boolean" ? ["false", "true"] : null),
          ui.iconButton("trash", `Remove property ${index + 1}`, () => {
            draft.splice(index, 1);
            draw();
            append.focus();
          }));
      }));
    }

    async function save() {
      if (draft.some(({ name }) => !name.trim()) || new Set(draft.map(({ name }) => name)).size !== draft.length) {
        problem.textContent = "Give each property a different, nonempty name.";
        return;
      }
      dialog.oncancel = (event) => event.preventDefault();
      fields.inert = submit.disabled = cancel.disabled = append.disabled = true;
      try {
        if (record) {
          await send("DELETE", route, target, record.etag);
          reset();
          status.textContent = "Entity deleted.";
        } else {
          const properties = Object.fromEntries(draft.map(({ name, type, value }) =>
            [name, type === "Boolean" ? value === "true" : value]));
          show(await send("PUT", route, { ...target, properties }));
          status.textContent = "Entity inserted.";
        }
        dialog.close();
        find.focus();
      } catch (error) {
        dialog.oncancel = null;
        fields.inert = submit.disabled = cancel.disabled = append.disabled = false;
        problem.textContent = error.message;
        cancel.focus();
      }
    }
    pane.append(dialog);
    dialog.showModal();
  }
}
