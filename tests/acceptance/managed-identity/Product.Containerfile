# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. The managed identity listener binds port 80 at the link-local address
# the acceptance check adds to the run's loopback interface, so the product runs as root inside
# that network namespace, which has no route off the host.
#
# The image creates the product's installation root, which issues the Key Vault listener's
# certificate, in a fixed state folder, and exports it to /acceptance/product-root.pem. The .NET
# client image copies that file from this image and trusts only that root.
FROM mcr.microsoft.com/azurelinux/core:4-2026122201@sha256:52b703b16f917620c0d131d74d11921c31961371df87572b635575fa616d32e1
ENV XDG_STATE_HOME=/var/lib/managed-identity-acceptance
COPY azure-double /usr/local/bin/azure-double
RUN chmod 755 /usr/local/bin/azure-double \
 && mkdir -m 0700 /var/lib/managed-identity-acceptance \
 && mkdir -m 0755 /acceptance \
 && /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
