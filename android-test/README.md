# Android test

Checks that Rust with embedded QuickJS (through [rquickjs](https://github.com/DelSkayn/rquickjs) 0.15) builds and runs on Android, and how fast. This is a test, not the Android host app, and nothing in the engine depends on it.

It runs two games in the sandbox the engine design describes: Crazy Eights, and a made-up large game with about 560 KB of code and 80 KB of state. It checks the sandbox limits, checks that every device computes the same game, and times each step.

## Run it

On this computer:

```
cargo run --release
```

On a phone, open `hmmm-android-test.apk` on it and tap **Share results** when it finishes. To build the APK yourself, set `ANDROID_NDK_HOME` and `ANDROID_HOME`, then:

```
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
./build.sh
./run-app.sh   # optional: installs and runs it over USB, or in an emulator
```
