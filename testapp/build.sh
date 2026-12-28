#!/usr/bin/env bash
# Builds testapp/build/probe.apk with the SDK's own tools (no Gradle).
# Needs ANDROID_SDK_ROOT with build-tools and a platform, plus a JDK.
set -euo pipefail
cd "$(dirname "$0")"
sdk=${ANDROID_SDK_ROOT:?set ANDROID_SDK_ROOT}
bt=$(ls -d "$sdk"/build-tools/* | sort -V | tail -1)
jar=$(ls -d "$sdk"/platforms/*/android.jar | sort -V | tail -1)
rm -rf build && mkdir -p build/classes
"$bt/aapt2" link -o build/base.apk --manifest AndroidManifest.xml -I "$jar"
javac -nowarn --release 8 -classpath "$jar" -d build/classes $(find src -name '*.java') 2>&1 | grep -v 'warning' || true
"$bt/d8" --min-api 21 --lib "$jar" --output build $(find build/classes -name '*.class')
(cd build && zip -q base.apk classes.dex)
"$bt/zipalign" -f 4 build/base.apk build/aligned.apk
# Throwaway test key, generated per build.
keytool -genkeypair -keystore build/test.jks -storepass android -keypass android -alias t \
  -dname CN=nexdroid-test -keyalg RSA -keysize 2048 -validity 3650 2>/dev/null
"$bt/apksigner" sign --ks build/test.jks --ks-pass pass:android --min-sdk-version 21 --out build/probe.apk build/aligned.apk
echo "testapp/build/probe.apk"
