// The Android side of `sysview`: one android.webkit.WebView per `Webview`, driven from Rust through string-only calls.
//
// - `create` builds the view on the UI thread inside the activity and wires the clients.
// - `run(id, op, arg)` is the one call into a view; `url` and `cookies` read state.
// - Page events go back to Rust through `nativeEvent`, the answer to a navigation through `nativeNavigating`, and a
//   custom scheme request through `nativeRequest`, which blocks the loading thread until the Rust handler replies.
// - Text crosses as strings only: a scheme answer is "status\nname: value\n...\n\n<base64 body>".

package dev.lwlaf;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.net.Uri;
import android.util.Base64;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.io.ByteArrayInputStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

public final class WebHost {
    private static final Map<Long, WebHost> ALL = new ConcurrentHashMap<>();

    private static native void nativeEvent(long id, int kind, String first, String second);
    private static native boolean nativeNavigating(long id, String url, boolean top);
    private static native String nativeRequest(long id, String method, String url, String headers, boolean top);

    private final long id;
    private final Activity activity;
    private final List<String> scripts = new ArrayList<>();
    private final List<String> schemes = new ArrayList<>();
    private WebView view;
    private volatile String current = "";

    private WebHost(Activity activity, long id) {
        this.activity = activity;
        this.id = id;
    }

    public static void create(Activity activity, long id, int x, int y, int width, int height, String agent, String schemeList, boolean devtools) {
        WebHost host = new WebHost(activity, id);
        for (String scheme : schemeList.split(",")) {
            if (!scheme.isEmpty()) host.schemes.add(scheme);
        }
        ALL.put(id, host);
        activity.runOnUiThread(() -> host.build(x, y, width, height, agent, devtools));
    }

    @SuppressWarnings("SetJavaScriptEnabled")
    private void build(int x, int y, int width, int height, String agent, boolean devtools) {
        view = new WebView(activity);
        WebSettings settings = view.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setMediaPlaybackRequiresUserGesture(false);
        if (!agent.isEmpty()) settings.setUserAgentString(agent);
        WebView.setWebContentsDebuggingEnabled(devtools);
        view.addJavascriptInterface(new Object() {
            @JavascriptInterface
            public void postMessage(String text) {
                nativeEvent(id, 0, text, "");
            }
        }, "__lwlaf_android");
        view.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest request) {
                return !nativeNavigating(id, request.getUrl().toString(), request.isForMainFrame());
            }

            @Override
            public void onPageStarted(WebView v, String url, Bitmap icon) {
                current = url;
                for (String script : scripts) v.evaluateJavascript(script, null);
                nativeEvent(id, 1, url, "");
            }

            @Override
            public void onPageFinished(WebView v, String url) {
                current = url;
                nativeEvent(id, 2, url, "");
            }

            @Override
            public void onReceivedError(WebView v, WebResourceRequest request, android.webkit.WebResourceError error) {
                if (request.isForMainFrame()) nativeEvent(id, 3, request.getUrl().toString(), String.valueOf(error.getDescription()));
            }

            @Override
            public boolean onRenderProcessGone(WebView v, android.webkit.RenderProcessGoneDetail detail) {
                nativeEvent(id, 4, current, "");
                return true;
            }

