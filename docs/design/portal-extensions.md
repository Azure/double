# Portal extensions design

This page describes the design for how a provider adds to the [portal](../portal.md). A provider that is installed can add tabs to a resource's panel, pages to the portal's navigation, one action to the portal's header, and places the portal's search box looks. At this revision nothing serves extension files, and the portal makes no request for them. A provider that isn't installed adds nothing: its parts aren't listed, and its files aren't served. The `azure-double-portal-extension` crate in [`crates/azure-double-portal-extension`](../../crates/azure-double-portal-extension) holds the declarations, checks them, and builds the descriptor and the file lookup that the server will use. The portal and the executable don't use the crate yet.

The design follows [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface) and keeps the core closed and the extension open: a provider adds to the portal through the declarations on this page, and the shell, the server, and `main` change only by the registration lines listed under [Register extensions in the executable](#register-extensions-in-the-executable).

## What a provider adds

A provider describes its contribution with a `PortalExtension`. The portal lists each part under the provider's name, so a person can tell which service added it.

| Part | What it is | Where it appears |
|---|---|---|
| Tab (`Blade`) | A view of one resource, with an `id`, a `title`, a one-sentence `summary` that the portal shows under the tabs, and the path of the module that draws it. A `ResourceView` groups tabs that apply to the same resource types | A tab in the panel that opens for a resource. Tabs that apply to every resource come first, then the tabs for the resource's own type |
| Header action (`HeaderAction`) | One control, with an `id`, a `label` that assistive technology reads and a tooltip shows, and the path of its module. A provider has at most one | The right side of the portal header, after the portal's own links in the keyboard order |
| Page (`Page`) | A view that needs room, such as a list with filters, with an `id`, a `title`, a one-sentence `summary` that the portal shows under the heading, and the path of the module that draws it | An entry under the provider's name in the portal's navigation, and the view it opens in the portal's main area |
| Search provider (`SearchProvider`) | A place the search box looks, with an `id`, a `scope` that heads its results, a `label` that says what it covers, and the path of its module | A group of results in the search box |
| Files (`File`) | The provider's built files, including every module the declarations point to | Served under `/extensions/` only while the provider is installed |

A module is a script. A declaration that gives a header action's, a page's, a tab's, or a search provider's module must point at one of the provider's own files, and the path must end in `.js` or `.mjs`. The extension is compared exactly, so `Tags.JS` and `tags.js.map` aren't scripts. A file that isn't a script is a supporting asset: a stylesheet, a data file, an image, or a source map. The crate gives a stylesheet, a JSON data file, an SVG image, or a text file its own content type, and any other file `application/octet-stream`. No declaration can use a supporting asset as a module, because the host imports a module as a script.

## Fluent UI and accessibility

An extension page is part of the portal, so a person meets it in the same visual language and with the same keyboard and screen reader behavior as the rest of the portal. The crate doesn't draw or run a module, so the requirements below are what a provider's module must meet. The crate's tests don't check them.

- **Components and tokens.** The portal publishes two Fluent pieces today. The first is the [Fluent 2](https://fluent2.microsoft.design/) design tokens, which `themeCss()` in [`portal/build.mjs`](../../portal/build.mjs) writes into `shell.css` as CSS custom properties. The second is the [Fluent UI](https://github.com/microsoft/fluentui) link component, which the build bundles into `navigation.js`. A module takes its colors, strokes, and sizes from those tokens and doesn't hard-code a color that would not follow the theme. A module that needs any other Fluent component brings the published `@fluentui/web-components` define module it needs, pinned to the same version the portal's lockfile pins. The portal doesn't bundle other components for it.
- **Both themes.** The page follows the operating system's light or dark setting, as [Appearance](../portal.md#appearance) describes, and text meets the contrast ratio that [WCAG 2.1 Level AA](https://www.w3.org/TR/WCAG21/) sets for its size. Contrast is measured, not judged by eye.
- **Keyboard.** Every control is reached with the Tab key in the order it appears on screen, works with the keyboard alone, and shows a visible focus indicator. A tab, a page, or the header action doesn't trap focus.
- **Names.** Each control has a name that assistive technology reads. The header action's `label` is that name, and a page's or tab's `title` names its region.
- **Motion.** A module that animates honors the operating system's reduced-motion setting and stops or shortens the animation when it is set.
- **Checks.** The portal's automated scan, AI-Scan, described in the [portal README](../../portal/README.md), covers only the pages in the portal's `dist` folder. Extension modules are never in `dist`, so the scan does not run on them. The extension host change (#117) must add extension pages to the scan. Until it does, no automated check covers extension pages. Keyboard use, focus order, and screen reader output still need the manual review that the portal README names, and the automated scan, once it covers extension pages, is partial evidence that does not replace that review.

## Check a declaration

The registry checks each declaration before it lists or serves anything. It refuses a declaration that breaks one of these rules:

- The provider's name is a lowercase word.
- Ids are lowercase words, and each is unique for its kind.
- Every title, summary, label, and scope has text.
- Each tab applies to `all` or to at least one named resource type.
- Each module is a script and is one of the provider's own files.
- File paths are plain relative paths: each segment starts with a letter or a digit, with no `..`, scheme, or query, and no path is listed twice.

There are two ways to build the registry from the providers the executable installs, and they differ in what a refusal does.

| Function | A refused provider | Use |
|---|---|---|
| `PortalExtensions::new` | Returns the first `ExtensionError` and builds nothing | A test or a tool that wants an error for a declaration it just wrote |
| `PortalExtensions::gather` | Leaves the provider out, records the refusal, and keeps every other provider | The executable |

`gather` keeps the first of two providers that share a name and records the second as refused. `PortalExtensions::refused` lists each refused provider with its `ExtensionError`.

## Failure containment

The crate keeps one provider's broken declaration from affecting the other providers. `PortalExtensions::gather` leaves out a provider whose declaration breaks a rule, keeps every other provider that passes, and records each refusal with its `ExtensionError`. `PortalExtensions::refused` returns those refusals in the order the providers were offered, and `PortalExtensions::descriptor` puts the same refusals in its `refused` list. A provider that shares a name with an earlier provider is refused the same way, and the earlier provider is kept.

`PortalExtensions::new` is the stopping variant: it returns the first refusal and builds nothing. It serves tests and tools that want an error for one declaration. It is not how the registry is built from installed providers.

A `refused` entry carries text only: the provider's name and the error's message. The message holds the declared provider name, id, path, or field name that broke the rule, and no file content.

The crate writes nothing to standard error and no portal message is shown: it only returns the refusals to its caller. What the executable and the portal do with them is described under [Register extensions in the executable](#register-extensions-in-the-executable).

## The descriptor

`PortalExtensions::descriptor` builds the JSON that the portal will read from `GET /api/portal/extensions`, once the server answers that route as the [registration steps](#register-extensions-in-the-executable) describe. The planned server serves each module from `./extensions/{provider}/`.

```json
{
  "extensions": [
    {
      "provider": "sample",
      "title": "Sample",
      "summary": "A provider the tests install.",
      "headerAction": { "id": "inbox", "label": "Inbox", "module": "./extensions/sample/inbox.js" },
      "blades": [
        { "id": "rules", "title": "Rules", "summary": "Access rules for key vaults.", "appliesTo": ["Microsoft.KeyVault/vaults"], "module": "./extensions/sample/rules.js" }
      ],
      "pages": [
        { "id": "board", "title": "Board", "summary": "Every task on the board, in one list, with the controls that filter it.", "module": "./extensions/sample/board.js" }
      ],
      "search": [
        { "id": "names", "scope": "Resources", "label": "Resource names", "module": "./extensions/sample/search.js" }
      ]
    }
  ],
  "refused": [
    { "provider": "tasks", "problem": "tasks: the module \"board.css\" must be a script that ends in `.js` or `.mjs`" }
  ]
}
```

`appliesTo` is `"all"` for a tab that applies to every resource, or a list of resource types. `refused` is empty when every provider passed. The crate's tests check the descriptor it builds against [`descriptor.golden.json`](../../crates/azure-double-portal-extension/tests/descriptor.golden.json), so a change to the descriptor's fields is a visible change to that file.

## Register extensions in the executable

The crate is separate from the shell, the server, and `main`. Serving extensions adds the following lines to them.

1. A provider that adds to the portal gives its `PortalExtension` to the executable through a defaulted `Provider::portal(&self) -> Option<(&'static str, PortalExtension)>`, so a provider with nothing to add changes nothing. The string is the provider's name.
2. The executable builds the registry once with `PortalExtensions::gather` and writes each refusal from `refused()` to standard error before it binds.
3. The server answers `GET /api/portal/extensions` with `PortalExtensions::descriptor()` as `application/json`, so the `refused` list reaches the portal.
4. The server answers `GET /extensions/{path}` with `PortalExtensions::file(path)`, using the decoded path, and sends the file's `content_type()`. It answers 404 when `file` returns `None`: a path outside every installed provider's files, a path that leaves a provider's folder, and a provider that isn't installed.
5. The shell loads the browser host with one line in `<head>`: `<script src="./extensions/host.js" defer></script>`.

The portal's built files are embedded in the executable from `portal/dist`. A provider crate embeds its own modules with `include_bytes!` in its `File` list, so its files exist in the executable only when the provider's crate is part of the build.

## The five surfaces

Each emulated service and each portal feature states its position on five surfaces: the control plane, data-plane operations and behavior, observable side effects, simulated external triggers, and cross-cutting interactions. The Azure portal's own layout is described in [What is the Azure portal?](https://learn.microsoft.com/en-us/azure/azure-portal/azure-portal-overview), which is the source for the discovered-but-not-covered items below.

| Surface | Position |
|---|---|
| Control plane | Not applicable. The extension API adds no Azure Resource Manager resource type, operation, or API version. It lists what installed providers add to the portal's pages, and each provider's page describes its own control plane. Discovered but not covered: the real portal shows a service menu whose commands are contextual to the service or resource in focus, and the tab is the one kind of contribution here that corresponds to it. The real portal's menu also lets a person reorder favorites and choose a flyout or docked menu, and the navigation entries a page adds have neither |
| Data-plane operations and behavior | Not applicable. The planned operations are two read-only requests, `GET /api/portal/extensions` and `GET /extensions/{path}`, and both change nothing. A tab, a page, or a header action that works with a service's data calls that service's own API |
| Observable side effects | Not applicable to the API itself, which causes none. It is where a provider's side effects become visible: a provider that records an effect, such as a message another service sent, adds a header action, a page, or a tab that shows it. Discovered but not covered: the real portal has a Notifications control among the global controls in its page header, and the extension API has no equivalent. A provider uses its one header action for its own indicator |
| Simulated external triggers | Not applicable. The extension API receives no event from outside the portal, and a person's selection is the only input. A trigger belongs to the provider that simulates it |
| Cross-cutting interactions | Fully emulated: none. The descriptor and the files carry no identity, so anyone who can reach the portal's listener can read them, and a provider's API does its own access check. Discovered but not covered: the real portal's account control lets a person switch directories, sign out, or sign in with a different account, and Azure Double's portal has no such control. No diagnostic setting or log records what the extension API served. A refusal is kept in the registry's `refused` list and in the descriptor's `refused` field, and nothing else records it yet |

## Check the crate

Run the crate's tests from the repository root:

```console
cargo test -p azure-double-portal-extension
```

The tests build registries from sample declarations and check each rule, the descriptor against its golden file, the lookup of a provider's files, and the two ways to build a registry. A declaration that breaks a rule is refused, whichever part breaks it, and a provider that isn't installed has no entry and no file. They check what the registry returns, which is `None` for a path that matches no installed provider's file. This change doesn't include the server's 404 for that case, because the server has no `/extensions/` route yet. The change that adds the route adds that 404 and a test for it, as the [registration steps](#register-extensions-in-the-executable) describe.
