const pages = [
  ["Check access", "person", "No effective access check",
    "Azure Double lets you manage this account in the local portal without signing in. In the default configuration, Resource Manager requires a valid token but accepts calls for this account without a role assignment. This is not a test of Azure permissions."],
  ["Role assignments", "group", "Role assignments are not available",
    "Azure Double does not list or change role assignments on this account. You cannot use this page to grant access or see who inherits access from a resource group or subscription."],
  ["Roles", "certificate", "Role definitions are not available",
    "Azure Double does not list role definitions for this account. You cannot inspect the actions in a role or create a custom role here."],
  ["Deny assignments", "secret", "Deny assignments are not available",
    "Azure Double does not list deny assignments for this account. This page cannot tell you which actions a deny assignment blocks in Azure."],
];

export function access(pane, { h, icon, uniqueId }, name) {
  const panel = h("div", { id: uniqueId("access-panel"), role: "tabpanel", tabindex: "0" });
  function select(index) {
    for (const [i, tab] of tabs.entries()) {
      tab.tabIndex = i === index ? 0 : -1;
      tab.setAttribute("aria-selected", String(i === index));
    }
    const [, glyph, title, explanation] = pages[index];
    panel.setAttribute("aria-labelledby", tabs[index].id);
    panel.replaceChildren(
      h("div", { class: "resource-art" }, icon(glyph, { size: 72 }), icon("secret", { size: 30 })),
      h("h4", null, title), h("p", null, explanation));
  }
  const tabs = pages.map(([label], index) => h("button", {
    role: "tab", id: uniqueId("access-tab"), "aria-controls": panel.id,
    onclick: () => select(index),
    onkeydown: (event) => {
      const end = pages.length - 1;
      const next = {
        Home: 0, End: end, ArrowRight: (index + 1) % pages.length, ArrowLeft: (index + end) % pages.length,
      }[event.key];
      if (!Number.isInteger(next)) return;
      event.preventDefault();
      select(next);
      tabs[next].focus();
    },
  }, label));
  pane.replaceChildren(h("h3", null, "Access control (IAM)"),
    h("p", null, `Review how access to ${name} works in this local environment.`),
    h("div", { class: "account-access" },
      h("div", { role: "tablist", "aria-label": "Access control" }, tabs), panel));
  select(0);
}
