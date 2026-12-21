# LwLaF

The Cascade application framework. An app is a runtime built once per platform plus a *pack* of its frontend and
manifest; a new version is a new pack, or a `.lwmod` holding only what changed. The backend registers commands and
events; the frontend calls them through `lwlaf.invoke` / `lwlaf.listen`, or the Tauri 2 (`__TAURI__.core.invoke`)
and Electron (`ipcRenderer`) names, so existing apps move over unchanged. Files are served in-process as
`app://localhost/...`: no local server, no open port.

```sh
lwlaf new hello && cd hello
lwlaf build                                   # dist/com.example.hello-0.1.0.lwpak
lwlaf release --version 0.2.0                 # the new pack and dist/...-0.1.0-to-0.2.0.lwmod
lwlaf bundle --runtime lwlaf-runtime --format exe,tar,deb
./dist/hello-0.1.0.bin --headless             # JSON lines on stdin/stdout: {"id":1,"cmd":"lwlaf:app.info"}
```

Mods go in `mods/` beside the executable or in `<data folder>/<app id>/mods`, applied in name order; each names the
version it applies to, and none can change the app id or its permissions. Built-in commands: `lwlaf:app.info`,
`lwlaf:app.exit`, `lwlaf:asset.read`, and with the `fs` permission `lwlaf:fs.readText/writeText/list` (inside the
app's data folder only), with `env` `lwlaf:env.get`, and with `net` `lwlaf:net.fetch` (HTTPS to public hosts through Netwrd).
With `extensions` the window's webview loads the MV2/MV3 extensions the user added in Cascade's browser.

From the Rust side, `Builder` also takes what wry offers a webview: custom schemes (`.protocol("media", ...)`),
initialization scripts (`.init_script(js)`), a navigation filter (`.navigation(|url| ...)`), a page-load handler
(`.on_page_load(...)`) and DevTools (`.devtools(true)`). `App::eval_result` runs script in the page and returns its
value, and `App::set_title` retitles the window; without a manifest title the window follows the page's. Storage,
cookies and caches persist in the app's data folder.

Windows show pages in the system's webview (WebView2, WKWebView, WebKitGTK, reached through `sysview`, with no binding
crates) inside Nrl's native window on Linux, Windows and macOS; apps without a window run headless.

Browser extensions: `Builder::extensions(folder)` (or `extensions_path` on a webview) loads unpacked Manifest V2 and V3
extensions where the webview allows it. WebView2 loads them through the profile (`AddBrowserExtension`); WKWebView
through `WKWebExtensionController` (macOS 15.4 and later); WebKitGTK has no extension loading, so on Linux the folder is
ignored. WebKitGTK needs an X11 window (GtkPlug), WebKitGTK 4.1 or 4.0 and libsoup, and prints no PDF; macOS 14 or later
is needed for per-webview profiles and proxies.

### Smear host

`Builder::smear(SmearHost::new(page).root(prefix, folder)...)` makes the window an Nrl screen: the page (Smear's
`ports/cascade/host.html`) and the folders it names (`smear/`, `frontend/`) are served as `app://localhost/...`, the page
runs in a hidden one-pixel system webview, and its `smear://host` messages (`ops`, `invoke`, `listen`, `unlisten`, `emit`,
`storage`, `error`) drive an Nrl retained tree drawn in the window, whose events, layout and viewport go back as
`smear://native` messages (`init`, `event`, `result`, `emit`, `layout`, `viewport`). `invoke` answers through the app's own
commands.

### Known limits

- WebKitGTK runs on GDK's X11 backend (`GDK_BACKEND=x11` is set, so XWayland on Wayland sessions) because the page is
  embedded in Nrl's window with a `GtkPlug`; a window Nrl opens as a native Wayland surface cannot host it.
- Dropped files reach `tauri://drag-drop` with their paths on Windows only (WebView2 hands over the files); WKWebView and
  WebKitGTK give the page the drop without paths.
- Browser extensions load on Windows and on macOS 15.4 and later; on Linux, and on older macOS, the folder is ignored
  and a warning names the window.
- Printing to PDF on Linux goes through a GTK "Print to File" job and needs the print backend of GTK to be installed.
- Cookie expiry on Linux needs libsoup 3 or the libsoup 2 date function; a cookie without it reads as a session cookie.
- The macOS and Linux backends have not been run against a real WKWebView or WebKitGTK yet, only type-checked. The
  Windows backend has opened a real WebView2 window.

Brought over from LiteView (same author) without its rendering engine.

## Desktop

Each feature is a `Builder`/`App` call in Rust, a `lwlaf:<plugin>.<command>` built-in, and the Tauri 2 name
(`plugin:dialog|open`, `__TAURI__.dialog.open`, ...), all checked against the window's capabilities.

- **Windows**: `Builder::window(json)`, `App::create_window` / `close_window`, manifest `windows: [...]`;
  `lwlaf:window.*` (create, list, close, setTitle, setSize, setPosition, focus, minimize, maximize, show, hide,
  setAlwaysOnTop, ...). Events go to one window with `App::emit_to`; `tauri://resize`, `tauri://destroyed`.
