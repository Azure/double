import { send } from "../../pages/api.js";

export function blobs(pane, { page, ui }, path, account, container) {
  const { h, icon, tooltip, uniqueId } = ui;
  const scope = { accountVersion: page.params.get("accountVersion"), containerVersion: page.params.get("containerVersion") };
  const route = `${path}/${encodeURIComponent(account)}/containers/${encodeURIComponent(container)}/blob`;
  const back = h("button", { onclick: () => page.set({ container: null, containerVersion: null, accountVersion: null }) },
    icon("back"), "All containers");
  const upload = h("button", { class: "primary", onclick: () => edit() }, "Upload");
  const refresh = h("button", { onclick: () => load() }, icon("refresh"), "Refresh");
  const status = h("p", { role: "status" });
  const alert = h("p", { role: "alert" });
  const results = h("div", null);
  pane.replaceChildren(back, h("h3", null, container),
    h("p", null, "Upload a new block blob or download a copy. Slashes in a name group files into virtual folders."),
    h("div", { class: "actions" }, upload, refresh), status, alert, results);

  async function download(blob, button) {
    button.disabled = true;
    alert.textContent = "";
    status.textContent = `Downloading ${blob}…`;
    try {
      const { content } = await send("GET", `${route}?${new URLSearchParams({ ...scope, blob })}`);
      const bytes = Uint8Array.from(atob(content), (c) => c.charCodeAt(0));
      const href = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
      const link = h("a", { href, download: blob.split("/").at(-1) || "blob" });
      link.click();
      setTimeout(() => URL.revokeObjectURL(href), 1000);
      status.textContent = `Download started for ${blob}.`;
    } catch (error) {
      status.textContent = "";
      alert.textContent = error.message;
    } finally {
      button.disabled = false;
    }
  }

  function edit(row) {
    const id = uniqueId("blob");
    const fileHint = "Select a file from this device. The upload never replaces an existing blob.";
    const nameHint = "Enter the full name, including any virtual folders.";
    const file = h("input", { type: "file", title: fileHint, onchange: () => {
      name.value = file.files[0]?.name ?? "";
      validate();
    } });
    const name = h("input", { title: nameHint, oninput: validate });
    const cancel = h("button", { onclick: () => dialog.close() }, "Cancel");
    const submit = h("button", { class: "primary", disabled: !row, onclick: save }, row ? "Delete" : "Upload");
    const problem = h("p", { role: "alert" });
    const dialog = h("dialog", { "aria-labelledby": id, onclose: () => dialog.remove() },
      h("h3", { id }, row ? `Delete ${row.blob}?` : "Upload blob"),
      row ? h("p", null, "Deleting this blob cannot be undone.") : [
        h("p", null, fileHint), h("label", null, "File", file), tooltip(file, fileHint),
        h("label", null, "Blob name", name), tooltip(name, nameHint),
      ], problem, h("div", { class: "actions" }, cancel, submit));
    function validate() {
      submit.disabled = !file.files.length || !name.value;
    }
    async function save() {
      const blob = row?.blob ?? name.value;
      submit.disabled = cancel.disabled = file.disabled = name.disabled = true;
      problem.textContent = "";
      dialog.oncancel = (event) => event.preventDefault();
      try {
        if (row) await send("DELETE", route, { ...scope, blob }, row.etag);
        else {
          const content = await encode(file.files[0]);
          await send("PUT", route, { ...scope, blob, content });
        }
        dialog.close();
        await load(`${blob} ${row ? "deleted" : "uploaded"}.`);
        upload.focus();
      } catch (error) {
        dialog.oncancel = null;
        submit.disabled = cancel.disabled = file.disabled = name.disabled = false;
        problem.textContent = error.message;
        cancel.focus();
      }
    }
    pane.append(dialog);
    dialog.showModal();
  }

  async function load(message = "") {
    upload.disabled = refresh.disabled = true;
    results.replaceChildren(h("div", { class: "resource-loading" }));
    status.textContent = "Loading blobs…";
    alert.textContent = "";
    try {
      const rows = await send("GET", `${route}s?${new URLSearchParams(scope)}`);
      upload.disabled = false;
      if (!rows.length) {
        results.replaceChildren(h("div", { class: "resource-empty" },
          h("div", { class: "resource-art" }, icon("storage", { size: 72 }), icon("resource", { size: 36 })),
          h("h4", null, "No blobs"), h("p", null, "Select Upload to add a file to this container.")));
        return;
      }
      const header = ["Name", "Size (bytes)", "Last modified", "Actions"].map((label) => h("th", { scope: "col" }, label));
      const body = rows.map((row) => h("tr", null,
        h("th", { scope: "row" }, icon("resource"), row.blob),
        h("td", null, row.size.toLocaleString()), h("td", null, ui.formatTime(row.modified)),
        h("td", null, h("button", { "aria-label": `Download ${row.blob}`,
          onclick: (event) => download(row.blob, event.currentTarget) }, "Download"),
        ui.iconButton("trash", `Delete ${row.blob}`, () => edit(row)))));
      results.replaceChildren(h("div", { class: "scroll", role: "region", tabindex: "0", "aria-label": "Blobs" },
        h("table", { "aria-label": "Blobs" }, h("thead", null, h("tr", null, header)), h("tbody", null, body))));
    } catch (error) {
      results.replaceChildren();
      alert.textContent = error.message;
    } finally {
      status.textContent = message;
      refresh.disabled = false;
    }
  }
  load();
}

function encode(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result.slice(reader.result.indexOf(",") + 1));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}
