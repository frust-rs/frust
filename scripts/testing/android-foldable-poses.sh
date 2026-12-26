#!/usr/bin/env bash
# scripts/testing/android-foldable-poses.sh — walk an already running Android
# emulator through foldable poses with a frust app in front, check the app
# survived each step, and save a screenshot per step.
#
# This script never creates an AVD, never downloads anything and never starts
# an emulator. Only an emulator serial (emulator-NNNN) is accepted: any other
# serial is refused before adb is asked about it.
#
# Usage:
#   scripts/testing/android-foldable-poses.sh --serial <emulator-serial>
#       --package <application id> [--activity <component>] [--out <dir>]
#       [--play-shots] [--shot-size <W>x<H>]... [--marker <text>]
#       [--align-device-states] [--allow-unknown]
#
#   --serial SERIAL        Running emulator, e.g. emulator-5554. Required.
#   --package ID           Application id of the installed app. Required.
#   --activity COMPONENT   package/.Activity to launch. Defaults to the
#                          package's launcher activity.
#   --out DIR              Output directory (created if missing). Defaults to
#                          build/foldable-poses-<UTC timestamp> in the repository
#                          (git-ignored; it holds unfiltered device logs).
#   --play-shots           Also save play-foldable-unfolded.png (open pose) and
#                          play-foldable-folded-portrait.png (closed pose), and
#                          check the Google Play aspect ratios.
#   --shot-size WxH        Repeatable; implies --play-shots. In the open pose,
#                          override the display size (`wm size`), capture
#                          play-<W>x<H>.png and reset. Google's own tool captures
#                          2106x2106, 2688x2016 and 1260x2016.
#   --marker TEXT          Text that must still be on screen after every step,
#                          read from `uiautomator dump`.
#   --align-device-states  Before the walk, shift the emulator's device-state
#                          ids to the ones the system image maps (see "Device
#                          states" below). Needs an image that allows
#                          `adb root`, and restarts the Android framework. If
#                          adbd was not root before, `adb unroot` runs when the
#                          script ends, also on failure, INT and TERM.
#   --allow-unknown        Exit 0 instead of 3 when nothing failed but a step was
#                          SKIP or UNKNOWN (for images that cannot do a step).
#
# Environment:
#   FOLDABLE_SETTLE   Seconds to wait after each step (default: 5).
#
# Creating and starting an AVD (run these yourself, once; see
# docs/testing/android-emulator-lab.md):
#   export ANDROID_HOME="$HOME/Android/Sdk"
#   export PATH="$ANDROID_HOME/emulator:$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
#   sdkmanager 'system-images;android-35;google_apis;x86_64'
#   echo no | avdmanager create avd -n frust_fold76 -k 'system-images;android-35;google_apis;x86_64' -d '7.6in Foldable'
#   echo no | avdmanager create avd -n frust_fold8 -k 'system-images;android-35;google_apis;x86_64' -d '8in Foldable'
#   echo no | avdmanager create avd -n frust_tablet -k 'system-images;android-35;google_apis;x86_64' -d pixel_tablet
#   emulator @frust_fold76 -no-window -gpu host -accel on -noaudio -no-boot-anim -no-snapshot -port 5554
#   adb -s emulator-5554 wait-for-device
#
# Device states: emulator 37 numbers closed, half-opened and opened 1, 2 and 3,
# while the API 35 google_apis image maps 0, 1 and 2. Unaligned, the closed pose
# keeps the full-size display and is reported to apps as half open, and the
# half-opened pose is reported as flat. The posture steps are then UNKNOWN; run
# again with --align-device-states. The change lasts until the next cold boot.
#
# Steps: launch; posture opened, half-opened, closed, reopened; rotate and back;
# density change and reset; split-screen enter, resize (divider drag) and leave.
#
# After every step: the pid is unchanged, logcat shows no activity relaunch for
# the package, the marker (if given) is still on screen, and a screenshot
# NN-<step>.png (plus NN-<step>.logcat) is saved. One line is printed per step:
#   PASS|FAIL|SKIP|UNKNOWN <step> <detail>
# UNKNOWN means a check could not be made (marker unreadable, app not in front,
# device state not read back as requested); it is never counted as a pass.
#
# A posture step passes only when the committed state (`cmd device_state state`)
# is the requested one, the image reports that state to apps as the same pose,
# and the display size fits: closed differs from the size recorded in the opened
# step, half-opened and reopened equal it.
#
# With --play-shots, a WARN line names each saved shot with a side under 960 px
# (Play Console's minimum); it does not change the exit status.
#
# The last line counts the PASS, FAIL, SKIP and UNKNOWN lines.
#
# Exit status:
#   0  every step passed (or, with --allow-unknown, no step failed)
#   1  at least one FAIL line (step or Play ratio)
#   2  usage error, refused serial, or a precondition that stopped the run
#   3  no FAIL line, but at least one step was SKIP or UNKNOWN

set -euo pipefail

usage() {
  # Print the leading comment block (minus the shebang) as help text.
  sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'
}

die() {
  echo "android-foldable-poses: $*" >&2
  exit 2
}

