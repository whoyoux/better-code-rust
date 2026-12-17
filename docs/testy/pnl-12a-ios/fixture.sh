#!/bin/bash
set -euo pipefail
app="${BETTER_CODE_DATA_DIR:?}/Probe.app"
mkdir -p "$app"
xcrun --sdk iphonesimulator clang -target arm64-apple-ios18.0-simulator -fobjc-arc \
    -framework UIKit -framework Foundation -framework QuartzCore Fixture.m -o "$app/Probe"
cat > "$app/Info.plist" <<'PLIST'
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.pnl12a.probe</string>
<key>CFBundleExecutable</key><string>Probe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
<key>UISceneConfigurations</key><dict>
<key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneDelegateClassName</key><string>Fixture</string>
</dict></array></dict></dict>
</dict></plist>
PLIST
xcrun simctl install "${UDID:?}" "$app"
xcrun simctl launch "$UDID" local.pnl12a.probe
