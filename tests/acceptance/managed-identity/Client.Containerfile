# The .NET released-client runner: Azure.Identity 1.21.0 with MSAL.NET 4.93.0, and
# Azure.Security.KeyVault.Secrets 4.12.0. The locked restore reads the package feed while the image
# builds; the image then runs with no network.
#
# The Key Vault case trusts only the product's installation root, which the product image creates.
# Build the product image first and name it with --build-arg PRODUCT_IMAGE=<product image>, and
# rebuild this image whenever the product image changes.
#
# The runner, run_suite.py, uses the loop the acceptance suites share, so the image runs the .NET
# tests from the pinned Azure Linux Python image with the .NET runtime copied in, as the Key Vault
# suite's client image does.
ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd AS build
ENV DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1
COPY tests/acceptance/managed-identity/dotnet /acceptance/dotnet
RUN dotnet restore /acceptance/dotnet/ManagedIdentityAcceptance.csproj --locked-mode \
 && dotnet build /acceptance/dotnet/ManagedIdentityAcceptance.csproj --no-restore -c Release -o /acceptance/bin

FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY --from=build /usr/share/dotnet /usr/share/dotnet
ENV PATH=/usr/share/dotnet:${PATH} DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1
COPY --from=product /acceptance/product-root.pem /acceptance/product-root.pem
COPY --from=build /acceptance/bin /acceptance/bin
COPY tests/acceptance/managed-identity/run_suite.py tests/acceptance/shared/suite_runner.py tests/acceptance/managed-identity/tests.json tests/acceptance/managed-identity/pack.json /acceptance/
WORKDIR /acceptance
ENTRYPOINT ["python3", "/acceptance/run_suite.py"]
