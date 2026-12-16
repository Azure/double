// A page that logs what the host does with it, so a test can see when it mounts, hears its address
// change, and is removed. `first` and `second` are two pages of one provider. The page's context is
// kept where a test can reach it, to try what a page may do after it has been removed.
export function mount(root, { provider, page }) {
  const log = (globalThis.__extensionLog ??= []);
  (globalThis.__pages ??= {})[page.id] = page;
  log.push(`mount page ${provider}/${page.id}`);
  const line = root.appendChild(document.createElement("p"));
  const show = () => { line.textContent = `${page.title}: q=${page.params.get("q") ?? ""}`; };
  show();
  page.listen(() => { log.push(`address ${page.id} ${page.params.toString()}`); show(); });
  return () => log.push(`dispose page ${provider}/${page.id}`);
}
