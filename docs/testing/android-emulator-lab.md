# Android Emulator GPU Lab and the X Fallback

The T5 emulator tier: AVD setup, foldable and tablet AVDs, start without X, build and capture, the
smoke and pose-walk entry points, and the Xorg/Xvfb fallback.

Owning crates: `frust-shell-android`, `frust-drive`, `scripts/testing/android-smoke.sh`,
`scripts/testing/android-foldable-poses.sh`

Read when: provisioning an emulator, running the Android smoke script or the foldable pose walk, or
debugging host-GPU emulator faults.

## Android Emulator GPU Lab

### Scope

The emulator tier proves behavior the native headless renderer cannot:

- x86_64 Rust artifact selection and JNI symbol loading.
- Kotlin `SurfaceView` and `ANativeWindow` surface creation.
- Android Vulkan adapter/device creation through gfxstream.
- Surface destroy/recreate, rotation, background/resume, and resize.
- Choreographer-driven frames and background-thread wakeups.
- Touch/key/IME input, insets, back, deep links, and accessibility glue.
- APK build/install/launch and composed-display screenshots.

The Android Emulator officially supports `-no-window` for servers and `-gpu host` for host graphics
acceleration: [command-line options](https://developer.android.com/studio/run/emulator-commandline),
[graphics acceleration](https://developer.android.com/studio/run/emulator-acceleration). Current
emulator releases use `-gpu swiftshader`; the older `swiftshader_indirect` spelling is deprecated.

### Install and Create the AVD

Use an x86_64 image on an x86_64 host so KVM can accelerate the guest. Align the primary AVD with
Frust's current compile/target SDK (API 36):

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export PATH="$ANDROID_HOME/emulator:$ANDROID_HOME/platform-tools:$PATH"
SDKMANAGER="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
AVDMANAGER="$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager"

yes | "$SDKMANAGER" --licenses
"$SDKMANAGER" \
  "emulator" \
  "platform-tools" \
  "system-images;android-36;google_apis;x86_64"

echo no | "$AVDMANAGER" create avd \
  --name frust_api36 \
  --package "system-images;android-36;google_apis;x86_64" \
  --device pixel_7
```

Pin the resolved emulator and system-image package revisions after the first known-good run. Do not
auto-update the rendering fleet immediately before a baseline run.

### Foldable and Tablet AVDs

The hardware profiles `7.6in Foldable`, `8in Foldable` and `pixel_tablet` work on an existing image;
the recorded run used Android 15:

```bash
IMAGE="system-images;android-35;google_apis;x86_64"
echo no | "$AVDMANAGER" create avd -n frust_fold76 -k "$IMAGE" -d '7.6in Foldable'
echo no | "$AVDMANAGER" create avd -n frust_fold8 -k "$IMAGE" -d '8in Foldable'
echo no | "$AVDMANAGER" create avd -n frust_tablet -k "$IMAGE" -d pixel_tablet
```

Start one as below. `-gpu host` needs a working host EGL; where there is none use `-gpu
swiftshader`, as the recorded run did (its frame timing means nothing). Poses are console commands:

```bash
adb -s emulator-5554 emu posture 1   # closed (older consoles: emu fold)
adb -s emulator-5554 emu posture 2   # half open (the 8in profile has no such pose)
adb -s emulator-5554 emu posture 3   # open (older consoles: emu unfold)
adb -s emulator-5554 emu rotate      # a quarter turn
```

Emulator 37 numbers the closed, half-open and open states 1, 2 and 3, while the android-35 image
maps 0, 1 and 2. Unaligned, a closed device keeps its full-size display and looks half open to apps.
The pose script's `--align-device-states` shifts the ids; it needs an image that allows `adb root`,
restarts the Android framework, and lasts until the next cold boot. If adbd was not root before,
`adb unroot` runs when the script ends, also on failure, INT and TERM.

`scripts/testing/android-foldable-poses.sh --serial <serial> --package <id>` walks the installed app
through the poses, a rotation, a density change and split-screen. After each step it checks that the
process and activity were kept and saves a screenshot and a logcat; `--marker TEXT` also requires
that text on screen, and `--play-shots` and `--shot-size` take store screenshots
([manual-tests-android.md](../shells/manual-tests-android.md)). It accepts emulator serials only and
never starts an emulator; `--help` lists every option. Results:
[gate-records.md](../shells/gate-records.md).

It writes to `build/foldable-poses-<UTC timestamp>` in the repository (git-ignored) unless `--out`
names another directory; either holds unfiltered device logs. A posture step passes only when the
committed device state and the pose the image reports to apps for it agree and the display size
fits: the opened step records the size, closed must differ from it, half-opened and reopened must
equal it. A check that could not be made is `UNKNOWN`, never a pass. Exit status:

| Status | Meaning |
|---|---|
| 0 | Every step passed, or, with `--allow-unknown`, no step failed |
| 1 | At least one `FAIL` line (step or Play ratio) |
| 2 | Usage error, refused serial, or a precondition that stopped the run |
| 3 | No `FAIL` line, but at least one step was `SKIP` or `UNKNOWN` |

`--allow-unknown` is for images that cannot do a step.

### KVM and Permissions

```bash
"$ANDROID_HOME/emulator/emulator" -accel-check
test -r /dev/kvm -a -w /dev/kvm
id
```

The service account normally needs the distribution's `kvm` group and any `video`/`render` access
required by its graphics stack. An emulator inside a container must be given `/dev/kvm` and the
required GPU device nodes; ordinary container isolation does not pass them automatically.

### Start Without X

```bash
__NV_PRIME_RENDER_OFFLOAD=1 \
__VK_LAYER_NV_optimus=NVIDIA_only \
"$ANDROID_HOME/emulator/emulator" @frust_api36 \
  -no-window \
  -gpu host \
  -accel on \
  -noaudio \
  -no-boot-anim \
  -no-snapshot \
  -port 5554
```

For a clean-room run add `-wipe-data`; do not use it for every local iteration because it makes boot
materially slower. For CI, prefer a known clean AVD data image or explicitly clear the application
between cases.

Wait for a complete boot, not merely an `adb` transport:

```bash
adb -s emulator-5554 wait-for-device
until [ "$(adb -s emulator-5554 shell getprop sys.boot_completed | tr -d '\r')" = 1 ]; do
  sleep 1
done
```

Normalize mutable device state before screenshots:

```bash
adb -s emulator-5554 shell settings put global window_animation_scale 0
adb -s emulator-5554 shell settings put global transition_animation_scale 0
adb -s emulator-5554 shell settings put global animator_duration_scale 0
adb -s emulator-5554 shell settings put system font_scale 1.0
adb -s emulator-5554 shell cmd uimode night no
```

Also fix locale, orientation, navigation mode, display size/density, time zone, and system-bar
policy in the automated harness. Record their observed values in the run metadata rather than
assuming commands were accepted.

### Build, Launch, and Capture

`frust run -d emulator-5554` automatically queries the emulator ABI and builds `x86_64`. Automation
should separate build/install/launch/log capture so it can wait for a deterministic ready signal:

```bash
cd examples/huddle
frust build apk --debug --target-platform android-x64
adb -s emulator-5554 install -r build/android/app/outputs/apk/debug/app-debug.apk
adb -s emulator-5554 shell am force-stop it.f0x.huddle
adb -s emulator-5554 shell am start -W -n it.f0x.huddle/.MainActivity
adb -s emulator-5554 exec-out screencap -p > actual-android.png
```

Android documents `adb exec-out screencap -p` as the raw PNG capture path: [ADB
screenshots](https://developer.android.com/tools/adb#screencap).

Do not use a fixed sleep as the final ready condition. Prefer an app/test build signal emitted after
the target state has been painted and presented. Until that exists, require two or more identical
consecutive screenshots within a bounded timeout and retain logs when stabilization fails.

### Hardware Verification

While the app renders:

```bash
nvidia-smi
adb -s emulator-5554 shell getprop ro.hardware.vulkan
adb -s emulator-5554 shell dumpsys SurfaceFlinger
```

Retain the emulator's startup log. It identifies the chosen graphics mode and is required evidence
when a supposedly hardware-backed result is promoted. Use `-gpu swiftshader` as a
diagnostic/reference mode, not as proof that the T400 path works.

### Automated Entry Point

`scripts/testing/android-smoke.sh --serial <serial>` is the automated entry point against an
attached device or a running emulator (`--serial` defaults to `$ANDROID_SERIAL`, else the sole `adb
devices` target). Device reachability (`adb get-state`) is checked before any build, failing fast
(exit 1) on a wrong `--serial` rather than after a multi-minute build. Both legs build a **debug**
APK — required, since the `frust-insets` log line and the playground DB auto-run are both debug-only
(`cfg!(debug_assertions)`). It runs two legs (`--leg template|playground|all`):

- **template** — scaffolds a fresh app, builds and installs it, and asserts `frust-insets` reports
  non-zero top/bottom `view_padding` and that the legacy-theme warning is absent; its scratch
  scaffold is removed at the end of the leg unless `--keep`.
- **playground** — builds/installs `examples/playground`, launches it via the
  `frustplay://section/db` deep link, and asserts `frust-database smoke: ok` appears in logcat
  alongside the same non-zero-insets check.

The artifacts directory is emptied of the script's own `logcat-*.log`/`*.png` files at the start of
each run. Each leg's dumped logcat is filtered to `frust:V AndroidRuntime:E DEBUG:I
ActivityManager:I libc:F` by default; `--full-logcat` (or `ANDROID_SMOKE_FULL_LOGCAT=1`) keeps the
unfiltered device-wide dump. A negative control (pointing the script at an APK built from a manifest
that still names the legacy theme, which must fail leg "template") is documented in the script's
header but not automated. `.github/workflows/android-smoke.yml` provisions an emulator
and runs this script with `--target-platform android-x64 --full-logcat`. It is manual only
(`workflow_dispatch`, no schedule), a delivered template and not part of this repository's required
gates. Every run so far has failed before the emulator starts: the pinned emulator action
(v2.9.0) creates the SDK's `cmdline-tools` directory without checking for it, and the runner image
already has one. GitHub registers a workflow only from the default branch (`main`), so it can be
dispatched only once it is on `main`.

### Android Scenario Matrix

Automate at least:

- Cold launch, warm launch, force-stop/relaunch, background/resume.
- Portrait/landscape rotation and repeated surface recreation.
- Light/dark mode, font scale, fixed density, safe-area/system-bar insets.
- Tap, drag, fling, long-press, hardware Enter, text composition, and keyboard show/hide.
- Root and nested back behavior.
- Cold and warm deep links.
- Loading, success, empty, error, modal, navigation, and scroll states.
- TalkBack semantics tree smoke where emulator accessibility automation is reliable; retain
  physical-device TalkBack as the authority.
- Host-GPU and SwiftShader smoke, with the full visual suite on the pinned host GPU configuration.

## Xorg, Xvfb, and VirtualGL Fallback

Xvfb is a software X server; it does not make NVIDIA rendering available. VirtualGL redirects
OpenGL/GLX/EGL work from a 2D X server to a separate 3D server. It does not redirect Vulkan calls.
Since Frust uses Vulkan inside the Android guest, VirtualGL is not the primary acceleration
mechanism.

Use this escalation order:

1. `-no-window -gpu host`, with no `DISPLAY`.
2. A minimal NVIDIA-backed Xorg with no desktop or window manager, then run the emulator with
   `DISPLAY=:0`.
3. Xvfb plus VirtualGL only when Qt/OpenGL initialization specifically requires a 2D X display.
4. `-gpu swiftshader` to distinguish emulator/host-GPU faults from Frust faults.

VirtualGL's headless NVIDIA guide creates a real 3D X server with an empty display configuration:

```bash
sudo nvidia-xconfig \
  --allow-empty-initial-configuration \
  --use-display-device=None \
  --virtual=1920x1200 \
  --busid PCI:1:0:0
sudo Xorg :0 -noreset &
```

Review the generated X configuration before replacing an existing system configuration. See the
[VirtualGL headless NVIDIA guide](https://virtualgl.org/Documentation/HeadlessNV).

If a separate 2D server is necessary:

```bash
Xvfb :99 -screen 0 1920x1200x24 -nolisten tcp &

DISPLAY=:99 \
VGL_DISPLAY=:0 \
__NV_PRIME_RENDER_OFFLOAD=1 \
__VK_LAYER_NV_optimus=NVIDIA_only \
vglrun -d :0 \
"$ANDROID_HOME/emulator/emulator" @frust_api36 \
  -no-window -gpu host -accel on -noaudio
```

In that topology, `:99` is the software 2D display and `:0` is the NVIDIA 3D server. Prove actual
GPU use from emulator logs and `nvidia-smi`; the presence of `vglrun` alone proves nothing about
guest Vulkan execution.
