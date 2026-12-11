# Azure Double portal

The Azure Double portal is the local browser view of Azure Double. Run `azure-double portal start` to serve its built pages on a loopback-only HTTP listener and expose live runtime status; the [CLI guide](cli.md#start-the-portal) describes launch options and output. The portal makes no outbound calls and accepts no credentials.

The [portal README](../portal/README.md) explains how to build the embedded assets and run the browser checks. The [emulator architecture](architecture.md#workspace) links the server and its embedded assets to their source files.

## Pages, navigation, and status

The portal has two pages, **Overview** and **About**. Each page has the same top bar, Workspace navigation, test-double notice, and live runtime status. Selecting a page updates the URL and page content without reloading the document; direct requests to `/` and `/about` open the matching page.

The runtime status shows the product version, the loopback address, and available CLI capabilities. It comes from `GET /api/status`, which returns JSON with `status`, `version`, `portal.status`, `portal.address`, and `capabilities` fields. The endpoint reports **ready** only after the listener accepts requests. It reports `directory check` as an available capability; it does not claim that a service emulator is running.

The portal's origin also serves the [management API](management.md) under `/api/management`. `GET /api/management` lists every management operation with its HTTP request, its `azure-double` command, and its inputs. A portal page that reads or changes Azure Double's data sends the same request as the matching command, so a change made in the portal can also be made from the command line or a script, and each sees the result of the other. The API refuses a change sent from any other origin, as [who can call it](management.md#who-can-call-it) describes.

The screenshots show a 1280-pixel-wide window after the live status request succeeds. The port in each portal address is an example; each run picks a free port.

To reproduce them, run `azure-double portal start --port 0`, open its reported URL, and wait for **Local runtime** to show **Ready**. Capture Overview, select **About** and capture it, then return to Overview, press Tab once, and capture the focused skip link. For the [Appearance](#appearance) screenshots, set the operating system to dark mode or a contrast theme, or start Microsoft Edge with `--force-dark-mode` or `--force-high-contrast`, and capture Overview again. The running executable supplies both the pages and `/api/status`.

![Portal Overview page in the light theme, with callouts on the top bar link, navigation, notice, heading, Services, and runtime status.](images/portal-overview-light-1280.png)

1. **Azure Double** in the top bar returns to **Overview** from any page.
2. **Workspace** labels the navigation, which lists every page.
3. The current page has a tinted background and a bar on its left edge. Screen readers announce it as the current page.
4. The **Test double** notice appears on every page. Screen readers announce it as a note named Test double.
5. The heading names the page.
6. **Services** is the place for installed services. Azure Double has no installable services yet, so the section says **No services installed**.
7. **Local runtime** shows the responding version, loopback address, and available CLI capability.

Select **About** to open the About page. The navigation marks **About** as the current page.

![Portal About page in the light theme, with callouts on the current About link, heading, and live runtime status.](images/portal-about-light-1280.png)

1. **About** is now the current page.
2. The heading and the sentence under it describe Azure Double.
3. **Local runtime** displays the same status as Overview.

## Use the keyboard

The skip link spares keyboard users the top bar and navigation on every page.

1. Press Tab once. **Skip to content** appears at the top left.
2. Press Enter. Focus moves to the page content, which is outlined inside its edge.
3. Press Tab to move to the next link, or Shift+Tab to move back.

![Portal Overview page in the light theme, with keyboard focus on Skip to content, marked by callout 1.](images/portal-skip-link-focus.png)

1. **Skip to content** appears only while it has keyboard focus.

Every focus outline has at least 3:1 contrast with the color behind it.

## Appearance

The portal follows the operating system's light or dark setting and has no theme switch of its own. When the setting changes, the open page changes with it, without a reload. Both themes use [Fluent 2](https://fluent2.microsoft.design/) design tokens, the named colors, strokes, and sizes that Microsoft's Fluent design system defines.

| Operating system setting | Portal theme |
|---|---|
| Light | Fluent light theme |
| Dark | Fluent dark theme |
| A contrast theme, such as a Windows contrast theme | The contrast theme's colors, which the browser applies in its forced-colors mode |

In the dark theme, the page keeps the light theme's layout and markers on darker backgrounds.

![Portal Overview page in the dark theme, with callouts on the current page, the test-double notice, and the empty Services section.](images/portal-overview-dark-1280.png)

1. The current page keeps its tinted background and the bar on its left edge.
2. The **Test double** notice has a dark blue background and a bright left border.
3. The empty **Services** section has a dashed border on a slightly lighter background.

In a contrast theme, the browser's forced-colors mode replaces every color with one the theme sets and removes the background tints. Borders take the tints' place, so each part still stands out.

![Portal Overview page in a light contrast theme, with callouts on the top bar line, current page, notice, and empty Services section.](images/portal-overview-high-contrast-1280.png)

1. A line separates the top bar from the page.
2. The bar on the current page's left edge uses the theme's highlight color.
3. The **Test double** notice keeps its left border.
4. The empty **Services** section keeps its dashed border.

Focus outlines are 2 pixels wide in every theme. In a contrast theme, the browser chooses their color.

When the window is narrower than 38rem, 608 pixels at the browser's default text size, the Workspace links sit in a row above the page content.

The Workspace links use the [Fluent UI](https://github.com/microsoft/fluentui) link component, which `navigation.js` defines before the page draws. The local `portal.js` handles same-origin page navigation and status display. If `navigation.js` is missing, rebuild the portal as the [portal README](../portal/README.md) describes and check that `dist/navigation.js` exists.
