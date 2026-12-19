// A header action that keeps its context where a test can reach it, to try what a module may call.
export function mount(root, context) {
  globalThis.__probe = context;
  root.append(context.ui.iconButton("mail", "Probe", () => {}));
}
