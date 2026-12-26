#!/usr/bin/env bash
# Builds the test for Android: command line programs, and an app (APK).
# Needs: ANDROID_NDK_HOME (r28 or newer), and for the app ANDROID_HOME with
# build-tools and a platform. Also needs the Rust Android targets and a JDK.
set -euo pipefail
cd "$(dirname "$0")"

API=24 # Android 7
LLVM=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*)
export LIBCLANG_PATH="${LIBCLANG_PATH:-$LLVM/lib}"

build() { # rust target, clang target, Android ABI name
  local env=${1//-/_}
  export "CC_$env=$LLVM/bin/$2$API-clang" "AR_$env=$LLVM/bin/llvm-ar"
  export "CARGO_TARGET_${env^^}_LINKER=$LLVM/bin/$2$API-clang"
  export "BINDGEN_EXTRA_CLANG_ARGS_$env=--sysroot=$LLVM/sysroot --target=$2$API"
  cargo build --release --target "$1"
  mkdir -p "out/cli/$3" "out/apk/lib/$3"
  cp "target/$1/release/hmmm-android-test" "out/cli/$3/"
  cp "target/$1/release/libhmmm_android_test.so" "out/apk/lib/$3/"
}

rm -rf out
build aarch64-linux-android aarch64-linux-android arm64-v8a
build armv7-linux-androideabi armv7a-linux-androideabi armeabi-v7a
build x86_64-linux-android x86_64-linux-android x86_64

if [ "${1:-}" = --static ]; then
  # Also a version that needs no Android system, to run on an ARM Linux machine.
  # Fails with NDK r30, whose own C library brings a conflicting copy of Rust.
  RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --bin hmmm-android-test \
    --target aarch64-linux-android --target-dir target/static
  mkdir -p out/cli/arm64-v8a-static
  cp target/static/aarch64-linux-android/release/hmmm-android-test out/cli/arm64-v8a-static/
fi

[ -n "${ANDROID_HOME:-}" ] || { echo "ANDROID_HOME is not set, so no app was built"; exit 0; }
TOOLS=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
PLATFORM=$(ls -d "$ANDROID_HOME"/platforms/* | sort -V | tail -1)/android.jar
javac --release 11 -cp "$PLATFORM" -d out/classes $(find app/java -name '*.java')
"$TOOLS/d8" --release --min-api $API --lib "$PLATFORM" --output out/apk $(find out/classes -name '*.class')
"$TOOLS/aapt2" link --manifest app/AndroidManifest.xml -I "$PLATFORM" \
  --min-sdk-version $API --target-sdk-version 35 -o out/app.zip
# The libraries are stored uncompressed, because Android loads them straight from the APK.
(cd out/apk && zip -q ../app.zip classes.dex && zip -q0r ../app.zip lib)
"$TOOLS/zipalign" -f -P 16 4 out/app.zip out/aligned.apk

# A throwaway key: enough to install the test on your own phone.
KEY="${ANDROID_TEST_KEY:-$HOME/.android/debug.keystore}"
[ -f "$KEY" ] || { mkdir -p "$(dirname "$KEY")"; keytool -genkeypair -keystore "$KEY" -storepass android \
  -alias androiddebugkey -dname "CN=Android Debug" -keyalg RSA -validity 10000; }
"$TOOLS/apksigner" sign --ks "$KEY" --ks-pass pass:android --out out/hmmm-android-test.apk out/aligned.apk
echo "Built out/hmmm-android-test.apk and out/cli/"
