FROM sha256:e9cabeb4261104a809e98db7386f98ce022f0e34d49ed3ff58fb8fd09d341d30
COPY tests/acceptance/graph /client
COPY fixture /fixture
ENV GRAPH_EXTERNAL=1 GRAPH_PRODUCT_ROOT=/fixture/product-root.pem
WORKDIR /client
RUN dotnet restore --locked-mode -p:RestoreSources= -p:NuGetAudit=false && dotnet publish --no-restore -o /program
ENTRYPOINT ["dotnet", "/program/Graph.Acceptance.dll"]
