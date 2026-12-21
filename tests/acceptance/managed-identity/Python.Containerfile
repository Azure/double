# The Python released-client runner: azure-identity 1.27.1 with msal 1.40.0, installed from a
# hash-locked list while the image builds; the image then runs with no network.
FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY tests/acceptance/managed-identity/python/requirements-lock.txt /acceptance/requirements-lock.txt
RUN python3 -m venv /locked \
 && /locked/bin/python -m pip install --quiet --no-deps --require-hashes -r /acceptance/requirements-lock.txt \
 && /locked/bin/python -m pip check
COPY tests/acceptance/managed-identity/run_suite.py tests/acceptance/shared/suite_runner.py tests/acceptance/managed-identity/python/run.py tests/acceptance/managed-identity/tests.json tests/acceptance/managed-identity/pack.json /acceptance/
WORKDIR /acceptance
ENTRYPOINT ["/locked/bin/python", "/acceptance/run_suite.py"]
