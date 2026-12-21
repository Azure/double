# Source of getting-started.gif, which docs/getting-started.md shows.
#
# Render it with VHS (https://github.com/charmbracelet/vhs) from an empty directory, so the
# downloaded archive stays out of the repository:
#
#   mkdir scratch && cd scratch && cp ../docs/images/getting-started.tape . && vhs getting-started.tape
#
# The recording runs the README's Installation block and Usage block as written, so it needs
# Podman and the GitHub CLI signed in with `gh auth login`, and it downloads the latest build and
# Microsoft's Azure CLI image. Keep each `Type` line identical to the line in the README, and
# render the recording again after either block changes. Command execution and the startup wait
# are hidden; each command's result stays visible for three seconds before the next step or loop.

Output getting-started.gif
Set Shell bash
Set FontSize 28
Set Width 1700
Set Height 900
Set Framerate 25
Set TypingSpeed 4ms
Set Padding 14
Hide
Type "export AZURE_CORE_COLLECT_TELEMETRY=false PS1='$ ' && rm -f azure-double.tar.gz && clear"
Enter
Wait@10s /\$$/
Show
Type "# Installation: download the latest build and start it"
Enter
Type `podman rm -f --ignore double`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `gh release download $(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName') --repo Azure/double --pattern "*-linux-$(podman info --format '{{.Host.Arch}}').tar.gz" --output azure-double.tar.gz --clobber`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman load -i azure-double.tar.gz`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman run -d --name double --read-only --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]')"`
Hide
Enter
Wait@240s /\$$/
Sleep 4s
Show
Sleep 3s
Type `podman logs double`
Hide
Enter
Wait+Screen@10s /Azure Double is running on this machine/
Wait@10s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type "# Usage: add a tenant, start the Azure CLI from Microsoft's image, and sign in"
Enter
Type `podman exec double azure-double init --directory /tmp/seed`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec double azure-double tenant import --document /tmp/seed/tenant.json`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman run --detach --replace --name az --network container:double -e AZURE_CORE_INSTANCE_DISCOVERY=false -e REQUESTS_CA_BUNDLE=/tmp/root.pem mcr.microsoft.com/azure-cli:2.94.1 sleep infinity`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec double azure-double certificate export | podman exec -i az sh -c 'cat > /tmp/root.pem'`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec az az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec az az cloud set --name AzureDouble`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec az az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman exec az az account list --output table`
Hide
Enter
Wait+Screen@240s /Contoso Test +AzureDouble/
Wait@10s /\$$/
Show
Sleep 3s
