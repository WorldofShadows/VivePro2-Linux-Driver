# Native Windows diagnostics

This directory contains optional experiments used while investigating HTC's Windows runtime. They are **not required by the replacement driver** and are not installed by `dist/install.ps1`.

The production driver uses SteamVR lighthouse for tracking and DirectMode 009, replaces only the HMD display component, and communicates with the headset directly through `vive-hid`. It does not load these diagnostic tools or HTC's HVR/ViveVRSDK libraries.

Build outputs under each tool's `bin` and `build` directories are ignored.

## Compositor frame-timing probe

`frame-timing-probe` connects to the running SteamVR instance as a background application and writes `IVRCompositor_029` frame timings to CSV. It records pre/post-submit GPU work, compositor CPU/GPU stages, present and submit intervals, update/render offsets, presentation counters, headset position, and angular velocity. It is read-only and does not change headset initialization or rendering settings.

Build and capture from the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/frame-timing-probe/build.ps1
native/diagnostics/frame-timing-probe/bin/frame-timing-probe.exe --seconds 60 --output native/diagnostics/frame-timing-probe/bin/capture.csv
```

The current probe targets the `IVRCompositor_029` ABI used by the tested SteamVR 2.19 release. Its timing method is vtable slot 11; older interfaces need an explicit ABI review rather than blindly using that slot.

Result: 5K/120 Hz captures showed late compositor scheduling even at zero angular velocity, while total GPU time remained below the 8.33 ms budget at p95/p99. Per-application `disableAsync` eliminated repeated presents. The shipped defaults were then verified without live overrides: all 3,720 captured frames were presented exactly once, with three dropped frames and no late render starts.

## DirectMode 009 proxy

`directmode009-proxy` wraps the stock HTC `driver_viveVR.dll`. It translates SteamVR DirectMode 009 submit layers to HTC's 007 layout and logs presentation and frame-timing behavior.

Purpose:

- Test whether SteamVR ABI differences caused jitter with the stock HTC driver.
- Observe prediction timestamps, reprojection flags, throttling, and frame counters.
- Preserve HTC's hardware initialization while intercepting DirectMode calls.

Result: the proxy operated, but did not resolve the measured jitter. It is not used by the replacement driver.

The installer requires the exact supported stock DLL (SHA-256 `E9E4DFA233DAD16C066ADD2194F087BC75837DF00E9E13A7215EDA4793F8E0BB`). Close SteamVR and VIVE Console before building or installing it:

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/directmode009-proxy/build.ps1
powershell -ExecutionPolicy Bypass -File native/diagnostics/directmode009-proxy/install.ps1
```

To remove the proxy registration and restore HTC's driver:

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/directmode009-proxy/install.ps1 -Restore
```

If `VIVE Runtime Service` was disabled for the replacement, restore it separately with `dist/vive-runtime.ps1 -Enable` from Administrator PowerShell.

## HVR initialization probe

`hvr-init-probe` is a native executable used to explore `ViveVR_api.dll`, `HVR_Init`, internal interfaces, and the compositor named-pipe protocol.

Purpose:

- Determine which HTC processes and interfaces participate in panel/compositor startup.
- Compare application types 3 and `0x14`.
- Observe display-mode commands and compositor registration.

Result: HVR initialization alone did not provide a usable standalone display path. HTC's server, compositor protocol, and GPU DirectMode initialization remained involved. The successful panel-power discovery was implemented directly in `vive-hid`; the probe is not part of the driver.

Build from the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/hvr-init-probe/build.ps1
```

The isolated runner must be started from **Administrator PowerShell**:

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/hvr-init-probe/run-isolated.ps1
```

The runner stops Vive/SteamVR processes, controls `VIVE Runtime Service`, suppresses selected HTC processes during the probe, and restores the service's previous running state afterward. It is a research tool, not a rendering test or an installation step.

## AMD LiquidVR panel probe

`amdlvr-panel-probe` is a standalone non-OpenVR test of `amdlvr64.dll` D2D panel presentation and vsync events on the connected VP2. Public types come from AMD's `LiquidVR.h` (`-LiquidVRInclude`, default `D:\LiquidVR\inc`); vendor D2D vtable slots (`ALVRDisplayInit` manager/display interfaces) were recovered from `ViveDisplayChecker.exe` and `vrcompositor.exe` disassembly on this machine (2026-12-23).

Run ONLY with SteamVR fully stopped and `VIVE Runtime Service` stopped/disabled: LiquidVR display `Open` is exclusive and conflicts with `vrcompositor`'s own LiquidVR session. The probe does NOT change display modes or DSC state; it enumerates the HMD via `EnumerateDisplays(2)`, opens the hidden display on its current mode, reads `GetDisplayMode` (validates struct layout before proceeding), creates two presentable surfaces, and (unless `--no-present` is passed) first presents black for `--warmup` seconds (default 3 s — panel takes ~2.5 s after open to light up) before running a bounded present loop (`--seconds N`, default 4 s, capped at 30 s) alternating dim colors (1 s per color), then presents black cleanup frames and disables the vsync event.

```powershell
powershell -ExecutionPolicy Bypass -File native/diagnostics/amdlvr-panel-probe/build.ps1
# Safe pre-check without presenting frames:
native/diagnostics/amdlvr-panel-probe/bin/amdlvr-panel-probe.exe --no-present
# Bounded present + vsync test:
native/diagnostics/amdlvr-panel-probe/bin/amdlvr-panel-probe.exe --seconds 4
```
