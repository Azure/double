FROM mcr.microsoft.com/dotnet/sdk@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd AS dotnet
FROM sha256:aa01c5520202c108011a6f34a52e6deb4368c40c6094a71c7dcfe74c72819a33
COPY --from=dotnet /usr/share/dotnet /usr/share/dotnet
ENV PATH=/usr/share/dotnet:${PATH} DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 AZURE_DOUBLE_BIN=/acceptance/product-client.py KEY_VAULT_ISSUER_DLL=/acceptance/dotnet/KeyVaultAcceptance.dll
COPY tests/acceptance/key-vault/run.py tests/acceptance/key-vault/product-client.py tests/acceptance/key-vault/run_suite.py tests/acceptance/key-vault/pack.json tests/acceptance/key-vault/tests.json /acceptance/
COPY dotnet /acceptance/dotnet
RUN chmod 755 /acceptance/product-client.py
WORKDIR /acceptance
ENTRYPOINT ["python3", "/acceptance/run_suite.py"]
