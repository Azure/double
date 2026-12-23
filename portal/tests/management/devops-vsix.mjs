import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import { strToU8, zipSync } from "fflate";

function contribution(id, type, target, properties) {
  return { id, type: `ms.vss-web.${type}`, targets: [target], properties };
}

export async function readonlyVsix(settingsProperties = {}) {
  const { outputFiles: [{ contents }] } = await build({
    stdin: {
      resolveDir: fileURLToPath(new URL("../../", import.meta.url)),
      contents: `
import * as SDK from "azure-devops-extension-sdk";
await SDK.init({ loaded: false });
const id = SDK.getContributionId();
const project = SDK.getPageContext().webContext.project;
const navigation = await SDK.getService("ms.vss-features.host-navigation-service");
const projectData = await SDK.getService("ms.vss-tfs-web.tfs-page-data-service");
const repositories = await SDK.getService("ms.vss-code-web.vc-repository-service");
const [{ mode, repositoryId, pullRequestId }, { id: route, routeValues }, serviceProject, repository] = await Promise.all([
  navigation.getQueryParams(), navigation.getPageRoute(), projectData.getProject(), repositories.getCurrentGitRepository(),
]);
const config = SDK.getConfiguration();
const context = config.pullRequestId ? "pull-request" : config.repositoryId ? "repos" : "project-settings";
if (route !== "azure-double.devops." + context || serviceProject.id !== project.id || routeValues.project !== project.id ||
    repository?.id !== config.repositoryId || repositoryId !== config.repositoryId ||
    routeValues.GitRepositoryName !== config.repositoryId ||
    routeValues.pullRequestId !== config.pullRequestId?.toString() || pullRequestId !== routeValues.pullRequestId) {
  throw new Error("Contribution services disagreed about the current scope.");
}
const state = document.querySelector("output");
state.value = [id, project.name, config.repositoryId, config.pullRequestId, mode].join("|");
state.dataset.token = await SDK.getAccessToken();
await SDK.notifyLoadSucceeded();`,
    },
    bundle: true, format: "esm", write: false,
  });
  const manifest = {
    manifestVersion: 1, scopes: ["vso.code"],
    contributions: [
      contribution("tab", "tab", "ms.vss-code-web.pr-tabs", { name: "Offline tab", uri: "dist/index.html" }),
      contribution("hub", "hub", "ms.vss-code-web.code-hub-group", { name: "Offline hub", uri: "dist/index.html" }),
      {
        ...contribution("settings", "hub", "ms.vss-web.project-admin-hub-group", { name: "Offline settings", uri: "dist/index.html" }),
        ...settingsProperties,
      },
    ],
  };
  const assets = {
    "dist/index.html": '<link rel="stylesheet" href="assets/theme.css"><output></output><script type="module" src="assets/client.js"></script>',
    "dist/assets/client.js": contents,
    "dist/assets/theme.css": "output { color: rgb(10, 20, 30) }",
    "dist/assets/icon.svg": '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>',
    "dist/assets/font.woff2": Uint8Array.of(0x77, 0x4f, 0x46, 0x32, 0xff),
  };
  const entries = {
    "extension.vsixmanifest": `<PackageManifest><Metadata><Identity Publisher="fabrikam" Id="offline-review" Version="1.0.0"/>
<DisplayName>Offline review</DisplayName></Metadata><Assets>
${Object.keys(assets).map((path) => `<Asset Addressable="true" Path="${path}"/>`).join("")}</Assets></PackageManifest>`,
    "extension.vsomanifest": JSON.stringify(manifest),
    ...assets,
    "dist/assets/internal.txt": "not addressable",
  };
  return Buffer.from(zipSync(Object.fromEntries(Object.entries(entries).map(([path, value]) =>
    [path, typeof value === "string" ? strToU8(value) : value])), { mtime: new Date("2020-01-01T12:00:00Z") }));
}