            @Override
            public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest request) {
                Uri uri = request.getUrl();
                if (uri.getScheme() == null || !schemes.contains(uri.getScheme())) return null;
                StringBuilder headers = new StringBuilder();
                for (Map.Entry<String, String> h : request.getRequestHeaders().entrySet()) {
                    headers.append(h.getKey()).append(": ").append(h.getValue()).append('\n');
                }
                String answer = nativeRequest(id, request.getMethod(), uri.toString(), headers.toString(), request.isForMainFrame());
                return answer == null ? null : response(answer);
            }
        });
        view.setWebChromeClient(new WebChromeClient() {
            @Override
            public void onReceivedTitle(WebView v, String title) {
                nativeEvent(id, 5, title, "");
            }
        });
        view.setBackgroundColor(Color.WHITE);
        activity.addContentView(view, params(x, y, width, height));
    }

    private static WebResourceResponse response(String answer) {
        int split = answer.indexOf("\n\n");
        String head = split < 0 ? answer : answer.substring(0, split);
        byte[] body = split < 0 ? new byte[0] : Base64.decode(answer.substring(split + 2), Base64.DEFAULT);
        String[] lines = head.split("\n");
        int status = Integer.parseInt(lines[0].trim());
        Map<String, String> headers = new HashMap<>();
        String type = "text/html";
        for (int i = 1; i < lines.length; i++) {
            int colon = lines[i].indexOf(':');
            if (colon <= 0) continue;
            String name = lines[i].substring(0, colon).trim();
            String value = lines[i].substring(colon + 1).trim();
            if (name.equalsIgnoreCase("content-type")) type = value;
            else headers.put(name, value);
        }
        String charset = null;
        int at = type.indexOf(';');
        if (at >= 0) {
            String rest = type.substring(at + 1).trim();
            if (rest.toLowerCase().startsWith("charset=")) charset = rest.substring(8);
            type = type.substring(0, at).trim();
        }
        return new WebResourceResponse(type, charset, status, status == 200 ? "OK" : "Response", headers, new ByteArrayInputStream(body));
    }

    private FrameLayout.LayoutParams params(int x, int y, int width, int height) {
        FrameLayout.LayoutParams p = new FrameLayout.LayoutParams(width, height);
        p.leftMargin = x;
        p.topMargin = y;
        return p;
    }

    public static String url(long id) {
        WebHost host = ALL.get(id);
        return host == null ? "" : host.current;
    }

    public static String cookies(long id, String url) {
        String all = CookieManager.getInstance().getCookie(url);
        return all == null ? "" : all;
    }

    public static void run(long id, String op, String arg) {
        WebHost host = ALL.get(id);
        if (host == null) return;
        host.activity.runOnUiThread(() -> host.apply(op, arg));
    }

    private void apply(String op, String arg) {
        if (view == null) return;
        if (op.equals("close")) {
            ViewGroup parent = (ViewGroup) view.getParent();
            if (parent != null) parent.removeView(view);
            view.destroy();
            view = null;
            ALL.remove(id);
        } else if (op.equals("navigate")) {
            view.loadUrl(arg);
        } else if (op.equals("html")) {
            view.loadDataWithBaseURL(null, arg, "text/html", "utf-8", null);
        } else if (op.startsWith("eval:")) {
            final String token = op.substring(5);
            view.evaluateJavascript(arg, (ValueCallback<String>) value -> nativeEvent(id, 6, token, value == null ? "null" : value));
        } else if (op.equals("script")) {
            scripts.add(arg);
        } else if (op.equals("bounds")) {
            String[] p = arg.split(",");
            view.setLayoutParams(params(Integer.parseInt(p[0]), Integer.parseInt(p[1]), Integer.parseInt(p[2]), Integer.parseInt(p[3])));
        } else if (op.equals("visible")) {
            view.setVisibility(arg.equals("1") ? View.VISIBLE : View.INVISIBLE);
        } else if (op.equals("focus")) {
            view.requestFocus();
        } else if (op.equals("reload")) {
            view.reload();
        } else if (op.equals("stop")) {
            view.stopLoading();
        } else if (op.equals("back")) {
            view.goBack();
        } else if (op.equals("forward")) {
            view.goForward();
        } else if (op.equals("zoom")) {
            view.getSettings().setTextZoom((int) Math.round(Double.parseDouble(arg) * 100));
        } else if (op.equals("agent")) {
            view.getSettings().setUserAgentString(arg);
        } else if (op.equals("background")) {
            view.setBackgroundColor((int) Long.parseLong(arg));
        } else if (op.equals("cookie")) {
            int bar = arg.indexOf('|');
            CookieManager.getInstance().setCookie(arg.substring(0, bar), arg.substring(bar + 1));
        } else if (op.equals("clear-cookies")) {
            CookieManager.getInstance().removeAllCookies(null);
        }
    }
}
