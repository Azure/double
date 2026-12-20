ARG AZURE_LINUX_IMAGE
FROM ${AZURE_LINUX_IMAGE}
ARG PYTHON_VERSION
ARG RUNTIME_IMAGE

RUN tdnf install -y python3-${PYTHON_VERSION} && tdnf clean all
ADD azure-cli.tar.gz /opt/azure-cli/
COPY licenses/ /usr/share/licenses/azure-cli-bundled/
ENV AZ_PYTHON=/usr/bin/python3 \
    PATH=/opt/azure-cli/bin:/usr/local/bin:/usr/bin:/bin \
    HOME=/tmp \
    PYTHONDONTWRITEBYTECODE=1 \
    AZURE_CORE_COLLECT_TELEMETRY=no \
    AZURE_CORE_CHECK_VERSION=false \
    AZURE_AUTO_UPGRADE_ENABLE=no \
    AZURE_AUTO_UPGRADE_PROMPT=no \
    AZURE_EXTENSION_USE_DYNAMIC_INSTALL=no
LABEL org.azure.double.runtime=${RUNTIME_IMAGE}
