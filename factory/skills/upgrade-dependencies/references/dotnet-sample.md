# .NET Sample

Update the NuGet packages of the Contoso Expenses sample in `samples/contoso-dotnet/`.

- List releases with `dotnet list package --outdated` in each project, and update each group with `dotnet add package <package> --version <version>`. The list ignores the cooldown, so check each version's `published` date on nuget.org, and skip a release that is still in the cooldown.
- Regenerate each `packages.lock.json` with `dotnet restore --force-evaluate`. NuGet resolves the lowest version each range allows, so when the restore moves a package that the update doesn't name to an older version, hold the update back and report it.
- Checks: `cargo xtask sample contoso-dotnet test` and `cargo xtask sample contoso-dotnet infra`, as the [sample page](../../../../docs/samples/contoso-dotnet.md) describes.
- A major upgrade moves a package to a new major version.