- **Menus**: `Builder::menu(items)`, `App::popup_menu`; `lwlaf://menu {id, window}` on a click. On Linux the page
  draws the menu bar and context menus itself (the bridge does it).
- **Tray**: `Builder::tray(Tray { icon, tooltip, menu, .. })`; `lwlaf://tray {kind, id}`. Linux uses our `tray` crate (StatusNotifierItem and dbusmenu over D-Bus, no helper program).
- **Dialogs**: open, save, folder, message, ask, confirm. Picked paths join the window's file scope.
- **Notifications**, **clipboard** (text and image), **global shortcuts** (`Builder::global_shortcut`,
  `lwlaf://shortcut`).

Linux uses `zenity`/`kdialog`, `notify-send`, `wl-clipboard`/`xclip`/`xsel` and `xdg-open` when present;
macOS uses AppKit and `osascript`.

## Lifecycle

- **Single instance** (`Builder::single_instance(|app, args, cwd| ..)` or manifest `single_instance: true`): a
  second start hands its arguments to the first (`lwlaf://single-instance`) and exits.
- **Deep links**: manifest `deep_links: ["myapp"]`, registered per user at start (Windows registry, Linux
  `.desktop` + `xdg-mime`, macOS `Info.plist` from `lwlaf bundle --format app`); `deep-link://new-url`.
- **Window state**: `window.remember_state` saves position, size and maximized state to `window-state.json`.
- **CLI**: manifest `cli: { args: [...] }`, read with `lwlaf:cli.matches` / `__TAURI__.cli.getMatches()`.
- **Shell**: `lwlaf:shell.open` (links, and files in scope), `spawn` / `execute` / `write` / `kill` for programs
  the `shell` scope names; **sidecars** from manifest `sidecars` beside the executable or in the pack.

## Security

Capabilities as in Tauri 2:

```json
{ "capabilities": [{ "identifier": "main", "windows": ["main", "settings-*"],
    "permissions": ["core:default", "dialog:allow-open",
      { "identifier": "fs:default", "allow": [{ "path": "$DOCUMENT/**" }], "deny": [{ "path": "$DOCUMENT/secret/**" }] }] }] }
```

Permissions are `<plugin>:default`, `<plugin>:allow-<command>` and `<plugin>:deny-<command>`; scopes take `$APPDATA`,
`$DOCUMENT`, `$HOME` and the like. A manifest with only the old `permissions` list keeps working: it becomes one
capability for every window, with `fs` limited to the data folder.

Plugins: `Builder::plugin(Plugin::new("name").command(..).on(..).js(..).permission("default", &[..]).setup(..))`.
Their commands are `plugin:name|command` and are gated by `name:*` permissions like the built-ins.

## Tauri projects

A folder with `src-tauri/tauri.conf.json` (or `tauri.conf.json`) needs no `lwlaf.json`: `lwlaf build`, `release`,
`bundle` and the runtime's `--dir` read the configuration (platform overrides included), `capabilities/*.json`,
resources, file associations, deep links, sidecars and signing settings; packages go to `lwlaf-dist/`.
Not carried over: the updater (different key format; use `lwlaf keygen`) and TOML or JSON5 configuration.

### The Rust side

`lwlaf cargo build --release` (run in the Tauri project) runs `beforeBuildCommand`, then builds with the crates in
`lwlaf/compat` patched over `tauri`, `tauri-build`, `tauri-plugin` and these plugins: opener, dialog, fs, shell,
notification, clipboard-manager, process, single-instance, window-state, deep-link and updater. The app's sources
and `Cargo.toml` stay as they are; `Cargo.lock` is rewritten. Then
`lwlaf bundle --runtime src-tauri/target/release/<app>.exe --format nsis` appends the frontend. A debug build reads
it from the project.