note() {
  echo "android-foldable-poses: $*" >&2
}

# --- Arguments ----------------------------------------------------------------

SERIAL=""
PACKAGE=""
ACTIVITY=""
OUT=""
MARKER=""
PLAY=0
ALIGN=0
ALLOW_UNKNOWN=0
SHOT_SIZES=()
SETTLE="${FOLDABLE_SETTLE:-5}"

while [ $# -gt 0 ]; do
  case "$1" in
    --serial) [ $# -ge 2 ] || die "--serial needs a value"; SERIAL="$2"; shift 2 ;;
    --package) [ $# -ge 2 ] || die "--package needs a value"; PACKAGE="$2"; shift 2 ;;
    --activity) [ $# -ge 2 ] || die "--activity needs a value"; ACTIVITY="$2"; shift 2 ;;
    --out) [ $# -ge 2 ] || die "--out needs a value"; OUT="$2"; shift 2 ;;
    --marker) [ $# -ge 2 ] || die "--marker needs a value"; MARKER="$2"; shift 2 ;;
    --play-shots) PLAY=1; shift ;;
    --align-device-states) ALIGN=1; shift ;;
    --allow-unknown) ALLOW_UNKNOWN=1; shift ;;
    --shot-size)
      [ $# -ge 2 ] || die "--shot-size needs a value"
      [[ "$2" =~ ^[1-9][0-9]*x[1-9][0-9]*$ ]] || die "--shot-size must be <W>x<H>, got '$2'"
      SHOT_SIZES+=("$2"); PLAY=1; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown argument: $1" ;;
  esac
done

[ -n "$SERIAL" ] || die "--serial is required (see --help)"
# Must stay ahead of every adb call: a physical device is never contacted.
[[ "$SERIAL" =~ ^emulator-[0-9]+$ ]] \
  || die "refusing serial '$SERIAL': not an emulator (expected emulator-NNNN); physical devices are never touched"
[ -n "$PACKAGE" ] || die "--package is required (see --help)"
# Package and component reach the device shell, so their characters are limited.
[[ "$PACKAGE" =~ ^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z0-9_]+)+$ ]] \
  || die "--package is not an application id: '$PACKAGE'"
[ -z "$ACTIVITY" ] || [[ "$ACTIVITY" =~ ^[A-Za-z0-9._]+/[A-Za-z0-9._]+$ ]] \
  || die "--activity must be a component like $PACKAGE/.MainActivity, got '$ACTIVITY'"
[[ "$SETTLE" =~ ^[0-9]+(\.[0-9]+)?$ ]] \
  || die "FOLDABLE_SETTLE must be a number of seconds, got '$SETTLE'"
command -v adb >/dev/null 2>&1 || die "adb not found on PATH; install Android SDK platform-tools"

adb_() {
  adb -s "$SERIAL" "$@" </dev/null
}

# Device shell command with CRs stripped; empty output on failure.
dsh() {
  adb_ shell "$@" 2>/dev/null | tr -d '\r' || true
}

# --- Preflight ----------------------------------------------------------------

console="$(adb_ emu avd name 2>&1 | tr -d '\r')" \
  || die "'$SERIAL' does not answer 'adb emu' (is the emulator running?): $console"
grep -qx 'OK' <<<"$console" \
  || die "'$SERIAL' does not answer 'adb emu' (is the emulator running?): $console"
[ "$(dsh getprop sys.boot_completed)" = "1" ] || die "$SERIAL has not finished booting"
grep -q '^package:' <<<"$(dsh pm path "$PACKAGE")" \
  || die "package '$PACKAGE' is not installed on $SERIAL"

if [ -z "$ACTIVITY" ]; then
  ACTIVITY="$(dsh cmd package resolve-activity --brief \
    -a android.intent.action.MAIN -c android.intent.category.LAUNCHER "$PACKAGE" | tail -n 1)"
  [[ "$ACTIVITY" =~ ^[A-Za-z0-9._]+/[A-Za-z0-9._]+$ ]] \
    || die "no launcher activity found for '$PACKAGE'; pass --activity"
fi

if [ -z "$OUT" ]; then
  # Under the git-ignored /build/ directory, as android-smoke.sh does.
  REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
  OUT="$REPO_ROOT/build/foldable-poses-$(date -u +%Y%m%dT%H%M%SZ)"
fi
mkdir -p "$OUT"

PKG_RE="${PACKAGE//./\\.}"
REMOTE_DUMP="/sdcard/frust-foldable-poses.xml"

# --- Cleanup: undo only what this script changed -----------------------------

ROTATIONS=0          # quarter turns not yet completed to a full turn
AUTOROTATE_BEFORE="" # set while accelerometer_rotation is overridden
DENSITY_CHANGED=0
DENSITY_BEFORE=""    # pre-existing density override, if any
SIZE_CHANGED=0
SIZE_BEFORE=""       # pre-existing size override, if any
SPLIT=0
SPLIT_TASK=""
SPLIT_OTHER=""       # package in the other half of the split
POSTURE_CHANGED=0    # set while the emulator may not be in the opened pose
ROOTED=0             # set when this script, not the caller, rooted adbd

