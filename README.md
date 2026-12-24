# Vive Pro 2 Linux Driver

A community-maintained SteamVR display driver for the **HTC Vive Pro 2 on Linux**, based on the original work by CertainLach and subsequent development by XeonDead.

The goal of this fork is straightforward: use the Vive Pro 2 for everyday VR gaming on Linux without relying on the Windows VIVE Console or proprietary lens distortion libraries during normal operation.

The Linux release incorporates improvements to optical calibration, visibility masking, render resolution, live IPD reporting and headset controls. The default visibility geometry has been tested through the lenses of a physical Vive Pro 2.

> **Linux is the focus of this fork.** Experimental Windows support inherited from XeonDead remains available, but this fork's changes have not been independently validated on Windows.

## Features

| Feature | Implementation |
| --- | --- |
| Display and tracking | SteamVR Lighthouse tracking, custom display component and headset configuration |
| High-resolution display modes | Mode selection up to 4896 × 2448 at 120 Hz, with DSC properties for compatible GPU/driver configurations |
| Native lens distortion | Pure-Rust model using the headset's factory calibration; no HTC lens DLL required at runtime in the default backend |
| Visibility meshes | Standard (hidden), inverse (visible) and line-loop meshes for both eyes; legacy geometry restores the verified peripheral masking behavior |
| Calibrated render target | Optional HTC-style enlargement of the recommended per-eye render resolution |
| IPD | Live headset IPD reporting, hysteresis filtering and renewed reporting after reconnect |
| Headset audio | Volume, microphone mute, volume limit and Sound Boost controls |
| Headset configuration | SteamVR settings for resolution, refresh rate, microphone noise cancellation and live brightness |
| Base stations | Optional driver-side Lighthouse power management |
| Reconnect handling | HID reconnect supervisor and bridge reprogramming after a disconnect |
| Diagnostics | Concise startup information and actionable errors; reduced per-call and raw IPD diagnostic logging |

SteamVR's existing Lighthouse driver continues to handle headset, controller and tracker tracking, as well as supported firmware updates. The front-facing camera uses the standard UVC interface; camera distortion and noise remain limitations.

## How it works

SteamVR's `driver_lighthouse` can track the Vive Pro 2 but expects a separate `viveVR` driver to provide its display component. This project replaces that component, configures the headset, supplies its optical calibration to SteamVR and exposes the headset's controls.

The default lens backend computes projection and chromatic lens distortion directly from the headset's factory `inhouse_lens_correction` data. A legacy DLL backend is retained for compatibility and diagnostic comparison.

This is not a standalone VR runtime or a replacement for SteamVR's tracking and compositor.

## Installation on Linux

### Requirements

