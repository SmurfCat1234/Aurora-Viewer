<div align="center">

<img src="assets/branding/oliviewer-logo.png" alt="OliViewer" width="180">

# OliViewer

**Independent fork of [Aurora Viewer](https://github.com/Aurora-Viewer/Aurora-Viewer) — a modern Second Life & OpenSim viewer written in Rust for Desktop (Windows, Linux, macOS) and Mobile (Android, iOS).**

[![License: GPLv3](https://img.shields.io/badge/license-GPLv3-4F46E5)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-5EEAD4?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Android%20%7C%20iOS%20%7C%20Windows%20%7C%20Linux%20%7C%20macOS-070B1F)](#build)

<sub><strong>Independent fork notice:</strong> OliViewer is a modified, independent fork based on <a href="https://github.com/Aurora-Viewer/Aurora-Viewer">Aurora Viewer</a>. It is <strong>not</strong> an official or endorsed build of Aurora Viewer, and is not provided or supported by Linden Lab, the makers of Second Life.</sub>

[Upstream Reference & Compliance](#upstream-reference-license--compliance) · [Desktop Features](#desktop-features-windows-linux-macos) · [Mobile & Android Features](#mobile--android-features) · [OpenGL Compatibility Backend](#opengl--opengl-es-compatibility-backend) · [Build](#build) · [Command Line](#command-line) · [Documentation & Policies](#documentation-security--license)

</div>

---

## Upstream Reference, License & Compliance

**OliViewer** is maintained by **OliveiraLands** as a downstream fork of **[Aurora Viewer](https://github.com/Aurora-Viewer/Aurora-Viewer)**.

> **Original Parent Project Documentation:** For the full upstream feature showcase, screenshots, performance architecture, and core viewer documentation, see the original **[Aurora Viewer `README.md`](https://github.com/Aurora-Viewer/Aurora-Viewer/blob/main/README.md)** and official releases at [Aurora-Viewer/Aurora-Viewer/releases](https://github.com/Aurora-Viewer/Aurora-Viewer/releases).

In full compliance with the **GNU General Public License v3.0 (GPLv3)**, [TRADEMARKS.md](TRADEMARKS.md), and upstream guidance:

- **Not an Official Aurora Build:** OliViewer is an independent third-party distribution. The Aurora Viewer team is not affiliated with and bears no responsibility for OliViewer builds, modifications, or store listings. Official Aurora Viewer builds are distributed exclusively via [aurora-viewer.org](https://aurora-viewer.org) and [Aurora-Viewer/Aurora-Viewer](https://github.com/Aurora-Viewer/Aurora-Viewer/releases).
- **Name, Logo & Trademarks:** OliViewer uses its own branding and icon. The **"Aurora Viewer"** name and wolf logo are trademarks reserved exclusively for official Aurora Viewer builds (see [TRADEMARKS.md](TRADEMARKS.md)).
- **GPLv3 & Complete Source Code:** OliViewer is free software licensed under **GPLv3** ([LICENSE](LICENSE)). The complete source code — including all Android, iOS, OpenGL/GLES compatibility, and mobile UI additions — is published openly in this repository (`https://github.com/OliveiraLands/Aurora-Viewer`).
- **Attribution & Modification Notices:** All copyright and license notices from Aurora Viewer, Firestorm, and Linden Lab are preserved in [LICENSE](LICENSE), [NOTICE.md](NOTICE.md), [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md), and the in-app **About** window (which displays both OliViewer's version and the upstream Aurora Viewer reference).
- **Second Life Third-Party Viewer Policy:** When connecting to Second Life grids, OliViewer is subject to [Linden Lab's Third-Party Viewer Policy](https://secondlife.com/corporate/tpv.php).
- **Policies:** [Code Signing Policy](docs/CODE_SIGNING.md) · [Google Play Store Compliance](docs/PLAYSTORE.md) · [Privacy Policy](https://oligrid.net/privacy-oliviewer).

---

## Desktop Features (Windows, Linux, macOS)

OliViewer tracks upstream **Aurora Viewer** so desktop users keep the full modern Rust viewer experience while gaining OliViewer's compatibility and branding improvements:

### Inherited from Upstream Aurora Viewer
- **Modern GPU Engine (`wgpu`):** Vulkan on Windows & Linux, native Metal on macOS (no MoltenVK), multi-threaded frame preparation, GPU culling, bindless texture pages, and disk pipeline caching.
- **High-Fidelity Rendering:** PBR & legacy materials, EEP skies, real night sky, GTAO ambient occlusion, contact shadows, Deluxe (RT) ray-traced shadows & indirect lighting, HDR/Emissive, AMD FSR 3.1 upscaling, and `aurora-j2k` Rust JPEG 2000 texture decoding.
- **Full Second Life & OpenSim Feature Set:** Multi-avatar login, customizable interface blocks/drawers and saved layouts, detachable outside windows, LiveMesh, Phototools, Shape Editor, Appearance XML export, AO, RLVa, Inventory Explorer, Conversations, Notification Center, Voice, Media, and desktop OpenXR VR.
- See the [upstream Aurora Viewer `README.md`](https://github.com/Aurora-Viewer/Aurora-Viewer/blob/main/README.md) for the complete list and screenshots.

### OliViewer Additions for Desktop
- **OpenGL 3.3+ Core Compatibility Backend:** Automatic fallback (or manual `AURORA_BACKEND=gl`) for older or non-bindless GPUs (such as Intel HD 3000/4000) that cannot open the primary Vulkan/Metal bindless renderer. See [OpenGL & OpenGL ES Compatibility Backend](#opengl--opengl-es-compatibility-backend).
- **Custom Branding & Default Grids:** Supports external local brand and grid presets (`brand.example.json`, `grids.example.json`) without polluting upstream merges.
- **Separate Versioning & About Attribution:** Displays OliViewer's own build version alongside the upstream Aurora Viewer commit/version reference in **About** and logs.
- **Toolbar Overflow Edge Arrows:** Subtle edge scroll arrows when bottom toolbars overflow narrow windows.
- **Posed Avatar & 3D-Print Export (STL / 3MF):** Export your avatar (system body morphs, posed attachments, and CPU-skinned rigged meshes) in its current pose via the self context menu (`Save as`), with incomplete-export permission warnings and 3MF Core assembly compatibility for slicers such as Bambu Studio.

---

## Mobile & Android Features

OliViewer adds a native mobile target (`packaging/android/`, `packaging/ios/`, `crates/aurora-viewer/src/android.rs`) designed for phones and tablets while keeping desktop behavior untouched:

### Mobile Rendering & Performance
- **Vulkan Mobile Optimizations:**
  - Single-pass forward path, **ETC2 RGB** texture compression (cutting mobile VRAM and bandwidth), and idle pass skipping.
  - Background Vulkan initialization (`SendRenderer`) off the Android event-loop thread to eliminate cold-start 5-second ANRs, with safe worker `join()` on `suspended` / `exiting` before `ANativeWindow` teardown.
  - Automatic display-matched render scale (`render_scale_auto`), `Preset::Low` default on new Android profiles, foreground focus restoration on resume (preventing false 15 FPS background throttling), and mobile-friendly rayon worker caps.
  - Per-pass GPU frame-split diagnostic (`android_frame_split`) is **off by default** so frames submit in a single batch without mid-frame `device.poll` stalls (can still be enabled for debugging via `adb shell setprop debug.aurora.split 1`).
- **OpenGL ES 3.0+ Always Default on Android:**
  - Android always starts directly on the high-parity **OpenGL ES 3.0 / 3.2 (`glow`)** renderer by default (`GraphicsBackend::platform_default()`, `AndroidManifest.xml`, and mobile startup) for maximum stability across Mali, Adreno, and PowerVR mobile drivers (Vulkan can still be forced for testing via `AURORA_BACKEND=vulkan`).
- **Mobile Vulkan Performance Presets (*Preferences › Mobile*):**
  - **Max FPS (Vulkan):** One-tap preset applying `Preset::Potato`, 50% render scale (4× fewer shaded pixels), Glow off, and VSync off for maximum mobile frame rate.
  - **Balanced (Low):** One-tap preset applying `Preset::Low`, automatic display-matched render scale, Glow off, and VSync on.

### Touch-First UI & Ergonomics
- **Collapsible Mobile HUD & Dock (`ui/mobile_hud.rs`):** Compact top bar featuring the responsive top-left **OLIViewer main menu button** (touch-styled brand pill opening a searchable, drill-down drawer with all desktop main-menu actions and Android Back support), region pill, FPS badge, voice mic toggle, Cinema Mode collapse/restore, and a horizontally scrollable 44 dp bottom dock.
- **Virtual Touch Controls (`ui/touch_pad.rs`, `touch.rs`):**
  - Floating or fixed virtual thumbstick with walk/run zones, proportional quadratic turning scaled by the configured sensitivity, and right-thumb jump/fly/down cluster.
  - **Bluetooth Gamepad / VR Remote Support (Android):** Native JNI forwarding of Android `SOURCE_GAMEPAD`, `SOURCE_JOYSTICK`, and D-Pad axes/buttons (`AuroraActivity.java`, `android.rs`).
  - **Optional Auto-Run Gesture:** Configurable toggle in *Preferences › Mobile* (`Auto-Run gesture`) to enable or disable locking Auto-Run by dragging the thumbstick upward.
  - **Left-Handed Layout, Haptics, Sensitivity & Opacity:** All persisted separately in `mobile_settings.json` (`ui/mobile_prefs.rs`) so desktop settings stay untouched.
  - **UI Long-Press Right-Click:** Touch-friendly context menus, compact small-screen dialogs/bottom sheets, fallback close button, and IME-aware chat composer with Android window insets / display cutout support.
- **Mobile VR (Android):** Cardboard / phone-in-headset stereoscopic mode (`mobile_vr.rs`) with Android sensor head tracking, side-by-side stereo rendering on both **Vulkan** and **OpenGL ES 3.0+**, recenter/exit controls, and a dedicated VR dock button.
- **AR Camera Photo Filter (Android, FOSS-safe):** Photo mode **AR** dock button (`ar_camera.rs`, `AuroraActivity.java`) using standard Android `Camera2` + `SensorManager` rotation vectors (zero Google/ARCore libraries, fully compatible with the `foss` flavor) to composite avatars over the live phone camera feed, with recenter and distance controls, composite photo capture, and automatic disabling on low-end devices (no camera/rotation sensor, `isLowRamDevice()`, or < 2.5 GB RAM).

### Android Packaging, CI & Telemetry
- **Target SDK 36 & Native Symbols:** R8 mapping and embedded native debug symbols for readable crash reports.
- **FOSS / F-Droid & Alternative Stores Flavor (`foss`):** Dedicated Gradle product flavor (`assembleFossRelease -Pfoss=true`) with zero Google/Firebase plugins or libraries (even when `google-services.json` is present locally) and `dependenciesInfo` disabled for F-Droid compliance.
- **Google Play Flavor (`play`) & Optional Firebase Crashlytics:** Activated only in the `play` flavor when `google-services.json` is provided at build time; logs lifecycle breadcrumbs and GPU/device metadata.
- **Codemagic CI (`codemagic.yaml`):** Automated signed Android AAB/APK (`play` + `foss` flavors, with Rust/Gradle caching and Play Store internal track upload) and iOS IPA builds.

---

## OpenGL & OpenGL ES Compatibility Backend

Implemented in `crates/aurora-render/src/glow_backend/` (`context.rs`, `renderer.rs`, `scene.rs`, `shaders.rs`, `targets.rs`) and `backend_choice.rs`:

- **Desktop (Windows / Linux / macOS):** OpenGL 3.3+ Core via `glutin` + `glow` + `egui_glow`, selected automatically when no Vulkan/Metal adapter meets bindless requirements, or explicitly via `AURORA_BACKEND`:
  ```powershell
  # PowerShell (Windows)
  $env:AURORA_BACKEND = "gl"
  cargo run -p aurora-viewer
  ```
  Accepted values: `auto` (default), `vulkan` (`vk`), `metal` (`mtl`), and `gl` (`opengl`, `glow`).
- **Android:** OpenGL ES 3.0 / 3.2 via EGL (`#version 300 es` shaders), always selected by default on Android (`AURORA_BACKEND=vulkan` can still be used to explicitly test Vulkan).
- **Visual Parity Pipeline:**
  - **Linear HDR & Post-Processing:** Offscreen `RGBA16F` scene FBO (with `RGBA8` fallback) + `DEPTH_COMPONENT24` depth texture, quarter-resolution glow & HDR bloom with separable Gaussian blur, and unified exposure, **Khronos PBR Neutral** / classic (`legacyGamma`) tonemapping, and single `linear_to_srgb` output.
  - **Terrain & Water:** Dedicated 4-texture classic terrain splatting (`TERRAIN_RAMP`) and 4-layer triplanar PBR terrain (`terrain_pbr` / `terrain_mask`), plus depth-aware refractive & reflective water with shoreline fade, animated waves, Fresnel reflections, and GGX sun glint.
  - **Materials, Lighting & Sky:** Full glTF PBR (albedo, normal, metallic-roughness/AO, emissive) and legacy materials (normal, specular, glossiness, environment), skinning, up to 16 local point lights per frame, orthographic sun shadow map with 4-tap PCF, full EEP atmospheric sky (animated clouds, sun/moon discs, procedural stars, underwater fog), and billboard/axis/ribbon particles.
  - **Mobile VR Stereo:** Full side-by-side left/right eye rendering in OpenGL ES when Mobile VR is enabled.
- **Compatibility-Tier Scope:** Uses CPU-culled, non-bindless rendering without requiring `wgpu::Device` (omitting `wgpu`-only features such as multi-cascade shadows, GTAO, SSR, OIT, and ray tracing).

---

## Build

### Desktop (Windows, Linux, macOS)

Requirements: [Rust](https://rustup.rs) (the toolchain in `rust-toolchain.toml` is installed automatically), and a Vulkan (Windows/Linux), Metal (macOS), or OpenGL 3.3+ GPU.

```powershell
git clone https://github.com/OliveiraLands/Aurora-Viewer.git oliviewer
cd oliviewer

# Day-to-day development build (default dev profile: opt-level 1 viewer, opt-level 3 deps)
cargo build -p aurora-viewer --locked
cargo run -p aurora-viewer

# Optimized release build
cargo build --release -p aurora-viewer --locked
./target/release/aurora-viewer.exe
```

- Run full CI quality checks locally: `./scripts/check.ps1` (formatting, `clippy -D warnings`, tests).
- Platform guides: [Linux](docs/LINUX.md) · [macOS](docs/MACOS.md) · [Development tools](HUMANS.md).

### Android (ARM64)

Requirements: Android SDK + NDK, `aarch64-linux-android` Rust target, `cargo-ndk`, and JDK 17/21. See [docs/ANDROID.md](docs/ANDROID.md) for full setup details.

```powershell
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked

# 1. Build the native Rust library (add --release for release builds)
cargo ndk -t arm64-v8a --platform 26 -o packaging/android/app/src/main/jniLibs build --lib -p aurora-viewer --locked

# 2. Copy libc++_shared.so from your Android NDK into packaging/android/app/src/main/jniLibs/arm64-v8a/

# 3. Assemble APK with Gradle and install via USB ADB
#    - Google Play flavor (optional Firebase Crashlytics when google-services.json is present):
.\packaging\android\gradlew.bat -p packaging/android assemblePlayDebug --no-daemon
adb install -r packaging\android\app\build\outputs\apk\play\debug\app-play-debug.apk

#    - FOSS / F-Droid / alternative stores flavor (zero Google/Firebase plugins or libraries, no Play metadata):
.\packaging\android\gradlew.bat -p packaging/android assembleFossRelease -Pfoss=true --no-daemon
```

### iOS

See `ios-release` in [codemagic.yaml](codemagic.yaml) (`aarch64-apple-ios` static library + `xcodegen` from `packaging/ios/project.yml`).

---

### Command line

| Argument | Effect |
|---|---|
| `--title <text>` | Names the window `"OliViewer <version> - <text> (Dev)"` and its log file |
| `--fps-limit <fps>` | Caps this instance at `1–500` fps without changing saved preferences |
| `--vr-mode=first-person\|avatar\|flycam` | Starting camera mode when used with `--vr` |
| `--vr` | Enters VR once the world shows, with a headset connected (Windows and Linux) |
| `--language <code>` | Forces the UI language (`en`, `fr`, `ja`, etc.) without changing saved preferences |
| `--grid <name>` | Selects the login grid (`agni`, `aditi`, saved grid name, or login URI; `--loginuri <uri>` also supported) |
| `--login <first> <last> <password>` | Logs in automatically when the login screen opens |
| `<slurl>`, `--url <slurl>` | Starts at or hands off a `secondlife://`, `hop://`, or `x-grid-location-info://` link (must come last) |
| `-h`, `--help` | Shows command-line help |
| `-V`, `--version` | Prints the built version and exits |
| `--uninstall` | Removes desktop OS registrations and prints remaining folders |

### Demo mode and test switches

Run offline without any grid connection or account:

```powershell
$env:AURORA_DEMO = "1"
cargo run -p aurora-viewer
```

| Variable | Effect |
|---|---|
| `AURORA_DEMO=1` | Offline demo mode (local plaza, avatars, objects, chat) |
| `AURORA_BACKEND=auto\|vulkan\|metal\|gl` | Selects or forces the graphics backend |
| `AURORA_CAPTURE=<file.png>` | Captures a screenshot frame |
| `AURORA_PROFILE=1` | Writes per-second profiling metrics to the log |

See [docs/TESTING.md](docs/TESTING.md) for the full list of `AURORA_*` test and diagnostic variables.

---

## Documentation, Security & License

- **Upstream Parent README:** [Aurora-Viewer/Aurora-Viewer `README.md`](https://github.com/Aurora-Viewer/Aurora-Viewer/blob/main/README.md)
- **Fork Task Tracking:** [TASKS-OLIVIEWER.md](TASKS-OLIVIEWER.md) · **Upstream Tasks:** [TASKS.md](TASKS.md)
- **Architecture & Guides:** [ARCHITECTURE.md](ARCHITECTURE.md) · [AGENTS.md](AGENTS.md) · [HUMANS.md](HUMANS.md) · [docs/ANDROID.md](docs/ANDROID.md) · [docs/LINUX.md](docs/LINUX.md) · [docs/MACOS.md](docs/MACOS.md)
- **Security & Policies:** [SECURITY.md](SECURITY.md) · [docs/CODE_SIGNING.md](docs/CODE_SIGNING.md) · [docs/PLAYSTORE.md](docs/PLAYSTORE.md) · [Privacy Policy](https://oligrid.net/privacy-oliviewer)
- **License & Attribution:** [LICENSE](LICENSE) (GPLv3) · [NOTICE.md](NOTICE.md) · [TRADEMARKS.md](TRADEMARKS.md) · [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md)
