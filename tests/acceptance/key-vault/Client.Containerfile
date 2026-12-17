ARG SDK_IMAGE
FROM ${SDK_IMAGE} AS build
USER dev
COPY --chown=dev:dev tests/acceptance/key-vault/dotnet/ /tmp/harness/
WORKDIR /tmp/harness
RUN . /etc/os-release && test "$ID:$VERSION_ID" = azurelinux:4.0 && \
    dotnet restore --locked-mode --source /nuget-packages && \
    dotnet build --no-restore --output /tmp/client/dotnet && \
    mkdir -m 700 /tmp/client/target

FROM ${SDK_IMAGE}
USER dev
ENV AZURE_DOUBLE_BIN=/acceptance/product-client.py KEY_VAULT_ISSUER_DLL=/acceptance/dotnet/KeyVaultAcceptance.dll
COPY tests/acceptance/key-vault/requirements-lock.txt /acceptance/requirements-lock.txt
COPY tests/acceptance/key-vault/run.py tests/acceptance/key-vault/run_suite.py tests/acceptance/key-vault/pack.json tests/acceptance/key-vault/tests.json /acceptance/
COPY --chmod=0755 tests/acceptance/key-vault/product-client.py /acceptance/product-client.py
COPY --from=build --chown=dev:dev /tmp/client/ /acceptance/
WORKDIR /acceptance
RUN test -w target && /locked/bin/python -I -c 'from pathlib import Path; import sys; sys.exit(Path("/locked-requirements.txt").read_text() != Path("requirements-lock.txt").read_text())' && \
    /locked/bin/python -m pip check && ! command -v azure-double
ENTRYPOINT ["/locked/bin/python", "/acceptance/run_suite.py"]
