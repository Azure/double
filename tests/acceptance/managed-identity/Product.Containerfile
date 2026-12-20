# The product: the azure-double executable built for Azure Linux 4 from this commit, placed at the
# root of the build context. The managed identity listener binds port 80 at the link-local address
# the acceptance check adds to the run's loopback interface, so the product runs as root inside
# that network namespace, which has no route off the host.
#
# The image creates the product's installation root, which issues the Key Vault listener's
# certificate, in a fixed state folder, and exports it to /acceptance/product-root.pem. The .NET
# client image copies that file from this image and trusts only that root.
FROM mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5
ENV XDG_STATE_HOME=/var/lib/managed-identity-acceptance
COPY azure-double /usr/local/bin/azure-double
RUN chmod 755 /usr/local/bin/azure-double \
 && mkdir -m 0700 /var/lib/managed-identity-acceptance \
 && mkdir -m 0755 /acceptance \
 && /usr/local/bin/azure-double certificate export > /acceptance/product-root.pem
ENTRYPOINT ["/usr/local/bin/azure-double"]
