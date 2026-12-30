# The client trusts only the product's installation root, which the product image creates. Build the
# product image first, name it with --build-arg PRODUCT_IMAGE=<product image>, and rebuild this image
# whenever the product image changes.
ARG PRODUCT_IMAGE
FROM ${PRODUCT_IMAGE} AS product

FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd AS build
ENV DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1
WORKDIR /src/blob
COPY tests/acceptance/storage/blob/BlobAcceptance.csproj tests/acceptance/storage/blob/packages.lock.json ./
RUN dotnet restore --locked-mode
COPY tests/acceptance/storage/blob/Program.cs ./
COPY tests/acceptance/storage/Exchanges.cs ../
RUN dotnet publish --no-restore -c Release -o /acceptance
RUN dotnet /acceptance/BlobAcceptance.dll --check-paging

FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd
ENV DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1
COPY --from=build /acceptance /acceptance
COPY --from=product /acceptance/product-root.pem /trust/product-root.pem
ENV SSL_CERT_FILE=/trust/product-root.pem
ENTRYPOINT ["dotnet", "/acceptance/BlobAcceptance.dll"]
