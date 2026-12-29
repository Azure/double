# The released Azure SDK for Python client, installed from a hash-locked list while the image
# builds. The image then runs with no network.
FROM mcr.microsoft.com/azurelinux/base/python:3.12.16-2-azl3.0.20261207-amd64@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545
COPY tests/acceptance/compute-microsoft-compute/requirements-lock.txt /suite/requirements-lock.txt
RUN python3 -m venv /locked \
 && /locked/bin/python -m pip install --quiet --no-deps --require-hashes -r /suite/requirements-lock.txt \
 && /locked/bin/python -m pip check
COPY tests/acceptance/shared/suite_runner.py /suite/tests/acceptance/shared/
COPY tests/acceptance/arm/locations_product.py tests/acceptance/arm/product-client.py /suite/tests/acceptance/arm/
RUN python3 -c "from pathlib import Path; p = Path('/suite/tests/acceptance/arm/product-client.py'); p.write_text(p.read_text()); p.chmod(0o755)"
COPY tests/acceptance/compute-microsoft-compute/ /suite/tests/acceptance/compute-microsoft-compute/
ENV AZURE_DOUBLE_BIN=/suite/tests/acceptance/arm/product-client.py PYTHONDONTWRITEBYTECODE=1
ENTRYPOINT ["/locked/bin/python", "/suite/tests/acceptance/compute-microsoft-compute/run_suite.py"]
