"""Start the packaged product with fresh state for each launch a location test asks for.

The client images hold no product. Their `product-client.py` sends each `azure-double start` and
`azure-double certificate export` command here, and tells this adapter when a test stops the product.
"""

from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
import subprocess
import tempfile

BINARY = "/usr/local/bin/azure-double"


class Product:
    def __init__(self):
        self.process = None
        self.state = None
        self.root = None

    def stop(self):
        if self.process is not None:
            self.process.terminate()
            self.process.wait(timeout=15)
            self.process.stdout.close()
            self.process = None
        if self.state is not None:
            self.state.cleanup()
            self.state = None
        self.root = None

    def start(self, args):
        self.stop()
        self.state = tempfile.TemporaryDirectory(prefix="arm-acceptance-")
        env = {"PATH": os.environ["PATH"], "HOME": self.state.name, "XDG_STATE_HOME": self.state.name}
        self.process = subprocess.Popen([BINARY, *args], env=env, stdout=subprocess.PIPE, text=True)
        ready = self.process.stdout.readline()
        if not ready:
            raise RuntimeError("The product exited before publishing its endpoints.")
        self.root = subprocess.check_output([BINARY, "certificate", "export"], env=env, text=True)
        return json.loads(ready)


product = Product()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def do_GET(self):
        self.reply({"root": product.root})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/start" and body["args"][:1] == ["start"]:
            self.reply(product.start(body["args"]))
        elif self.path == "/stop":
            product.stop()
            self.reply({})
        else:
            self.send_error(400)

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


try:
    HTTPServer(("127.0.0.1", 18445), Handler).serve_forever()
finally:
    product.stop()
