// The frontend side of LwLaF, put into every page before its own scripts. The surface (webview or headless)
// supplies window.__lwlaf_post and calls lwlaf.__resolve / lwlaf.__event. Tauri 2 and Electron renderer names are
// set up as well, so apps written for those move over unchanged.

(() => {
  const pending = new Map();
  const listeners = new Map();
  let next = 1;
  const post = (message) => window.__lwlaf_post(JSON.stringify(message));
  // Bytes cross the bridge as `{__raw: base64}` in both directions.
  const toBase64 = (bytes) => {
    let text = "";
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(text);
  };
  const fromBase64 = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0)).buffer;
  const lwlaf = {
    invoke(cmd, args = {}, options) {
      if (args instanceof ArrayBuffer || ArrayBuffer.isView(args)) {
        const bytes = args instanceof ArrayBuffer ? new Uint8Array(args) : new Uint8Array(args.buffer, args.byteOffset, args.byteLength);
        args = { __raw: toBase64(bytes), __headers: (options && options.headers) || {} };
      }
      return new Promise((resolve, reject) => {
        const id = next++;
        pending.set(id, { resolve, reject });
        post({ id, cmd, args });
      });
    },
    listen(event, callback) {
      if (!listeners.has(event)) listeners.set(event, new Set());
      listeners.get(event).add(callback);
      return () => listeners.get(event).delete(callback);
    },
    emit(event, payload = null) {
      post({ event, payload });
    },
    __resolve(id, ok, value) {
      const waiting = pending.get(id);
      if (!waiting) return;
      pending.delete(id);
      if (ok && value && typeof value.__raw === "string") value = fromBase64(value.__raw);
      ok ? waiting.resolve(value) : waiting.reject(new Error(value));
    },
    __event(event, payload) {
      for (const callback of listeners.get(event) || []) {
        try { callback({ event, payload }); } catch (error) { console.error(error); }
      }
    },
  };
  Object.defineProperty(window, "lwlaf", { value: Object.freeze(lwlaf) });
  // Tauri's `Channel`: passed as an argument, it receives what the command sends back while it runs.
  class Channel {
    constructor(onmessage = () => {}) {
      this.id = `${Date.now().toString(36)}${Math.random().toString(36).slice(2)}`;
      this.onmessage = onmessage;
      lwlaf.listen(`lwlaf://channel/${this.id}`, (e) => this.onmessage(e.payload));
    }

    toJSON() {
      return `__CHANNEL__:${this.id}`;
    }
  }
  const listen = (event, callback) => Promise.resolve(lwlaf.listen(event, callback));
  const once = (event, callback) => {
    const stop = lwlaf.listen(event, (e) => { stop(); callback(e); });
    return Promise.resolve(stop);
  };
  const call = (name) => (args = {}) => lwlaf.invoke(`lwlaf:${name}`, args);
  const label = window.__LWLAF_LABEL__ || "main";

  // Tauri's drag regions: a press moves the window, a double press maximizes it.
  window.addEventListener("mousedown", (e) => {
    if (e.button !== 0 || !(e.target instanceof Element) || !e.target.hasAttribute("data-tauri-drag-region")) return;
    e.preventDefault();
    lwlaf.invoke(`lwlaf:window.${e.detail === 2 ? "toggleMaximize" : "startDragging"}`, { label }).catch((error) => console.error(error));
  });

  // One window by label, shaped like Tauri's Window / WebviewWindow.
  const windowOf = (name) => {
    const op = (cmd, extra = {}) => lwlaf.invoke(`lwlaf:window.${cmd}`, { label: name, ...extra });
    const size = (s) => ({ width: s.width, height: s.height });
    return {
      label: name,
      setTitle: (title) => op("setTitle", { title }),
      title: () => op("title"),
      close: () => op("close"),
      destroy: () => op("close"),
      show: () => op("show"),
      hide: () => op("hide"),
      setFocus: () => op("focus"),
      minimize: () => op("minimize"),
      maximize: () => op("maximize"),
      unmaximize: () => op("unmaximize"),
      toggleMaximize: () => op("toggleMaximize"),
      startDragging: () => op("startDragging"),
      setDecorations: (on) => op("setDecorations", { on }),
      setFullscreen: (on) => op("setFullscreen", { on }),
      isFullscreen: () => op("isFullscreen"),
      isMaximized: () => op("isMaximized"),
      isMinimized: () => op("isMinimized"),
      isVisible: () => op("isVisible"),
      isFocused: () => op("isFocused"),
      setAlwaysOnTop: (on) => op("setAlwaysOnTop", { on }),
      setSize: (s) => op("setSize", size(s)),
      setPosition: (p) => op("setPosition", { x: p.x, y: p.y }),
      innerSize: () => op("size"),
      outerSize: () => op("size"),
      innerPosition: () => op("position"),
      outerPosition: () => op("position"),
      navigate: (url) => op("navigate", { url }),
      listen: (event, callback) => listen(event, callback),
      once: (event, callback) => once(event, callback),
      emit: (event, payload) => lwlaf.invoke("lwlaf:event.emit", { event, payload }),
      emitTo: (target, event, payload) => lwlaf.invoke("lwlaf:event.emitTo", { target, event, payload }),
      onResized: (callback) => listen("tauri://resize", callback),
      onCloseRequested: (callback) => listen("tauri://close-requested", callback),
    };
  };
  function WebviewWindow(name, options = {}) {
    const win = windowOf(name);
    lwlaf.invoke("lwlaf:window.create", { ...options, label: name })
      .then(() => lwlaf.__event("tauri://created", { label: name }))
      .catch((error) => lwlaf.__event("tauri://error", String(error)));
    return win;
  }
  WebviewWindow.getByLabel = async (name) => ((await call("window.list")()).includes(name) ? windowOf(name) : null);
  const getAllWindows = async () => (await call("window.list")()).map(windowOf);
  const windowApi = { getCurrentWindow: () => windowOf(label), getCurrentWebviewWindow: () => windowOf(label), getAllWindows, getAllWebviewWindows: getAllWindows, Window: WebviewWindow, WebviewWindow };

  // A child program from the window's shell scope.
  class Command {
    constructor(program, args = [], sidecar = false) {
      Object.assign(this, { program, args, sidecar, listeners: { stdout: [], stderr: [], close: [] } });
      const on = (kind) => ({ on: (name, callback) => name === "data" && this.listeners[kind].push(callback) });
      this.stdout = on("stdout");
      this.stderr = on("stderr");
    }
    static create(program, args) { return new Command(program, args); }
    static sidecar(program, args) { return new Command(program, args, true); }
    on(name, callback) { if (name === "close") this.listeners.close.push(callback); return this; }
    execute() { return call("shell.execute")({ program: this.program, args: this.args, sidecar: this.sidecar }); }
    async spawn() {
      const pid = await call("shell.spawn")({ program: this.program, args: this.args, sidecar: this.sidecar });
      const stop = lwlaf.listen("lwlaf://process", ({ payload }) => {
        if (payload.pid !== pid) return;
        if (payload.kind === "exit") { stop(); this.listeners.close.forEach((f) => f({ code: payload.code })); }
        else (this.listeners[payload.kind] || []).forEach((f) => f(payload.data));
      });
      return { pid, write: (data) => call("shell.write")({ pid, data }), kill: () => call("shell.kill")({ pid }) };
    }
  }

  const shortcuts = new Map();
  lwlaf.listen("lwlaf://shortcut", ({ payload }) => { const f = shortcuts.get(payload.shortcut); if (f) f(payload); });

  window.__TAURI__ = {
    core: { invoke: lwlaf.invoke, Channel },
    event: {
      listen,
      once,
      emit: (event, payload) => Promise.resolve(lwlaf.emit(event, payload)),
      emitTo: (target, event, payload) => lwlaf.invoke("lwlaf:event.emitTo", { target, event, payload }),
    },
    window: windowApi,
    webviewWindow: windowApi,
    webview: {
      getCurrentWebview: () => ({
        onDragDropEvent: (callback) => {
          const stops = ["enter", "over", "drop", "leave"].map((type) => lwlaf.listen(`tauri://drag-${type}`, ({ payload }) => callback({ payload: { type, ...payload } })));
          return Promise.resolve(() => stops.forEach((stop) => stop()));
        },
      }),
    },
    app: { getVersion: call("app.version"), getName: call("app.name") },
    dialog: {
      open: (options = {}) => call("dialog.open")({ options }),
      save: (options = {}) => call("dialog.save")({ options }),
      message: (message, options = {}) => call("dialog.message")({ message, options: typeof options === "string" ? { title: options } : options }),
      ask: (message, options = {}) => call("dialog.ask")({ message, options: typeof options === "string" ? { title: options } : options }),
      confirm: (message, options = {}) => call("dialog.confirm")({ message, options: typeof options === "string" ? { title: options } : options }),
    },
    clipboardManager: {
      readText: call("clipboard.readText"),
      writeText: (text) => call("clipboard.writeText")({ text }),
      readImage: call("clipboard.readImage"),
      writeImage: (image) => call("clipboard.writeImage")(image),
      clear: call("clipboard.clear"),
    },
    notification: {
      sendNotification: (options) => call("notification.send")(typeof options === "string" ? { title: options } : options),
      isPermissionGranted: call("notification.isPermissionGranted"),
      requestPermission: call("notification.requestPermission"),
    },
    shell: { open: (path) => call("shell.open")({ path }), Command },
    globalShortcut: {
      register: async (shortcut, handler) => {
        for (const one of [].concat(shortcut)) shortcuts.set(one, handler);
        return call("shortcut.register")(Array.isArray(shortcut) ? { shortcuts: shortcut } : { shortcut });
      },
      unregister: async (shortcut) => {
        for (const one of [].concat(shortcut)) shortcuts.delete(one);
        return call("shortcut.unregister")(Array.isArray(shortcut) ? { shortcuts: shortcut } : { shortcut });
      },
      unregisterAll: () => { shortcuts.clear(); return call("shortcut.unregisterAll")(); },
      isRegistered: (shortcut) => call("shortcut.isRegistered")({ shortcut }),
    },
    cli: { getMatches: call("cli.matches") },
    process: { exit: (code = 0) => call("process.exit")({ code }), relaunch: call("process.relaunch") },
    deepLink: {
      getCurrent: call("deepLink.getCurrent"),
      onOpenUrl: (callback) => listen("deep-link://new-url", ({ payload }) => callback(payload)),
      register: (scheme) => call("deepLink.register")({ scheme }),
    },
    updater: {
      check: async () => {
        const found = await call("updater.check")();
        return found && { ...found, available: true, downloadAndInstall: () => call("updater.install")(found), install: () => call("updater.install")(found) };
      },
    },
    menu: {
      setAppMenu: (items) => call("menu.set")({ items }),
      popup: (items) => call("menu.popup")({ items }),
      onMenuEvent: (callback) => listen("lwlaf://menu", ({ payload }) => callback(payload.id)),
    },
    tray: {
      setTray: (tray) => call("tray.set")(tray),
      removeTray: call("tray.remove"),
      onTrayEvent: (callback) => listen("lwlaf://tray", ({ payload }) => callback(payload)),
    },
  };
  // What the `@tauri-apps/api` package talks to, so a frontend bundled with it runs unchanged.
  const callbacks = new Map();
  const events = new Map();
  let callbackId = 1;
  const transformCallback = (callback, once = false) => {
    const id = callbackId++;
    callbacks.set(id, (data) => { if (once) callbacks.delete(id); return callback && callback(data); });
    return id;
  };
  const channels = new Set();
  // A channel the package made travels as `__CHANNEL__:<callback id>`; its messages arrive numbered.
  const watch = (value, depth = 0) => {
    if (!value || typeof value !== "object" || depth > 4 || ArrayBuffer.isView(value)) return;
    const text = typeof value.toJSON === "function" ? value.toJSON() : null;
    const match = typeof text === "string" && /^__CHANNEL__:(\d+)$/.exec(text);
    if (match) {
      const id = Number(match[1]);
      if (channels.has(id) || !callbacks.has(id)) return;
      channels.add(id);
      let index = 0;
      lwlaf.listen(`lwlaf://channel/${id}`, (e) => callbacks.get(id)?.({ message: e.payload, index: index++ }));
      return;
    }
    for (const inner of Object.values(value)) watch(inner, depth + 1);
  };
  const invoke = (cmd, args = {}, options) => {
    if (cmd === "plugin:event|listen") {
      const id = transformCallback(null);
      events.set(id, lwlaf.listen(args.event, (e) => callbacks.get(args.handler)?.({ event: args.event, id, payload: e.payload })));
      return Promise.resolve(id);
    }
    if (cmd === "plugin:event|unlisten") {
      events.get(args.eventId)?.();
      events.delete(args.eventId);
      return Promise.resolve();
    }
    if (cmd === "plugin:event|emit") return lwlaf.invoke("lwlaf:event.emit", args);
    if (cmd === "plugin:event|emit_to") {
      const target = typeof args.target === "string" ? args.target : args.target && args.target.label;
      return lwlaf.invoke(target ? "lwlaf:event.emitTo" : "lwlaf:event.emit", { ...args, target });
    }
    watch(args);
    return lwlaf.invoke(cmd, args, options);
  };
  window.__TAURI_INTERNALS__ = {
    invoke,
    transformCallback,
    unregisterCallback: (id) => callbacks.delete(id),
    runCallback: (id, data) => callbacks.get(id)?.(data),
    convertFileSrc: (path, protocol = "asset") => `${protocol}://localhost/${encodeURIComponent(path)}`,
    metadata: { currentWindow: { label }, currentWebview: { label, windowLabel: label.split("/")[0] } },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  const one = (values) => (values.length === 1 ? values[0] : values);
  window.ipcRenderer = {
    invoke: (channel, ...values) => lwlaf.invoke(channel, one(values)),
    send: (channel, ...values) => lwlaf.emit(channel, one(values)),
    on: (channel, callback) => lwlaf.listen(channel, (e) => callback(e, e.payload)),
  };

  // Where the system has no menu bar of its own for the window (Linux), the page draws the menus it is sent.
  let open = null;
  const closeMenu = () => { if (open) { open.remove(); open = null; } };
  const picked = (id) => { closeMenu(); if (id) lwlaf.emit("lwlaf://menu", { id, window: label }); };
  const style = "font:13px system-ui,sans-serif;background:#f6f6f6;color:#222;border:1px solid #bbb;box-shadow:0 2px 8px #0003;padding:4px 0;position:fixed;z-index:2147483647;min-width:160px";
  const list = (items, x, y) => {
    const box = document.createElement("div");
    box.setAttribute("style", `${style};left:${x}px;top:${y}px`);
    for (const item of items) {
      const row = document.createElement("div");
      if (item.separator) { row.setAttribute("style", "border-top:1px solid #ccc;margin:4px 0"); box.append(row); continue; }
      const enabled = item.enabled !== false;
      row.textContent = `${item.checked ? "\u2713 " : ""}${item.text || item.label || ""}${item.items && item.items.length ? "  \u25B8" : ""}`;
      row.setAttribute("style", `padding:4px 16px;cursor:default;white-space:nowrap;${enabled ? "" : "opacity:.5"}`);
      row.onmouseenter = () => { row.style.background = enabled ? "#dde6ff" : ""; };
      row.onmouseleave = () => { row.style.background = ""; };
      row.onclick = (e) => {
        e.stopPropagation();
        if (!enabled) return;
        if (item.items && item.items.length) { const r = row.getBoundingClientRect(); const sub = list(item.items, r.right, r.top); box.append(sub); }
        else picked(item.id || item.text);
      };
      box.append(row);
    }
    return box;
  };
  const show = (items, x, y) => { closeMenu(); open = list(items, x, y); document.body.append(open); };
  addEventListener("mousedown", (e) => { if (open && !open.contains(e.target)) closeMenu(); }, true);
  let pointer = { x: 0, y: 0 };
  addEventListener("contextmenu", (e) => { pointer = { x: e.clientX, y: e.clientY }; }, true);
  lwlaf.listen("lwlaf://menu-popup", ({ payload }) => show(payload || [], pointer.x, pointer.y));
  lwlaf.listen("lwlaf://menu-bar", ({ payload }) => {
    const draw = () => {
      let bar = document.getElementById("__lwlaf_menubar");
      if (!bar) {
        bar = document.createElement("div");
        bar.id = "__lwlaf_menubar";
        bar.setAttribute("style", "font:13px system-ui,sans-serif;background:#ececec;border-bottom:1px solid #ccc;display:flex;position:sticky;top:0;z-index:2147483646");
        document.body.prepend(bar);
      }
      bar.replaceChildren();
      for (const top of payload || []) {
        const cell = document.createElement("div");
        cell.textContent = top.text || top.label || "";
        cell.setAttribute("style", "padding:4px 10px;cursor:default");
        cell.onclick = (e) => {
          e.stopPropagation();
          const r = cell.getBoundingClientRect();
          if (top.items && top.items.length) show(top.items, r.left, r.bottom); else picked(top.id);
        };
        bar.append(cell);
      }
    };
    document.body ? draw() : addEventListener("DOMContentLoaded", draw);
  });
})();
