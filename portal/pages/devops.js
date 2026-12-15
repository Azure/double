// The published SDK ships XDM separately but exports only its client entry point.
import { channelManager } from "../node_modules/azure-devops-extension-sdk/esm/XDM.js";
import { h, PREFIX, send } from "./api.js";

const root = document.querySelector("#devops-app");
const parameters = new URLSearchParams(location.search);
const names = ["organization", "projectId", "repositoryId", "pullRequestId"];
let channel;

async function local(path, options) {
  const response = await fetch(new URL(`.${path}`, document.baseURI), options);
  const value = await response.json();
  if (!response.ok) throw new Error(value.message ?? `Azure Double answered ${response.status}.`);
  return value;
}

function message(node, text, failed = false) {
  node.textContent = text;
  node.dataset.state = failed ? "error" : "ready";
}

function packageDocument(file) {
  if (file.size > 8 * 1024 * 1024) throw new Error("The local VSIX limit is 8 MiB compressed.");
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error("Could not read the selected VSIX."));
    reader.onload = () => resolve({ base64: reader.result.slice(reader.result.indexOf(",") + 1) });
    reader.readAsDataURL(file);
  });
}

function contextForm() {
  const labels = ["Organization", "Project ID", "Repository ID", "Pull request number"];
  const inputs = names.map((name, index) => h("input", {
    name, id: `devops-${name}`, value: parameters.get(name) ?? "", required: true,
    type: index === 3 ? "number" : "text", ...(index === 3 ? { min: "1" } : {}),
  }));
  return h("form", { className: "panel", onsubmit: (event) => {
    event.preventDefault();
    const url = new URL(location.href);
    url.search = new URLSearchParams(inputs.map((input) => [input.name, input.value])).toString();
    location.assign(url.href);
  } },
  h("h2", {}, "Open a local pull request"),
  h("p", {}, "Create a project with the Core API and its repository, branches and pull request with the Git API. Alternatively, import a PR fixture with ",
    h("code", {}, "azure-double devops scenario import"), "."),
  inputs.map((input, index) => h("div", { className: "field" },
    h("label", { for: input.id }, labels[index]), input)),
  h("button", { type: "submit", className: "primary" }, "Open pull request"));
}

function host(frame, extension, data, status) {
  const frameOrigin = new URL(extension.uri).origin;
  if (frameOrigin === location.origin) throw new Error("Extension assets must use the separate DevOps listener, not the management portal's origin.");
  if (channel) channelManager.removeChannel(channel);
  const registry = (channel = channelManager.addChannel(frame.contentWindow, frameOrigin)).getObjectRegistry();
  registry.register("DevOps.HostControl", {
    initialHandshake() {
      return {
        contributionId: extension.contributionId,
        context: {
          extension: {
            id: `${extension.publisherId}.${extension.extensionId}`,
            publisherId: extension.publisherId, extensionId: extension.extensionId,
            version: extension.version, baseUri: extension.baseUri,
          },
          pageContext: { webContext: { project: data.project } },
          user: { ...data.actor, name: data.actor.uniqueName ?? data.actor.displayName },
          host: { id: data.organization, name: data.organization, type: 4, isHosted: true, serviceVersion: "7.1" },
        },
        initialConfig: { pullRequestId: data.pullRequest.pullRequestId, repositoryId: data.pullRequest.repository.id },
      };
    },
    getAccessToken() { return { token: "azure-double-local" }; },
    notifyLoadSucceeded() { message(status, `${extension.displayName} is running locally. No email is sent.`); },
    notifyLoadFailed(why) { message(status, `The extension could not load: ${String(why)}`, true); },
    resize() {},
  });
  registry.register("DevOps.ServiceManager", {
    getService(id) {
      if (id === "ms.vss-features.location-service") return {
        getResourceAreaLocation(resourceArea) {
          if (resourceArea.toLowerCase() !== "4e080c62-fa21-4fbc-8fef-2a10a2b38049") {
            throw new Error("Only the local Git resource area is supported.");
          }
          return data.baseUrl;
        },
      };
      if (id === "ms.vss-features.host-navigation-service") return {
        getPageRoute() {
          return { routeValues: {
            project: data.project.id, GitRepositoryName: data.pullRequest.repository.id,
            pullRequestId: String(data.pullRequest.pullRequestId),
          } };
        },
      };
      throw new Error(`Unsupported local extension host service: ${id}`);
    },
  });
  frame.src = extension.uri;
}