restore_density() {
  if [ -n "$DENSITY_BEFORE" ]; then
    adb_ shell wm density "$DENSITY_BEFORE" >/dev/null 2>&1 || return 1
  else
    adb_ shell wm density reset >/dev/null 2>&1 || return 1
  fi
  DENSITY_CHANGED=0
}

restore_size() {
  if [ -n "$SIZE_BEFORE" ]; then
    adb_ shell wm size "$SIZE_BEFORE" >/dev/null 2>&1 || return 1
  else
    adb_ shell wm size reset >/dev/null 2>&1 || return 1
  fi
  SIZE_CHANGED=0
}

# `emu rotate` only turns one way, so returning means completing the full turn.
restore_rotation() {
  while [ "$ROTATIONS" -ne 0 ]; do
    adb_ emu rotate >/dev/null 2>&1 || return 1
    ROTATIONS=$(( (ROTATIONS + 1) % 4 ))
    sleep 1
  done
}

restore_autorotate() {
  [ -n "$AUTOROTATE_BEFORE" ] || return 0
  if [ "$AUTOROTATE_BEFORE" = "null" ]; then
    adb_ shell settings delete system accelerometer_rotation >/dev/null 2>&1 || return 1
  else
    adb_ shell settings put system accelerometer_rotation "$AUTOROTATE_BEFORE" >/dev/null 2>&1 || return 1
  fi
  AUTOROTATE_BEFORE=""
}

launch_app() {
  adb_ shell am start -W -a android.intent.action.MAIN \
    -c android.intent.category.LAUNCHER -n "$ACTIVITY" 2>&1 | tr -d '\r'
}

leave_split() {
  # Removing the other half collapses the split.
  [ -z "$SPLIT_OTHER" ] || dsh am force-stop "$SPLIT_OTHER" >/dev/null
  dsh input keyevent KEYCODE_HOME >/dev/null
  sleep 1
  launch_app >/dev/null 2>&1 || true
  SPLIT=0
}

# `adb unroot` restarts adbd, so the shell user is read back until it is there.
unroot() {
  local try uid
  adb_ unroot >/dev/null 2>&1 || return 1
  for try in $(seq 1 30); do
    sleep 1
    uid="$(dsh id -u)"
    [ -z "$uid" ] || [ "$uid" = 0 ] || return 0
  done
  return 1
}

cleanup() {
  local status=$?
  set +e
  [ "$SPLIT" -eq 0 ] || leave_split
  [ "$SIZE_CHANGED" -eq 0 ] || restore_size || note "could not restore wm size"
  [ "$DENSITY_CHANGED" -eq 0 ] || restore_density || note "could not restore wm density"
  restore_rotation || note "could not restore rotation"
  restore_autorotate || note "could not restore accelerometer_rotation"
  if [ "$POSTURE_CHANGED" -eq 1 ]; then
    set_posture 3 || note "could not return the emulator to the opened pose"
  fi
  adb_ shell rm -f "$REMOTE_DUMP" >/dev/null 2>&1
  # Last: the restores above run with the same rights as the steps did.
  [ "$ROOTED" -eq 0 ] || unroot || note "could not run 'adb unroot'; adbd may still be root"
  exit "$status"
}

# --- Device probes ------------------------------------------------------------

# set_posture ID — 1 closed, 2 half-opened, 3 opened. `adb emu` exits 0 even
# when the console refuses, so the reply text decides. Sets POSTURE_HOW.
set_posture() {
  local id="$1" reply fallback=""
  reply="$(adb_ emu posture "$id" 2>&1 | tr -d '\r')" || reply="KO: $reply"
  if ! grep -q 'KO' <<<"$reply"; then
    POSTURE_HOW="posture $id"
    return 0
  fi
  case "$id" in
    1) fallback=fold ;;
    3) fallback=unfold ;;
  esac
  if [ -n "$fallback" ]; then
    reply="$(adb_ emu "$fallback" 2>&1 | tr -d '\r')" || reply="KO: $reply"
    if ! grep -q 'KO' <<<"$reply"; then
      POSTURE_HOW="emu $fallback (posture refused)"
      return 0
    fi
  fi
  POSTURE_HOW="posture $id refused: $(tr '\n' ' ' <<<"$reply")"
  return 1
}

# "<id> <name>" of the committed device state, nothing if it cannot be read.
committed_state() {
  dsh cmd device_state state \
    | sed -nE "s/^Committed state: .*identifier=([0-9]+), name='([^']*)'.*/\1 \2/p" \
    | sed -n '1p'
}

