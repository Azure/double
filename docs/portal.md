# Azure Double portal

The Azure Double portal is a set of static web pages that identify the local test environment. Each page carries a notice that Azure Double is a test double for development and testing only. The portal shows no data and calls no service. The [portal README](../portal/README.md) describes how to build it and check the built pages.

## Pages and navigation

The portal has two pages, **Overview** and **About**. Each page has the same top bar, Workspace navigation, and notice. The screenshots show a 1280-pixel-wide window in the light theme. The pages hold only fixed text, so they show no data.

![Portal Overview page, 1280 px light theme, callouts 1 to 5 on the top bar link, navigation, notice, and heading. No data shown.](images/portal-overview-light-1280.png)

1. **Azure Double** in the top bar returns to **Overview** from any page.
2. **Workspace** labels the navigation, which lists every page.
3. The current page has a tinted background and a bar on its left edge. Screen readers announce it as the current page.
4. The **Test double** notice appears on every page. Screen readers announce it as a note named Test double.
5. The heading names the page.

Select **About** to open the About page. The navigation marks **About** as the current page.

![Portal About page, 1280 px light theme, callouts 1 and 2 on the current About link and the heading. No data shown.](images/portal-about-light-1280.png)

1. **About** is now the current page.
2. The heading and the sentence under it describe Azure Double.

## Use the keyboard

The skip link spares keyboard users the top bar and navigation on every page.

1. Press Tab once. **Skip to content** appears at the top left.
2. Press Enter. Focus moves to the page content, which is outlined inside its edge.
3. Press Tab to move to the next link, or Shift+Tab to move back.

![Portal Overview page with keyboard focus on Skip to content, marked by callout 1. No data shown.](images/portal-skip-link-focus.png)

1. **Skip to content** appears only while it has keyboard focus.

Every focus outline has at least 3:1 contrast with the color behind it.

## Appearance

The portal has one light theme. A browser set to prefer a dark theme shows the same light page. When the window is narrower than 38rem, the Workspace links sit in a row above the page content.

In a forced-colors mode, such as a Windows contrast theme, the browser draws the portal in the theme's colors. The top bar, the navigation, the current page, and the notice lose their background tints. The current page keeps the bar on its left edge and the notice keeps its left border, so both still stand out, and focus outlines stay 3 pixels wide in a color the theme sets.

The Workspace links use the [Fluent UI](https://github.com/microsoft/fluentui) link component, which `navigation.js` defines before the page draws. If that script is blocked or missing, the Workspace links can't be clicked or reached with Tab. **Azure Double** in the top bar and **Skip to content** still work. To fix it, rebuild the portal as the [portal README](../portal/README.md) describes and check that `dist/navigation.js` exists.
