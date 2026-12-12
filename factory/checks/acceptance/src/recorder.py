"""Answers DNS lookups in the product's network namespace and logs each one as a JSON line.

Suite host names resolve to 127.0.0.1, every other name is reported as not existing, and
nothing is forwarded. The check runs this with `python3 -c` and the suite's hosts as arguments.
"""
import json, socket, sys

hosts = {name.lower().rstrip(".") for name in sys.argv[1:]}
server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
server.bind(("127.0.0.1", 53))
while True:
    query, client = server.recvfrom(512)
    try:
        labels, end = [], 12
        while query[end]:
            labels.append(query[end + 1 : end + 1 + query[end]].decode("ascii", "replace"))
            end += 1 + query[end]
        kind = int.from_bytes(query[end + 1 : end + 3], "big")
    except IndexError:
        continue
    name = ".".join(labels).lower()
    known, address = name in hosts, name in hosts and kind == 1
    answer = "127.0.0.1" if address else "no address" if known else "not found"
    print(json.dumps({"name": name, "type": kind, "answer": answer}), flush=True)
    flags = b"\x81\x80" if known else b"\x81\x83"
    counts = b"\x00\x01" + (b"\x00\x01" if address else b"\x00\x00") + b"\x00" * 4
    record = b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04\x7f\x00\x00\x01" if address else b""
    server.sendto(query[:2] + flags + counts + query[12 : end + 5] + record, client)