# confirm_posture ID — sets UNSURE unless the committed state is the requested
# pose and the image's "<state>:<posture>" table, which is what apps are told,
# says the same.
confirm_posture() {
  local id="$1" want state number name map posture
  case "$id" in
    1) want=CLOSED ;;
    2) want=HALF_OPENED ;;
    *) want=OPENED ;;
  esac
  state="$(committed_state)"
  if [ -z "$state" ]; then
    UNSURE="; cannot read the committed device state"
    return 0
  fi
  number="${state%% *}"
  name="${state#* }"
  DETAIL="$DETAIL; state $name ($number)"
  if [ "$name" != "$want" ]; then
    UNSURE="; committed device state is $name, not $want"
    return 0
  fi
  map="$(dsh cmd overlay lookup android android:array/config_device_state_postures)"
  posture="$(awk -F: -v state="$number" '$1 == state { print $2; exit }' <<<"$map")"
  if [ -z "$posture" ]; then
    UNSURE="; cannot read what the image reports to apps for device state $number"
  elif [ "$posture" != "$id" ]; then
    UNSURE="; the image reports device state $number to apps as another pose (see --align-device-states)"
  fi
}

# Size of the first display as WxH, any override and rotation applied.
display_size() {
  dsh dumpsys window displays | grep -Eo 'cur=[0-9]+x[0-9]+' | sed -n '1s/cur=//p' || true
}

# Subtract one from every device-state id when the emulator counts from 1 and
# the image maps an id 0, then restart the framework, which reads the file only
# at start. The restart also drops the folded area, so it is put back.
align_device_states() {
  local file=/data/system/devicestate/device_state_configuration.xml
  local ids config area try uid
  ids="$(dsh cmd device_state print-states | grep -Eo 'identifier=[0-9]+' | cut -d= -f2 || true)"
  [ -n "$ids" ] \
    || die "--align-device-states: no device-state id in 'cmd device_state print-states'"
  if grep -qx 0 <<<"$ids" || ! grep -qx 1 <<<"$ids" \
    || ! grep -q '^0:' <<<"$(dsh cmd overlay lookup android android:array/config_device_state_postures)"; then
    note "device-state ids already match the image"
    return 0
  fi
  area="$(dsh wm folded-area | grep -Eo '[0-9]+,[0-9]+,[0-9]+,[0-9]+' || true)"
  uid="$(dsh id -u)"
  [[ "$uid" =~ ^[0-9]+$ ]] || die "cannot read the adb shell user"
  # Flagged before the call, so that an interrupt cannot leave adbd rooted.
  [ "$uid" -eq 0 ] || ROOTED=1
  adb_ root >/dev/null 2>&1 || true
  sleep 2
  adb_ wait-for-device
  [ "$(dsh id -u)" = 0 ] || die "--align-device-states needs an image that allows 'adb root'"
  config="$(dsh cat "$file")"
  [[ "$config" == *"<identifier>1</identifier>"* ]] || die "cannot read $file"
  config="$(awk '{
    out = ""
    while (match($0, /<identifier>[0-9]+</)) {
      out = out substr($0, 1, RSTART - 1) "<identifier>" (substr($0, RSTART + 12, RLENGTH - 13) - 1) "<"
      $0 = substr($0, RSTART + RLENGTH)
    }
    print out $0 }' <<<"$config")"
  adb -s "$SERIAL" shell "cat > $file" <<<"$config" || die "cannot write $file"
  dsh stop >/dev/null
  dsh setprop sys.boot_completed 0 >/dev/null
  dsh start >/dev/null
  for try in $(seq 1 90); do
    sleep 2
    [ "$(dsh getprop sys.boot_completed)" != 1 ] || break
    [ "$try" -lt 90 ] || die "the framework did not come back after the restart"
  done
  sleep 15
  [ -z "$area" ] || adb_ shell wm folded-area "$area" >/dev/null 2>&1 \
    || die "cannot restore the folded area $area"
}

wake_device() {
  dsh input keyevent KEYCODE_WAKEUP >/dev/null
  dsh wm dismiss-keyguard >/dev/null
}

app_pid() {
  dsh pidof "$PACKAGE"
}

# True if any display or split half has one of the app's activities resumed.
app_in_front() {
  grep -Eq "[Rr]esumedActivity.*[ {=]$PKG_RE/" <<<"$(dsh dumpsys activity activities)"
}

app_task_id() {
  dsh dumpsys activity activities \
    | sed -nE "s|.*[Rr]esumedActivity.* $PKG_RE/[^ }]* t([0-9]+).*|\1|p" | sed -n '1p'
}

# "<package> <left> <top> <right> <bottom>" of every activity in a split half.
split_halves() {
  dsh dumpsys activity containers | grep ActivityRecord | sed -nE \
    's!.* ([A-Za-z0-9_.]+)/[^ ]* t[0-9]+\}.* mode=(MULTI-WINDOW|multi-window) .* bounds=\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]$!\1 \3 \4 \5 \6!p' || true
}

# Bounds of the app's half as "<left> <top> <right> <bottom>".
app_half() {
  split_halves | awk -v app="$PACKAGE" '$1 == app { print $2, $3, $4, $5; exit }'
}

app_in_multiwindow() {
  [ -n "$(app_half)" ]
}

