package com.github.shadowsocks.bg;

// This class name matches the JNI symbols shipped by tun2proxy.
public final class Tun2proxy {
    static {
        System.loadLibrary("tun2proxy");
    }

    private Tun2proxy() {}

    public static native int run(String args, char mtu);
    public static native int stop();
}
