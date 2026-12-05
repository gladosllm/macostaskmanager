#!/bin/zsh
set -e
cd "$(dirname "$0")"
NAME="Task Manager"
APP="dist/$NAME.app"
rm -rf dist && mkdir -p dist

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" dist/icon_out
cargo build --release
xcrun actool assets/AppIcon.icon --compile dist/icon_out --output-format human-readable-text \
  --output-partial-info-plist dist/icon_out/partial.plist --app-icon AppIcon --include-all-app-icons \
  --enable-on-demand-resources NO --development-region en --target-device mac \
  --minimum-deployment-target 26.0 --platform macosx >/dev/null
cp dist/icon_out/Assets.car dist/icon_out/AppIcon.icns "$APP/Contents/Resources/"
cp target/release/taskmgr "$APP/Contents/MacOS/taskmgr"
cat > "$APP/Contents/Info.plist" <<'PL'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Task Manager</string>
<key>CFBundleDisplayName</key><string>Task Manager</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>ru</string></array>
<key>CFBundleIdentifier</key><string>local.taskmgr</string>
<key>CFBundleExecutable</key><string>taskmgr</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleIconName</key><string>AppIcon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PL
for l in en ru; do mkdir -p "$APP/Contents/Resources/$l.lproj"; done
printf '"CFBundleName" = "Task Manager";\n"CFBundleDisplayName" = "Task Manager";\n' > "$APP/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"CFBundleName" = "Диспетчер задач";\n"CFBundleDisplayName" = "Диспетчер задач";\n' > "$APP/Contents/Resources/ru.lproj/InfoPlist.strings"
codesign --force --deep --sign - "$APP"

STAGE=dist/stage
mkdir -p $STAGE && cp -R "$APP" $STAGE/ && ln -s /Applications $STAGE/Applications
hdiutil create -volname "$NAME" -srcfolder $STAGE -ov -format UDZO "dist/$NAME.dmg" >/dev/null
rm -rf $STAGE dist/icon_out
echo "Готово:"; ls -la dist