# Centre "<x> <y>" of a launcher icon for a preinstalled app, never this one.
launcher_icon() {
  local xml label box
  dsh rm -f "$REMOTE_DUMP" >/dev/null
  dsh uiautomator dump "$REMOTE_DUMP" >/dev/null
  xml="$(dsh cat "$REMOTE_DUMP" | grep -o '<node [^>]*>' || true)"
  for label in Messages Photos Chrome YouTube Gmail; do
    box="$(grep -F " text=\"$label\"" <<<"$xml" | grep -F launcher \
      | grep -Eo 'bounds="[^"]*"' | grep -Eo '[0-9]+' | sed -n '1,4p' | tr '\n' ' ' || true)"
    [ -n "$box" ] || continue
    awk '{ print int(($1 + $3) / 2), int(($2 + $4) / 2) }' <<<"$box"
    return 0
  done
}

# Size and rotation of the first display, to tell whether a rotate took effect.
orientation_signature() {
  dsh dumpsys window displays \
    | grep -Eo 'mCurrentRotation=[A-Za-z0-9_]+|mRotation=[A-Za-z0-9_]+|cur=[0-9]+x[0-9]+' \
    | awk -F= '!seen[$1]++' | tr '\n' ' ' || true
}

# `screencap -d` wants a physical display id, while the activity manager names
# logical displays. With one physical display no id is needed. With two, take
# the logical display the app is resumed on and read its "local:<physical id>"
# uniqueId from `cmd display get-displays` (the mapping moves on fold).
screencap_display_id() {
  local count logical
  count="$(dsh dumpsys SurfaceFlinger --display-id | grep -c '^Display ' || true)"
  [ "$count" -gt 1 ] || return 0
  logical="$(dsh dumpsys activity activities | awk -v app="$PACKAGE/" '
    /^Display #[0-9]+/ { d = $2; sub(/^#/, "", d) }
    /[Rr]esumedActivity/ && index($0, " " app) { print d; exit }')"
  [ -n "$logical" ] || logical=0
  dsh cmd display get-displays \
    | grep -E "displayId $logical[^0-9]" \
    | grep -Eo 'local:[0-9]+' | sed -n '1s/local://p' || true
}

# capture FILE — screenshot the app's display; non-zero unless FILE is a PNG.
capture() {
  local file="$1" id
  id="$(screencap_display_id)"
  rm -f "$file"
  if [ -n "$id" ]; then
    adb_ exec-out screencap -d "$id" -p >"$file" 2>/dev/null || return 1
  else
    adb_ exec-out screencap -p >"$file" 2>/dev/null || return 1
  fi
  [ -n "$(png_size "$file")" ]
}

# Prints "<width> <height>" from the PNG header, nothing if not a PNG.
png_size() {
  od -An -v -tu1 -N24 "$1" 2>/dev/null | tr -s ' \n' '  ' | awk '
    NF == 24 && $1 == 137 && $2 == 80 && $3 == 78 && $4 == 71 {
      printf "%d %d", (($17 * 256 + $18) * 256 + $19) * 256 + $20,
                      (($21 * 256 + $22) * 256 + $23) * 256 + $24
    }'
}

# Sets MARK to present / missing / unknown. Only nodes of the app's own package
# with text or a content description count as frust nodes; a dump without any
# (or no dump, or another window active, as can happen in split) is unknown.
check_marker() {
  local xml values try
  MARK=unknown
  # The first dump is what switches accessibility on, so allow a second one.
  for try in 1 2; do
    dsh rm -f "$REMOTE_DUMP" >/dev/null
    dsh uiautomator dump "$REMOTE_DUMP" >/dev/null
    xml="$(dsh cat "$REMOTE_DUMP")"
    values="$(grep -o '<node [^>]*>' <<<"$xml" \
      | grep -F " package=\"$PACKAGE\"" \
      | grep -Eo ' (text|content-desc)="[^"]+"' \
      | sed -e 's/^ [a-z-]*="//' -e 's/"$//' \
            -e 's/&#10;/ /g' -e 's/&lt;/</g' -e 's/&gt;/>/g' \
            -e 's/&quot;/"/g' -e "s/&apos;/'/g" -e 's/&amp;/\&/g' || true)"
    [ -z "$values" ] || break
    [ "$try" -eq 2 ] || sleep 1
  done
  [ -n "$values" ] || return 0
  if grep -qF -- "$MARKER" <<<"$values"; then MARK=present; else MARK=missing; fi
}

# --- Steps --------------------------------------------------------------------

STEP=0
PASSES=0
FAILS=0
SKIPS=0
UNKNOWNS=0
PREV_PID=""
STEP_NAME=""
LOG_CLEARED=1

# begin NAME — number the step and start a fresh logcat window.
begin() {
  STEP=$((STEP + 1))
  STEP_NAME="$(printf '%02d-%s' "$STEP" "$1")"
  SKIP_WHY=""   # set by a step whose action did not happen
  UNSURE=""     # set by a step that could not confirm its action
  DETAIL=""
  LOG_CLEARED=1
  adb_ logcat -b main -b system -b events -b crash -c >/dev/null 2>&1 || LOG_CLEARED=0
}

