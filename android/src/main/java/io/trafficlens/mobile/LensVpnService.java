package io.trafficlens.mobile;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.net.IpPrefix;
import android.net.InetAddresses;
import android.net.ProxyInfo;
import android.net.VpnService;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;

import com.github.shadowsocks.bg.Tun2proxy;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.charset.StandardCharsets;

public final class LensVpnService extends VpnService {
    static final String STOP = "io.trafficlens.mobile.STOP";
    static final String CHANGED = "io.trafficlens.mobile.CHANGED";
    static final String IDLE = "Capture stopped";
    static final String STARTING = "Connecting to Mac…";
    static final String RUNNING = "Capture active";
    static final String STOPPING = "Stopping capture…";
    static volatile String status = IDLE;
    private static final String CHANNEL = "capture";
    private static final int MTU = 1400;

    private final Handler main = new Handler(Looper.getMainLooper());
    private Thread worker;
    private volatile boolean stopping;
    private volatile boolean nativeStarting;

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null || STOP.equals(intent.getAction())) {
            stopCapture();
            return START_NOT_STICKY;
        }
        if (worker != null) return START_NOT_STICKY;

        startForeground(1, notification());
        stopping = false;
        String host = intent.getStringExtra("host");
        int http = intent.getIntExtra("http", 8080);
        int socks = intent.getIntExtra("socks", 1080);
        publish(STARTING);
        worker = new Thread(() -> runTunnel(host, http, socks), "traffic-lens-vpn");
        worker.start();
        return START_NOT_STICKY;
    }

    private void runTunnel(String host, int http, int socks) {
        String outcome = IDLE;
        try {
            checkProxy(host, http, false);
            checkProxy(host, socks, true);
            if (stopping) return;

            PendingIntent activity = PendingIntent.getActivity(this, 0,
                new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
            Builder builder = new Builder()
                .setSession("Traffic Lens")
                .setConfigureIntent(activity)
                .setMtu(MTU)
                .addAddress("198.19.0.1", 30)
                .addAddress("fd17:7a0b:be42::1", 64)
                .addRoute("0.0.0.0", 0)
                .addRoute("::", 0)
                .excludeRoute(new IpPrefix(InetAddresses.parseNumericAddress(host), 32))
                .addDnsServer("1.1.1.1")
                .setHttpProxy(ProxyInfo.buildDirectProxy(host, http))
                .addDisallowedApplication(getPackageName())
                .setBlocking(false)
                .setMetered(false);

            try (ParcelFileDescriptor tun = builder.establish()) {
                if (tun == null) throw new IOException("VPN permission was revoked.");
                if (stopping) return;
                String args = "tun2proxy --tun-fd " + tun.getFd() + " --close-fd-on-drop false"
                    + " --proxy socks5://" + host + ":" + socks
                    + " --dns direct --dns-addr 1.1.1.1 --ipv6-enabled --verbosity warn";
                nativeStarting = true;
                if (stopping) return;
                main.post(() -> {
                    if (!stopping) publish(RUNNING);
                });
                int result = Tun2proxy.run(args, (char) MTU);
                if (result < 0 && !stopping) outcome = "VPN stopped with error " + result;
            }
        } catch (Exception | LinkageError error) {
            if (!stopping) {
                outcome = error instanceof IOException
                    ? "Could not connect or start VPN. " + error.getMessage()
                    : "Could not start VPN. " + error.getMessage();
            }
        } finally {
            nativeStarting = false;
            String message = outcome;
            main.post(() -> {
                main.removeCallbacks(stopNative);
                worker = null;
                stopping = false;
                publish(message);
                stopForeground(STOP_FOREGROUND_REMOVE);
                stopSelf();
            });
        }
    }

    private void checkProxy(String host, int port, boolean socks) throws IOException {
        String endpoint = host + ":" + port;
        String failure;
        try (Socket socket = new Socket()) {
            socket.connect(new InetSocketAddress(host, port), 2500);
            socket.setSoTimeout(2500);
            if (socks) {
                socket.getOutputStream().write(new byte[]{5, 1, 0});
                var input = socket.getInputStream();
                if (input.read() == 5 && input.read() == 0) return;
                failure = " did not accept SOCKS5. Check the SOCKS5 port and allowed phone IP on the Mac.";
            } else {
                String request = "GET http://traffic-lens.test/health HTTP/1.1\r\n"
                    + "Host: traffic-lens.test\r\nConnection: close\r\n\r\n";
                socket.getOutputStream().write(request.getBytes(StandardCharsets.US_ASCII));
                var reader = new BufferedReader(new InputStreamReader(socket.getInputStream(),
                    StandardCharsets.US_ASCII));
                String line = reader.readLine();
                if (line != null && line.startsWith("HTTP/1.1 204 ")) return;
                failure = line != null && line.startsWith("HTTP/1.1 403 ")
                    ? " refused access. Check the allowed phone IP on the Mac."
                    : " did not answer as Traffic Lens. Use the HTTP port shown in the Mac inspector.";
            }
        } catch (IOException error) {
            throw new IOException(endpoint + " did not respond.", error);
        }
        throw new IOException(endpoint + failure);
    }

    private final Runnable stopNative = new Runnable() {
        @Override public void run() {
            if (nativeStarting && Tun2proxy.stop() != 0) main.postDelayed(this, 40);
        }
    };

    private void stopCapture() {
        if (worker == null) {
            stopSelf();
            return;
        }
        if (!stopping) {
            stopping = true;
            publish(STOPPING);
            stopNative.run();
        }
    }

    @Override public void onRevoke() {
        main.post(this::stopCapture);
    }

    @Override public void onDestroy() {
        if (worker != null) {
            stopping = true;
            stopNative.run();
        }
        super.onDestroy();
    }

    private void publish(String message) {
        status = message;
        sendBroadcast(new Intent(CHANGED).setPackage(getPackageName()));
    }

    private Notification notification() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(CHANNEL, "Traffic capture",
            NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class),
            PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 1, new Intent(this, LensVpnService.class)
            .setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.lens)
            .setContentTitle("Traffic Lens")
            .setContentText("Mobile traffic capture session")
            .setContentIntent(open)
            .addAction(new Notification.Action.Builder(null, "Stop capture", stop).build())
            .setOngoing(true)
            .build();
    }
}
