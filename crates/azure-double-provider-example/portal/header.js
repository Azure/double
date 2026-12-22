// The example provider's header action: one button that says the provider is installed. It shows
// that a provider adds to the portal header through the extension host, with no change to the
// portal itself.
export function mount(root, context) {
  const { iconButton } = context.ui;
  root.append(iconButton("resource", "Example provider", () => {
    context.announce("The example provider is installed.");
  }));
}