# finish — settle, run every check, save the screenshot, print the step line.
finish() {
  local pid log relaunch fails="" unsure="$UNSURE" status detail
  sleep "$SETTLE"

  pid="$(app_pid)"
  if [ -z "$pid" ]; then
    fails="$fails; process is gone (was $PREV_PID)"
  elif [ -n "$PREV_PID" ] && [ "$pid" != "$PREV_PID" ]; then
    fails="$fails; pid changed $PREV_PID -> $pid"
  fi
  [ -z "$pid" ] || PREV_PID="$pid"

  log="$OUT/$STEP_NAME.logcat"
  if adb_ logcat -b main -b system -b events -b crash -v threadtime -d >"$log" 2>/dev/null; then
    # Window manager "finishDrawing of relaunch", the wm_relaunch_* events, and
    # any activity-manager relaunch line after a "Config changes=" line.
    relaunch="$(grep -E '(ActivityTaskManager|WindowManager) *:.*[Rr]elaunch|wm_relaunch[a-z_]* *:' "$log" \
      | grep -E "(^|[^A-Za-z0-9_.])$PKG_RE/" | sed -n '1p' || true)"
    if [ -n "$relaunch" ]; then
      fails="$fails; activity relaunched (see $STEP_NAME.logcat)"
      [ "$LOG_CLEARED" -eq 1 ] || fails="$fails [logcat was not cleared, may be older]"
    fi
  else
    unsure="$unsure; logcat unreadable, relaunch not checked"
  fi

  app_in_front || unsure="$unsure; app not in front"

  if [ -n "$MARKER" ]; then
    check_marker
    case "$MARK" in
      present) DETAIL="$DETAIL; marker present" ;;
      missing) fails="$fails; marker not on screen" ;;
      *) unsure="$unsure; marker unreadable" ;;
    esac
  fi

  capture "$OUT/$STEP_NAME.png" || fails="$fails; screenshot failed"

  if [ -n "$fails" ]; then
    status=FAIL; detail="$fails$unsure"; FAILS=$((FAILS + 1))
  elif [ -n "$SKIP_WHY" ]; then
    status=SKIP; detail="; $SKIP_WHY"; SKIPS=$((SKIPS + 1))
  elif [ -n "$unsure" ]; then
    status=UNKNOWN; detail="$unsure"; UNKNOWNS=$((UNKNOWNS + 1))
  else
    status=PASS; detail="; pid $pid, no relaunch"; PASSES=$((PASSES + 1))
  fi
  detail="$detail$DETAIL"
  echo "$status $STEP_NAME ${detail#; }"
}

PLAY_FILES=()
PLAY_KINDS=()

# keep_play KIND NAME — copy the current step screenshot as a Play shot, only
# when the pose really changed, the app is what the screenshot shows and the file
# is a PNG (the ratio report divides by its size).
keep_play() {
  local kind="$1" name="$2"
  if [ -n "$SKIP_WHY$UNSURE" ] || ! app_in_front || [ -z "$(png_size "$OUT/$STEP_NAME.png")" ]; then
    note "not saving $name: the pose was not applied, the app is not in front or the screenshot is not a PNG"
    return 0
  fi
  cp -f "$OUT/$STEP_NAME.png" "$OUT/$name"
  PLAY_FILES+=("$name")
  PLAY_KINDS+=("$kind")
}

OPEN_SIZE=""         # display size in the confirmed opened step

posture_step() {
  local name="$1" id="$2" size
  begin "$name"
  if set_posture "$id"; then
    DETAIL="; $POSTURE_HOW"
    POSTURE_CHANGED=1
    [ "$id" -ne 3 ] || POSTURE_CHANGED=0
    wake_device
    sleep "$SETTLE"
    size="$(display_size)"
    DETAIL="$DETAIL; display ${size:-unknown}"
    confirm_posture "$id"
    if [ -n "$UNSURE" ]; then
      :
    elif [ -z "$size" ]; then
      UNSURE="; cannot read the display size"
    elif [ "$name" = posture-opened ]; then
      OPEN_SIZE="$size"
    elif [ -z "$OPEN_SIZE" ]; then
      UNSURE="; no recorded open size to compare with"
    elif [ "$id" -eq 1 ] && [ "$size" = "$OPEN_SIZE" ]; then
      UNSURE="; the display did not fold (see --align-device-states)"
    elif [ "$id" -ne 1 ] && [ "$size" != "$OPEN_SIZE" ]; then
      UNSURE="; display $size is not the open size $OPEN_SIZE"
    fi
  else
    SKIP_WHY="$POSTURE_HOW"
  fi
  finish
}

shot_size_step() {
  local size="$1" name="play-$1.png"
  begin "shot-size-$size"
  SIZE_CHANGED=1
  if adb_ shell wm size "$size" >/dev/null 2>&1; then
    sleep "$SETTLE"
    if ! grep -qx "Override size: $size" <<<"$(dsh wm size)"; then
      UNSURE="; wm size does not read back as $size, $name not captured"
      rm -f "$OUT/$name"
    elif app_in_front && capture "$OUT/$name"; then
      PLAY_FILES+=("$name")
      PLAY_KINDS+=(sized)
    else
      UNSURE="; $name not captured"
      rm -f "$OUT/$name"
    fi
  else
    SKIP_WHY="wm size $size refused"
  fi
  restore_size || die "could not reset wm size after $size"
  finish
}

