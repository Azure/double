"""Start isolated product state for each released-client test."""

from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, HTTPServer
import subprocess
import tempfile

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec


VAULT = "vault.azure-double.localhost"


def vault_certificate(state, root):
  """Sign only the fixed vault name with this test's fresh installation root."""
  issuer = x509.load_pem_x509_certificate(root.encode("ascii"))
  issuer_id = issuer.extensions.get_extension_for_class(x509.SubjectKeyIdentifier).value
  pem = (state / "azure-double" / "installation-root.pem").read_bytes()
  signer = serialization.load_pem_private_key(pem, password=None)
  key = ec.generate_private_key(ec.SECP256R1())
  now = datetime.now(timezone.utc)
  leaf = (x509.CertificateBuilder()
          .subject_name(x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, VAULT)]))
          .issuer_name(issuer.subject)
          .public_key(key.public_key())
          .serial_number(x509.random_serial_number())
          .not_valid_before(now - timedelta(minutes=1))
          .not_valid_after(now + timedelta(hours=1))
          .add_extension(x509.AuthorityKeyIdentifier.from_issuer_subject_key_identifier(issuer_id),
                         critical=False)
          .add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
          .add_extension(x509.SubjectAlternativeName([x509.DNSName(VAULT)]), critical=False)
          .add_extension(x509.ExtendedKeyUsage([x509.ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
          .sign(signer, hashes.SHA256()))
  certificate = state / "vault.pem"
  certificate.write_bytes(leaf.public_bytes(serialization.Encoding.PEM))
  with tempfile.NamedTemporaryFile(dir=state, delete=False) as private:
    private.write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                    serialization.NoEncryption()))
  return f"{VAULT}={certificate},{private.name}"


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
    root = subprocess.check_output([
      "/usr/local/bin/azure-double", "certificate", "export"
    ], env=env, text=True)
    host_certificate = vault_certificate(Path(self.state.name), root)
    self.process = subprocess.Popen([
      "/usr/local/bin/azure-double", "start", "--portal-port", "0",
      "--resource-manager-port", "0", "--authority-origin", "https://localhost:0", "--graph-port", "0",
      "--key-vault-origin", f"https://{VAULT}:0", "--host-certificate", host_certificate,
      "--output", "json"
    ], env=env, stdout=subprocess.PIPE, text=True)
    line = self.process.stdout.readline()
    if not line:
      raise RuntimeError("The product exited before publishing its endpoints.")
    ready = json.loads(line)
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
