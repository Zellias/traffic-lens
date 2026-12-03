#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
tools="$sdk/build-tools/36.0.0"
platform="$sdk/platforms/android-36/android.jar"
java_bin=""
if [[ -n "${JAVA_HOME:-}" ]]; then java_bin="$JAVA_HOME/bin/"; fi

if [[ ! -x "$tools/aapt2" || ! -f "$platform" ]]; then
    echo "Install Android SDK Platform 36 and Build Tools 36.0.0." >&2
    exit 1
fi

work="$PWD/build"
version=v0.8.7
digest=e85d311ade195fe90d6b018585bb86f2f0d8c5ec61f52603b016a6a5d78c6cc4
archive="$work/tun2proxy/tun2proxy-$version.zip"
mkdir -p "$work/tun2proxy" "$work/generated" "$work/classes" "$work/dex" "$work/package" "$work/outputs"

if [[ ! -f "$archive" ]]; then
    curl -fL --retry 2 "https://github.com/tun2proxy/tun2proxy/releases/download/$version/tun2proxy-android-libs.zip" -o "$archive.part"
    mv "$archive.part" "$archive"
fi
printf '%s  %s\n' "$digest" "$archive" | shasum -a 256 -c -

for abi in arm64-v8a armeabi-v7a x86_64 x86; do
    mkdir -p "$work/package/lib/$abi"
    unzip -p "$archive" "tun2proxy-android-libs/$abi/libtun2proxy.so" > "$work/package/lib/$abi/libtun2proxy.so"
done

"$tools/aapt2" compile --dir src/main/res -o "$work/resources.zip"
"$tools/aapt2" link -I "$platform" --manifest src/main/AndroidManifest.xml \
    --min-sdk-version 33 --target-sdk-version 36 --version-name 0.1.2 --version-code 3 \
    --java "$work/generated" -o "$work/package/base.apk" "$work/resources.zip"

"${java_bin}javac" --release 17 -classpath "$platform" -d "$work/classes" \
    src/main/java/io/trafficlens/mobile/*.java src/main/java/com/github/shadowsocks/bg/*.java \
    "$work/generated/io/trafficlens/mobile/R.java"
"${java_bin}jar" cf "$work/classes.jar" -C "$work/classes" .
"$tools/d8" --min-api 33 --lib "$platform" --output "$work/dex" "$work/classes.jar"
cp "$work/dex/classes.dex" "$work/package/classes.dex"
mkdir -p "$work/package/assets/licenses"
cp licenses/tun2proxy-MIT.txt "$work/package/assets/licenses/"
(cd "$work/package" && zip -q -0 -r base.apk classes.dex lib assets)
"$tools/zipalign" -P 16 -f 4 "$work/package/base.apk" "$work/aligned.apk"

if [[ ! -f "$work/debug.keystore" ]]; then
    "${java_bin}keytool" -genkeypair -keystore "$work/debug.keystore" -storepass android \
        -alias androiddebugkey -keypass android -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Traffic Lens Debug" -noprompt
fi
apk="$work/outputs/Traffic-Lens-Android.apk"
"$tools/apksigner" sign --ks "$work/debug.keystore" --ks-pass pass:android --out "$apk" "$work/aligned.apk"
"$tools/apksigner" verify "$apk"
printf '%s\n' "$apk"
