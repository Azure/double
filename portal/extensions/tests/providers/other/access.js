// A second provider's shared blade.
export function mount(root, context) {
  const log = (globalThis.__extensionLog ??= []);
  log.push(`mount blade ${context.provider}/access for ${context.resource.name}`);
  root.append(context.ui.h("p", { "data-blade": "access" }, `Who can use ${context.resource.name}`));
  return () => log.push(`dispose blade ${context.provider}/access`);
}