trap cleanup EXIT
trap 'exit 130' INT TERM

[ "$ALIGN" -eq 0 ] || align_device_states

size_report="$(dsh wm size)"
SIZE_BEFORE="$(sed -n 's/^Override size: //p' <<<"$size_report")"
density_report="$(dsh wm density)"
DENSITY_BEFORE="$(sed -n 's/^Override density: //p' <<<"$density_report")"
density_now="${DENSITY_BEFORE:-$(sed -n 's/^Physical density: //p' <<<"$density_report")}"

# 1. launch
begin launch
wake_device
started="$(launch_app)" || die "am start failed for $ACTIVITY: $started"
! grep -q '^Error' <<<"$started" || die "am start failed for $ACTIVITY: $started"
sleep "$SETTLE"
[ -n "$(app_pid)" ] || die "$PACKAGE has no process after launching $ACTIVITY"
finish

# 2-5. postures
posture_step posture-opened 3
[ "$PLAY" -eq 0 ] || keep_play unfolded play-foldable-unfolded.png
posture_step posture-half-opened 2
posture_step posture-closed 1
[ "$PLAY" -eq 0 ] || keep_play folded play-foldable-folded-portrait.png
posture_step posture-reopened 3

if [ "${#SHOT_SIZES[@]}" -gt 0 ]; then
  for size in "${SHOT_SIZES[@]}"; do
    shot_size_step "$size"
  done
fi

# 6. rotate and back. The sensor turn is ignored while auto-rotate is off, so
# turn it on for these two steps.
autorotate="$(dsh settings get system accelerometer_rotation)"
[[ "$autorotate" =~ ^(0|1|null)$ ]] || die "cannot read accelerometer_rotation: '$autorotate'"
AUTOROTATE_BEFORE="$autorotate"
adb_ shell settings put system accelerometer_rotation 1 >/dev/null 2>&1 \
  || die "cannot enable auto-rotate"
sleep "$SETTLE"
upright="$(orientation_signature)"

begin rotate
rotate_reply="$(adb_ emu rotate 2>&1 | tr -d '\r')" || rotate_reply="KO: $rotate_reply"
if grep -q 'KO' <<<"$rotate_reply"; then
  SKIP_WHY="emu rotate refused"
else
  ROTATIONS=1
  sleep "$SETTLE"
  turned="$(orientation_signature)"
  if [ -z "$upright" ] || [ -z "$turned" ]; then
    UNSURE="; could not read the display rotation"
  elif [ "$upright" = "$turned" ]; then
    SKIP_WHY="display did not rotate (app or device locks orientation)"
  else
    DETAIL="; ${turned% }"
  fi
fi
finish

begin rotate-back
if [ "$ROTATIONS" -eq 0 ]; then
  SKIP_WHY="nothing was rotated"
else
  restore_rotation || die "emu rotate failed while turning back"
  sleep "$SETTLE"
  returned="$(orientation_signature)"
  if [ -z "$upright" ] || [ -z "$returned" ]; then
    UNSURE="; could not read the display rotation"
  elif [ "$returned" != "$upright" ]; then
    UNSURE="; display did not return to its first orientation"
  fi
fi
finish
restore_autorotate || die "cannot restore accelerometer_rotation"

# 7. density change and reset
begin density
if [[ "$density_now" =~ ^[0-9]+$ ]]; then
  density_other=$((density_now * 115 / 100))
  DENSITY_CHANGED=1
  if adb_ shell wm density "$density_other" >/dev/null 2>&1; then
    DETAIL="; $density_now -> $density_other"
    grep -qx "Override density: $density_other" <<<"$(dsh wm density)" \
      || UNSURE="; wm density does not read back as $density_other"
  else
    SKIP_WHY="wm density $density_other refused"
  fi
else
  SKIP_WHY="could not read the current density"
fi
finish

begin density-reset
if [ "$DENSITY_CHANGED" -eq 0 ]; then
  SKIP_WHY="density was not changed"
else
  restore_density || die "could not reset wm density"
  density_report="$(dsh wm density)"
  if ! grep -q '^Physical density: ' <<<"$density_report" \
    || [ "$(sed -n 's/^Override density: //p' <<<"$density_report")" != "$DENSITY_BEFORE" ]; then
    UNSURE="; wm density does not read back as before"
  fi
fi
finish

# 8. split-screen. On the API 35 image neither `am start --windowingMode`, nor
# the window manager shell's moveToSideStage, nor LAUNCH_ADJACENT gives a split;
# the Meta+Ctrl+Left shortcut does, once a second app is picked on the home
# screen. The window mode is read back, and a split that did not happen is a
# SKIP, never a PASS.
begin split-enter
launch_app >/dev/null 2>&1 || true
sleep 2
SPLIT_TASK="$(app_task_id)"
SPLIT=1
# keycodes: 117 META_LEFT, 113 CTRL_LEFT, 21 DPAD_LEFT
dsh input keycombination 117 113 21 >/dev/null
sleep "$SETTLE"
icon="$(launcher_icon)"
if [ -z "$icon" ]; then
  SKIP_WHY="no known app icon on the home screen to pair with"
