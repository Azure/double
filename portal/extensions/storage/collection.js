import { send } from "../../pages/api.js";

export function collection(pane, ui, path, record, config) {
  const { h, icon, tooltip, uniqueId } = ui;
  const { title, noun, field, description, hint, valid, columns, consequence } = config;
  const accountVersion = record.etag.slice(1, -1);
  const route = `${path}/${encodeURIComponent(record.account.name)}/${config.segment}`;
  const feedback = h("p", { role: "status" });
  const alert = h("p", { role: "alert" });
  const results = h("div", null);
  const add = h("button", { class: "primary", onclick: () => edit() }, `New ${noun}`);
  const refresh = h("button", { onclick: () => load() }, icon("refresh"), "Refresh");
  const controls = h("div", { class: "actions" }, add, refresh);
  pane.replaceChildren(h("h3", null, title), h("p", null, description), controls, alert, feedback, results);

  function edit(row) {
    const id = uniqueId("edit");
    const name = row?.[field];
    const input = h("input", { "aria-label": `${config.label} name`, autocomplete: "off", title: hint,
      oninput: () => { submit.disabled = !valid.test(input.value); } });
    const cancel = h("button", { onclick: () => dialog.close() }, "Cancel");
    const submit = h("button", { class: "primary", disabled: !row, onclick: submitChange }, row ? "Delete" : "Create");
    const problem = h("p", { role: "alert" });
    const dialog = h("dialog", { "aria-labelledby": id, onclose: () => dialog.remove() },
      h("h3", { id }, row ? `Delete ${name}?` : `New ${noun}`),
      row ? h("p", null, consequence) : [
        h("p", null, hint), h("label", null, `${config.label} name`, input), tooltip(input, hint),
      ], problem, h("div", { class: "actions" }, cancel, submit));
    async function submitChange() {
      const target = name ?? input.value;
      problem.textContent = "";
      submit.disabled = cancel.disabled = input.disabled = true;
      dialog.oncancel = (event) => event.preventDefault();
      try {
        await send(row ? "DELETE" : "PUT", `${route}/${encodeURIComponent(target)}`, { accountVersion }, row?.etag);
        dialog.close();
        await load(`${target} ${row ? "deleted" : "created"}.`);
        add.focus();
      } catch (error) {
        dialog.oncancel = null;
        submit.disabled = cancel.disabled = input.disabled = false;
        problem.textContent = error.message;
        cancel.focus();
      }
    }
    pane.append(dialog);
    dialog.showModal();
  }

  async function load(message = "") {
    feedback.textContent = `Loading ${title.toLowerCase()}…`;
    alert.textContent = "";
    results.replaceChildren(h("div", { class: "resource-loading" }));
    add.disabled = refresh.disabled = true;
    try {
      const rows = await send("GET", `${route}?${new URLSearchParams({ accountVersion })}`);
      add.disabled = false;
      feedback.textContent = message;
      if (!rows.length) {
        results.replaceChildren(h("div", { class: "resource-empty" },
          h("div", { class: "resource-art" }, icon(config.glyph, { size: 72 }), icon("resource", { size: 36 })),
          h("h4", null, `No ${title.toLowerCase()}`), h("p", null, `Select New ${noun} to create one.`)));
        return;
      }
      const header = ["Name", ...Object.keys(columns), "Actions"].map((label) => h("th", { scope: "col" }, label));
      const body = rows.map((row) => h("tr", null,
        h("th", { scope: "row" }, icon(config.glyph),
          config.link ? h("a", { href: config.link(row) }, row[field]) : row[field]),
        Object.values(columns).map((value) => h("td", null, value(row))),
        h("td", null, ui.iconButton("trash", `Delete ${row[field]}`, () => edit(row)))));
      results.replaceChildren(h("div", { class: "scroll", role: "region", tabindex: "0", "aria-label": title },
        h("table", { "aria-label": title }, h("thead", null, h("tr", null, header)), h("tbody", null, body))));
    } catch (error) {
      feedback.textContent = message;
      results.replaceChildren();
      alert.textContent = error.message;
    } finally {
      refresh.disabled = false;
    }
  }
  load();
}
