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

  def start(self):
    self.stop()
    scratch = Path.cwd() / "target"
    scratch.mkdir(exist_ok=True)
    self.state = tempfile.TemporaryDirectory(prefix="key-vault-acceptance-", dir=scratch)
    env = dict(os.environ, XDG_STATE_HOME=self.state.name)
    env.pop("AZURE_DOUBLE_SEED", None)
    self.process = subprocess.Popen([
      "/usr/local/bin/azure-double", "start", "--portal-port", "0",
      "--resource-manager-port", "0", "--authority-port", "0", "--graph-port", "0",
      "--key-vault-origin", "https://localhost:18444", "--service", "key-vault",
      "--output", "json"
    ], env=env, stdout=subprocess.PIPE, text=True)
    line = self.process.stdout.readline()
    if not line:
      raise RuntimeError("The product exited before publishing its endpoints.")
    ready = json.loads(line)
    with build_opener(ProxyHandler({})).open(ready["endpoints"]["portal"] + "api/status",
                                             timeout=10) as response:
      running = sorted(service["name"] for service in json.load(response)["providers"]["running"])
    if running != ["clock", "directory", "faults", "key-vault"]:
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
    self.reply(product.start())

  def reply(self, value):
    body = json.dumps(value).encode()
    self.send_response(200)
    self.send_header("Content-Type", "application/json")
    self.send_header("Content-Length", str(len(body)))
    self.end_headers()
    self.wfile.write(body)


try:
  product.start()
  HTTPServer(("127.0.0.1", 18445), Handler).serve_forever()
finally:
  product.stop()
