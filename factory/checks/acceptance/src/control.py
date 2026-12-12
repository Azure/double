"""A control product: it listens on the product's port and closes every connection it accepts.

A required scenario whose test still passes against it never reached the product. The argument
is the port. IPv6 may be off in the namespace, so a listener that can't bind is reported, not fatal.
"""
import selectors, socket, sys

port = int(sys.argv[1])
selector = selectors.DefaultSelector()
for family, address in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")):
    try:
        listener = socket.socket(family)
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        if family == socket.AF_INET6:
            listener.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 1)
        listener.bind((address, port))
        listener.listen(64)
        selector.register(listener, selectors.EVENT_READ)
    except OSError as error:
        print(f"no control listener on {address}:{port}: {error}", file=sys.stderr, flush=True)
while True:
    for key, _ in selector.select():
        connection, _ = key.fileobj.accept()
        connection.close()