- A wired HTC Vive Pro 2 and a supported SteamVR installation with Lighthouse tracking.
- A GPU, graphics driver and Linux kernel supporting the desired headset display mode and direct-mode presentation. Full-resolution modes additionally require working DSC support. NVIDIA users should also check the [companion NVIDIA DSC patch repository](https://github.com/WorldofShadows/VivePro2-NVIDIA-Patches) before selecting modes 4 or 5.
- A Rust toolchain and the normal build dependencies for the repository, including your distribution's development packages as required.
- `rsync` for the supplied installation script.

The native lens backend does not require VIVE Console to be installed. The optional DLL backend requires access to the appropriate lens library and its dependencies.

### 1. Install build dependencies (Arch Linux)

Install the standard native build tools, Git, rsync and rustup:

```sh
sudo pacman -S --needed base-devel git rsync rustup
rustup toolchain install stable
```

On other distributions, install the equivalent build tools and packages. If you already have a compatible stable Rust toolchain managed by rustup, you can reuse it.

This fork supports the manual Cargo build described below. The Nix build is no longer maintained here.

### 2. Clone the driver repository

```sh
git clone https://github.com/WorldofShadows/VivePro2-Linux-Driver.git
cd VivePro2-Linux-Driver
```

To explicitly use the Linux release branch, check out `release/linux` before building.

All build commands below are run from the driver repository root.

### 3. Build the SteamVR room-setup patching utility

The installation script uses CertainLach's [sewer](https://github.com/CertainLach/sewer) utility to apply the optional SteamVR room-setup asset fix. Build it in a sibling directory so that its source and generated files do not become part of the driver repository:

```sh
git clone https://github.com/CertainLach/sewer.git ../sewer
cargo +stable build --manifest-path ../sewer/Cargo.toml --release --all-features
```

If you already have a checkout of `sewer`, reuse it instead of cloning again. Adjust the paths accordingly.

### 4. Build the Vive Pro 2 driver

```sh
cargo +stable build --locked --release -p driver-vivevr
```

### 5. Stage the compiled binaries

From the driver repository root:

```sh
mkdir -p dist/tools dist/bin/linux64
cp ../sewer/target/release/sewer dist/tools/sewer
cp target/release/libdriver_vivevr.so dist/bin/linux64/driver_viveVR.so
```

The room-setup patching utility is not needed for lens distortion or normal gameplay, but building and bundling it ensures the installer can apply the room-setup fix when necessary.

### 6. Install the driver

Close SteamVR completely, then install:

```sh
cd dist
./install.sh
```

The installer copies the driver to `${XDG_DATA_HOME:-$HOME/.local/share}/vivepro2-linux-driver` and registers it using SteamVR's `vrpathreg`. It unregisters other registered `viveVR` driver locations. If SteamVR is installed at a nonstandard path, set the `STEAMVR` environment variable before running the installer.

By default, the script looks for SteamVR at `$HOME/.local/share/Steam/steamapps/common/SteamVR`.

The installer also attempts the optional room-setup texture fix using `sewer` if available. The original room-setup assets are backed up as `sharedassets0.assets.bak`. This addresses an old Mesa assertion issue and is independent of the optical improvements.

If an older version of this driver replaced `driver_lighthouse.so`, restore the SteamVR tool files through Steam's **Properties / Installed Files / Verify integrity** before installing this version.

Return to the repository root before applying patches or using Git to update source files:

```sh
cd ..
```

The manual build procedure is based on [santeri3700's SteamVR setup guide](https://github.com/santeri3700/vive-pro-2-on-linux/blob/master/STEAMVR.md), updated for this fork's workspace layout, dependency lockfile and distribution packaging.

## Configuration

Most headset controls are available under **SteamVR Settings → Vive Pro 2**. Manual settings can be edited in SteamVR's `steamvr.vrsettings` file, normally:

```text
~/.local/share/Steam/config/steamvr.vrsettings
```

Close SteamVR before manually editing the file. Merge settings into the existing configuration rather than replacing unrelated sections.

### Display modes

Set `vivepro2.resolution` to the desired mode. These dimensions describe the combined physical display resolution, not the recommended application render target.

| Mode | Combined resolution | Refresh rate |
| --- | --- | --- |
| 0 | 2448 × 1224 | 90 Hz |
| 1 | 2448 × 1224 | 120 Hz |
| 2 | 3264 × 1632 | 90 Hz |
| 3 | 3680 × 1836 | 90 Hz |
| 4 | 4896 × 2448 | 90 Hz |
| 5 | 4896 × 2448 | 120 Hz |

The shipped configuration defaults to mode 5. Choose a lower mode or mode 4 if your GPU, display link or graphics driver cannot reliably support the default. Restart SteamVR after changing modes.

### Optical settings

| Setting | Default | Description |
| --- | --- | --- |
| `vivepro2.lensBackend` | `"htc"` | Built-in Rust factory-calibrated lens model. `"dll"` selects the legacy DLL backend. |
| `vivepro2.visibilityMeshes` | `true` | Registers the hidden, visible and line-loop meshes for both eyes. |
| `vivepro2.visibilityMeshFromDistortion` | `false` | Experimental distortion-derived contour, retained for A/B testing. |
| `vivepro2.calibratedRenderTarget` | `false` | Apply the calibration's mean lens enlargement ratio to SteamVR's recommended per-eye render target. |
| `vivepro2.directModeBackend` | `"steamvr"` | Normal SteamVR presentation path. Other experimental backends are associated with Windows development. |

Restart SteamVR after changing these settings.

If the native lens model cannot parse the factory calibration, the driver attempts to fall back to the DLL backend and reports the failure in the log. If neither backend is available, correct lens distortion cannot be provided.

#### Visibility meshes

Earlier Linux testing revealed colored or invalid pixels at the extreme visible edges of the headset image. This fork added all three OpenVR visibility mesh types to address these artifacts and provide applications with the appropriate visibility geometry.

During subsequent through-the-lens testing, the distortion-derived contour introduced a yellow region in the left eye. The previously hardware-tested 80-point intrinsics-based contour, with expansion 1.0, resolved that regression on the test headset. It is therefore the default in this fork.

The distortion-derived contour remains available as an experimental setting. The default is a practical, calibration-based heuristic, not a mathematically exact reconstruction of HTC's visibility mask.

#### HTC-style calibrated render resolution

The recommended render target is not the physical panel resolution. The optional calibrated mode scales each native per-eye dimension using the arithmetic mean of the factory enlargement ratios:

```text
enlarge_ratio = (left_enlarge_ratio + right_enlarge_ratio) / 2
```

The result is rounded to the nearest even pixel count and cached for both normal operation and the reconnect render-target notification. The display mode, output viewports and lens projection are not changed by this option.

For example, with a calibration ratio of 1.7893 in a full-resolution display mode:

| Recommended resolution per eye | Pixels per eye |
| --- | ---: |
| 2448 × 2448 (native) | 5.99 million |
| 4380 × 4380 (calibrated) | 19.18 million |

That is approximately **3.2 times as many pixels** at the same SteamVR render scale. The actual resolution depends on the individual headset's calibration and selected display mode. Application GPU load does not necessarily scale linearly with pixel count.

Enable `calibratedRenderTarget` if you want the HTC-style recommended resolution and have sufficient GPU performance. SteamVR's own resolution scaling still applies. The option defaults to off to avoid unexpectedly increasing GPU load.

### IPD

The headset's physical IPD sensor is polled and the measured value is reported to SteamVR through `Prop_UserIpdMeters_Float`. The current filter suppresses small idle fluctuations, follows finer wheel movements after crossing its hysteresis threshold, and republishes IPD after a successful reconnect.

There is no custom driver-drawn IPD overlay. SteamVR's own IPD interface is used. This release does not apply an arbitrary IPD offset or override eye-to-head transforms.

### Headset controls

| Setting | Purpose |
| --- | --- |
| `steamvr.analogGain` | SteamVR's built-in brightness slider (0–1); mirrored onto the headset panel |
| `vivepro2.noiseCancel` | Built-in microphone noise cancellation |
| `vivepro2.volume` | Headset playback volume, 0–100 (default 80) |
| `vivepro2.micMuted` | Microphone mute |
| `vivepro2.volumeLimit` | Playback volume limiter (default enabled) |
| `vivepro2.volumeLimitPercent` | Volume limit, default 80 |
| `vivepro2.soundBoost` | Separate high-impedance headphone output setting |
| `vivepro2.basestationPowerManagement` | 0 = disabled (SteamVR handles power management), 1 = sleep, 2 = standby |

The brightness slider maps its 0–100% range onto the panel's raw brightness range of 80–130. There is no separate `vivepro2.brightness` setting.

The Linux audio path uses the headset's ALSA mixer. Hardware volume and mute controls update the matching settings where supported.

### Timing settings for advanced troubleshooting

The upstream timing settings and their defaults are preserved; they were introduced in part for Windows presentation work.

| Setting | Shipped default | Behavior |
| --- | ---: | --- |
| `vivepro2.vsyncToPhotons` | 0.0004 | Nonnegative values override the property in seconds. A negative value selects the mode-dependent calculation. |
| `vivepro2.photonsToVblank` | -1.0 | Nonnegative values override the property in seconds; values around -1 select the mode's scanout span; values below -1.5 leave the existing property untouched. |

During testing on the maintainer's Linux configuration at 90 Hz, setting `vsyncToPhotons` to `-1.0` and `photonsToVblank` to `-2.0` restored comfortable head-motion responsiveness. These are configuration-specific results, not universal timing recommendations. The defaults have not been changed.

A useful starting configuration for the tested Linux optical path is:

```json
{
  "vivepro2": {
    "lensBackend": "htc",
    "visibilityMeshes": true,
    "visibilityMeshFromDistortion": false,
    "calibratedRenderTarget": false,
    "directModeBackend": "steamvr"
  }
}
```

Restart SteamVR after changing timing settings and discontinue testing a configuration that causes visual discomfort.

## Linux graphics and kernel support

The Vive Pro 2 needs working HMD direct-mode presentation, DisplayID timings and, for full-resolution modes, display stream compression. Driver-side configuration alone cannot make an unsupported display link or graphics driver work.

The original project's kernel work is documented in these historical patch discussions:

- [HMD/non-desktop detection](https://lore.kernel.org/linux-kernel/20220118170037.14584-1-iam@lach.pw/)
- [DisplayID Type VII timing support](https://lore.kernel.org/linux-kernel/20220118215956.17229-1-iam@lach.pw/)
- [Fixed DSC bits-per-pixel support, part 1](https://lore.kernel.org/linux-kernel/20220220151940.58327-1-iam@lach.pw/) and [part 2](https://lore.kernel.org/linux-kernel/20220220151940.58327-2-iam@lach.pw/)

See the repository's `kernel-patches` directory and the original [Vive Pro 2 on Linux guide](https://github.com/santeri3700/vive-pro-2-on-linux) for historical context and distribution-specific build notes.

These old links are not a list of patches that must be applied blindly to a current kernel. Requirements depend on the actual kernel, GPU and graphics driver.

### NVIDIA: high-resolution DSC display modes

For affected NVIDIA Open GPU Kernel Module releases, the companion [**VivePro2-NVIDIA-Patches**](https://github.com/WorldofShadows/VivePro2-NVIDIA-Patches) repository provides two independently configurable patches:

- **2Heads1OR viewport correction:** based on the work of [rvdende](https://github.com/rvdende) in [NVIDIA PR #1262](https://github.com/NVIDIA/open-gpu-kernel-modules/pull/1262), addressing duplicated half-images in merged-head display modes.
- **Experimental DSC rate-control correction:** based on [triple-groove's investigation in NVIDIA issue #1039](https://github.com/NVIDIA/open-gpu-kernel-modules/issues/1039), addressing potential compressed-image block artifacts at the DSC 1.1 RGB 8 BPC / 8 BPP operating point.

The companion repository documents DKMS integration, automatic patch application during kernel-module rebuilds, compatibility checks and removal instructions. Both patches are enabled in the maintainer's working Arch Linux / RTX 4090 configuration.

These are GPU-side workarounds, separate from this SteamVR driver. They are intended for affected NVIDIA open kernel module releases, not AMD GPUs or NVIDIA's closed-source kernel modules. Check whether each fix is already included or needed on your driver version before applying it. The patches will be maintained separately until equivalent fixes are available in official NVIDIA releases and verified on the Vive Pro 2.

## Diagnostics

SteamVR's server log is normally located at:

```text
~/.local/share/Steam/logs/vrserver.txt
```

Useful startup information includes:

```text
using built-in pure-Rust HTC lens model
visibility mesh boundary: legacy intrinsics
visibility mesh eye=...
Recommended render target: ...
timing-props values applied: ...
```

To confirm the active optical path and render target:

```sh
grep -E 'using built-in pure-Rust|visibility mesh boundary|visibility mesh eye=|Recommended render target|timing-props values applied' ~/.local/share/Steam/logs/vrserver.txt | tail -30
```

The experimental distortion contour may produce a colored region visible only through the headset lenses. Disable `visibilityMeshFromDistortion` and restart SteamVR. If unexpected artifacts persist, disable `visibilityMeshes` temporarily to isolate the issue. This also disables masking of peripheral pixels.

If reporting a problem, include the driver commit, graphics driver and kernel versions, headset display mode, relevant settings and log entries. Through-the-lens photographs can be particularly useful for optical issues that are absent from ordinary VR mirror captures.

## Current limitations and experimental features

- Hardware configurations vary. Full-resolution DSC and 120 Hz depend on the graphics driver, link and kernel.
- The legacy visibility contour fixes the observed peripheral artifacts on the tested headset; it is not a universal proof of correct masking for every headset or optical setup.
- A reconnect supervisor is available, but compositor/display recovery after every possible cable or linkbox power-cycle is not guaranteed.
- Front-facing camera noise and calibrated camera distortion remain unresolved.
- The Vive Wireless Adapter and standalone runtimes (OpenHMD/Monado) are not supported by this SteamVR driver.
- HTC's VIVE Console is not part of this replacement driver.
- Experimental SmartMesh interpolation is not included in this release. The native or DLL backend computes lens distortion directly.

### Windows (experimental)

The inherited Windows support uses SteamVR Lighthouse tracking and DirectMode 009. Windows-specific presentation experiments, including the prototype and LiquidVR paths, are not part of this fork's Linux validation.

See [WINDOWS.md](WINDOWS.md) for the upstream Windows installation instructions, configuration, build process and limitations.

## Development

- `master`: published Linux-focused driver and documentation.
- `release/linux`: tested Linux release branch and corresponding source changes.
- `debug`: earlier diagnostic implementation and experimental work, retained for reference; not the recommended gaming build.

Run the existing unit tests before making changes:

```sh
cargo test --locked -p lens-distortion --lib
cargo test --locked -p driver-vivevr --lib
```

The DLL comparison test is intentionally ignored by default because it needs the external library available through `LENS_DISTORT_LIBS`.

## License

The fork retains the original repository's license and attribution notices. Third-party dependencies and optional libraries retain their own licenses.

This project is community-developed and is not officially supported by HTC or Valve.

## Credits

- [CertainLach](https://github.com/CertainLach/VivePro2-Linux-Driver) — original Vive Pro 2 Linux driver, reverse-engineered headset configuration and lens library integration.
- [XeonDead](https://github.com/XeonDead/VivePro2-Driver) and **Kimi Code** — further development of the driver, including the native Rust lens model, calibration parsing, display/DSC configuration, headset controls, reconnect handling, IPD filtering, experimental visibility contours and Windows support.
- [WorldofShadows](https://github.com/WorldofShadows/VivePro2-Linux-Driver) — optical calibration investigation, physical headset testing, visibility meshes, calibrated render-target integration and regression testing on Linux, with development and diagnostic assistance from **ChatGPT**. See [PR #5](https://github.com/XeonDead/VivePro2-Driver/pull/5) for the exchange of findings and improvements between the forks.
- [ChristophHaag](https://github.com/ChristophHaag) — initial OpenVR guidance for the original project.
- [santeri3700](https://github.com/santeri3700/vive-pro-2-on-linux) — original driver and kernel build instructions, including the [manual SteamVR setup procedure](https://github.com/santeri3700/vive-pro-2-on-linux/blob/master/STEAMVR.md).
- All contributors, reverse engineers, testers and users who have helped make wired Vive Pro 2 VR on Linux possible.
