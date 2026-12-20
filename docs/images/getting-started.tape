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
# render the recording again after either block changes.

Output getting-started.gif
Set Shell bash
Set FontSize 14
Set Width 1700
Set Height 900
Set TypingSpeed 4ms
Set Padding 14
Hide
Type "export AZURE_CORE_COLLECT_TELEMETRY=false PS1='$ ' && rm -f azure-double.tar.gz && clear"
Enter
Sleep 1s
Show
Type "# Installation: download the latest build and start it"
Enter
Type `podman rm -f --ignore double`
Enter
Sleep 2s
Type `gh release download $(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName') --repo Azure/double --pattern "*-linux-$(podman info --format '{{.Host.Arch}}').tar.gz" --output azure-double.tar.gz --clobber`
Enter
Sleep 12s
Type `podman load -i azure-double.tar.gz`
Enter
Sleep 6s
Type `podman run -d --name double --read-only --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]')"`
Enter
Sleep 4s
Type `podman logs double`
Enter
Sleep 3s
Hide
Type "clear"
Enter
Show
Type "# Usage: add a tenant, then sign in with the Azure CLI from Microsoft's image"
Enter
Type `podman exec double azure-double init --directory /tmp/seed`
Enter
Sleep 3s
Type `podman exec double azure-double tenant import --document /tmp/seed/tenant.json`
Enter
Sleep 3s
Type `podman exec double azure-double certificate export | podman run --rm -i --network container:double -e AZURE_CORE_INSTANCE_DISCOVERY=false -e REQUESTS_CA_BUNDLE=/tmp/root.pem mcr.microsoft.com/azure-cli:2.94.1 sh -c 'cat > /tmp/root.pem; az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery; az cloud set --name AzureDouble; az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none; az account list --output table'`
Enter
Sleep 1s
Wait+Screen@240s /Contoso Test +AzureDouble/
Sleep 6s
