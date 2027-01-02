export function resourceList(root, ui, config) {
  const { h, icon, uniqueId, tooltip } = ui;
  let rows = [];
  let visible = [];
  let columns = new Set(config.defaults);
  let mounted = true;
  let sortKey;
  let ascending = true;
  const conditions = new Map();
  const notices = h("div", { class: "resource-notices", role: "region", "aria-label": "Notifications" });
  let timer;
  function notify(text, state = "done") {
    clearTimeout(timer);
    const close = command("Dismiss", "dismiss", "Dismiss notification.", () => notices.replaceChildren());
    const toast = h("div", { class: `resource-toast ${state}` }, icon(state === "failed" ? "warning" : "storage"),
      h("span", { role: "status" }, text), close);
    notices.replaceChildren(toast);
    if (state === "done") timer = setTimeout(() => {
      if (toast.matches(":focus-within, :hover")) return;
      if (matchMedia("(prefers-reduced-motion: reduce)").matches) toast.remove();
      else toast.classList.add("leaving");
    }, 5000);
    toast.addEventListener("animationend", (event) => {
      if (event.animationName === "resource-leave") toast.remove();
    });
  }
  const selected = new Set();
  const status = h("span", { role: "status" });
  const errors = h("div", { role: "alert" });
  const results = h("div", { class: "resource-results" });

  function command(label, glyph, title, onclick) {
    return h("button", { type: "button", title, onclick }, icon(glyph), label);
  }

  function check(label, checked, onchange) {
    const input = h("input", { type: "checkbox", "aria-label": label, checked, onchange });
    return h("span", { class: "resource-check" }, input, tooltip(input, label));
  }

  function field(input, label, hint) {
    input.setAttribute("aria-label", label);
    return h("label", { class: "resource-field" }, label, input, tooltip(input, hint));
  }

  function choices(items) {
    return [...new Set(items)].sort().map((item) => h("option", { value: `=${item}` }, item || "(empty)"));
  }

  function addFilter() {
    const keys = rows.flatMap(({ tags }) => Object.keys(tags ?? {}));
    const tag = h("select", { onchange: update }, h("option", { value: "" }, "Choose a tag"), choices(keys));
    const value = h("select", { disabled: true });
    function update() {
      const key = tag.value.slice(1);
      const values = rows.filter((row) => Object.hasOwn(row.tags ?? {}, key)).map((row) => row.tags[key]);
      value.replaceChildren(h("option", { value: "" }, "All values"), ...choices(values));
      value.disabled = !tag.value;
      apply.disabled = !tag.value;
    }
    const apply = panel("Add filter", [
      h("p", null, "Match all of the filters. Choosing a tag again replaces its filter."),
      field(tag, "Tag name", "Choose a tag to show resources with that tag."),
      field(value, "Tag value", "Choose an exact value, or match any value."),
    ], "Apply filter", () => {
      conditions.set(tag.value.slice(1), value.value ? value.value.slice(1) : null);
      applyFilters();
    });
    apply.disabled = true;
  }
  const refresh = command("Refresh", "refresh", "Reload the latest resources and clear selection.", () => load());
  const edit = command("Edit columns", "columns", "Choose which details appear in the list.", chooseColumns);
  const assign = command("Assign tags", "tag", "Add or replace a tag on each selected resource.", assignTags);
  const remove = command("Delete", "trash", "Review selected resources before deleting them.", confirmDelete);
  const unavailable = "Moving resources to another resource group or subscription is not available in Azure Double yet.";
  const move = command("Move", "move", unavailable);
  move.setAttribute("aria-disabled", "true");
  const add = command("Add filter", "tag", "Filter by tag name and value.", addFilter);
  const filters = h("div", { class: "resource-filters" });
  const bar = h("div", { class: "resource-commands" }, refresh, edit, config.assign && assign, remove, move, tooltip(move, unavailable));
  const list = h("div", { class: "resource-list" }, bar, filters, status, errors, results, notices);
  root.append(list);

  function applyFilters() {
    const active = [...conditions];
    visible = rows.filter(({ tags }) => active.every(([key, match]) =>
      Object.hasOwn(tags ?? {}, key) && (match === null || tags[key] === match)));
    selected.clear();
    add.disabled = !rows.some((row) => Object.keys(row.tags ?? {}).length);
    filters.replaceChildren(...active.map(([key, match]) => {
      const text = match === null ? `${key} exists` : `${key} == ${match || "(empty)"}`;
      return h("button", { "aria-label": `Remove filter: ${text}`, title: "Remove this filter.", onclick: () => {
        conditions.delete(key);
        applyFilters();
        add.focus();
      } }, icon("tag"), `Tag: ${text}`, icon("dismiss"));
    }), add);
    render();
  }

  function render() {
    const all = check(`Select all visible ${config.plural}`, false, (event) => {
      for (const row of visible) {
        if (event.target.checked) selected.add(row);
        else selected.delete(row);
      }
      sync();
    });
    const inputs = new Map();
    function sync() {
      const count = selected.size;
      all.firstChild.checked = count > 0 && count === visible.length;
      all.firstChild.indeterminate = count > 0 && count < visible.length;
      remove.disabled = assign.disabled = count === 0;
      status.replaceChildren(`${visible.length} of ${rows.length} shown · `,
        h("strong", { class: "resource-count" }, `${count} selected`));
      for (const [row, input] of inputs) input.checked = selected.has(row);
    }
    if (!visible.length) {
      results.replaceChildren(h("div", { class: "resource-empty" },
        h("div", { class: "resource-art" }, icon(config.art, { size: 90 }), icon("search", { size: 36 })),
        h("h2", null, rows.length ? "No matching resources" : `No ${config.collection}`),
        h("p", null, rows.length ? "Clear the tag filter or choose another value." : config.empty)));
    } else {
      const headings = [...columns];
      const text = (row) => sortKey === "Name" ? row.name : config.sort?.[sortKey]?.(row) ?? config.columns[sortKey](row);
      if (sortKey) visible.sort((left, right) => String(text(left)).localeCompare(String(text(right))) * (ascending ? 1 : -1));
      const sortable = (key) => {
        const current = key === sortKey;
        const button = h("button", { title: `Sort by ${key}`, onclick: () => {
          ascending = !current || !ascending;
          sortKey = key;
          render();
          results.querySelector("[aria-sort] button").focus();
        } }, key, h("span", { "aria-hidden": "true" }, current ? ascending ? "↑" : "↓" : "↕"));
        return h("th", { scope: "col", "aria-sort": current ? ascending ? "ascending" : "descending" : null }, button);
      };
      const body = visible.map((row) => {
        const selector = check(`Select ${row.name}`, selected.has(row), (event) => {
          if (event.target.checked) selected.add(row);
          else selected.delete(row);
          sync();
        });
        inputs.set(row, selector.firstChild);
        return h("tr", null, h("td", null, selector),
          h("th", { scope: "row" }, icon(config.glyph), h("a", { href: config.link(row) }, row.name)),
          headings.map((key) => h("td", null, config.columns[key](row))));
      });
      results.replaceChildren(h("div", { class: "scroll", role: "region", tabindex: "0", "aria-label": config.title },
        h("table", { "aria-label": config.title },
          h("thead", null, h("tr", null, h("th", { scope: "col" }, all), ["Name", ...headings].map(sortable))),
          h("tbody", null, body))));
    }
    sync();
  }

  function panel(title, content, action, accept) {
    const id = uniqueId("resource-title");
    const cancel = h("button", { onclick: () => dialog.close() }, "Cancel");
    const submit = h("button", { class: "primary", onclick: () => {
      dialog.close();
      accept();
    } }, action);
    const dialog = h("dialog", { "aria-labelledby": id, onclose: () => dialog.remove() },
      h("h2", { id, tabindex: "-1", autofocus: true }, title), content, h("div", { class: "actions" }, cancel, submit));
    list.append(dialog);
    dialog.showModal();
    return submit;
  }

  function chooseColumns() {
    const draft = new Set(columns);
    const fields = Object.keys(config.columns).map((name) => {
      const field = check(name, draft.has(name), (event) => {
        if (event.target.checked) draft.add(name);
        else draft.delete(name);
      });
      return h("label", { class: "check" }, field, name);
    });
    panel("Edit columns", [h("p", null, "Name always appears. Choose the other details to show."), fields], "Apply", () => {
      columns = new Set(Object.keys(config.columns).filter((key) => draft.has(key)));
      if (sortKey !== "Name" && !columns.has(sortKey)) sortKey = null;
      render();
      notify("Columns saved.");
    });
  }

  function assignTags() {
    const name = h("input", { oninput: () => { submit.disabled = !name.value.trim(); } });
    const value = h("input");
    const submit = panel("Assign tags", [
      h("p", null, `Add a tag to ${selected.size} selected resources. A matching name replaces its value. Other tags stay unchanged.`),
      field(name, "Tag name", "Enter the name of the tag to add or replace."),
      field(value, "Tag value", "Enter a value, or leave it empty."),
    ], "Save", () => load([...selected], (row) => config.assign(row, name.value.trim(), value.value)));
    submit.disabled = true;
  }

  function confirmDelete() {
    const batch = [...selected];
    const confirmation = h("input", { autocomplete: "off", oninput: () => { submit.disabled = confirmation.value !== "DELETE"; } });
    const submit = panel(`Delete ${batch.length} selected?`, [
      h("p", null, "This action cannot be undone. ", config.consequence),
      h("ul", null, batch.map((row) => h("li", null, row.name))),
      batch.length > 1 && [h("p", null, "Type DELETE to confirm."), field(confirmation, "Confirm deletion", "Enter DELETE in uppercase.")],
    ], "Delete", () => load(batch, config.remove));
    submit.disabled = batch.length > 1;
  }

  async function load(batch = [], action) {
    const deleting = action === config.remove;
    const failures = [];
    refresh.disabled = edit.disabled = assign.disabled = remove.disabled = true;
    filters.inert = true;
    errors.replaceChildren();
    results.replaceChildren(h("div", { class: "resource-loading", "aria-hidden": "true" }));
    status.textContent = "Loading resources…";
    if (action) {
      notify(deleting ? "Deleting selected resources…" : "Saving tags…", "pending");
      for (const row of batch) {
        if (!mounted) return;
        try {
          await action(row);
        } catch (error) {
          failures.push(`${row.name}: ${error.message}`);
        }
      }
      if (!mounted) return;
      notify(`${batch.length - failures.length} ${deleting ? "deleted" : "saved"} · ${failures.length} failed`,
        failures.length ? "failed" : "done");
    }
    try {
      rows = await config.list();
      if (!mounted) return;
      applyFilters();
      edit.disabled = filters.inert = false;
    } catch (error) {
      results.replaceChildren();
      status.textContent = "";
      failures.push(`${error.message} Select Refresh to try again.`);
    } finally {
      refresh.disabled = false;
      errors.replaceChildren(...failures.map((message) => h("p", null, message)));
      if (action && mounted) refresh.focus();
    }
  }

  load();
  return () => { mounted = false; clearTimeout(timer); };
}
