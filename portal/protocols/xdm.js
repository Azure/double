// XDM, the Azure DevOps extension SDK's protocol between an extension's frame and the page that
// hosts it: method calls carried by window.postMessage. The host page answers the extension's
// DevOps.HostControl and DevOps.ServiceManager calls.
// The published SDK ships XDM separately but exports only its client entry point.
import { channelManager } from "../node_modules/azure-devops-extension-sdk/esm/XDM.js";

// Opens a channel to the extension in `frame`, answers its calls, and loads `uri` into the frame.
// `handshake()` gives the context the extension receives, `accessToken()` the token it asks for,
// and `service(id)` the host service with that ID, or nothing when the host has none. `loaded`
// and `failed` report how the extension loaded. Returns the channel, for `disconnect`.
export function connect(frame, uri, { handshake, accessToken, service, loaded, failed }) {
  const frameOrigin = new URL(uri).origin;
  if (frameOrigin === location.origin) throw new Error("Extension assets must use the separate DevOps listener, not the management portal's origin.");
  const channel = channelManager.addChannel(frame.contentWindow, frameOrigin);
  const registry = channel.getObjectRegistry();
  registry.register("DevOps.HostControl", {
    initialHandshake(options) {
      if (options?.loaded !== false) loaded();
      return handshake();
    },
    getAccessToken() {
      return { token: accessToken() };
    },
    getAppToken() { throw new Error("Azure Double doesn't issue extension app tokens."); },
    notifyLoadSucceeded: loaded,
    notifyLoadFailed(why) { failed(new Error(`The extension could not load: ${String(why)}`)); },
    resize() {},
  });
  registry.register("DevOps.ServiceManager", {
    getService(id) {
      const found = service(id);
      if (found) return found;
      throw new Error(`Unsupported local extension host service: ${id}`);
    },
  });
  frame.src = uri;
  return channel;
}

// Closes a channel `connect` opened.
export function disconnect(channel) {
  channelManager.removeChannel(channel);
}
