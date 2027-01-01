# Connect a client

[Azure DevOps](README.md) / Connect a client

Start the Azure DevOps listener, sign in with the fictional marker, and run a released client against a local organization.

## Start the listener

The listener is off by default. Start it with `azure-double start --devops-port 7499` for plain HTTP, or with `azure-double start --devops-origin https://localhost:7499` for HTTPS through the [listener controls](../../cli.md#serve-a-listener-over-https). Stock Git and the Azure Pipelines agent need HTTPS. Use port `0` to let the operating system choose, and read the address from `endpoints.devOps` in the readiness JSON of `--output json`.

From a source checkout, build with `cargo build --locked -p azure-double` and start `./target/debug/azure-double start --devops-port 0 --output json`. The other listeners keep their usual ports, so set their port options to `0` too when you run several instances. The listener takes part in `--bind` like the other service listeners, and the portal stays separate.

The organization URL is the listener's address followed by a fictional organization and a trailing slash, such as `http://127.0.0.1:7499/fabrikam/`. Organizations are local namespaces, created on demand, and share no state.

Sign in with the fictional marker `azure-double-local`, never a real token. It isn't a credential or an authorization model.

Project, Git, policy, and pipeline operations take it as a bearer token or as the Basic password with any user name, and refuse a different marker with `401`. They also take a [Microsoft Entra](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) token for Azure DevOps from this instance's [authority](../entra/README.md), as [Create a project](projects.md#authenticate-with-a-microsoft-entra-token) shows. [Operations](operations.md#authentication) lists what each route takes.

Over HTTPS, a client trusts the [installation root](../../manage-installation-root.md#trust-the-root-in-one-shell). `eval "$(azure-double certificate env)"` sets `SSL_CERT_DIR` and `NODE_EXTRA_CA_CERTS` in one shell. Keep certificate validation on.

## Connect a released client

The listener settings above apply to every client. Each client below starts with a working sample and the command that runs it, then explains the configuration and what the sample does.

### JavaScript (Node client)

**Sample:** [`the released client creates distinct projects and retrieves their own state.js`](../../../tests/clients/azure-devops/projects.test.js#L42) creates and reads projects with `azure-devops-node-api` 17.0.2. From the repository root, run `bash xtask/ci/prepare.sh devops-client`, then `cargo test --locked -p azure-double --features engine --test devops_node`.

#### Configure the client

Pass the organization URL and `getBearerHandler("azure-double-local")` to the [`WebApi` constructor](https://github.com/microsoft/azure-devops-node-api#get-started). `getPersonalAccessTokenHandler` and `getBasicHandler` send the same marker as a Basic password. The samples set `allowRedirects: false` and `socketTimeout: 5000`, and the client accepts plain HTTP on this loopback address. The [client setup](../../../tests/clients/azure-devops/scenario-client.js) holds these settings.

#### What the sample does

1. Starts Azure Double with every port chosen by the operating system, and reads `endpoints.devOps` from the readiness JSON.
2. Creates a `WebApi` for `fabrikam` with the bearer marker, and calls `getCoreApi()`.
3. Calls `queueCreateProject` with a name, a description, private visibility, and the Git and process capabilities. The reference it returns is `queued`.
4. Reads the operation URL with the client's `rest.get`, which returns `succeeded` and the project URL. This client release has no generated operations API.
5. Calls `getProject(id, true)` and checks the name, description, visibility, `wellFormed` state, and capabilities.
6. Creates a second project, then checks that the organization `contoso` can't read the first project and can create a project with the same name.

### JavaScript (extension SDK)

**Sample:** [`an extension built with the released SDK and REST client reaches its organization through the host.js`](../../../tests/clients/azure-devops/extension.test.js#L385) runs a tab built with `azure-devops-extension-sdk` 4.2.0 and `azure-devops-extension-api` 5.282.0. It runs with the Node client suite above, and needs Microsoft Edge or the browser that `PORTAL_BROWSER` names.

#### Configure the client

An extension needs no endpoint setting. After the portal installs it, the extension gets the organization URL from its host through the SDK's [location service](https://learn.microsoft.com/en-us/javascript/api/azure-devops-extension-api/ilocationservice), and `getClient()` sends requests there with the access marker. Generated REST client methods send `7.2-preview` versions, which return `501`. Call a supported route through `beginRequest()` with API version `7.1`.

#### What the sample does

1. Starts Azure Double and imports a pull request fixture.
2. Bundles a pull request tab with esbuild from the released SDK and REST client, and packs it into a VSIX, the package an extension ships in.
3. Installs the VSIX through the portal's management API.
4. Opens the pull request on the portal's **Azure DevOps** page in a browser and selects the **Host context** tab.
5. Inside the tab, calls `SDK.init()`, reads `getHost()`, resolves the core, Git, and policy locations, and reads the pull request with `beginRequest()`.
6. Checks that each location is the organization URL, that the host reports the organization name as its `id`, and that the generated `getPullRequestById` returns `501`.

[Install and run Request Review](extensions.md) runs an unmodified extension the same way.

### Stock Git

**Sample:** [`test_clone_by_name_from_rest_state.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L350) clones a repository that REST pushed with Git 2.98.0. Run it with `cargo test --locked -p azure-double --features engine --test devops_git`, which builds the [acceptance driver](../../../tests/acceptance/azure-devops/README.md) and runs every Git scenario.

#### Configure the client

Start the listener over HTTPS. A clone URL follows the [Azure Repos format](https://learn.microsoft.com/en-us/azure/devops/repos/git/clone?view=azure-devops#get-the-clone-url-of-an-azure-repos-git-repo) with project and repository names, such as `https://localhost:7499/fabrikam/Workshop/_git/Library`. Encode a space as `%20`.

Give Git the installation root with [`http.sslCAInfo`](https://git-scm.com/docs/git-config#Documentation/git-config.txt-httpsslCAInfo), keep certificate verification on, and use `protocol.version=2`. Send the [marker as the Basic password](https://learn.microsoft.com/en-us/azure/devops/repos/git/auth-overview?view=azure-devops#personal-access-tokens-alternative-option), after a challenge or with `http.proactiveAuth=basic`, or as an `Authorization: Basic` or `Authorization: Bearer` header from `http.extraHeader`. Keep these settings local to the test process.

An Entra token works only as a bearer header, as Microsoft Learn [clones with a Microsoft Entra token](https://learn.microsoft.com/en-us/azure/devops/repos/git/auth-overview?view=azure-devops#microsoft-entra-oauth-tokens-recommended) with `http.extraheader="AUTHORIZATION: bearer $accessToken"`. A token sent as the Basic password returns `401`, though Git Credential Manager can send one that way to Azure Repos. The [Entra suite](../../../tests/clients/azure-devops/entra.test.js) reads the discovery response with a token over HTTPS.

A clone returns `404` until the project, the repository, and a first commit exist. Create them through REST first, as [Create repositories and pull requests](git.md) shows.

#### What the sample does

1. Creates the project `Workshop history` and the repository `library-history` through REST.
2. Pushes two commits to `main` through REST, and creates the branch `snapshot` at the first one.
3. Runs `git clone` with an `Authorization: Basic` header that carries the marker, with certificate verification on.
4. Checks that Git discovered refs with `info/refs?service=git-upload-pack` and fetched with `git-upload-pack`.
5. Checks that `HEAD`, `origin/main`, and `origin/snapshot` match the REST branch tips, and that each branch holds its own version of `greeting.txt`.

### Azure Pipelines agent

**Sample:** [`run_once_takes_queued_job.rs`](../../../crates/azure-double/tests/devops_node.rs#L363) registers the released agent 5.282.0 and runs one job. On Linux, set `AZURE_PIPELINES_AGENT_DIR` to an unpacked agent release and `CMDLINE_TASK_PACKAGE` to a [`CmdLine` task package](agents.md#install-the-task-and-queue-a-job), then run `cargo test -p azure-double --features engine --test devops_node -- --ignored`.

#### Configure the client

Start the listener over HTTPS and trust the installation root in the agent's shell. The agent reads `SSL_CERT_DIR`, and the task's Node.js reads `NODE_EXTRA_CA_CERTS`. The agent runs only on Linux: .NET on macOS doesn't read `SSL_CERT_DIR`, so the agent there refuses the certificate. Pass the HTTPS organization URL as `--url` to [`config.sh`](https://learn.microsoft.com/en-us/azure/devops/pipelines/agents/linux-agent?view=azure-devops#unattended-config), with `--auth pat --token azure-double-local`.

#### What the sample does

1. Starts Azure Double with `--devops-origin https://localhost:0` and a request log.
2. Runs `./config.sh --unattended --auth pat --token azure-double-local --pool Default --agent agent-one` with the `contoso` organization URL.
3. Installs the `CmdLine` task with `devops task install`, and queues a job that runs `echo hello` with `devops job queue`.
4. Runs `./run.sh --once`, which takes the job, downloads the task, and runs it.
5. Reads the job with `devops job show` and checks that it completed with a log, and that the agent downloaded its task.
