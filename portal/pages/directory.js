// The Directory page: the tenants the directory service holds, and their users, groups,
// applications, service principals, app role assignments, permission grants, and settings, in the
// Microsoft Graph form a tenant document holds them. Every action runs a declared tenant operation,
// and each editor shows the command and the resource file that make the same change.

import { bare, busy, call, commandLine, empty, field, h, holdsInexact, quote, start, table } from "./api.js";
import { COLLECTIONS } from "./directory-forms.js";

const IMPORT = "azure-double tenant import";
const LIST = "azure-double tenant list";
const SHOW = "azure-double tenant show";
const DELETE = "azure-double tenant delete";
const ITEMS = "azure-double tenant resource list";
const SET = "azure-double tenant resource set";
const REMOVE = "azure-double tenant resource delete";
// The collections every editor may need to name or pick a directory object from.
const LOOKUPS = ["users", "groups", "servicePrincipals"];
const COUNTS = [["users", "Users"], ["groups", "Groups"], ["applications", "Applications"], ["servicePrincipals", "Service principals"],
  ["appRoleAssignments", "App role assignments"], ["oauth2PermissionGrants", "Permission grants"], ["subscriptions", "Subscriptions"],
  ["roleAssignments", "Role assignments"]];

// Marks `region` busy while `work` runs, so a screen reader, and a test, knows it's still loading.
async function loading(region, work) {
  region.setAttribute("aria-busy", "true");
  try {
    return await work();
  } finally {
    region.setAttribute("aria-busy", "false");
  }
}

