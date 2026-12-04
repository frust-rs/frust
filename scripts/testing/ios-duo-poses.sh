#!/usr/bin/env bash
# scripts/testing/ios-duo-poses.sh — walk the iPhone Duo simulator poses and
# capture one screenshot per pose.
#
# `xcrun simctl` has no pose command. The poses are switched in Xcode's
# Device Hub app, whose bottom-toolbar buttons (Rotate Right, Closed,
# Partially Open, Open) are reachable through macOS accessibility scripting.
# This script clicks them through System Events, locating each button by its
# accessibility help text (never by button index or screen coordinates; the
# toolbar container itself is a fixed accessibility path), and takes a
# `simctl io screenshot` after every step.
#
# Walk (12 screenshots), in order:
#   closed   rotations 0..3   -> closed-r0..r3    outer display (--display=1)
#   open     rotations 0..3   -> open-r0..r3      inner display (--display=3)
#   partial  rotations 0..3   -> partial-r0..r3   inner display (--display=3)
# Each pose is rotated four quarter turns (one Rotate Right click per step), so
# it ends in the rotation it started in. The device is finally returned to the
# Closed pose. Rotation steps are relative to the rotation the device starts in
# (start it upright), and a failure mid-walk leaves the device where it stopped:
# the script then prints the pose and rotation step it had reached.
#
# Requirements:
#   - macOS with Xcode 27.1 or later (Device Hub ships inside Xcode).
#   - Device Hub (process "DeviceHub") running with ONE device window open for
#     the booted iPhone Duo simulator.
#   - The calling terminal must have the macOS Accessibility permission
#     (System Settings > Privacy & Security > Accessibility) and be allowed to
#     control System Events (Automation).
#   - The app under test must already be in the foreground on the simulator;
#     this script neither installs nor launches anything.
#   - Only macOS built-ins: osascript, xcrun, sips, pgrep.
#
# Usage:
#   scripts/testing/ios-duo-poses.sh [--udid UDID] [--out DIR] [--settle SECONDS]
#
#   --udid UDID        Simulator to capture. Defaults to the single booted
#                       iPhone Duo; none or more than one is a hard error.
#   --out DIR          Output directory (created if missing). Defaults to
#                       ./duo-poses-<UTC timestamp> under the current directory.
#   --settle SECONDS   Seconds to wait after each pose or rotation change before
#                       capturing (default: 3).
#
# Environment:
#   DUO_HUB_PROCESS    Accessibility process name of Device Hub (default:
#                       DeviceHub). Overridable only for testing failure paths.
#
# Output: <out>/<pose>-r<N>.png (12 files) and <out>/index.txt listing each
# file with its pose, rotation step, display and pixel size. The output
# directory is printed last. Exit is non-zero if any step fails.

set -euo pipefail

HUB_PROCESS="${DUO_HUB_PROCESS:-DeviceHub}"
# Toolbar group holding the pose buttons, as seen with Xcode 27.2.
TOOLBAR='group 3 of splitter group 1 of group 1 of splitter group 1 of group 1 of window 1'

UDID=""
OUT=""
SETTLE=3

usage() {
  # Print the leading comment block (minus the shebang) as help text.
  sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'
}

die() {
  echo "ios-duo-poses: $*" >&2
  exit 1
}