function pullRequest(data, installed, status, contextPath) {
  const pr = data.pullRequest;
  const content = h("div", { className: "devops-tab-content", id: "devops-tab-panel", role: "tabpanel", "aria-labelledby": "devops-overview" });
  const tabs = h("div", { className: "actions", role: "tablist", "aria-label": "Pull request tabs" });
  function select(button) {
    for (const tab of tabs.children) {
      tab.setAttribute("aria-selected", String(tab === button));
      tab.tabIndex = tab === button ? 0 : -1;
    }
    content.setAttribute("aria-labelledby", button.id);
  }
  const overview = h("button", {
    type: "button", role: "tab", id: "devops-overview", "aria-selected": "true", "aria-controls": content.id,
    async onclick() {
      select(overview);
      content.replaceChildren(h("p", {}, "Refreshing pull request..."));
      try {
        const current = await local(contextPath);
        if (overview.getAttribute("aria-selected") === "true") showOverview(current.pullRequest.reviewers);
      } catch (error) { message(status, error.message, true); }
    },
  }, "Overview");
  function showOverview(reviewers) {
    content.replaceChildren(
      h("p", {}, `${reviewers.length} reviewers. Open the installed extension's Reviewers tab to request a review.`),
      h("ul", {}, reviewers.map((reviewer) => h("li", {}, `${reviewer.displayName} - ${reviewer.vote === 0 ? "No vote" : `Vote ${reviewer.vote}`}`))),
    );
  }
  tabs.append(overview);
  function addExtension(extension) {
    const button = h("button", {
      type: "button", role: "tab", id: `devops-tab-${tabs.children.length}`, "aria-selected": "false", tabIndex: -1,
      "aria-controls": content.id,
      onclick() {
        select(button);
        const frame = h("iframe", {
          title: extension.displayName, className: "devops-extension",
          sandbox: "allow-scripts allow-same-origin", referrerpolicy: "no-referrer",
          allow: "camera 'none'; microphone 'none'; geolocation 'none'; payment 'none'",
        });
        content.replaceChildren(frame);
        try { host(frame, extension, data, status); }
        catch (error) { message(status, error.message, true); }
      },
    }, extension.tabName);
    tabs.append(button);
  }
  tabs.addEventListener("keydown", (event) => {
    const list = [...tabs.children];
    const index = list.indexOf(document.activeElement);
    if (index < 0 || !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const next = event.key === "Home" ? 0 : event.key === "End" ? list.length - 1
      : (index + (event.key === "ArrowRight" ? 1 : -1) + list.length) % list.length;
    list[next].focus();
    list[next].click();
  });
  installed.forEach(addExtension);
  showOverview(pr.reviewers);
  return {
    section: h("section", { className: "panel devops-pr", "aria-labelledby": "devops-pr-title" },
      h("p", { className: "hint" }, `${data.organization} / ${data.project.name} / ${pr.repository.name}`),
      h("h2", { id: "devops-pr-title" }, `${pr.title} - #${pr.pullRequestId}`),
      h("p", { className: "hint" }, `${pr.status} - ${pr.sourceRefName.replace("refs/heads/", "")} -> ${pr.targetRefName.replace("refs/heads/", "")}`),
      tabs, content),
    addExtension,
  };
}

async function open() {
  if (!names.every((name) => parameters.get(name))) {
    root.replaceChildren(contextForm());
    return;
  }
  const status = h("p", { role: "status", "aria-live": "polite" }, "Loading the local pull request...");
  root.replaceChildren(status);
  try {
    const parts = names.map((name) => encodeURIComponent(parameters.get(name)));
    const contextPath = `/api/devops/context/${parts.join("/")}`;
    const data = await local(contextPath);
    const pr = pullRequest(data, data.extensions, status, contextPath);
    const notifications = h("ul", {});
    function showNotifications(items) {
      notifications.replaceChildren(...items.map((item) => h("li", {},
        `${item.recipient.displayName} - thread ${item.threadId}, comment ${item.commentId} - ${item.createdDate}`)));
      if (!items.length) notifications.append(h("li", {}, "No local notifications."));
    }
    showNotifications(data.notifications);
    const notificationSection = h("section", { className: "panel", "aria-labelledby": "devops-notifications" },
      h("h2", { id: "devops-notifications" }, "Local notifications"),
      h("p", {}, "Mention notifications stay in this process. No email is sent."),
      h("button", { type: "button", onclick: async () => {
        try {
          const current = await local(contextPath);
          showNotifications(current.notifications);
          message(status, "Local notifications refreshed.");
        } catch (error) { message(status, error.message, true); }
      } }, "Refresh notifications"),
      notifications);
    const file = h("input", { type: "file", id: "devops-vsix", accept: ".vsix", required: true });
    const button = h("button", { type: "submit", className: "primary" }, "Install extension");
    const form = h("form", { className: "panel", onsubmit: async (event) => {
      event.preventDefault();
      if (!file.files[0]) return;
      button.disabled = true;
      try {
        const extension = await send("POST", `${PREFIX}/devops/extensions/${parts[0]}`, {
          package: await packageDocument(file.files[0]),
        });
        pr.addExtension(extension);
        installation.open = false;
        message(status, `${extension.displayName} ${extension.version} installed locally.`);
      } catch (error) {
        message(status, error.message, true);
      } finally {
        button.disabled = false;
      }
    } },
    h("h2", {}, "Install a local VSIX"),
    h("p", { className: "hint" }, "Trusted extensions only. Runs packaged code locally; no Marketplace connection or real Azure credentials."),
    h("div", { className: "field" }, h("label", { for: file.id }, "VSIX package"), file),
    button);
    const installation = h("details", { open: data.extensions.length === 0 },
      h("summary", {}, "Local extension packages"), form);
    root.replaceChildren(installation, status, pr.section, notificationSection);
    message(status, data.extensions.length ? "Installed extensions are ready. Open a pull request tab." : "Choose the Request Review VSIX to add its real Reviewers tab.");
  } catch (error) {
    message(status, error.message, true);
    root.append(contextForm());
  }
}

open();
