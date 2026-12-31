import { send } from "../../pages/api.js";

export function messages(pane, { page, ui }, path, account, queue) {
  const { h, icon, tooltip, uniqueId } = ui;
  const scope = { accountVersion: page.params.get("accountVersion") };
  const route = `${path}/${encodeURIComponent(account)}/queues/${encodeURIComponent(queue)}/messages`;
  const back = h("button", { onclick: () => page.set({ queue: null, accountVersion: null }) }, icon("back"), "All queues");
  const refresh = h("button", { onclick: () => load() }, icon("refresh"), "Refresh");
  const add = h("button", { class: "primary", onclick: () => edit("Send") }, "Add message");
  const dequeue = h("button", { onclick: () => edit("Dequeue") }, "Dequeue message");
  const clear = h("button", { onclick: () => edit("Clear") }, icon("trash"), "Clear queue");
  const status = h("p", { role: "status" });
  const alert = h("p", { role: "alert" });
  const results = h("div", null);
  let current;
  pane.replaceChildren(back, h("h3", null, queue),
    h("p", null, "Peek at the first 32 visible messages without hiding them. Refresh to see the latest messages."),
    h("div", { class: "actions" }, add, dequeue, clear, refresh), status, alert, results);

  function edit(action) {
    const id = uniqueId("message");
    const first = current.messages[0];
    const hint = "Enter up to 64 KiB of text. The message is visible immediately and expires after seven days.";
    const size = h("p", { role: "status" }, "0 of 65,536 bytes");
    const input = h("textarea", { rows: 5, title: hint, oninput: () => {
      const bytes = new TextEncoder().encode(input.value).length;
      size.textContent = `${bytes.toLocaleString()} of 65,536 bytes`;
      submit.disabled = !bytes || bytes > 65536;
    } });
    const cancel = h("button", { onclick: () => dialog.close() }, "Cancel");
    const submit = h("button", { class: "primary", disabled: action === "Send", onclick: save }, action);
    const problem = h("p", { role: "alert" });
    const dialog = h("dialog", { "aria-labelledby": id, onclose: () => dialog.remove() },
      h("h3", { id }, action === "Clear" ? "Clear queue?" : `${action} message`),
      action === "Send" ? [
        h("p", null, hint), h("label", null, "Message text", input), tooltip(input, hint), size,
      ] : action === "Dequeue" ? [
        h("p", null, "Permanently remove the first visible message?"), h("blockquote", null, first.text),
      ] : h("p", null, "Permanently remove every message in this queue, including invisible messages?"),
      problem, h("div", { class: "actions" }, cancel, submit));
    async function save() {
      submit.disabled = cancel.disabled = input.disabled = true;
      dialog.oncancel = (event) => event.preventDefault();
      try {
        if (action === "Send") await send("PUT", route, { ...scope, text: input.value }, current.etag);
        else if (action === "Dequeue") await send("DELETE", `${route}/front`, { ...scope, id: first.id }, current.etag);
        else await send("DELETE", route, scope, current.etag);
        dialog.close();
        await load({ Send: "Message sent.", Dequeue: "Message removed.", Clear: "Queue cleared." }[action]);
        refresh.focus();
      } catch (error) {
        dialog.oncancel = null;
        submit.disabled = cancel.disabled = input.disabled = false;
        problem.textContent = `${error.message} Cancel and refresh to review the current queue.`;
        cancel.focus();
      }
    }
    pane.append(dialog);
    dialog.showModal();
  }

  async function load(message = "") {
    add.disabled = dequeue.disabled = clear.disabled = refresh.disabled = true;
    alert.textContent = "";
    status.textContent = "Loading messages…";
    results.replaceChildren(h("div", { class: "resource-loading" }));
    try {
      current = await send("GET", `${route}?${new URLSearchParams(scope)}`);
      const { messages, count } = current;
      add.disabled = false;
      dequeue.disabled = !messages.length;
      clear.disabled = !count;
      status.textContent = `${message} Showing ${messages.length} of ${count} messages, including invisible ones in the total.`;
      if (!messages.length) {
        results.replaceChildren(h("div", { class: "resource-empty" },
          h("div", { class: "resource-art" }, icon("mail", { size: 72 }), icon("resource", { size: 36 })),
          h("h4", null, "No visible messages"), h("p", null, "Select Add message to send one.")));
        return;
      }
      const header = ["Message", "Inserted", "Dequeue count", "Message ID"].map((label) => h("th", { scope: "col" }, label));
      const rows = messages.map((row) => h("tr", null,
        h("th", { scope: "row", class: "message-text" }, row.text || "(empty)"),
        h("td", null, ui.formatTime(row.inserted)), h("td", null, row.dequeues), h("td", null, row.id)));
      results.replaceChildren(h("div", { class: "scroll", role: "region", tabindex: "0", "aria-label": "Queue messages" },
        h("table", { "aria-label": "Queue messages" }, h("thead", null, h("tr", null, header)), h("tbody", null, rows))));
    } catch (error) {
      results.replaceChildren();
      status.textContent = message;
      alert.textContent = error.message;
    } finally {
      refresh.disabled = false;
    }
  }
  load();
}
