# Azure Double portal

The Azure Double portal is the local browser view of Azure Double. Run `azure-double portal start` to serve its built pages on a loopback-only HTTP listener and expose live runtime status; the [CLI guide](cli.md#start-the-portal) describes launch options and output. The portal makes no outbound calls and accepts no credentials.

The [portal README](../portal/README.md) explains how to build the embedded assets and run the browser checks. The [emulator architecture](architecture.md#workspace) links the server and its embedded assets to their source files.

## Pages, navigation, and status

The portal has two pages, **Overview** and **About**. Each page has the same top bar, Workspace navigation, test-double notice, and live runtime status. Selecting a page updates the URL and page content without reloading the document; direct requests to `/` and `/about` open the matching page.

The runtime status shows the product version, the loopback address, and available CLI capabilities. It comes from `GET /api/status`, which returns JSON with `status`, `version`, `portal.status`, `portal.address`, and `capabilities` fields. The endpoint reports **ready** only after the listener accepts requests. It reports `directory check` as an available capability; it does not claim that a service emulator is running.

The portal's origin also serves the [management API](management.md) under `/api/management`. `GET /api/management` lists every management operation with its HTTP request, its `azure-double` command, and its inputs. A portal page that reads or changes Azure Double's data sends the same request as the matching command, so a change made in the portal can also be made from the command line or a script, and each sees the result of the other. The API refuses a change sent from any other origin, as [who can call it](management.md#who-can-call-it) describes.

The screenshots show a 1280-pixel-wide window in the light theme after the live status request succeeds.

To reproduce them, run `azure-double portal start --port 0`, open its reported URL, and wait for **Local runtime** to show **Ready**. Capture Overview, select **About** and capture it, then return to Overview, press Tab once, and capture the focused skip link. The running executable supplies both the pages and `/api/status`.

![Portal Overview page, 1280 px light theme, with callouts on the top bar link, navigation, test-double notice, heading, and live runtime status.](images/portal-overview-light-1280.png)

1. **Azure Double** in the top bar returns to **Overview** from any page.
2. **Workspace** labels the navigation, which lists every page.
3. The current page has a tinted background and a bar on its left edge. Screen readers announce it as the current page.
4. The **Test double** notice appears on every page. Screen readers announce it as a note named Test double.
5. The heading names the page.
6. **Local runtime** shows the responding version, loopback address, and available CLI capability.

Select **About** to open the About page. The navigation marks **About** as the current page.

![Portal About page, 1280 px light theme, with callouts on the current About link, heading, and live runtime status.](images/portal-about-light-1280.png)

1. **About** is now the current page.
2. The heading and the sentence under it describe Azure Double.
3. **Local runtime** displays the same status as Overview.

## Use the keyboard

The skip link spares keyboard users the top bar and navigation on every page.

1. Press Tab once. **Skip to content** appears at the top left.
2. Press Enter. Focus moves to the page content, which is outlined inside its edge.
3. Press Tab to move to the next link, or Shift+Tab to move back.

![Portal Overview page with keyboard focus on Skip to content, marked by callout 1. The live runtime status is visible below the page description.](images/portal-skip-link-focus.png)

1. **Skip to content** appears only while it has keyboard focus.

Every focus outline has at least 3:1 contrast with the color behind it.

## Appearance

The portal has one light theme. A browser set to prefer a dark theme shows the same light page. When the window is narrower than 38rem, the Workspace links sit in a row above the page content.

In a forced-colors mode, such as a Windows contrast theme, the browser draws the portal in the theme's colors. The top bar, the navigation, the current page, and the notice lose their background tints. The current page keeps the bar on its left edge and the notice keeps its left border, so both still stand out, and focus outlines stay 3 pixels wide in a color the theme sets.

The Workspace links use the [Fluent UI](https://github.com/microsoft/fluentui) link component, which `navigation.js` defines before the page draws. The local `portal.js` handles same-origin page navigation and status display. If `navigation.js` is missing, rebuild the portal as the [portal README](../portal/README.md) describes and check that `dist/navigation.js` exists.
