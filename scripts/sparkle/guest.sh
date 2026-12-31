#!/bin/bash
# Run only inside the disposable macOS guest from smoke_sparkle_tart.sh.
set -euo pipefail
share='/Volumes/My Shared Files/UpdateTest'
test "$(stat -f %Su /dev/console)" = "$(id -un)"
test -f "$share/seed.zip"
dir=$(mktemp -d "$HOME/UpdateTest.XXXXXX")
cd "$dir"
mkdir project config feed
echo '{"shell":"/bin/sh"}' >config/config.json
export ULTRA_TERMINAL_CONFIG_HOME="$dir/config" ULTRA_ICED_WINDOW_WIDTH=1100 ULTRA_ICED_WINDOW_HEIGHT=700
app="$dir/Ultra Terminal.app"
bin="$app/Contents/MacOS/Ultra Terminal"
ditto -x -k "$share/seed.zip" "$dir"
codesign --verify --deep --strict "$app"
version() { plutil -extract CFBundleVersion raw "$app/Contents/Info.plist"; }
test "$(version)" = 20261231050100
ruby -run -e httpd feed -b 127.0.0.1 -p 18752 >http.log 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT
sleep 1
kill -0 "$server"

for scenario in altered-feed altered-dmg upgrade; do
    cp "$share"/{update.dmg,appcast.xml} feed/
    case "$scenario" in
        altered-feed)
            sed -i '' 's/<title>Ultra Terminal</<title>Ultra TerminaX</' feed/appcast.xml
            if cmp -s feed/appcast.xml "$share/appcast.xml"; then exit 1; fi
            expected="SUSparkleErrorDomain 1000"
            ;;
        altered-dmg)
            ruby -e 'File.open("feed/update.dmg","r+b") { |f| f.seek(2500); v=f.readbyte; f.seek(2500); f.write((v ^ 1).chr) }'
            expected="SUSparkleErrorDomain 4005"
            ;;
        upgrade) expected="update staged for quit (20261231050101)" ;;
    esac
    defaults write dev.ultra.terminal SUEnableAutomaticChecks -bool true
    defaults write dev.ultra.terminal SUAutomaticallyUpdate -bool true
    defaults write dev.ultra.terminal SUHasLaunchedBefore -bool true
    defaults write dev.ultra.terminal SULastCheckTime -date '2024-01-01 00:00:00 +0000'
    export ULTRA_ICED_NATIVE_MENU_REPORT_PATH="$dir/menu.json"
    "$bin" --project "$dir/project" >"$scenario.log" 2>&1 &
    pid=$!
    for _ in {1..60}; do
        kill -0 "$pid"
        if grep -Fq "$expected" "$scenario.log" && grep -Fq "$dir/project" config/workspace.json 2>/dev/null; then break; fi
        sleep 1
    done
    grep -F "$expected" "$scenario.log" || { tail "$scenario.log"; exit 1; }
    grep -Fq "$dir/project" config/workspace.json
    grep -Fq 'application.updates.check' menu.json
    if [[ "$scenario" = altered-feed ]]; then
        if grep -q 'GET /update.dmg' http.log; then exit 1; fi
    fi
    # The app and its interactive shell must still be live before a normal quit.
    shell=$(pgrep -P "$pid" -x sh | head -1)
    sleep 2
    kill -0 "$pid" "$shell"
    test "$(version)" = 20261231050100
    osascript -l JavaScript -e "ObjC.import('AppKit'); $.NSRunningApplication.runningApplicationWithProcessIdentifier($pid).terminate"
    for _ in {1..20}; do
        if ! kill -0 "$pid" 2>/dev/null; then break; fi
        sleep 1
    done
    if kill -0 "$pid" 2>/dev/null; then exit 1; fi
    wait "$pid"
    sleep 3
    if [[ "$scenario" != upgrade ]]; then
        test "$(version)" = 20261231050100
        echo "$scenario rejected and build unchanged"
    fi
done

for _ in {1..30}; do
    if [[ "$(version)" = 20261231050101 ]]; then break; fi
    sleep 1
done
test "$(version)" = 20261231050101
codesign --verify --strict --deep "$app"
defaults write dev.ultra.terminal SUEnableAutomaticChecks -bool false
ULTRA_ICED_CAPTURE_PATH="$dir/restored.png" "$bin" >restore.log 2>&1
test -s restored.png
grep -q ExistingStable restore.log
grep -Fq "$dir/project" config/workspace.json
echo 'Sparkle upgrade, signature, shell continuity until quit and workspace restoration passed.'
