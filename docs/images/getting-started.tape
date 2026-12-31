# Source of getting-started.gif, which docs/getting-started.md shows.
#
# Render it with VHS (https://github.com/charmbracelet/vhs) from an empty directory:
#
#   mkdir scratch && cd scratch && cp ../docs/images/getting-started.tape . && vhs getting-started.tape
#
# The recording runs Replace an Existing Container in docs/container-image.md, then Add a
# Test Tenant and Sign In with the Azure CLI Container in docs/getting-started.md. It needs
# Podman and pulls the latest release and Microsoft's Azure CLI image. Keep each command's
# `Type` line identical to the line in those guides, and render again after a command
# changes. Command execution and the startup wait are hidden; each command's result stays
# visible for three seconds before the next step or loop. A hidden `clear` separates the Usage
# steps, because the recorder stalls when output scrolls the screen.

Output getting-started.gif
Set Shell bash
Set FontSize 28
Set Width 1700
Set Height 900
Set Framerate 25
Set TypingSpeed 4ms
Set Padding 14
Hide
Type "export AZURE_CORE_COLLECT_TELEMETRY=false PS1='$ ' && clear"
Enter
Wait@10s /\$$/
Show
Type "# Installation: pull the latest release and start it"
Enter
Type `podman rm -f --ignore double`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Type `podman run -d --name double --read-only --pull=newer -p 127.0.0.1:7400-7404:7400-7404 ghcr.io/azure/double:latest`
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
Hide
Type "clear"
Enter
Show
Type `podman exec double azure-double tenant import --document /tmp/seed/tenant.json`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman run --detach --replace --name az --network container:double -e AZURE_CORE_INSTANCE_DISCOVERY=false -e REQUESTS_CA_BUNDLE=/tmp/root.pem mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a sleep infinity`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman exec double azure-double certificate export | podman exec -i az sh -c 'cat > /tmp/root.pem'`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman exec az az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman exec az az cloud set --name AzureDouble`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman exec az az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none`
Hide
Enter
Wait@240s /\$$/
Show
Sleep 3s
Hide
Type "clear"
Enter
Show
Type `podman exec az az account list --output table`
Hide
Enter
Wait+Screen@240s /Contoso Test +AzureDouble/
Wait@10s /\$$/
Show
Sleep 3s
