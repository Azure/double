// A page for the extension tests: a task board with a form that filters the list, a form that adds
// a task, and a table of tasks. Every control is a component the host registers, and each control
// carries its own description. The data is fictional.

const TASKS = [
  { title: "Write the release notes", owner: "Alex Rivera", status: "Open" },
  { title: "Review the access rules", owner: "Sam Okafor", status: "Open" },
  { title: "Archive the old tags", owner: "Alex Rivera", status: "Done" },
  { title: "Rotate the sample secrets", owner: "Priya Nair", status: "Done" },
];

export function mount(root, { ui, page }) {
  const log = (globalThis.__extensionLog ??= []);
  log.push("mount page sample/board");
  const { h, field, group, table, tooltip } = ui;

  const search = h("fluent-text-input", { "data-control": "search", value: page.params.get("q") ?? "" });
  const hideDone = h("fluent-switch", { "data-control": "hide-done", checked: page.params.get("hideDone") === "1" });
  const mine = h("fluent-checkbox", { "data-control": "mine" });
  const title = h("fluent-text-input", { "data-control": "title" });
  const notes = h("fluent-textarea", { "data-control": "notes", rows: 3 });
  const urgent = h("fluent-checkbox", { "data-control": "urgent" });
  const add = ui.button("Add task", () => { log.push("add task"); }, { appearance: "primary", id: "add-task" });
  const list = h("div", { class: "board-list", "data-board": "list" });

  const draw = () => {
    const words = search.value.trim().toLowerCase();
    const rows = TASKS.filter((task) => (!words || task.title.toLowerCase().includes(words)) && !(hideDone.checked && task.status === "Done"));
    list.replaceChildren(table({
      caption: "Tasks on the board",
      columns: [{ key: "title", label: "Title", rowHeader: true }, { key: "owner", label: "Owner" }, { key: "status", label: "Status" }],
      rows,
      empty: { title: "No task matches", text: "Clear the search words or show finished tasks to list more." },
    }));
  };
  const remember = () => page.set({ q: search.value, hideDone: hideDone.checked ? "1" : "" }, { replace: true });
  search.addEventListener("input", () => { draw(); remember(); });
  hideDone.addEventListener("change", () => { draw(); remember(); });
  page.listen(() => {
    search.value = page.params.get("q") ?? "";
    hideDone.checked = page.params.get("hideDone") === "1";
    draw();
  });

  root.append(
    group({
      title: "Filter the board",
      text: "These controls choose which tasks the table lists. They change the list only, never a task.",
      children: [
        field({ label: "Search tasks", description: "Lists the tasks whose title contains these words.", control: search }),
        field({ label: "Hide finished tasks", description: "Turn on to leave finished tasks out of the table.", control: hideDone }),
        field({ label: "Only tasks that are mine", description: "Turn on to list only the tasks assigned to you.", control: mine }),
      ],
    }),
    group({
      title: "Add a task",
      text: "A new task joins the board as open and appears in the table below.",
      children: [
        field({ label: "Task title", description: "A short name that says what has to be done.", control: title }),
        field({ label: "Notes", description: "Anything the person who picks the task up should know.", control: notes }),
        field({ label: "Mark as urgent", description: "Turn on to put the task at the top of the list.", control: urgent }),
        h("div", { class: "ext-actions" }, add, tooltip(add, "Adds the task to the board and clears the title and notes.")),
      ],
    }),
    list,
  );
  draw();
  return () => log.push("dispose page sample/board");
}
