// The catalog's version choosers, drawn with the host's Fluent helpers so they look and behave like
// every other control in the portal. A chooser is a Fluent drop-down in a Fluent field. Its label is
// the control's accessible name, and its description opens in a tooltip when the pointer or the
// keyboard reaches the control and is read as the control's description.

/**
 * A list of rows in the host's table. The host's table draws the caption, headers and cells; this
 * adds what the catalog needs to find a row and a cell again: `row.data` becomes data attributes
 * on the row, `column.className` a class on each cell of that column, and `row.cellData[key]` data
 * attributes on that cell.
 */
export function dataTable(ui, { caption, columns, rows }) {
  const wrap = ui.table({ caption, columns, rows });
  wrap.classList.add("cat-table-wrap");
  wrap.querySelectorAll("tbody tr").forEach((tr, index) => {
    Object.assign(tr.dataset, rows[index].data ?? {});
    columns.forEach((column, position) => {
      const cell = tr.children[position];
      if (column.className) cell.classList.add(column.className);
      Object.assign(cell.dataset, rows[index].cellData?.[column.key] ?? {});
    });
  });
  return wrap;
}

/**
 * A drop-down with a label and a description. `options` is a list of `{ key, label }`, `value` is
 * the key chosen at first, and `onChange(key)` runs when a person picks another. Returns
 * `{ element, control, setOptions }`: the element to place in the page, the drop-down, and a way to
 * replace the choices (the keys and the one chosen).
 */
export function chooser(ui, { label, ariaLabel, description, options, value, className, data = {}, onChange }) {
  const { h, field } = ui;
  const control = h("fluent-dropdown", { class: className, ...(ariaLabel ? { "aria-label": ariaLabel } : {}), ...data });
  // The drop-down takes its choices from a listbox it holds.
  const listbox = h("fluent-listbox");
  control.append(listbox);
  const fill = (items, chosen) => {
    listbox.replaceChildren(...items.map((item) => h("fluent-option", { value: item.key, ...(item.key === chosen ? { selected: true } : {}) }, item.label)));
  };
  fill(options, value);
  control.addEventListener("change", () => onChange(control.value));
  // The drop-down's inner control is made after it connects and carries no `aria-expanded` until
  // it is first opened, which a screen reader needs from the start. State that it is closed.
  const markClosed = (tries = 0) => requestAnimationFrame(() => {
    if (control.control) {
      if (!control.control.hasAttribute("aria-expanded")) control.control.setAttribute("aria-expanded", "false");
      // The tooltip describes the drop-down; the control a screen reader reaches is the inner one.
      const tip = element.querySelector("fluent-tooltip");
      if (tip) control.control.setAttribute("aria-describedby", tip.id);
    } else if (!control.control && tries < 300) markClosed(tries + 1);
  });
  markClosed();
  const element = field({ label, description, control });
  return {
    control,
    element,
    setOptions(items, chosen) {
      fill(items, chosen);
      // Before the drop-down is in the page the chosen option's `selected` attribute carries the
      // choice; once it is in the page the drop-down takes the value itself.
      if (control.isConnected && chosen !== null) control.value = chosen;
    },
  };
}
