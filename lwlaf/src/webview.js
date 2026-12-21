(() => {
  const hooks = window.__LWLAF_HOOKS__ || {};
  const label = window.__LWLAF_LABEL__ || "main";
  const emit = (event, payload) => window.lwlaf && window.lwlaf.emit(event, { label, ...payload });
  const absolute = (value) => {
    try { return new URL(value, location.href).href; } catch (error) { return String(value); }
  };
  const near = (event, selector) => (event.target && event.target.closest ? event.target.closest(selector) : null);

  window.ipc = { postMessage: (message) => window.__lwlaf_post(JSON.stringify({ ipc: String(message) })) };

  if (hooks.pageLoad) emit("lwlaf://page-start", { url: location.href });

  if (hooks.newWindow) {
    window.open = (url, target, features) => {
      emit("lwlaf://new-window", { url: absolute(url || "about:blank"), features: features || "" });
      return null;
    };
    addEventListener("click", (event) => {
      const link = near(event, "a[target=_blank]");
      if (!link || !link.href || link.hasAttribute("download")) return;
      event.preventDefault();
      emit("lwlaf://new-window", { url: absolute(link.href), features: "" });
    }, true);
  }

  if (hooks.download) {
    addEventListener("click", async (event) => {
      const link = near(event, "a[download]");
      if (!link || !link.href) return;
      event.preventDefault();
      const url = absolute(link.href);
      const filename = link.getAttribute("download") || url.split("?")[0].split("/").pop() || "download";
      if (/^(blob|data):/.test(url)) {
        const blob = await (await fetch(url)).blob();
        const data = await new Promise((resolve) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result).split(",")[1] || "");
          reader.readAsDataURL(blob);
        });
        emit("lwlaf://download", { url: url.startsWith("blob:") ? "blob:" : url, filename, data });
      } else {
        emit("lwlaf://download", { url, filename });
      }
    }, true);
  }
})();
