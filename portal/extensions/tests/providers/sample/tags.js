// A blade that applies to every resource type.
export function mount(root, context) {
  const log = (globalThis.__extensionLog ??= []);
  log.push(`mount blade ${context.provider}/tags for ${context.resource.name}`);
  root.append(context.ui.h("p", { "data-blade": "tags" }, `Tags of ${context.resource.name} (${context.resource.type})`));
  return () => log.push(`dispose blade ${context.provider}/tags`);
}