else
  # shellcheck disable=SC2086
  dsh input tap $icon >/dev/null
  sleep "$SETTLE"
  SPLIT_OTHER="$(split_halves | awk -v app="$PACKAGE" '$1 != app { print $1; exit }')"
  if app_in_multiwindow && [ -n "$SPLIT_OTHER" ]; then
    DETAIL="; task $SPLIT_TASK beside $SPLIT_OTHER"
  else
    SKIP_WHY="could not enter split-screen on this image"
  fi
fi
[ -z "$SKIP_WHY" ] || leave_split
finish

begin split-resize
if [ "$SPLIT" -eq 0 ]; then
  SKIP_WHY="not in split-screen"
else
  half="$(app_half)"
  read -r left top right bottom <<<"$half"
  display="$(display_size)"
  width="${display%x*}"
  height="${display#*x}"
  # The divider is about 26 px thick; drag it a quarter of the display away from
  # the edge the app's half touches.
  if [ "$bottom" -lt "$height" ]; then
    drag="$((width / 2)) $((bottom + 13)) $((width / 2)) $((bottom + height / 4))"
  elif [ "$top" -gt 0 ]; then
    drag="$((width / 2)) $((top - 13)) $((width / 2)) $((top - height / 4))"
  elif [ "$right" -lt "$width" ]; then
    drag="$((right + 13)) $((height / 2)) $((right + width / 4)) $((height / 2))"
  else
    drag="$((left - 13)) $((height / 2)) $((left - width / 4)) $((height / 2))"
  fi
  # A drag that lands while the split is still settling is ignored: try twice.
  for try in 1 2; do
    # shellcheck disable=SC2086
    dsh input swipe $drag 1500 >/dev/null
    sleep "$SETTLE"
    resized="$(app_half)"
    [ "$resized" = "$half" ] || break
  done
  if [ -n "$resized" ] && [ "$resized" != "$half" ]; then
    DETAIL="; app bounds $half -> $resized"
  else
    SKIP_WHY="the divider drag did not resize the app"
  fi
fi
finish

# 9. leave split-screen
begin split-leave
if [ "$SPLIT" -eq 0 ]; then
  SKIP_WHY="not in split-screen"
else
  leave_split
  sleep 2
  if ! grep -q ActivityRecord <<<"$(dsh dumpsys activity containers)"; then
    UNSURE="; cannot read the window mode"
  elif app_in_multiwindow; then
    UNSURE="; app is still in multi-window mode"
  fi
fi
finish

# --- Play ratios --------------------------------------------------------------

gcd() {
  local a="$1" b="$2" t
  while [ "$b" -ne 0 ]; do
    t=$((a % b)); a="$b"; b="$t"
  done
  echo "$a"
}

# play_ratio LABEL RW RH MIN_W MAX_W EXCLUDED_KIND — PASS if a shot of another
# kind is exactly RW:RH with a width in range. Nothing is rescaled or cropped.
play_ratio() {
  local label="$1" rw="$2" rh="$3" min="$4" max="$5" excluded="$6" i w h
  if [ "${#PLAY_FILES[@]}" -gt 0 ]; then
    for i in "${!PLAY_FILES[@]}"; do
      [ "${PLAY_KINDS[$i]}" != "$excluded" ] || continue
      read -r w h <<<"$(png_size "$OUT/${PLAY_FILES[$i]}") "
      if [ $((w * rh)) -eq $((h * rw)) ] && [ "$w" -ge "$min" ] && [ "$w" -le "$max" ]; then
        echo "PASS play-ratio-$label ${PLAY_FILES[$i]} ${w}x${h}"
        PASSES=$((PASSES + 1))
        return 0
      fi
    done
  fi
  echo "FAIL play-ratio-$label no captured shot is exactly $label with width ${min}-${max} px"
  FAILS=$((FAILS + 1))
}

if [ "$PLAY" -eq 1 ]; then
  if [ "${#PLAY_FILES[@]}" -gt 0 ]; then
    for name in "${PLAY_FILES[@]}"; do
      read -r w h <<<"$(png_size "$OUT/$name") "
      d="$(gcd "$w" "$h")"
      echo "$name ${w}x${h} aspect $((w / d)):$((h / d))"
      if [ "$w" -lt 960 ] || [ "$h" -lt 960 ]; then
        echo "WARN $name has a side under 960 px, Play Console's minimum (${w}x${h})"
      fi
    done
  fi
  play_ratio 1:1 1 1 320 3840 folded
  play_ratio 4:3 4 3 427 3840 folded
  play_ratio 10:16 10 16 320 2400 unfolded
fi

echo "output: $OUT"
echo "summary: PASS=$PASSES FAIL=$FAILS SKIP=$SKIPS UNKNOWN=$UNKNOWNS"
[ "$FAILS" -eq 0 ] || exit 1
[ "$((SKIPS + UNKNOWNS))" -eq 0 ] || [ "$ALLOW_UNKNOWN" -eq 1 ] || exit 3
