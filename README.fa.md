# Traffic Lens

[English](README.md)

ابزار محلی برای بررسی ترافیک موبایل. پراکسی و پنل روی مک با Rust اجرا می‌شوند. اپ همراه اندروید با VPN سیستم، اتصال‌های TCP و UDP را به پراکسی SOCKS5 مک می‌فرستد و پراکسی HTTP را به اپ‌ها معرفی می‌کند.

## اتصال اندروید

1. مک و گوشی را به یک شبکهٔ Wi-Fi وصل کنید. آدرس IP گوشی را در صفحهٔ اتصال اپ، زیر **Phone Wi-Fi IP** بخوانید.
2. روی مک فایل `Start Traffic Lens.command` را باز کنید. IP گوشی و سپس IP مک را وارد کنید. پنل در مرورگر باز می‌شود.
3. [APK اندروید](https://github.com/Zellias/traffic-lens/releases/latest/download/Traffic-Lens-Android.apk) را روی اندروید ۱۳ به بالا نصب کنید. IP مک و پورت‌های نشان‌داده‌شده در **Connect device** را در اپ وارد کنید. پورت‌های پیش‌فرض HTTP و SOCKS5 به‌ترتیب `8080` و `1080` هستند.
4. روی **Start capture** بزنید و درخواست VPN اندروید را تأیید کنید. اپ مورد آزمایش را باز کنید. اگر از قبل باز بوده، یک بار آن را ببندید و دوباره باز کنید. در پنل می‌توانید از فیلترهای **HTTP**، **WebSocket** و **Sockets** استفاده کنید و روی ردیف‌ها برای نمایش جزئیات بزنید.

برای اجرای مستقیم از ترمینال، آدرس‌های نمونه را با آدرس‌های شبکهٔ خودتان جایگزین کنید.

```sh
cargo run --locked -- --open --lan 192.168.1.20 --device 192.168.1.42
```

برای Android Emulator با میزبان `10.0.2.2` اجرا کنید.

```sh
cargo run --locked -- --open --emulator
adb install -r android/build/outputs/Traffic-Lens-Android.apk
```

## مشاهدهٔ HTTPS

در پنل **Connect device** گزینهٔ **Download debug CA** را بزنید و فایل `traffic-lens-ca.cer` را به گوشی منتقل کنید. پس از اتصال، دانلود مستقیم از [صفحهٔ گواهی روی پراکسی](http://traffic-lens.test/ca.cer) هم ممکن است. گواهی را از تنظیمات امنیتی گوشی به‌عنوان CA نصب کنید.

در اندروید بسیاری از اپ‌های جدید به CA نصب‌شده توسط کاربر اعتماد نمی‌کنند. برای نسخهٔ debug اپ خودتان می‌توانید CA را طبق مستند رسمی در تنظیمات امنیتی شبکهٔ همان build معرفی کنید. برنامه‌های دارای pinning ممکن است با پراکسی HTTPS اتصال برقرار نکنند. گزینهٔ `--pass-through example.com` اتصال CONNECT را برای آن میزبان رمزگذاری‌شده عبور می‌دهد. [مستند Android Network Security Configuration](https://developer.android.com/privacy-and-security/security-config#DebuggingOverrides)

در آیفون برای HTTP، HTTPS و WebSocket، پراکسی Wi-Fi را روی **Manual** بگذارید و IP مک و پورت HTTP را وارد کنید. اگر گواهی را نصب کردید، برای HTTPS اعتماد کامل را در **Settings → General → About → Certificate Trust Settings** فعال کنید. [راهنمای Apple برای اعتماد به گواهی نصب‌شده](https://support.apple.com/en-us/102390)

## پوشش کپچر

| مسیر | آنچه در پنل می‌بینید |
| --- | --- |
| HTTP/HTTPS از طریق پراکسی HTTP | متد، URL، وضعیت، هدر، بدنهٔ درخواست و پاسخ، حجم و مدت |
| WebSocket از طریق پراکسی HTTP | هدرهای handshake و پیام‌های رفت‌وبرگشت، از جمله پیام باینری |
| TCP/UDP از طریق VPN اندروید | مقصد، وضعیت، حجم و پیش‌نمایش بایت‌ها یا دیتاگرام‌ها |
| CONNECT یا TLS/QUIC مستقیم | اطلاعات اتصال و بایت‌های رمزگذاری‌شده، بسته به مسیر |

پنل فقط از مک باز می‌شود و پراکسی LAN به IP گوشی مشخص‌شده محدود است. ترافیک در حافظه می‌ماند. پنل ۴۰۰ اتصال اخیر، حداکثر ۳۲ کیلوبایت از هر بدنه، و تا ۴۸ پیام از هر اتصال پیام‌محور را نگه می‌دارد. پراکسی پاسخ‌های فشردهٔ gzip، deflate و Brotli را برای پیش‌نمایش باز می‌کند و نسخهٔ اصلی را به کلاینت می‌فرستد.

در اندروید اپ‌هایی که پراکسی HTTP سیستم را نادیده می‌گیرند از VPN به‌صورت اتصال خام دیده می‌شوند. [رفتار پراکسی در VpnService اندروید](https://developer.android.com/reference/android/net/VpnService.Builder#setHttpProxy(android.net.ProxyInfo))

VPN اپ همراه برای اندروید است و تنظیم Wi-Fi آیفون فقط ترافیکی را می‌بیند که به پراکسی HTTP فرستاده می‌شود. از اتصال LAN روی شبکهٔ مورداعتماد استفاده کنید. بعد از پایان آزمایش، capture و پراکسی گوشی را قطع کنید و CA آزمایشی را از گوشی بردارید. فایل `.traffic-lens/authority.json` کلید خصوصی CA را نگه می‌دارد.

## ساخت

ساخت مک به Rust و ابزارهای خط فرمان Xcode نیاز دارد.

```sh
cargo build --locked
```

برای APK، Android SDK Platform 36، Build Tools 36.0.0 و JDK 17 یا جدیدتر را نصب کنید و در صورت نیاز `ANDROID_HOME` و `JAVA_HOME` را تنظیم کنید.

```sh
./android/build.sh
```

اسکریپت APK خروجی را در `android/build/outputs/Traffic-Lens-Android.apk` می‌گذارد و نسخهٔ ثابت کتابخانهٔ Rust را با SHA-256 بررسی می‌کند. [سورس tun2proxy](https://github.com/tun2proxy/tun2proxy/tree/v0.8.7)
