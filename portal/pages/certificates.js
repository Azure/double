// The certificate list of an application's editor: the keyCredentials the application holds, and a
// file picker that adds a public certificate in its Microsoft Graph keyCredential shape. A private
// key is refused before anything is sent; the directory service fills in the thumbprint on save.

import { busy, field, h, table, uuid } from "./api.js";

const PEM = /-----BEGIN CERTIFICATE-----[\s\S]+?-----END CERTIFICATE-----/;
const PRIVATE = /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----/;

// The SHA-1 thumbprint as Windows and Azure show it, from customKeyIdentifier, which holds it as base64.
function thumbprint(base64) {
  try {
    return [...atob(base64)].map((byte) => byte.charCodeAt(0).toString(16).padStart(2, "0")).join("").toUpperCase();
  } catch {
    return base64;
  }
}

function base64(bytes) {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

export function certificates(initial) {
  let list = structuredClone(initial);
  const added = new Set();
  const shown = h("div", {});
  const status = h("div", { role: "status", className: "result notice", "aria-live": "polite" });
  const picker = h("input", { type: "file", accept: ".pem,.crt,.cer,.der" });
  const element = h("fieldset", {}, h("legend", {}, "Certificates"), shown,
    field("Add a certificate", picker, "A public certificate file: PEM (.pem, .crt) or DER (.cer). Never a private key."), status);
  const changed = () => element.dispatchEvent(new Event("change", { bubbles: true }));

  function render() {
    if (list.length === 0) {
      shown.replaceChildren(h("p", {}, "No certificates."));
      return;
    }
    const listed = table("Certificates", ["Name", "Key ID", "Thumbprint", "Usage", "Actions"], list.map((credential) => [
      credential.displayName ?? "", credential.keyId ?? "",
      credential.customKeyIdentifier ? thumbprint(credential.customKeyIdentifier) : added.has(credential.keyId) ? "Shown after you save" : "",
      credential.usage ?? "", removal(credential)]));
    listed.caption.className = "visually-hidden";
    shown.replaceChildren(listed);
  }

  function removal(credential) {
    const name = credential.displayName || credential.keyId;
    const button = h("button", { type: "button", "aria-label": `Remove ${name}` }, "Remove");
    button.addEventListener("click", () => {
      list = list.filter((entry) => entry !== credential);
      render();
      status.replaceChildren(`Removed ${name}. Save to delete it.`);
      status.dataset.outcome = "ok";
      picker.focus();
      changed();
    });
    return h("td", {}, button);
  }

  async function add(file) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const text = new TextDecoder().decode(bytes);
    if (PRIVATE.test(text)) {
      throw new Error(`${file.name} holds a private key. Add only the public certificate; Azure Double never needs the private key.`);
    }
    const pem = PEM.exec(text);
    if (!pem && bytes[0] !== 0x30) {
      throw new Error(`${file.name} isn't a certificate. Choose a PEM (.pem, .crt) or DER (.cer) certificate file.`);
    }
    const keyId = uuid();
    list.push({ keyId, type: "AsymmetricX509Cert", usage: "Verify", displayName: file.name, key: pem ? `${pem[0]}\n` : base64(bytes) });
    added.add(keyId);
    render();
    changed();
    return `Added ${file.name} with key ID ${keyId}. Save to upload it.`;
  }

  picker.addEventListener("change", () => {
    const [file] = picker.files;
    if (!file) return;
    void busy(status, async () => {
      try {
        return await add(file);
      } finally {
        picker.value = "";
      }
    });
  });
  render();
  return {
    element,
    read: () => structuredClone(list),
    // Shows the credentials as saved, with the thumbprints the directory service filled in.
    reset(next) {
      list = structuredClone(next);
      added.clear();
      status.replaceChildren();
      delete status.dataset.outcome;
      render();
    },
  };
}