while [ $# -gt 0 ]; do
  case "$1" in
    --udid) [ $# -ge 2 ] || die "--udid needs a value"; UDID="$2"; shift 2 ;;
    --out) [ $# -ge 2 ] || die "--out needs a value"; OUT="$2"; shift 2 ;;
    --settle) [ $# -ge 2 ] || die "--settle needs a value"; SETTLE="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown argument: $1" ;;
  esac
done

[[ "$SETTLE" =~ ^[0-9]+(\.[0-9]+)?$ ]] \
  || die "--settle must be a number of seconds, got '$SETTLE'"

[ "$(uname -s)" = "Darwin" ] || die "macOS only"
command -v xcrun >/dev/null 2>&1 || die "xcrun not found (install Xcode 27.1 or later)"
command -v osascript >/dev/null 2>&1 || die "osascript not found"

xcode_version() {
  xcodebuild -version 2>/dev/null | tr '\n' ' ' || true
}

# --- Resolve the simulator ----------------------------------------------------
booted="$(xcrun simctl list devices booted | grep 'iPhone Duo' || true)"
if [ -z "$UDID" ]; then
  count="$(printf '%s' "$booted" | grep -c . || true)"
  [ "$count" -ge 1 ] || die "no booted iPhone Duo simulator found (boot one first)"
  if [ "$count" -gt 1 ]; then
    ids="$(printf '%s\n' "$booted" | grep -Eo '[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}' | tr '\n' ' ')"
    die "more than one booted iPhone Duo simulator ($ids); pass --udid"
  fi
  UDID="$(printf '%s\n' "$booted" | grep -Eo '[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}')"
else
  printf '%s\n' "$booted" | grep -q "$UDID" \
    || die "$UDID is not a booted iPhone Duo simulator"
fi

# --- Device Hub checks ----------------------------------------------------------
pgrep -x "$HUB_PROCESS" >/dev/null 2>&1 \
  || die "Device Hub is not running (process '$HUB_PROCESS'); open it from Xcode > Open Developer Tool > Device Hub and show the simulator window"

# osa_find_all — print "<index>=<help text>" for every toolbar button.
osa_find_all() {
  osascript <<APPLESCRIPT
tell application "System Events" to tell process "$HUB_PROCESS"
  if (count of windows) is 0 then error "NOWINDOW"
  set g to $TOOLBAR
  set hs to help of every button of g
  set out to ""
  repeat with i from 1 to count of hs
    set h to item i of hs
    if h is not missing value then set out to out & i & "=" & h & linefeed
  end repeat
  return out
end tell
APPLESCRIPT
}

# click_help NAME — click the toolbar button whose help text is exactly NAME.
click_help() {
  local name="$1" res
  res="$(osascript <<APPLESCRIPT 2>&1
tell application "System Events" to tell process "$HUB_PROCESS"
  if (count of windows) is 0 then error "NOWINDOW"
  set g to $TOOLBAR
  set hs to help of every button of g
  repeat with i from 1 to count of hs
    if (item i of hs) is "$name" then
      click button i of g
      return "clicked"
    end if
  end repeat
  error "NOBUTTON"
end tell
APPLESCRIPT
)" || die "could not click '$name' in Device Hub: $res ($(xcode_version))"
  [ "$res" = "clicked" ] || die "click on '$name' did not report success: $res"
}

# Enumerate the toolbar; explain a failed accessibility lookup.
inventory="$(osa_find_all 2>&1)" || {
  case "$inventory" in
    *NOWINDOW*) die "Device Hub is running but has no device window; open the iPhone Duo simulator window in it" ;;
    *-1743*|*-25211*|*"not allowed"*) die "Accessibility/Automation permission denied for this terminal: $inventory" ;;
    *) die "could not read Device Hub toolbar: $inventory ($(xcode_version))" ;;
  esac
}
for want in "Closed" "Partially Open" "Open" "Rotate Right"; do
  printf '%s\n' "$inventory" | grep -qx "[0-9]*=$want" \
    || die "Device Hub control '$want' not found in the toolbar; this script needs Xcode 27.1 or later (found: $(xcode_version))"
done

# --- Output ---------------------------------------------------------------------
if [ -z "$OUT" ]; then
  OUT="./duo-poses-$(date -u +%Y%m%dT%H%M%SZ)"
fi
mkdir -p "$OUT"
INDEX="$OUT/index.txt"
printf '# file\tpose\trotation\tdisplay\tpixels\n' >"$INDEX"

# Where the walk is, for the message printed when it stops early.
AT_POSE="(not started)"
AT_ROT=0
DONE=0
on_exit() {
  [ "$DONE" -eq 1 ] \
    || echo "ios-duo-poses: stopped early at pose '$AT_POSE', rotation step $AT_ROT; the device was left there" >&2
}
trap on_exit EXIT

capture() {
  local pose="$1" rot="$2" display="$3" file w h
  file="$pose-r$rot.png"
  xcrun simctl io "$UDID" screenshot --display="$display" "$OUT/$file" >/dev/null 2>&1 \
    || die "screenshot failed for $file (display $display, udid $UDID)"
  [ -s "$OUT/$file" ] || die "screenshot $file is empty"
  w="$(sips -g pixelWidth "$OUT/$file" | awk '/pixelWidth/ {print $2}')"
  h="$(sips -g pixelHeight "$OUT/$file" | awk '/pixelHeight/ {print $2}')"
  printf '%s\t%s\t%s\t%s\t%sx%s\n' "$file" "$pose" "$rot" "$display" "$w" "$h" >>"$INDEX"
  echo "captured $file (display $display, ${w}x${h})"
}

walk_pose() {
  local pose="$1" button="$2" display="$3" rot
  echo "pose: $pose"
  click_help "$button"
  AT_POSE="$pose"
  AT_ROT=0
  sleep "$SETTLE"
  for rot in 0 1 2 3; do
    capture "$pose" "$rot" "$display"
    click_help "Rotate Right"
    AT_ROT=$(( (rot + 1) % 4 ))
    sleep "$SETTLE"
  done
  # The fourth click above completed the turn back to the starting rotation.
}

walk_pose closed "Closed" 1
walk_pose open "Open" 3
walk_pose partial "Partially Open" 3

echo "returning to Closed"
click_help "Closed"
sleep "$SETTLE"
DONE=1

echo "$OUT"