void start([IMPORT, LIST, SHOW, DELETE, ITEMS, SET, REMOVE], "No directory service installed",
  "This instance doesn't declare the tenant operations.", async (find, status) => {
    const state = { tenants: [], tenant: "", kind: COLLECTIONS[0], items: [], lookup: { users: [], groups: [], servicePrincipals: [] } };
    const titleOf = (kind, item) => kind.title?.(item, state.lookup) ?? (item.displayName || item.id);
    // A resource's address: this page, with the tenant, the collection, and the id that open its editor.
    const address = (kind, item) => `?${new URLSearchParams({ tenant: state.tenant, collection: kind.name, id: item.id })}`;
    const asked = new URLSearchParams(location.search);
    // A resource that holds a number outside the safe integer range is listed without that number,
    // so the page names it, offers no editor, which would save it without the number, and gives the
    // command that reads it exactly.
    const reading = (kind, item) =>
      `azure-double tenant resource show --tenant ${quote(state.tenant)} --collection ${kind.name} --id ${quote(item.id)} --output json`;
    const withheld = (kind, item) => [`${item.displayName || item.id} can't be opened here: it holds a number outside the portal's safe `
      + "integer range, which the portal would round. It's unchanged. To read it, run ", h("code", {}, reading(kind, item)), "."];

    // What the last change did, with Undo when it can be undone.
    const said = h("div", { role: "status", className: "notice", "aria-live": "polite" });
    const notice = h("div", { id: "directory-notice", className: "notice-bar" }, said);
    function offerUndo(work) {
      notice.querySelector("button")?.remove();
      if (!work) return;
      const undo = h("button", { type: "button" }, "Undo");
      undo.addEventListener("click", () => void busy(said, async () => {
        const message = await work();
        undo.remove();
        (collectionHeading.isConnected ? collectionHeading : importHeading).focus();
        return message;
      }));
      notice.append(undo);
      undo.focus();
    }
    const guard = (region, work) => loading(region, async () => {
      try {
        await work();
      } catch (error) {
        said.replaceChildren(error.message);
        said.dataset.outcome = "error";
      }
    });

    // The tenant: which one, and how many of each resource it holds.
    const tenantSelect = h("select", {});
    const tenantName = h("h2", {});
    const tenantId = h("p", { className: "hint" });
    const facts = h("dl", { className: "facts" });
    const deleteTenant = h("button", { type: "button" }, "Delete tenant");
    const tenantRegion = h("section", { className: "panel", "aria-label": "Tenant" }, tenantName, tenantId, facts,
      h("div", { className: "actions" }, deleteTenant));

    // The chosen collection's resources.
    const collectionSelect = h("select", {}, COLLECTIONS.map((kind) => h("option", { value: kind.name }, kind.label)));
    const collectionHeading = h("h2", { id: "collection-heading", tabIndex: -1 });
    const collectionActions = h("div", { className: "actions" });
    const listed = h("div", {});
    const collection = h("section", { "aria-labelledby": "collection-heading" }, collectionHeading, collectionActions, listed);
    const editorHolder = h("div", {});
    const body = h("div", {});
    const pickers = [field("Tenant", tenantSelect), tenantRegion, field("Collection", collectionSelect), collection, editorHolder];

    async function loadTenants(prefer) {
      state.tenants = await call(find(LIST), {});
      const ids = state.tenants.map((tenant) => tenant.tenant);
      state.tenant = [prefer, state.tenant, ids[0]].find((id) => id && ids.includes(id)) ?? "";
      const summary = state.tenants.find((tenant) => tenant.tenant === state.tenant);
      if (!summary) {
        editorHolder.replaceChildren();
        body.replaceChildren(empty("No tenants yet", "Import a tenant document below to start."));
        return;
      }
      tenantSelect.replaceChildren(...state.tenants.map((tenant) =>
        h("option", { value: tenant.tenant }, `${tenant.displayName || tenant.tenant} (${tenant.tenant})`)));
      tenantSelect.value = state.tenant;
      tenantName.textContent = summary.displayName || summary.tenant;
      tenantId.textContent = `Tenant ID ${summary.tenant}`;
      facts.replaceChildren(...COUNTS.flatMap(([key, label]) => [h("dt", {}, label), h("dd", {}, String(summary[key] ?? 0))]));
      if (!tenantSelect.isConnected) body.replaceChildren(...pickers);
    }

    async function loadCollection() {
      if (!state.tenant) return;
      const kind = state.kind;
      const names = [...new Set([kind.name, ...LOOKUPS])];
      const lists = await Promise.all(names.map((name) =>
        call(find(ITEMS), { tenant: state.tenant, collection: name }, undefined, { omitInexact: true })));
      const by = Object.fromEntries(names.map((name, index) => [name, lists[index]]));
      state.lookup = { users: by.users, groups: by.groups, servicePrincipals: by.servicePrincipals };
      state.items = by[kind.name];
      collectionHeading.textContent = kind.label;
      const create = h("button", { type: "button" }, `New ${kind.thing}`);
      create.addEventListener("click", () => openEditor(undefined, create));
      collectionActions.replaceChildren(...(kind.fixed ? [] : [create]));
      if (state.items.length === 0) {
        listed.replaceChildren(empty(`No ${kind.label.toLowerCase()}`, `Choose New ${kind.thing} to add one.`));
        return;
      }
      const shown = table(kind.label, [...kind.columns, "Actions"], state.items.map((item) => {
        if (holdsInexact(item)) return [item.displayName || item.id, h("td", { colSpan: kind.columns.length }, withheld(kind, item))];
        const edit = h("button", { type: "button", "aria-label": `Edit ${titleOf(kind, item)}` }, "Edit");
        edit.addEventListener("click", () => openEditor(item, edit));
        const cells = kind.row(item, state.lookup);
        if (kind.linked !== undefined && cells[kind.linked]) cells[kind.linked] = h("a", { href: address(kind, item) }, cells[kind.linked]);
        return [...cells, h("td", {}, edit)];
      }), { hiddenCaption: true });
      listed.replaceChildren(shown);
    }
    const reload = async () => {
      await loadTenants();
      await loadCollection();
    };

    // An editor for one resource, or for a new one when `item` is undefined. It starts from the
    // resource's import form and saves at the version it opened, so a change made elsewhere since
    // is refused rather than overwritten.
    function openEditor(item, opener) {
      const kind = state.kind;
      const tenant = state.tenant;
      let current = item;
      let base = structuredClone(item?.document ?? kind.create());
      const working = structuredClone(base);
      const form = kind.form(working, !item, state.lookup);
      // The property that names a new resource: its id, a subscription's subscriptionId, or a role assignment's name.
      const key = kind.key ?? "id";
      // Each read starts again from the resource as it was, so reading never changes it.
      const read = () => {
        for (const key of Object.keys(working)) delete working[key];
        Object.assign(working, structuredClone(base));
        const resource = structuredClone(form.read());
        if (!current) resource[key] = idInput.value.trim();
        return resource;
      };
      const idInput = h("input", { type: "text", autocomplete: "off", spellcheck: "false", value: base[key] ?? "", readOnly: Boolean(item) });
      const heading = h("h2", { id: "editor-heading", tabIndex: -1 }, item ? `Edit ${titleOf(kind, item)}` : `New ${kind.thing}`);
      const line = h("code", { className: "command", "data-command-line": true });
      const preview = h("pre", {});
      const result = h("div", { role: "status", className: "result notice", "aria-live": "polite" });
      const save = h("button", { type: "submit", className: "primary" }, "Save");
      const remove = h("button", { type: "button" }, "Delete");
      const close = h("button", { type: "button" }, "Close");
      const element = h("form", { noValidate: true },
        field(kind.keyLabel ?? "Id", idInput, item ? undefined : "A new GUID. Change it only to match an id your tests expect."),
        form.fields.map((entry) => (Array.isArray(entry) ? field(...entry) : entry)),
        h("p", { className: "label" }, "Command"), line,
        h("details", {}, h("summary", {}, `Resource file (${kind.file})`), preview),
        h("div", { className: "actions" }, save, current && !kind.fixed ? remove : null, close), result);
      const editor = h("section", { id: "editor", className: "panel editing", "aria-labelledby": "editor-heading" }, heading, element);
      const shown = () => {
        const id = current?.id ?? idInput.value.trim();
        line.textContent = commandLine(find(SET), { tenant, collection: kind.name, id, resource: {} }, bare(current?.etag), { resource: kind.file });
        try {
          preview.textContent = JSON.stringify(read(), null, 2);
        } catch (error) {
          preview.textContent = error.message;
        }
      };
      element.addEventListener("input", shown);
      element.addEventListener("change", shown);
      const closeEditor = (focus = opener) => {
        editor.remove();
        (focus?.isConnected ? focus : collectionHeading).focus();
      };
      close.addEventListener("click", () => closeEditor());
      editor.addEventListener("keydown", (event) => {
        if (event.key === "Escape") closeEditor();
      });

      element.addEventListener("submit", (event) => {
        event.preventDefault();
        void busy(result, async () => {
          const resource = read();
          const saved = await call(find(SET), { tenant, collection: kind.name, id: current?.id ?? resource[key], resource }, current?.etag);
          if (!current) {
            heading.textContent = `Edit ${titleOf(kind, saved)}`;
            idInput.readOnly = true;
            if (!kind.fixed) save.after(remove);
          }
          current = saved;
          base = structuredClone(saved.document);
          form.saved?.(saved);
          shown();
          await reload();
          return `Saved ${titleOf(kind, saved)}.`;
        });
      });

      remove.addEventListener("click", () => void busy(result, async () => {
        const gone = current;
        const name = titleOf(kind, gone);
        await call(find(REMOVE), { tenant, collection: kind.name, id: gone.id }, gone.etag);
        await reload();
        said.replaceChildren(`Deleted ${name}.`);
        said.dataset.outcome = "ok";
        closeEditor(null);
        // Undo puts the resource back as it was, as a new resource, without a version.
        offerUndo(async () => {
          await call(find(SET), { tenant, collection: kind.name, id: gone.id, resource: gone.document });
          await reload();
          return `Restored ${name}.`;
        });
        return `Deleted ${name}.`;
      }));

      editorHolder.replaceChildren(editor);
      form.mounted?.();
      shown();
      heading.focus();
    }

    tenantSelect.addEventListener("change", () => void guard(collection, async () => {
      state.tenant = tenantSelect.value;
      editorHolder.replaceChildren();
      await reload();
    }));
    collectionSelect.addEventListener("change", () => void guard(collection, async () => {
      state.kind = COLLECTIONS.find((kind) => kind.name === collectionSelect.value);
      editorHolder.replaceChildren();
      await loadCollection();
    }));
    deleteTenant.addEventListener("click", () => void busy(said, async () => {
      offerUndo(null);
      // Undo needs the whole tenant document, so a tenant that holds a number outside the safe
      // integer range stays as it is rather than going with no way back.
      const tenant = await call(find(SHOW), { tenant: state.tenant }).catch((error) => {
        if (!(error instanceof RangeError)) throw error;
        const summary = state.tenants.find((entry) => entry.tenant === state.tenant);
        throw new Error("This tenant holds a number outside the portal's safe integer range, so the portal can't keep the copy "
          + `that Undo puts back. It's unchanged. To delete it, run ${commandLine(find(DELETE), { tenant: state.tenant }, bare(summary?.etag))}`);
      });
      const name = tenant.displayName || tenant.tenant;
      await call(find(DELETE), { tenant: tenant.tenant }, tenant.etag);
      await reload();
      // Undo imports the tenant document as it was, passwords and memberships included.
      offerUndo(async () => {
        await call(find(IMPORT), { document: tenant.document });
        await loadTenants(tenant.tenant);
        await loadCollection();
        return `Restored ${name}.`;
      });
      return `Deleted ${name}.`;
    }));

    // Importing a tenant document: a seed file, or the document field `azure-double tenant show` prints.
    const importHeading = h("h2", { id: "import-heading", tabIndex: -1 }, "Import a tenant");
    const picker = h("input", { type: "file", accept: ".json,application/json" });
    const importLine = h("code", { className: "command", "data-command-line": true });
    const imported = h("div", { role: "status", className: "result notice", "aria-live": "polite" });
    const importer = h("form", { noValidate: true, className: "panel", "data-command": IMPORT, "aria-labelledby": "import-heading" },
      importHeading,
      field("Tenant document file", picker, "A JSON file with organization, users, groups, applications, servicePrincipals, appRoleAssignments, oauth2PermissionGrants, subscriptions, and roleAssignments."),
      h("p", { className: "label" }, "Command"), importLine,
      h("div", { className: "actions" }, h("button", { type: "submit", className: "primary" }, "Import")), imported);
    const importCommand = () => {
      importLine.textContent = commandLine(find(IMPORT), { document: {} }, "", { document: picker.files[0]?.name ?? "tenant.json" });
    };
    picker.addEventListener("change", importCommand);
    importer.addEventListener("submit", (event) => {
      event.preventDefault();
      void busy(imported, async () => {
        const [chosen] = picker.files;
        if (!chosen) throw new Error("Choose a tenant document file first: a seed file, or the document field that azure-double tenant show prints.");
        const summary = await call(find(IMPORT), { document: await chosen.text() });
        importer.reset();
        importCommand();
        await loadTenants(summary.tenant);
        await loadCollection();
        return `Imported ${summary.displayName || summary.tenant}.`;
      });
    });
    importCommand();

    // An address names a tenant, a collection, and a resource whose editor opens with the page.
    const askedKind = COLLECTIONS.find((kind) => kind.name === asked.get("collection"));
    if (askedKind) {
      state.kind = askedKind;
      collectionSelect.value = askedKind.name;
    }
    await loadTenants(asked.get("tenant") ?? undefined);
    await loadCollection();
    status.replaceChildren();
    status.dataset.state = "ready";
    status.after(notice, body, importer);
    const id = asked.get("id");
    if (id) {
      const tenant = asked.get("tenant") ?? state.tenant;
      const item = tenant === state.tenant ? state.items.find((candidate) => candidate.id === id) : undefined;
      if (item && holdsInexact(item)) {
        said.replaceChildren(...withheld(state.kind, item));
        said.dataset.outcome = "error";
      } else if (item) {
        openEditor(item);
      } else {
        said.replaceChildren(`There's no ${state.kind.thing} with ID ${id} in tenant ${tenant}. It may have been deleted.`);
        said.dataset.outcome = "error";
      }
    }
  });
