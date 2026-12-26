#!/usr/bin/env bash
# Installs the app on the connected phone or emulator, runs it and prints its report.
set -euo pipefail
cd "$(dirname "$0")"
ADB="${ANDROID_HOME:+$ANDROID_HOME/platform-tools/}adb"
APP=org.hmmm.androidtest

"$ADB" install -r out/hmmm-android-test.apk
"$ADB" logcat -c
"$ADB" shell am start -W -n $APP/.MainActivity
for _ in $(seq "${WAIT:-300}"); do
  report=$("$ADB" logcat -d -v raw -s HmmmTest:I)
  if grep -q '^DONE' <<<"$report"; then
    echo "$report"
    ! grep -q FAILED <<<"$report"
    exit
  fi
  sleep 1
done
echo "The app did not finish. Last log lines:"
"$ADB" logcat -d | tail -50
exit 1
