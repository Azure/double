export { pick, optionTexts, selectedText };

/** Opens a Fluent drop-down and chooses the option whose text contains `text`. */
async function pick(control, text) {
  await control.click();
  await control.locator("fluent-option", { hasText: text }).first().click();
}

/** The text of each option in a Fluent drop-down. */
const optionTexts = async (control) => (await control.locator("fluent-option").allTextContents()).map((text) => text.trim());

/** The text of the option a Fluent drop-down has chosen. */
const selectedText = (control) => control.evaluate((element) => element.selectedOptions?.[0]?.textContent?.trim() ?? "");
