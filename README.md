# Traffic Lens

[راهنمای فارسی](README.fa.md) · [Android APK](https://github.com/Zellias/traffic-lens/releases/latest/download/Traffic-Lens-Android.apk) · [Releases](https://github.com/Zellias/traffic-lens/releases)

Traffic Lens is a local network inspector for mobile app development. It pairs a Rust proxy and browser dashboard on your Mac with an optional Android companion.

| Traffic | Details in the inspector |
| --- | --- |
| HTTP and HTTPS | URLs, headers, request and response bodies, status, transfer size, and timing |
| WebSocket | Handshake headers and text or binary messages in both directions |
| Android VPN TCP and UDP | Destinations, transfer sizes, raw byte previews, and datagrams |

The dashboard binds to loopback. LAN proxy access is limited to the phone IP you provide, and captures stay in memory.

## Quick start on macOS and Android

1. Install stable Rust and the Xcode command line tools on your Mac. Install the [APK](https://github.com/Zellias/traffic-lens/releases/latest/download/Traffic-Lens-Android.apk) on Android 13 or later.
2. Connect both devices to the same Wi-Fi network. Open Traffic Lens on the phone and read **Phone Wi-Fi IP**.
3. On the Mac, open `Start Traffic Lens.command` and enter the phone's IP. Or run the following command using your own Mac and phone addresses.

   ```sh
   cargo run --locked -- --open --lan 192.168.1.20 --device 192.168.1.42
   ```

4. In the Android app, enter the Mac address and both ports listed under **Connect device** in the Mac dashboard. Tap **Start capture** and approve the Android VPN prompt.

The default ports are `8080` for HTTP, `1080` for SOCKS5, and `8787` for the dashboard. If a port is in use, pass an available one with `--http-port`, `--socks-port`, or `--ui-port` and use the same proxy ports in Android.

For Android Emulator, run `cargo run --locked -- --open --emulator` and enter `10.0.2.2` as the Mac address.

## HTTPS and iPhone

From **Connect device**, download the debug CA and install it on the phone. A test app must trust that CA for HTTPS inspection. For your own Android debug build, configure the CA in [Android Network Security Configuration](https://developer.android.com/privacy-and-security/security-config#DebuggingOverrides). Use `--pass-through example.com` to forward HTTP CONNECT for a host while keeping its TLS session encrypted.

On iPhone, set the Wi-Fi network's HTTP proxy to **Manual** and use the Mac address and HTTP port. To inspect HTTPS, install the debug CA and [enable full trust in Settings](https://support.apple.com/en-us/102390).

Android apps that send traffic directly appear as socket connections in the VPN capture. Direct TLS and QUIC payloads appear as encrypted bytes. The Wi-Fi proxy on iPhone captures HTTP and WebSocket traffic that apps send through it.

## Build from source

Build the Mac inspector with `cargo build --locked`. The UI is embedded in the binary.

To build the Android APK, install Android SDK Platform 36, Build Tools 36.0.0, and JDK 17 or later. Set `ANDROID_HOME` and `JAVA_HOME` if needed.

```sh
./android/build.sh
adb install -r android/build/outputs/Traffic-Lens-Android.apk
```

The build pins and verifies the Android library from [tun2proxy](https://github.com/tun2proxy/tun2proxy/tree/v0.8.7). The Rust HTTP proxy uses [Hudsucker](https://github.com/omjadas/hudsucker).

## Data and license

Traffic Lens keeps up to 400 recent connections in memory. Individual body previews are capped at 32 KiB and WebSocket or UDP captures retain up to 48 messages per connection. The generated CA private key lives in `.traffic-lens/authority.json`.

Traffic Lens is available under the [MIT License](LICENSE). The bundled Android tunnel library includes its own [MIT notice](android/licenses/tun2proxy-MIT.txt).
