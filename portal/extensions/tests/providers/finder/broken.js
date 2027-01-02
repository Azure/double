// A search provider that fails, to try that it adds nothing and hides nothing.
export async function search() {
  throw new Error("The notes index is unavailable.");
}
