FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd
COPY tests/acceptance/graph /client
COPY fixture /fixture
ENV GRAPH_EXTERNAL=1 GRAPH_PRODUCT_ROOT=/fixture/product-root.pem
WORKDIR /client
RUN dotnet restore --locked-mode -p:NuGetAudit=false && dotnet publish --no-restore -o /program
ENTRYPOINT ["dotnet", "/program/Graph.Acceptance.dll"]
