package io.trafficlens.mobile;

import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.VpnService;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.net.Inet4Address;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.Map;

public final class MainActivity extends Activity {
    private static final int CONSENT = 30;
    private static final String SHOW_CONNECTION = "io.trafficlens.mobile.SHOW_CONNECTION";
    private static final int BG = Color.rgb(16, 19, 24);
    private static final int TEXT = Color.rgb(237, 242, 247);
    private static final int MUTED = Color.rgb(157, 170, 188);
    private static final int ACCENT = Color.rgb(138, 184, 255);
    private static final int POSITIVE = Color.rgb(128, 218, 179);
    private static final int ALERT = Color.rgb(255, 154, 158);
    private EditText host;
    private EditText http;
    private EditText socks;
    private Button action;
    private TextView status;
    private TextView phoneAddress;
    private SharedPreferences saved;
    private ConnectivityManager connectivity;

    private final Map<Network, String> wifiAddresses = new LinkedHashMap<>();
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Runnable updatePhoneAddress = this::renderPhoneAddress;
    private final ConnectivityManager.NetworkCallback wifi = new ConnectivityManager.NetworkCallback() {
        @Override public void onLinkPropertiesChanged(Network network, LinkProperties properties) {
            wifiAddresses.remove(network);
            for (LinkAddress link : properties.getLinkAddresses()) {
                if (link.getAddress() instanceof Inet4Address && !link.getAddress().isLinkLocalAddress()) {
                    wifiAddresses.put(network, link.getAddress().getHostAddress());
                    break;
                }
            }
            main.post(updatePhoneAddress);
        }

        @Override public void onLost(Network network) {
            wifiAddresses.remove(network);
            main.post(updatePhoneAddress);
        }
    };

