ARG SDK_IMAGE
FROM ${SDK_IMAGE}
USER dev
WORKDIR /tmp
COPY tests/acceptance/key-vault/requirements-lock.txt /acceptance/requirements-lock.txt
RUN . /etc/os-release && test "$ID:$VERSION_ID" = azurelinux:4.0 && \
    /locked/bin/python -I -c 'from pathlib import Path; import sys, cryptography.x509; sys.exit(Path("/locked-requirements.txt").read_text() != Path("/acceptance/requirements-lock.txt").read_text())'
COPY --chmod=0755 azure-double /usr/local/bin/azure-double
COPY tests/acceptance/key-vault/product.py /acceptance/product.py
ENTRYPOINT ["/locked/bin/python", "-I", "/acceptance/product.py"]
