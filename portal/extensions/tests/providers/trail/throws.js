// A page whose first address listener throws, to try that a page's bug stops neither the page's
// other listeners nor the portal's own routes.
export function mount(root, { page }) {
  const log = (globalThis.__extensionLog ??= []);
  const line = root.appendChild(document.createElement("p"));
  line.textContent = "A page that listens to its address.";
  page.listen(() => { throw new Error("listener bug"); });
  page.listen(() => { log.push(`second listener q=${page.params.get("q") ?? ""}`); });
}
