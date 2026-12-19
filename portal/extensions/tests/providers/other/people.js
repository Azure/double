// A second provider's search: people the test provider "knows".
const PEOPLE = [
  { id: "u1", title: "Contoso Admin", subtitle: "admin@contoso.example", href: "./directory.html?tenant=contoso&collection=users&id=u1" },
  { id: "u2", title: "contoso", subtitle: "A user whose name is exactly the query", href: "./directory.html?tenant=contoso&collection=users&id=u2" },
];

export async function search(query) {
  (globalThis.__extensionLog ??= []).push(`search other/people ${query}`);
  return PEOPLE;
}
