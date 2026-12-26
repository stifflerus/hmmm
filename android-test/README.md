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

## Results (26 December 2026)

It builds for 64-bit and 32-bit ARM and x86-64. rquickjs ships no Android bindings, so it needs its `bindgen` feature there.

| Where | What it shows | Sandbox checks |
|---|---|---|
| Google Pixel 6a, Android 16 | the app runs on a real phone, at close to the speed of the servers | all pass |
| Android 11 and 15 emulators, x86-64 | the app installs and runs; on GitHub (Android 15) a whole large-game move takes 33 ms compiled, 9 ms with the reset | all pass |
| 64-bit ARM server (GitHub) | the Android ARM build on real ARM hardware, without an Android system | all pass |
| 32-bit ARM | builds only | |

Typical time for one whole move, which is one `update` and six views:

| | Crazy Eights, cloud x86 | Crazy Eights, ARM server | Large game, cloud x86 | Large game, ARM server | Crazy Eights, Pixel 6a | Large game, Pixel 6a |
|---|---|---|---|---|---|---|
| Load from source for each call | 2.2 ms | 2.3 ms | 126 ms | 172 ms | 2.6 ms | 187 ms |
| Compile once, new environment for each call | 1.2 ms | 1.4 ms | 25 ms | 30 ms | 1.5 ms | 32 ms |
| Compile once, one environment for all views | 0.6 ms | 0.7 ms | 12 ms | 14 ms | 0.8 ms | 15 ms |
| Load once, reset memory before each call | 0.3 ms | 0.4 ms | 8 ms | 10 ms | 0.5 ms | 11 ms |

The last row is an experiment (`src/template.rs`). QuickJS memory only works at its original address, so one loaded copy can serve one call at a time.

Crazy Eights played out identically everywhere. `Math.sin`, `Math.pow` and similar did not: all five systems tried (Linux, two Android emulators, the ARM server and the Pixel) gave different results. A replay of a game that uses them could differ between devices.
