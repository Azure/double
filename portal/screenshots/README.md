# Portal screenshot records

Each `.json` file in this folder records one picture in the documentation: the picture's file, the page of documentation that shows it, the portal page it shows, the script that takes it, and any other inputs.

A record doesn't list the shared frame, which every picture of the portal depends on. The refresh command, `cargo xtask screenshots`, adds these to every record's inputs itself:

- `portal/shell.html`, which holds the top bar, and the files it loads: `shell.css`, `portal.js`, and the extension host.
- `portal/build.mjs`, which writes the navigation, `portal/package-lock.json`, which pins the components and theme, and `portal/extensions/host.css`.
- The page's script in `portal/pages`, the capture script, and everything they import.

A record's `inputs` lists only what none of these loads by name, such as a fixture that a script reads.