Covered: commands (sync, async, generic over the runtime; `State`, `AppHandle`, `Window`, `Channel`),
`generate_handler!`, `generate_context!`, `Builder` (and `build().run(..)` with `Ready` and `Exit`), `Manager`,
`Emitter`, `Listener`, window events (`CloseRequested`, `Resized`, `Destroyed`), menus and the tray built in Rust,
plugins written with `tauri::plugin::Builder` (the app's own or third-party ones that stay within this list),
basic window methods, `path()` and `async_runtime`.

`tauri::http` and custom schemes (`register_uri_scheme_protocol`, `register_asynchronous_uri_scheme_protocol`)
work; pages reach them as `name://localhost/...`, not as `http://name.localhost/...`.

Webviews: `WebviewBuilder` and `Window::add_child` (a webview inside a window), `get_webview`, `webviews()`,
`navigate`, `url`, `reload`, `go_back`, `go_forward`, `set_size`, `set_position`, `inner_size`; on both builders
`initialization_script`, `user_agent`, `proxy_url`, `data_directory`, `incognito` (a webview with its own profile
folder or proxy gets a webview profile of its own; webviews with the same ones share it),
`shield(block, cosmetic)`, `on_navigation`, `on_page_load`, `on_new_window` and `on_download`. Limits: the host does
not say which webview navigates or downloads, so `on_navigation` goes to the webviews whose page has the initiating
origin (all of them when none has) and `on_download` to the webview that loaded a page last; the shield is one for
the whole app. `window::{Effect, EffectsBuilder, Color}` and `set_effects` are accepted and do nothing (no window
material), `set_background_color` takes an opaque colour.

The updater plugin has Tauri's `app.updater_builder().pubkey(..).endpoints(..)?.build()?.check().await`,
`Update::{download, install}`; it reads Tauri's update JSON but checks LwLaF's Ed25519 signatures (`lwlaf keygen`),
not minisign ones.

Anything else stops the build naming what is missing, among it: other plugins (store, sql, http, log,
global-shortcut, autostart...), changing a menu item after it is made, other window events and `ExitRequested`.
A click on the title bar's close button reaches `CloseRequested` on Windows only.

## Distribution

```sh
lwlaf bundle --runtime lwlaf-runtime --format nsis,msi        # makensis, wix
lwlaf bundle --runtime lwlaf-runtime --format app,dmg         # dmg on macOS (hdiutil)
lwlaf bundle --runtime lwlaf-runtime --format appimage,rpm    # appimagetool, rpmbuild
lwlaf keygen                                                  # update signing keys
lwlaf sign dist/app-1.1.0.lwmod --key secret.txt              # dist/app-1.1.0.lwmod.sig
```

`lwlaf.json` `bundle` sets `identifier`, `publisher`, `icon`, and signing: `windows.certificateThumbprint` (signtool),
`macos.signingIdentity` (codesign), or any `signCommand` with `%1` for the file.

Updates: manifest `updater: { endpoints: ["https://.../{{target}}/{{current_version}}"], pubkey }`. The endpoint
answers `{ version, notes, platforms: { "<target>": { url, signature } } }`; `lwlaf:updater.check` /
`__TAURI__.updater.check()` finds it, and `install` downloads it, checks the Ed25519 signature and puts a `.lwmod`
in the mods folder, or a full `.lwpak` as the next base. With a `pubkey` set, unsigned mods are not loaded.

## Webview (wry's feature set)

`Builder` methods: `protocol_with` / `protocol_async` (custom schemes with `Request`/`Response`), `ipc_handler`
(`window.ipc.postMessage`), `on_new_window`, `on_download`, `on_page_load_event`, `user_agent`, `background_color`,
`data_directory`, `incognito`. `App` methods: `eval_with_callback`, `load_url`, `load_html`, `reload`, `go_back`,
`go_forward`, `url`, `set_zoom`, `set_user_agent`, `set_background_color`, `print`, `cookies`, `set_cookie`,
`delete_cookie`, `clear_browsing_data`, `open_devtools`, `create_webview`, `set_webview_bounds`. Child webviews
(`createWebview`, labelled `window/child`) are composited over the window and get mouse input by hit-test.
Commands that run script in, load pages into or read cookies of other webviews (`webview:allow-eval`, ...) are
left out of `core:default`.

Also: window option `transparent` (Cocoa and Wayland only; the others stay opaque), file drag-drop as
`tauri://drag-enter` / `drag-over` / `drag-drop` / `drag-leave` (`{paths, position}`; Cocoa and Wayland fully, Win32
drop only), and Ctrl/Cmd + wheel or `+` / `-` / `0` zoom.

On the host's new API: custom protocols see the whole request and set status and headers; cookies (HttpOnly and
session ones too) come from the host's jar (`webview:cookies` takes an optional `url`); `loadUrl` takes `headers`
(first request only); `Builder::proxy` and `webview_arg` (extra host switches, e.g. autoplay) pass to the host;
`user_agent` and `setUserAgent` change the real header; attachment downloads and popups reach `on_download` and
`on_new_window`; `print` writes a PDF and opens it in the system's viewer, `printToPdf` returns it as base64.

Not done: transparency on Win32/X11; drag-drop on X11/Android; `with_webview` / `PlatformWebview`; zoom is CSS zoom;
`PageLoad::Started` comes from the page's init script; printing needs the host's print renderer helper (not built
yet), until then `print` falls back to `window.print()`.

Window limits: `min_width` / `min_height`, `resizable` and `maximized` apply (a size outside them is put back after
the resize, so a drag can flicker). The input method's candidates follow the focused field (Windows and macOS).

Installers: `bundle.mainBinaryName` names the program, `bundle.resources` names extra files put beside it
by `nsis`, `msi`, `app`, `dmg` and `appimage` (`tar` carries it in its folder, `deb`
and `rpm` in `/usr/lib/<name>`). `lwlaf bundle --config <json or file>` is merged over `lwlaf.json`, as
`tauri build --config` is.

On Windows windows are per-monitor DPI aware (sizes in manifests and `setSize` are logical; pass
`type: "Physical"` for device pixels), limits are set natively, right and middle clicks reach the page and the
pointer follows the page's CSS `cursor`. Elsewhere nrl reports scale 1 and cannot set the pointer yet.
