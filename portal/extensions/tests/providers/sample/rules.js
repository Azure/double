// A blade that applies to key vaults only.
export function mount(root, context) {
  const log = (globalThis.__extensionLog ??= []);
  log.push(`mount blade ${context.provider}/rules for ${context.resource.name}`);
  root.append(context.ui.h("p", { "data-blade": "rules" }, `Access rules of ${context.resource.name}`));
  return () => log.push(`dispose blade ${context.provider}/rules`);
}
