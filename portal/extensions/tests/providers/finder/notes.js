// A search provider with more matches than a group shows, each with the address it opens.
const NOTES = Array.from({ length: 10 }, (_, index) => {
  const name = `note-${String(index + 1).padStart(2, "0")}`;
  return { id: name, title: name, subtitle: "Sample note", href: `#resource?${new URLSearchParams({ id: `/notes/${name}`, type: "Sample.Notes/notes", name })}` };
});

export async function search() {
  return NOTES;
}
