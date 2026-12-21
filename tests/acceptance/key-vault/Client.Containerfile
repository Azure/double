FROM mcr.microsoft.com/dotnet/sdk:10.0.405@sha256:aff8e56307cc2389d1b07d60a2d9512402361d445be6e24630e1edf89ae50bcd AS dotnet
FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY --from=dotnet /usr/share/dotnet /usr/share/dotnet
COPY tests/acceptance/key-vault/requirements-lock.txt /acceptance/requirements-lock.txt
RUN python3 -m venv /locked && /locked/bin/python -m pip install --quiet --require-hashes -r /acceptance/requirements-lock.txt && /locked/bin/python -m pip check
ENV PATH=/usr/share/dotnet:/locked/bin:${PATH} DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 DOTNET_CLI_TELEMETRY_OPTOUT=1 AZURE_DOUBLE_BIN=/acceptance/product-client.py KEY_VAULT_ISSUER_DLL=/acceptance/dotnet/KeyVaultAcceptance.dll
COPY tests/acceptance/key-vault/run.py tests/acceptance/key-vault/product-client.py tests/acceptance/key-vault/run_suite.py tests/acceptance/shared/suite_runner.py tests/acceptance/key-vault/pack.json tests/acceptance/key-vault/tests.json /acceptance/
COPY dotnet /acceptance/dotnet
RUN chmod 755 /acceptance/product-client.py
WORKDIR /acceptance
ENTRYPOINT ["python3", "/acceptance/run_suite.py"]
