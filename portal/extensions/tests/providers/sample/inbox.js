// A header action for the extension tests: one button that counts its clicks.
export function mount(root, context) {
  const log = (globalThis.__extensionLog ??= []);
  log.push(`mount header ${context.provider}`);
  const { iconButton } = context.ui;
  let clicks = 0;
  const button = iconButton("mail", "Inbox", () => {
    clicks += 1;
    root.dataset.clicks = String(clicks);
    context.announce(`Inbox clicked ${clicks}`);
  });
  root.append(button);
  return () => log.push(`dispose header ${context.provider}`);
}
