# Lists the subscriptions that the client built by the Python snippet of `azure-double cloud
# settings` reads, with no setting other than the printed ones and the application's own
# service principal in the environment. The test writes the printed snippet into printed.py,
# after the imports it needs, so the program runs only in the test's directory. Python's audit
# hook reports each name the client and its credential look up before they connect, and the
# program prints those hosts last, also when the client fails, so a run shows where the
# credential asked about the authority.
import sys

hosts = set()


def audit(event, arguments):
    if event == "socket.getaddrinfo":
        host = arguments[0]
        hosts.add(host.decode() if isinstance(host, bytes) else str(host))


sys.addaudithook(audit)

try:
    from printed import client

    for subscription in client.subscriptions.list():
        print(f"subscription: {subscription.subscription_id}", flush=True)
finally:
    print(f"hosts: {', '.join(sorted(hosts))}", flush=True)