    private final BroadcastReceiver changes = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) { render(); }
    };

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        saved = getSharedPreferences("connection", MODE_PRIVATE);
        connectivity = getSystemService(ConnectivityManager.class);

        LinearLayout shell = column();
        shell.setBackgroundColor(BG);
        shell.setPadding(dp(24), dp(20), dp(24), dp(16));
        shell.setOnApplyWindowInsetsListener((view, insets) -> {
            var bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            var keyboard = insets.getInsets(WindowInsets.Type.ime());
            shell.setPadding(bars.left + dp(24), bars.top + dp(20), bars.right + dp(24),
                Math.max(bars.bottom, keyboard.bottom) + dp(16));
            return insets;
        });
        shell.setFocusableInTouchMode(true);

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(false);
        shell.addView(scroll, new LinearLayout.LayoutParams(-1, 0, 1));
        LinearLayout fields = column();
        scroll.addView(fields);
        TextView app = text("Traffic Lens", 16, ACCENT);
        app.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        fields.addView(app);
        TextView title = text("Connect to your Mac", 30, TEXT);
        title.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        add(fields, title, 12);
        add(fields, text("Use the proxy address shown in the desktop inspector.", 16, MUTED), 8);

        add(fields, text("Phone Wi-Fi IP · Enter on the Mac", 14, MUTED), 24);
        phoneAddress = text("Checking Wi-Fi…", 16, ACCENT);
        phoneAddress.setTypeface(Typeface.MONOSPACE);
        phoneAddress.setTextIsSelectable(true);
        add(fields, phoneAddress, 4);

        host = input(fields, "Mac IPv4 address", "192.168.1.20", saved.getString("host", ""), false, 24);
        LinearLayout ports = new LinearLayout(this);
        ports.setGravity(Gravity.TOP);
        add(fields, ports, 16);
        LinearLayout left = column();
        LinearLayout right = column();
        var leftSize = new LinearLayout.LayoutParams(0, -2, 1);
        leftSize.setMarginEnd(dp(12));
        ports.addView(left, leftSize);
        ports.addView(right, new LinearLayout.LayoutParams(0, -2, 1));
        http = input(left, "HTTP port", "8080", Integer.toString(saved.getInt("http", 8080)), true, 0);
        socks = input(right, "SOCKS5 port", "1080", Integer.toString(saved.getInt("socks", 1080)), true, 0);

        status = text("", 14, MUTED);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        add(fields, status, 20);

        TextView note = text("For HTTPS, install the debug CA from Connection setup on your Mac.", 14, MUTED);
        add(shell, note, 8);
        action = new Button(this);
        action.setAllCaps(false);
        action.setTextSize(16);
        action.setMinHeight(dp(52));
        action.setTextColor(BG);
        action.setBackgroundTintList(ColorStateList.valueOf(ACCENT));
        action.setOnClickListener(view -> onAction());
        add(shell, action, 12);

        setContentView(shell);
        showConnection(getIntent());
        shell.requestFocus();
        registerReceiver(changes, new IntentFilter(LensVpnService.CHANGED), RECEIVER_NOT_EXPORTED);
        render();
    }

    @Override protected void onResume() {
        super.onResume();
        renderPhoneAddress();
        connectivity.registerNetworkCallback(new NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .build(), wifi, main);
        render();
    }

    @Override protected void onPause() {
        connectivity.unregisterNetworkCallback(wifi);
        main.removeCallbacks(updatePhoneAddress);
        wifiAddresses.clear();
        super.onPause();
    }

    private void renderPhoneAddress() {
        String address = wifiAddresses.get(connectivity.getActiveNetwork());
        if (address == null && !wifiAddresses.isEmpty()) {
            address = String.join(", ", new LinkedHashSet<>(wifiAddresses.values()));
        }
        phoneAddress.setText(address != null ? address : "No Wi-Fi IPv4 address");
    }

    @Override protected void onDestroy() {
        unregisterReceiver(changes);
        super.onDestroy();
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        showConnection(intent);
    }

    private void showConnection(Intent intent) {
        if (!SHOW_CONNECTION.equals(intent.getAction())) return;
        String state = LensVpnService.status;
        if (LensVpnService.RUNNING.equals(state) || LensVpnService.STARTING.equals(state)
            || LensVpnService.STOPPING.equals(state)) return;

        String address = intent.getStringExtra("host");
        int httpPort = intent.getIntExtra("http", -1);
        int socksPort = intent.getIntExtra("socks", -1);
        if (address == null || !validIp(address) || httpPort < 1 || httpPort > 65535
            || socksPort < 1 || socksPort > 65535 || httpPort == socksPort) return;

        host.setText(address);
        http.setText(Integer.toString(httpPort));
        socks.setText(Integer.toString(socksPort));
    }

    private void onAction() {
        if (LensVpnService.RUNNING.equals(LensVpnService.status)) {
            startService(new Intent(this, LensVpnService.class).setAction(LensVpnService.STOP));
            return;
        }
        String address = host.getText().toString().trim();
        if (!validIp(address)) {
            host.setError("Enter the Mac’s IPv4 address.");
            host.requestFocus();
            return;
        }
        int httpPort = port(http);
        int socksPort = port(socks);
        if (httpPort < 0 || socksPort < 0) return;
        if (httpPort == socksPort) {
            socks.setError("Use a different port for SOCKS5.");
            return;
        }
        saved.edit().putString("host", address).putInt("http", httpPort).putInt("socks", socksPort).apply();
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(host.getWindowToken(), 0);

        Intent ask = VpnService.prepare(this);
        if (ask != null) startActivityForResult(ask, CONSENT);
        else startCapture();
    }

    @Override protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == CONSENT && resultCode == RESULT_OK) startCapture();
    }

    private void startCapture() {
        startForegroundService(new Intent(this, LensVpnService.class)
            .putExtra("host", saved.getString("host", ""))
            .putExtra("http", saved.getInt("http", 8080))
            .putExtra("socks", saved.getInt("socks", 1080)));
    }

    private void render() {
        String message = LensVpnService.status;
        boolean active = LensVpnService.RUNNING.equals(message);
        boolean waiting = LensVpnService.STARTING.equals(message) || LensVpnService.STOPPING.equals(message);
        status.setText(message);
        status.setTextColor(active ? POSITIVE : message.startsWith("Could not") || message.contains("error") ? ALERT : MUTED);
        host.setEnabled(!active && !waiting);
        http.setEnabled(!active && !waiting);
        socks.setEnabled(!active && !waiting);
        action.setEnabled(!waiting);
        action.setText(active ? "Stop capture" : "Start capture");
    }

    private LinearLayout column() {
        LinearLayout view = new LinearLayout(this);
        view.setOrientation(LinearLayout.VERTICAL);
        return view;
    }

    private TextView text(String value, int size, int color) {
        TextView view = new TextView(this);
        view.setText(value);
        view.setTextSize(size);
        view.setTextColor(color);
        return view;
    }

    private EditText input(LinearLayout parent, String label, String example, String value, boolean number, int top) {
        TextView heading = text(label, 14, TEXT);
        add(parent, heading, top);
        EditText edit = new EditText(this);
        edit.setId(View.generateViewId());
        heading.setLabelFor(edit.getId());
        edit.setSingleLine(true);
        edit.setTextSize(16);
        edit.setTextColor(TEXT);
        edit.setHintTextColor(MUTED);
        edit.setHint(example);
        edit.setText(value);
        edit.setInputType(number ? InputType.TYPE_CLASS_NUMBER : InputType.TYPE_CLASS_PHONE);
        edit.setTypeface(Typeface.MONOSPACE);
        edit.setSelectAllOnFocus(true);
        edit.setMinHeight(dp(52));
        edit.setPadding(dp(12), dp(6), dp(12), dp(6));
        GradientDrawable border = new GradientDrawable();
        border.setColor(Color.rgb(21, 25, 32));
        border.setStroke(dp(1), Color.rgb(62, 76, 96));
        border.setCornerRadius(dp(8));
        edit.setBackground(border);
        add(parent, edit, 6);
        return edit;
    }

    private void add(LinearLayout parent, View view, int top) {
        var params = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        params.topMargin = dp(top);
        parent.addView(view, params);
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private static boolean validIp(String address) {
        String[] parts = address.split("\\.", -1);
        if (parts.length != 4) return false;
        for (String part : parts) {
            if (!part.matches("0|[1-9][0-9]{0,2}") || Integer.parseInt(part) > 255) return false;
        }
        return !address.equals("0.0.0.0");
    }

    private static int port(EditText view) {
        try {
            int value = Integer.parseInt(view.getText().toString());
            if (value >= 1 && value <= 65535) return value;
        } catch (NumberFormatException ignored) {
            // The input can be blank.
        }
        view.setError("Enter a port between 1 and 65535.");
        return -1;
    }
}
