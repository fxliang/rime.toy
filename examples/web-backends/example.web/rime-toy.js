/* Web backend ABI 1. Each update's methods retain that update's revision. */
(() => {
  "use strict";
  const listeners = new Set();
  let latest;
  window.rimeToy = Object.freeze({
    onUpdate(listener) {
      listeners.add(listener);
      if (latest) listener(latest);
      return () => listeners.delete(listener);
    }
  });
  window.chrome.webview.addEventListener("message", ({ data }) => {
    if (data.type !== "update" || data.abi_version !== 1) return;
    const revision = data.model.revision;
    const send = (type, fields) => window.chrome.webview.postMessage({ type, revision, ...fields });
    latest = Object.freeze({
      ...data,
      select: index => send("select", { index }),
      highlight: index => send("highlight", { index }),
      page: down => send("page", { down }),
      resize: (width, height) => send("resize", { width: Math.ceil(width), height: Math.ceil(height) })
    });
    for (const listener of listeners) listener(latest);
  });
})();
