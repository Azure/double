"""Start isolated product state for each released-client test."""

import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, HTTPServer
import subprocess
import tempfile
from urllib.request import ProxyHandler, build_opener


class Product:
  def __init__(self):
    self.process = None
    self.state = None
    self.ready = None

  def stop(self):
    if self.process is not None:
      self.process.terminate()
      self.process.wait(timeout=15)
      self.process.stdout.close()
      self.process = None
    if self.state is not None:
      self.state.cleanup()
      self.state = None

  def start(self, args, certificates, trust_roots):
    """Start the product with a test's own `start` arguments.

    Each `--host-certificate` argument carries only its name; `certificates` maps that name to
    the PEM certificate and key the test generated, which are written to this run's state. Each
    `--trust-root` argument likewise carries only its name, and `trust_roots` maps it to the PEM
    certificates the test wrote.
    """
    self.stop()
    if args[:1] != ["start"]:
      raise ValueError("The adapter starts the product only with a start command.")
    scratch = Path.cwd() / "target"
    scratch.mkdir(exist_ok=True)
    self.state = tempfile.TemporaryDirectory(prefix="key-vault-acceptance-", dir=scratch)
    args = list(args)
    for index, arg in enumerate(args[:-1]):
      if arg == "--host-certificate":
        name = args[index + 1]
        pem = certificates[name]
        paths = []
        for part in ("certificate", "key"):
          path = Path(self.state.name) / f"host-{index}-{part}.pem"
          path.write_text(pem[part], encoding="ascii")
          paths.append(str(path))
        args[index + 1] = f"{name}={paths[0]},{paths[1]}"
      elif arg == "--trust-root":
        path = Path(self.state.name) / f"trust-root-{index}.pem"
        path.write_text(trust_roots[args[index + 1]], encoding="ascii")
        args[index + 1] = str(path)
    env = dict(os.environ, XDG_STATE_HOME=self.state.name)
    env.pop("AZURE_DOUBLE_SEED", None)
    self.process = subprocess.Popen(
      ["/usr/local/bin/azure-double", *args], env=env, stdout=subprocess.PIPE, text=True)
    line = self.process.stdout.readline()
    if not line:
      raise RuntimeError("The product exited before publishing its endpoints.")
    ready = json.loads(line)
    with build_opener(ProxyHandler({})).open(ready["endpoints"]["portal"] + "api/status",
                                             timeout=10) as response:
      running = sorted(service["name"] for service in json.load(response)["providers"]["running"])
    services = {args[index + 1] for index, arg in enumerate(args[:-1]) if arg == "--service"}
    if "key-vault" not in services or running != sorted({"arm", "clock", "directory", "faults", *services}):
      raise RuntimeError(f"The product runs {running}, not only Key Vault and what it needs.")
    root = subprocess.check_output([
      "/usr/local/bin/azure-double", "certificate", "export"
    ], env=env, text=True)
    self.ready = {"endpoints": ready["endpoints"], "root": root}
    return self.ready


product = Product()


class Handler(BaseHTTPRequestHandler):
  def log_message(self, format, *args):
    pass

  def do_GET(self):
    self.reply(product.ready)

  def do_POST(self):
    if self.path == "/command":
      body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
      args = body["args"]
      if args[:2] != ["fault", "set"]:
        self.send_error(400)
        return
      result = subprocess.run(["/usr/local/bin/azure-double", *args],
                  capture_output=True, text=True, timeout=20)
      self.reply({"stdout": result.stdout, "stderr": result.stderr, "exit_code": result.returncode})
      return
    if self.path != "/start":
      self.send_error(404)
      return
    body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
    self.reply(product.start(body["args"], body["hostCertificates"], body["trustRoots"]))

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
