# Services

Azure Double builds each emulated service from a *declaration* that the service's crate writes. The platform reads the declarations when the program starts, starts the services you select and the services they need, and fails before any listener binds when the selection can't run. No source file lists the providers: a crate added to the workspace registers itself, so adding a provider changes neither the server, the command line, nor a central list.

## Declare a service

A declaration names the service, says what it needs and what it offers, and holds the function that builds it. This is the declaration of a service that needs the service clock and offers a mailbox:

```rust
pub fn declaration() -> Declaration {
    Declaration::new("mail", "The fake email system.", |handles| {
        let clock = handles.require(&CLOCK)?;
        let mailbox = Mailbox::with_clock(clock);
        Ok(Built::new()
            .offer(&MAILBOX, mailbox.clone())
            .provider(Box::new(Mail::new(mailbox))))
    })
    .needs(&CLOCK)
    .offers(&MAILBOX)
    .management(&["mail"])
}
```

- `Declaration::new(name, summary, build)` names the service. The name is the word a person gives `--service`. `build` receives the handles of the services built before it and returns a `Built`: the providers the service serves, with `provider`, and the handles it offers, with `offer`. It returns a message when it can't start.
- `.needs(&HANDLE)` is a hard dependency. The service starts only with a service that offers the handle, and is built after it.
- `.integrates(&HANDLE)` is an optional dependency. When a running service offers the handle, `handles.get(&HANDLE)` returns it. Otherwise it returns `None`, and the service runs without the integration. An integration never starts another service.
- `.offers(&HANDLE)` says the service offers a handle. A name that two services offer is an error.
- `.hosts(&[Host::Graph])` lists the platform hosts on which the service serves routes, so a request can report when the service isn't running.
- `.endpoints(&[Endpoint { ... }])` declares a dedicated, opt-in listener. Its provider supplies the host, labels, protocol, and options. Only that provider can serve routes on its host. See [Declare a listener](providers.md#declare-a-listener).
- `.management(&["mail"])` lists the management roots the service owns, the first path segment after `/api/management/`.
- `.manifest(Manifest { ... })` declares what the service's Resource Manager routes can't say: the namespace, each resource type's locations and capabilities, and an optional default resource, as [Routes](providers.md#routes) describes. While the service isn't running, `resource list` of a type its manifest lists gets the not-started error, unless a running service serves the type.
- `.resource_types(&["Microsoft.Storage/storageAccounts"])` lists the top-level Resource Manager types the service serves in resource groups that it has no manifest for. While the service isn't running, `resource list` of one of them gets the not-started error, unless a running service serves the type, as for a type its manifest lists. A running service must serve each type it lists here as a top-level type in a resource group, and the service fails to start when it doesn't.
- `.core()` marks a service of the platform, which starts whatever you select. `--service` can't name it.
- `.listed("Azure Key Vault", Category::Security)` gives the name a person knows the service by and the category the portal's [All services](portal.md#browse-all-services) page lists it under. The category names and their order follow the [Azure product categories](https://azure.microsoft.com/products/category) page, as read in December 2026: `Analytics`, `Compute`, `DeveloperTools`, `DevOps`, `Identity`, `Integration`, `ManagementAndGovernance`, `Security`, and `Storage`, with `Other` for what Azure Double adds that no Azure category names, such as its clock. A service without it is listed by its name under **Other**.

A `Handle<T>` is a name and a type, defined once in a crate that both sides depend on, such as `MAILBOX` in the mail crate. The platform holds no mail type. A need whose type differs from what the offerer built is refused at startup.

A provider crate registers by adding this to its `Cargo.toml`, and `azure-double` adds one dependency line:

```toml
[package.metadata.azure-double]
provider = true
```

The key means the crate has a public `declaration()` function. The `azure-double` build script reads the key from each path dependency and generates a call to `<crate>::declaration()` for it, in the list its `main` passes to `azure_double::run`. It generates plain Rust and uses no macro and no unsafe code. A crate without the key is a library and never starts. The build fails, naming the crate, when a crate with the key is an optional dependency, or when a workspace crate has the key and `azure-double` has no dependency line for it. The rule is that no source file lists providers; the one dependency line in a manifest is how Cargo links the crate.

One provider, Microsoft Graph, still lives in the executable's own crate and so is listed in a frozen list in `main.rs`, with a test that fails when an entry is added. Every new provider is its own crate. The Graph module leaves the list when it becomes a crate.

A service's build function does no I/O and binds nothing. After it builds, the registry checks that every host in the provider's routes is one the declaration lists with `.hosts()` or `.endpoints()`, and fails naming the service when one isn't.

Two services may serve routes on one host, as Graph's host is shared, if no method and path matches on both. Two that serve the same route fail at startup, and the error names both services and the route.

## Select services

By default every service starts. `azure-double start --service <name>` starts only that service, the services it needs, and the platform's own, and the option can repeat. For example, `--service key-vault` also starts `directory`, whose tenants Key Vault reads, and `arm`, Resource Manager, whose checks run before Key Vault's vault routes.

Without `--service`, `start` reads the selection from the `AZURE_DOUBLE_SERVICES` environment variable, a list of service names separated by commas, such as `key-vault,mail`. Spaces around a name and empty entries are ignored, so an empty variable starts every service. Any `--service` replaces the variable instead of adding to it. When a name from the variable fails, the error says that the variable chose it.

The product includes the fault rules as a platform service. Azure DevOps is a selectable service, but its network listener still needs a [port or HTTPS origin](services/azure-devops/projects.md).

```console
$ azure-double start --service mail
```

These plans fail before any listener binds, with a message that says what to change: a name that isn't a service, a need that no service offers, two services that offer one handle name, a cycle among needs, two services that serve one route, a type listed with `.resource_types()` that the service's routes don't serve as a top-level type in a resource group, and a manifest that disagrees with its service's routes or leaves out its default resource's type.

A request for a service that isn't running gets `503` with an error that names the option that starts it: a management path of the service, a request on a host that only that service serves, and `resource list` of a resource type that the service's manifest or `.resource_types()` lists and no running service serves. The command line gives the same message.

## See what is running

`azure-double service show` and `GET /api/management/service` list the running services and why each runs, the integrations and whether each is present or absent, and the services that aren't running. `GET /api/status` on the portal carries the same report in its `providers` field, so a portal extension can read it and show nothing for a service that isn't running.

`azure-double service list` and `GET /api/management/services` list every service the build declares, running or not, ordered by category and then by title, so each category's services are together. Each entry has the service's `name`, `title`, `category`, and `summary`, whether it is `running`, the `start` option for a service that isn't running, and, for a running service, its `resourceTypes`: each top-level Resource Manager type it serves in resource groups, with the `count` of resources of that type the inventory lists. A child type, such as a Service Bus namespace's `queues`, isn't listed: Azure Double's inventory lists the top-level resources its providers register with the resource index. `azure-double resource list` and `GET /api/management/resources` list those resources across subscriptions, ordered by ID, and `--type`, or `?type=` on the request, keeps one type, compared without regard to case. Each has its `id`, `name`, `type`, `location`, `subscriptionId`, and `resourceGroup`. Both lists, and the counts, keep only a resource of a type that a running service lists in `resourceTypes`, whose ID names it directly in a resource group. A provider may also register a child resource, or a resource at subscription scope, so that deleting a resource group sees it; neither list counts or shows it. Both lists, and the counts, exclude a resource whose subscription is missing, because no tenant holds it, or is in a state that disallows reads. They check only the subscription, not whether a caller may read the resource, so they don't predict the answer to any one Resource Manager request. Removing a subscription through Directory, or setting its state to `Deleted`, takes its resources out of both, and adding it back or restoring its state returns them. This check applies to the inventory only; a data-plane request, such as a secret read from a vault, doesn't change with it. A provider adds its resources to both lists by registering them with the resource index, as [Write a provider](providers.md) describes. The portal's [All services](portal.md#browse-all-services) page shows both lists. `azure-double resource search --query <text>` and `GET /api/management/search?query=<text>` find what those lists hold whose name or ID contains the text, compared without regard to case: the services, the resource types of running services, the resources, the resource groups Resource Manager offers under its `arm.resource-groups` handle, which leaves out a group whose delete has finished, whose subscription no tenant holds, or whose subscription's state doesn't allow a read, such as `Deleted`, and the subscriptions, users, groups, and applications of each tenant in the directory, in that order, with at most `--limit` of each kind, 8 by default. Each kind comes best match first: a name equal to the text, then a name that starts with it, a name with a word that starts with it, a name that holds it, and last a match only in the ID, which is the rule the portal ranks a search provider's results by; matches that rank the same keep the order of the lists, resource groups by subscription and name, and directory objects by tenant and ID. A result never holds a password or a client secret. The portal's [search box](portal.md#search-the-local-cloud) shows them.

## What this slice leaves out

The portal has no page that shows the dependency graph, and no provider has a Cargo feature of its own.
