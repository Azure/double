// A header action whose module never finishes mounting.
export function mount() {
  return new Promise(() => {});
}
