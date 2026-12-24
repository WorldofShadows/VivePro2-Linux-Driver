# HANDOFF FOR WINDOWS LIVE SESSION (2026-12-23) — consume first, then proceed

Self-contained hand-off for an agent running on the **Windows machine with the Vive Pro 2 connected and powered on**. Supersedes `motion-skew-handoff.md` and `motion-compensation-handoff.md` as the starting point; `motion-skew-resolution.md` and `motion-compensation-handoff.md` §14 hold the long-form evidence. **All further findings from here require Windows + live headset; Linux offline analysis and binary-only static RE are done for now.**

## 0. Ground rules and state

- **Evidence discipline:** a number must carry when/how it was measured and under which settings. Save tool outputs to files immediately (do not compute counters and only print a summary). Copy SteamVR logs after *each* run before restarting SteamVR again (restarts rotate `vrserver.txt` → `vrserver.previous.txt`). One variable per A/B, and repeat promising fixes across 2–3 toggles before calling anything fixed.
- **Scope boundaries:** install/switch only our driver vs HTC baseline as described here. Do not power-cycle the link box or yank cables mid-DSC unless user agrees (see DSC cautions below). Do **not** `git push` or publish logs containing device serials/addresses publicly without explicit user permission. Do **not** edit `steamvr.vrsettings` while `vrserver`/`vrcompositor`/`vrstartup` are running — SteamVR overwrites it on exit.
- **Repo commits (local on Linux `master`, NOT pushed):**
  - `106d459` — `HtcLens` pure-Rust lens model (`lensBackend`), removal of `useStockDisplay` and its wrapper.
  - `98cce13` — `timing-props` startup log (props 2001/2002/2042/2043 before/after `set_hmd_properties`).
  - `8e4c4e0` — `DirectMode009Prototype` behind `vivepro2.directModeBackend`.
  - `16b0d56` — hand-off commit containing this file and `OpenSharedResource1` fallback in `SharedTextureCache`.
  - Followed by a **dead-code cleanup commit** (see below): 009 switch kept unchanged.
  - Windows picking-up agent: confirm `git log --oneline -6` shows these commits. If your Windows checkout does not have them yet (they were made on the Linux checkout and not pushed), ask the user how you sync checkouts (shared mount, local branch fetch, or patch file); do not push on your own.
- **Working tree at hand-off:** clean at cleanup commit (on top of `16b0d56`). Verification already done on Linux (2026-12-23, post-cleanup): `lens-distortion` pure unit test + DLL-oracle test pass; `cargo check -p driver-vivevr` passes with **zero warnings**; MinGW `x86_64-pc-windows-gnu` release cross-build links `driver_vivevr.dll` and `lens-probe.exe` cleanly; `directmode-util` Windows-target tests pass under Wine (3 passed, 1 native-only handle test ignored — run it on Windows per Step 1). Note: `cargo check --workspace` on **Linux host** fails in pre-existing `switch-gui` -> `windows-future 0.2.1` feature resolution (unrelated to driver; CI builds `switch-gui` on `windows-latest` MSVC). **MSVC release build on Windows still needs to be run.**

### Dead-code cleanup after `16b0d56` (already committed on top)

- `crates/frame-synthesis` renamed/slimmed to **`crates/directmode-util`**: keeps ONLY `SharedTextureCache`/`create_d3d11_device` (`src/shared.rs`) and `PresentationAccounting` (`src/presentation.rs`) used by `direct_mode.rs` and `direct_mode_009.rs`. Removed from tree: synthesis CPU model (`image.rs`, `math.rs`, `scheduler.rs`, `synthesizer.rs`), `main.rs` demo, D3D11 compute backends (`d3d11.rs`, `d3d11/depth_pose.rs`, `d3d11/device_tests.rs`), and `D3d11LuminanceSampler` (unused brightness experiment). All recoverable from git commit `16b0d56`.
- Removed stale root duplicates `native/directmode009-proxy` (old install.ps1 path string, rest identical) and `native/hvr-init-probe` (byte-identical). Canonical copies + `frame-timing-probe` remain in `native/diagnostics/`.
- Removed provably dead driver code: uncalled `mapping_protection` (`driver_host.rs`), unused `COMPONENTS` const and never-read `Component` `name`/`value` fields (`hmd_input.rs`), never-called `Setting<String>::set` (`settings.rs`); `region` dependency moved to `cfg(not(windows))` target (it was unused on Windows); `CString` import cleaned if unused. 009 Stage-1 prototype and A/B switch are unchanged.
- Native shared-handle unit test command on Windows is now: `cargo test -p directmode-util cache_opens_legacy_and_nt_textures -- --ignored --test-threads=1`.

## 1. Live paths and install/switcher gotchas on Windows

- SteamVR default path: `${env:ProgramFiles(x86)}\Steam\steamapps\common\SteamVR`.
- SteamVR logs: `C:\Program Files (x86)\Steam\logs\vrserver.txt`, `vrcompositor.txt` (rotated to `.previous.txt`).
- SteamVR config: `C:\Program Files (x86)\Steam\config\steamvr.vrsettings`.
- HTC compositor logs (only exist from HTC baseline runs): `C:\ProgramData\HTC\ViveSoftware\ViveVRRuntime\logs\vrcompositor_*.txt`.
- Our settings section in `steamvr.vrsettings` is `"vivepro2"`. Current defaults in `dist/resources/settings/default.vrsettings`:
  - `resolution` = 5 (mode 5 = 4896x2448 @ 120 Hz DSC; mode 4 = 4896x2448 @ 90 Hz DSC; mode 1 = 2448x1224 @ 120 Hz non-DSC; mode 0 = 2448x1224 @ 90 Hz non-DSC).
  - `lensBackend` = `"htc"` (`"dll"` = `LibLensDistortion.dll`).
  - `directModeBackend` = `"steamvr"` (`"prototype"` = Rust 009 prototype).
  - No `useStockDisplay` / `useLighthouseDisplay` key exists anymore (removed from code and schema).
- **Installer vs Switcher path mismatch (verified in scripts):**
  - `dist/install.ps1` default `-Target` = `$env:ProgramW6432\VivePro2-Driver` (`C:\Program Files\VivePro2-Driver`).
  - `dist/switch-gui.ps1` default `-Target` = `$env:LOCALAPPDATA\VivePro2-Driver`.
  - Therefore pass `-Target` explicitly to `dist\switch-gui.ps1` matching wherever `install.ps1` installed (check with `vrpathreg show`). `switch-gui.ps1` has **no CLI `-To` parameter** (params are `Target`, `SteamVR`, `HtcDriver`); its window buttons call `Invoke-Switch`, which stops SteamVR, swaps `vrpathreg` `viveVR` registration, and **disables VIVE Runtime Service for `vivepro2` / enables it for `htc`**. `switch-gui.ps1` self-elevates (one UAC prompt) — a non-interactive Windows agent cannot click buttons without a desktop session, so prefer scriptable commands below (or `dist/install.ps1 -Restore` which is scriptable).
  - `dist/install.ps1 -Restore` also re-registers HTC `viveVR` and takes `-OriginalDriver`. Record the HTC `viveVR` path from `& "$SteamVR\bin\win64\vrpathreg.exe" show` **before** installing ours, and pass `-OriginalDriver <that path>` to `-Restore` (default guesses sibling `VIVEDriver` next to SteamVR, which may not be the installed location). Run `dist/vive-runtime.ps1 -Enable` (elevated) to enable+start VIVE Runtime Service for HTC baseline, and `dist/vive-runtime.ps1` (no `-Enable`) to disable+stop it for ours. `install.ps1` stops SteamVR processes itself and registers via `vrpathreg`.

## 2. DSC / mode-switch cautions (from `WINDOWS.md` — verified in repo testing)

- Modes 4 and 5 (4896x2448) require DSC (`Prop_DSCVersion/SliceCount/DSCBPPx16` = `17, 8, 128`; our `set_hmd_properties` writes these at `Activate`).
- Modes 4/5 are **not yank-proof**: power-cycling link box or unplugging cable during DSC can leave HMD black with tracking alive; recovery is SteamVR restart (or worse, link-box power cycle).
- **Switching DSC mode (4/5) down to low mode (0–3) can latch the video bridge and stay black** even for HTC's own runtime. A link-box power cycle restores it. So test non-DSC modes 0/1 in a session that **started directly in mode 0/1** (set `vivepro2.resolution` while SteamVR is stopped, then start SteamVR). Do not bounce 5 → 1 → 5 in one session and interpret black screen as a rendering bug.
- Also keep VIVE Console closed during our driver runs; driver `install.ps1` notes VIVE Runtime Service must be disabled for our driver (`switch-gui` handles this via buttons; manually use `dist\vive-runtime.ps1`).

## 3. What is implemented in code right now

### 3a. Lens model (`HtcLens` vs `LibLensDistortion.dll`)

- `crates/lens-distortion/src/htc.rs` implements `HtcLens` (`LensClient` trait: `project`, `matrix_needs_inversion`, `distort`, `set_config` returns Err since immutable) over `vive_config.inhouse_lens_correction`.
- Supported `model_type`s: `traditional_simple`, `traditional_with_tangential`, `radial_tangential_prism`, `strengthen_high_order` (Monado's 4 modern models). Any other `model_type` or parse failure returns Err -> `prepare_hmd()` logs warning and falls back to `LensLibrary` (`LibLensDistortion.dll`), and if that fails falls back to `StubClient` (with `fatal` message box). Check `vrserver.txt` for `using built-in pure-Rust HTC lens model` vs `falling back to LibLensDistortion.dll`.
- `HmdDisplay` now stores `projections: [LeftRightTopBottom; 2]` and `inverse: bool` computed **once** in `make_hmd_display` (`create_display`) instead of calling `project()` per sample. `GetProjectionRaw` uses cached values; `ComputeDistortion` passes `[fU, if self.inverse { 1.0 - fV } else { fV }]` to `lens.distort` (same UV pairing as before, right-side-up static orientation preserved). `ComputeInverseDistortion` still returns 0 (`false` -> runtime estimates from forward, officially allowed). Pre-existing note: `crates/openvr/src/a.hpp` has an outdated 4-param declaration vs 5-param Rust impl — untouched, last vtable slot, not on main warp path.
- `lens-probe` (`bin/lens-probe/src/main.rs`) prints original DLL `projection` and 11x11 red grid, then appends `built-in Rust lens model (HtcLens) comparison`: per-eye builtin raw projection + `dll diff max`, and `builtin vs dll max abs distortion diff over 21x21 grid` across all RGB channels. It reads HTC's `inhouse_lens_correction` via `ViveDevice::read_config` (HID `0bb4:0342`) and compares with `%ProgramData%\HTC\ViveSoftware\ViveVRRuntime\config\vive_lh\<dir>\Config.json` (`calibration matches stock Config.json: ...`). `find_stock_config` requires that `vive_lh` config dir to exist (it does on this machine from prior runs).

### 3b. Startup timing properties (`timing-props`)

In `HmdDriver::Activate` (`bin/driver-vivevr/src/driver/hmd.rs`), right after `self.real.Activate` and container lookup:
- Logs `timing-props before set_hmd_properties container ...` and `timing-props after set_hmd_properties container ...`.
- Fields in each line: `2001=<...>` (`Prop_SecondsFromVsyncToPhotons_Float`), `2002=<...>` (`Prop_DisplayFrequency_Float`), `2042=<...>` (`Prop_SecondsFromPhotonsToVblank_Float`), `2043=<true/false or err>` (`Prop_DriverDirectModeSendsVsyncEvents_Bool`). Errors print `err(...)`, never silent zero.
- Driver writes **2001** = `1/frame_rate + mode.extra_photon_vsync` (modes 4/5 have `extra_photon_vsync = 0` -> 0.011111 s at 90 Hz, 0.008333 s at 120 Hz). `WINDOWS.md` already notes HTC 120 Hz uses 0.008333 s. **2042 and 2043 are never written by us** — they show whatever `lighthouse` set during its `Activate` or SteamVR default. Compare `before` vs `after` 2001 to see if `lighthouse` originally set a different 2001.

### 3c. `IVRDriverDirectModeComponent_009` prototype (`directModeBackend`)

- Setting `vivepro2.directModeBackend`: `"steamvr"` (default) -> existing `DirectModeAdapter` (`direct_mode.rs`) wrapping non-null `real`; `"prototype"` -> `DirectMode009Prototype` (`direct_mode_009.rs`, Windows-only module, registered in `driver/mod.rs`).
- Provider `GetInterfaceVersions` in `bin/driver-vivevr/src/driver/server_tracked_provider.rs` (`INTERFACE_VERSIONS`, around line 30–40) **already includes `IVRDriverDirectModeComponent_Version` (`IVRDriverDirectModeComponent_009`)** — verified. So SteamVR is told our driver implements 009.
- In `HmdDriver::GetComponent` for `IVRDriverDirectModeComponent_Version`, both modes log:
  `DirectMode component request: underlying null=<true|false> (vivepro2.directModeBackend=...)`.
  If `real` (`self.real.GetComponent(...)`) is null, returns `real` (null) in both modes — SteamVR keeps its normal compositor DirectMode (`Headset is using direct mode` in `vrcompositor.txt`).
- If `real` is non-null and backend is `"prototype"`, returns cached `DirectMode009Prototype` pointer (all 8 methods return void -> no MSVC sret wrapper needed; `#[impl_vtables(IVRDriverDirectModeComponent)]` handles vtable, same as `DirectModeAdapter`):
  - `CreateSwapTextureSet`: forwards to `real` first, logs first 8 `desc` (`nWidth` per-eye width, `nHeight`, `nFormat` DXGI_FORMAT, `nSampleCount`) and `out` handles + `unTextureFlags` (`VRSwapTextureFlag_Shared_NTHandle = 1` means NT handles).
  - `DestroySwapTextureSet` / `DestroyAllSwapTextureSets`: logs and forwards.
  - `GetNextSwapTextureSetIndex`: pure forward to `real` (critical — `real` owns index cycling).
  - `SubmitLayer`: counts `layers_since_present`, accumulates `flHmdPosePredictionTimeInSecondsFromNow` (in ms for stats, raw s in first 4 logs); logs first 4 layers' `hTexture`, `hDepthTexture`, `bounds`, `pred_s`; forwards to `real`. (`SubmitLayer` is called once per layer per frame per official header.)
  - `Present`: calls `check_sync_texture` (opens `syncTexture` via `SharedTextureCache.open` — now with `OpenSharedResource1` fallback — and checks `IDXGIKeyedMutex` cast, **without acquiring mutex** to avoid double-acquire against `real.Present`); times `real.Present` CPU wall duration; records `layers_this_frame` (and counts frames with >2 layers); logs first 4 presents and every **300 presents** a `dm009 window` summary line.
  - `PostPresent`: counts frames with `nFramesToThrottle > 0`, max `nFramesToThrottle`, max `nAdditionalFramesToPredict`; logs first 4; forwards.
  - `GetFrameTiming`: records `in_flags` before `real.GetFrameTiming` and resulting stats; logs first 5 `size`, `in_flags`, `out_flags`, presents/mispresented/dropped; passes `real` flags unchanged (pure measurement, no behavior change).

## 4. Verified findings — do NOT re-test dead hypotheses

### 4a. Why `useStockDisplay` was removed (facts measured 2026-12-22/23)

- Delegating to `self.real.GetComponent(IVRDisplayComponent_003)` delegated to **Valve's `driver_lighthouse`** (directly via SteamVR `lighthouse`, or via OpenHouse `stock_hmd.cpp` loading `driver_lighthouse.dll.stock` for HMD display/projection/distortion/direct mode). It was **not** VIVE Console's display driver.
- HTC's `vive_lh` (`driver_vive_lh.dll`) has `"resourceOnly": true` in its `driver.vrdrivermanifest` and runs under HTC's `ViveVRServer.exe`. Earlier `InitLDC`/`distortUV` reverse engineering was **HTC's** driver (`LibLensDistortion.dll`), a different component from what `useStockDisplay` called.
- Valve's component reported for VP2: window **2880x1600** (=2x1440x1600, VP1/Index class), recommended RT **2016x2240** (=1.4x1440x1600), eye viewport **1440x1600**; left frustum `-1.3502/+1.1961`, UV center ~0.500, vertical span ~0.984 vs our custom `-1.6709/+0.8068`, span ~1.027. It is a VP1-class fallback, not VP2 optics scaled down. Removed completely by user decision on 2026-12-23. Monado also bypasses Valve's stock `ComputeDistortion` and geometry for VP2.

### 4b. Lens model math & conventions (verified against real `LibLensDistortion.dll` on Linux via champagne, 2026-12-23)

- Synthetic JSON oracle test (`htc::tests::matches_lib_lens_distortion_dll`) **passes natively on Windows MSVC** (DLL oracle test `#[cfg(not(windows))]` gate removed; runs with `LENS_DISTORT_LIBS` set). Asserts `< 2e-5` max diff on non-sentinel 21x21 samples (DLL coords with `abs > 3` treated as sentinels and skipped, `sentinel_count <= 8`) across all 4 models, `version` 1.8 and 1.10, `scale_ratio` `1.0, 1.07, 2.0, 2.5`, `g3` 0 and 0.01; `project` `< 1e-4`. Non-sentinel diffs observed are ~0 (0.0 on `strengthen_high_order` sr=2.0 median/all non-sentinel points checked).
- **`inhouse_lens_correction` JSON schema — two shapes accepted by `loadJsonStr` and `HtcLens` (measured on Windows native DLL + real HMD 2026-12-23):**
  1. **Real factory shape:** `inhouse_lens_correction` = `{ "left": <eye record L>, "right": <eye record R> }`. Each `<eye record>` has top-level `resolution` `{width, height}`, `model_type`, `version` (`"1.10"` on this unit), `scale_ratio` (`2.0`), `normalizedRadius`, `scale`, `enlarge_ratio`, `center`, `grow_for_undistort{,2,3,4}`, `intrinsics` (3x3, `intr[0][0]` ~1.2509 normalized focal), `distortion_coeff`. Within record `L` ONLY `[side="left"]` subkeys are populated (`scale.right=0`, `center.right={0,0}`, `intrinsics.right=null`); record `R` similarly only `"right"` subkeys. Earlier `HtcLens` only accepted flat root and failed on this unit with `fatal: missing resolution.width` -> silent driver fallback to DLL. **Fixed in `htc.rs` (uncommitted local edit 2026-12-23).**
  2. **Flat synthetic shape:** root itself has `resolution`, `model_type`, `version`, `center {left,right}`, `scale {left,right}`, `distortion_coeff {left:{red,green,blue}, right:...}`, etc. (`HtcLens` picks branch by `root.get("resolution")`). Monado's outer `inhouse_lens_correction["left"]`/`["right"]` split matches real factory files — keep per-side extraction for real shape while supporting flat synthetic root.
- **`scale_ratio` rule (measured via native DLL `ctypes` probes 2026-12-23):** for `version` minor >= 7, DLL truncates `scale_ratio` to an **integer divisor** (`scale_div = (u32)scale_ratio`, min 1): `1.0 -> 1`, `1.07 -> 1`, `1.99 -> 1`, `2.0 -> 2`, `2.5 -> 2` (2.0 and 2.5 give bit-identical DLL outputs), `3.0 -> 3`. That is why earlier Linux synthetic tests with `sr=1.07` saw no `scale_ratio` effect. Effective resolution `W,H = res.width/scale_div, res.height/scale_div`; `r` in `warp.pre/post` = `normalizedRadius / (scale_div * scale)`; `cx = center.x / ((W)*0.5)`, `cy = -center.y / ((H)*0.5)` (in pixel units of effective res `W,H`); `norm_cx = center.x / W + 0.5`, `norm_cy = center.y / H + 0.5`; `distortUV` pixel mapping uses `W-1, H-1`.
- **Monado math bugs corrected in `HtcLens` (verified against DLL):**
  - `radial_tangential_prism` uses `k1..k5` and evaluates tangential and prism on **original pre-warped `(x, y)` and `r2`** (`u = x*radial + p2*(2x^2+r2) + 2*p1*x*y + r2*s1`, `v = y*radial + p1*(2y^2+r2) + 2*p2*x*y + r2*s2`). Monado recomputed `r2` and sequentially mutated `x` into `y`, and its `apply_prism` added both `s` terms to `x`.
  - `strengthen_high_order` uses 12 radial terms in `r` (`k[0..12]` polynomial in `r`), 6 `p`, `s1..s4` prism `r2*s1 + r4*s2` for u and `r2*s3 + r4*s4` for v; WVR and `distortion_coeff_modify` are parsed but not used by `distortUV` (matches DLL).
  - `version == 1.8` focal special case: `t1 = f32(f32((14882.25293 for L / 14861.04102 for R) as f32 / scale as f32) / 1000.0)` in f64->f32 sequence: exact Rust code in `htc.rs` (uses `global_res.0 * 0.5`) — matched DLL `fx` to last digit. `minor == 5` halves fx/fy; `minor < 8` zeros `grow2..4`.
  - `getGrowForUndistort` (used by `project`): if raw `grow_for_undistort3 == 0` returns `[g1_side; 4]`; else returns `[g1, g2, g3, g4]` with first two swapped for right eye (`[g2_right, g1_right, ...]`).
  - DLL `distortUV(u, v)` outer math: pixel input `px = u*(W-1)`, `py = (1-v)*(H-1)` (with `W,H` = effective resolution above); model polynomial `pre`->poly->`post`; output `x' = (norm_cx*(er-1) + out_x/(W-1))/er`, `y' = 1 - ((norm_cy*(er-1) + out_y/(H-1))/er)`; then `grow_remap` (ported register-exact from DLL `0x180011250`) if `grow3 != 0`. `HmdDisplay` calls `HtcLens.distort(fU, 1 - fV)`. Channel order in DLL color index is `0=blue, 1=green, 2=red`; `HtcLens::distort` maps `red` from `"red"` into slot index 2 — verified in oracle test.
- **Real factory calibration result on this HMD (2026-12-23, `lens-probe` on Windows):** `calibration matches stock Config.json: true`; model `strengthen_high_order`, version `1.10`, `scale_ratio=2.0`, res 2448x2448 (effective 1224x1224), `scale` L 0.46111 / R 0.45523. After `HtcLens` fix: `project` diff vs DLL = **0** on both eyes; 21x21 max diff = **0.000380** left / **0.00150** right overall, **non-sentinel max 0.000380 (L) / 0.000580 (R)**, **interior [0.05,0.95] max 0.000380 (L) / 0.000252 (R)**. DLL has 38/441 left and 10/441 right outer sentinel/outlier samples (left constant sentinel `(-4.9794, 6.6904)`; right outer corner blowup up to ~`(17.44, 16.91)`). Live Run A confirmed `using built-in pure-Rust HTC lens model` loads and `vrcompositor.txt` reports `Warp mesh ... covers 100.00% of its viewport` both eyes.

### 4c. `GetProjectionRaw` convention — settled, do not flip

OpenVR `Driver_API_Documentation.md` (lines 1132–1156) explicitly specifies for 90° FOV: `*pfLeft = -1, *pfRight = 1, *pfTop = -1, *pfBottom = 1`. `pfTop` is tangent to bottom (−Y) plane, `pfBottom` to top (+Y) plane ("bottom and top are backwards"). Our `project` raw `top` is positive up-tan, `bottom` negative down-tan; driver swaps to `pfTop = bottom` (negative), `pfBottom = top` (positive). That matches spec. Removing swap and/or V-flip was headset-tested 3 times already (upside-down alone; inversion-coupling-off gave skew unchanged + backfaces only). **Do not retry inversion A/Bs.**

### 4d. Motion skew / "rolling-shutter" symptom — known vs unknown

- Symptom (user reports, repeated A/Bs): yaw -> diagonal shear ("top scanlines move more than bottom"); pitch -> vertical compression; at rest correct; symmetric across eyes (stereo stays aligned); present in modes 0, 1, 4, 5; HTC baseline on same HMD has no skew. `motionSmoothing: false` in live `steamvr.vrsettings`.
- Ruled out by earlier A/Bs: DSC (present in non-DSC modes), photonLatencyMs amount 0→20 ms (only lead/float changed), lens DLL build/version and `set_resolution`, removing inversion coupling, Valve stock display delegation (PR #4 reported "Skew still is there" even with wrapper around stock display — note PR #4 mixed custom viewports/V-flip so not a pure unmodified test, and it's removed now anyway).
- **Unresolved and explicitly NOT root-caused:** why SteamVR async reprojection causes frame-timing issues (user corrected on 2026-12-23). `steamvr.disableAsync` + `disableAsyncCompositor` is a documented workaround that correlated with fewer repeated presents (frame-timing probe notes: 3,720–3,721 frames presented once with 3–6 dropped frames and zero late render starts in shipped defaults; motion smoothing earlier failed with estimator shutdown, 614 repeated presents and 85 drops in 30 s). Do not cite `disableAsync` as proven cure for yaw shear.
- `GetPose` passthrough only proves our wrapper doesn't change pose vs underlying `lighthouse`; it does **not** prove `lighthouse` + SteamVR pose prediction equals HTC's `vive_lh`/OpenHouse pose prediction. HTC's `ViveVRServer/config/default.vrsettings` contains `"externalPredictPose": { "enable": true, "disableHMDVel": true, "diablePredictHMDPose": false, ... }` (key `diablePredictHMDPose` is misspelled verbatim in HTC's file) and `htcvr` `"QuatPredict": true, "TransPredict": true`.

### 4e. Frame synthesis is RULED OUT for us (do not revive it)

Frame synthesis / motion smoothing (creating intermediate frames between app frames — SteamVR motion smoothing, optical-flow ASW/MotionCompensationHandler, depth/motion-vector interpolation) **is not a viable fix for us**, established by prior findings and user testing:

1. **SteamVR motion smoothing failed on hardware and visually tears**: on headset it produced visible shift/tear instead of clean intermediate frames; hardware logs recorded SteamVR shutting down its motion estimator for poor performance (614 repeated presents and 85 drops in 30 s — `motion-compensation-handoff.md` §13). User confirmed frame synthesis via SteamVR causes image shift through a visible tear.
2. **No live interception point on compositor-owned presentation**: `lighthouse` HMD returned null for `IVRDriverDirectModeComponent_005`–`_009` in the §13 probe (we are re-checking `null=` live now because old notes conflict), so `DirectModeAdapter` could not intercept live frames; a compositor plugin provider probe was not invoked by SteamVR.
3. **Application motion vectors are not available at DirectMode 009**: `SubmitLayerPerEye_t` has color, optional depth, `bounds`, `mProjection`, `mHmdPose`, `flHmdPosePredictionTimeInSecondsFromNow` — **no app motion-vector texture** (§11). `Submit_TextureWithMotion` / `XR_EXT_frame_synthesis` app-vector paths require unaware OpenVR apps or compositor cooperation; an API layer cannot add relaxed-frame-interval synthesis to unaware apps (§6), and HTC's `ViveOpenXR.dll` does not advertise `XR_EXT_frame_synthesis`.

Therefore: **do NOT enable, wire, or re-propose the old `frame-synthesis` compute shaders (`D3d11MotionVectorSynthesizer`, `D3d11DepthPoseVectorGenerator` — removed from tree in cleanup commit, see `16b0d56` in git history) for frame generation/motion smoothing, and do not enable SteamVR motion smoothing.** In `DirectMode009Prototype` the only things imported from the `directmode-util` crate are `SharedTextureCache` and `create_d3d11_device` (shared-texture open utilities) — zero synthesis shaders run. Even the native unit test `cargo test -p directmode-util cache_opens_legacy_and_nt_textures` in Step 1 only tests `OpenSharedResource`/`OpenSharedResource1` handle opening.

**Important distinction — two-pose rolling scanout warp is NOT frame synthesis:** it warps ONE real, app-rendered frame, sampling different rows with poses corresponding to when those rows actually scan out. It creates zero intermediate frames and has no frame-interpolation tearing mechanism. That is why two-pose scanout warp remains on the table even though frame synthesis is ruled out.

### 4f. Vive binary motion/ATW/vsync findings (verified by disassembly, details in `motion-compensation-handoff.md` §14)

- `ViveVRCompositor.exe` (not `driver_vive_lh.dll`) contains HTC's ATW/ASW and motion estimation (`D3D11/D3D12MotionCompensationHandler`, NVIDIA NvOF, AMD LiquidVR `amdlvr64.dll`/`ALVRInit`). None of it runs when SteamVR's `vrcompositor` presents.
- HTC settings namespaces (inside HTC compositor only): `DisableATW` and `ForceClientFrameRate` read from section **`extParam`** in `DisplaySettingHandler` (`UpdateExtParam: DisableATW: %d, ForceFrameRate: %d`); `EnableASW` read from **`htcvr`** (HTC default `EnableASW: false`, `EnableDepthATW: false`) alongside `EnableContentDepth` and gated on OS build, dedicated VRAM, DXVA/DXEncoder init. `htcvr.ghostCorrection` (default true) is **OLED pixel-persistence correction** (`DisplaySetting`), not geometric shear.
- HTC `NV_DirectMode` path has a **virtual vsync thread** (`0x140071c80` region): `WaitForSingleObject` on handle `[this+0x130]` timeout 2000 ms then blocking wait on second handle, `QueryPerformanceCounter`, posts event `0x20018`. Log strings in `ViveVRCompositor.exe` worth grepping in HTC logs: `VSync to Photons: `, `Photons to VBlank: `, `ATW enabled: `, `ASW enabled: `, `Set DSC parameter:` (DSC ground truth `version = 17, sliceCount = 8, outputBpp = 128`).
- False leads (do not cite): `MaxRollingCount` = log file rotation; `ghostCorrection` = pixel persistence.

### 4g. Monado rolling scanout model and compositor feasibility

- `monado/src/xrt/auxiliary/vive/vive_common.c` (`vive_variant_scanout_info`): for `VIVE_VARIANT_PRO2`, `ROLLING`, `TOP_TO_BOTTOM`, `scanout_time_ns = frame_period_ns * 2448.0 / 2574.0`. **2574 is mode 5's V Total from our EDID** (`DSC-FIX.md`: mode 4 V Total 3432, mode 5 V Total 2574, pixel clock 1,543,470 kHz, 8.0 bpp DSC). At 120 Hz scanout time ≈ 7.93 ms (~95% of 8.33 ms frame); at ~100°/s yaw that predicts ~0.79° (~19 px on 2448 px) top-to-bottom offset — matches reported shear scale. Monado hardcodes 2448/2574 (mode-5-specific); a general implementation should use per-mode `active_height / V_total(mode)` from that mode's EDID timings.
- Monado's compositor (`src/xrt/compositor/main/comp_renderer.c` `calc_scanout_compensation_ns` + `calc_pose_data`) queries `get_compositor_info`, and for `ROLLING`+`TOP_TO_BOTTOM` fetches poses at `predicted_display_time` (scanout begin) and `predicted_display_time + scanout_time` (scanout end), passing `world_pose_scanout_begin` and `world_pose_scanout_end` to GPU warp (`comp_render_cs.c`, `comp_render_gfx.c`). Monado `steamvr_lh/device.cpp:885` flags a timing caveat: Monado wants first-pixel-out time, not vsync, and uses `vsync_to_photon_ns` as proxy. Monado is BSL-1.0 (permissive, keep license notice on copied algorithm code).
- **Rolling compensation cannot be done inside `IVRDisplayComponent`** because `ComputeDistortion` is pure UV->UV with no pose/time parameter and `vrcompositor` builds a static warp mesh (49) from it. It needs control of final warp/presentation.
- **Monado itself as Windows step-in `vrcompositor`: not viable as-is** (verified): SteamVR `vrcompositor.exe` is closed IPC and cannot host Monado as compositor; Monado's `steamvr_drv` exposes Monado HMDs *to* SteamVR's `vrcompositor` (SteamVR still owns warp/present); Monado's `XRT_BUILD_DRIVER_VIVE` and `XRT_BUILD_DRIVER_STEAMVR_LIGHTHOUSE` both `DEPENDS XRT_HAVE_LINUX` (`monado/CMakeLists.txt:387, 382`); `doc/winbuild.md` calls Monado Windows port WIP with "rough edges and lack of drivers". To use Monado's compositor one would run apps against Monado's OpenXR runtime after porting VP2 drivers to Windows — rejected as heavy detour for SteamVR OpenVR games (user has not decided between custom presentation vs other routes; see §6 Stage-2 options).

## 5. DirectMode 009 API contract facts for Stage 2 (`openvr_driver.h`, `Driver_API_Documentation.md`, `proxy.cpp`)

- Interface string: `"IVRDriverDirectModeComponent_009"`. 8 virtual methods in order: `CreateSwapTextureSet`, `DestroySwapTextureSet`, `DestroyAllSwapTextureSets`, `GetNextSwapTextureSetIndex`, `SubmitLayer`, `Present`, `PostPresent`, `GetFrameTiming` — all return `void`. Binding structs in `crates/openvr/src/lib.rs` have compile-time size asserts (`SwapTextureSetDesc` = 16 B, `SwapTextureSet` = 32 B, `SubmitLayerPerEye` = 152 B, `Throttling` = 8 B, `FrameTiming` = 20 B). `proxy.cpp` (which successfully wrapped HTC's stock 007/008 driver as 009 — **proxy operated on hardware**, just didn't fix jitter) static-asserts `SubmitLayerPerEye009` `posePredictionTimeInSecondsFromNow` at offset **144**.
- `SwapTextureSetDesc_t` = `{nWidth, nHeight, nFormat, nSampleCount}` (`nWidth` per eye per sample — official doc sample creates 2D textures `unWidth x unHeight`, 3 per set, shared). `SwapTextureSet_t` = `{rSharedTextureHandles: [u64;3], unTextureFlags}`; `VRSwapTextureFlag_Shared_NTHandle = 1`. Driver allocates these in `CreateSwapTextureSet` (default shared sample uses `D3D11_RESOURCE_MISC_SHARED` + `SHADER_RESOURCE | RENDER_TARGET` bind flags; docs `Present` sample queries `IDXGIKeyedMutex`). Official doc sample `CreateSwapTextureSet` uses legacy `GetSharedHandle`; repo `SharedTextureCache` supports both legacy and NT (`ID3D11Device1::OpenSharedResource1`) and `swap.rs` tests require `D3D11_RESOURCE_MISC_SHARED_NTHANDLE` + `D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX` for NT shared handles (learned in §13 native Windows testing). If creating our own swap sets in Stage 2, set `unTextureFlags` consistently with how handles were created (NT handle creation -> set flag 1; legacy `GetSharedHandle` -> flag 0), and prefer `D3D11_RESOURCE_MISC_SHARED | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX` unless following exact doc sample — test under SteamVR.
- `SubmitLayerPerEye_t` = `{hTexture, hDepthTexture, bounds (uMin,vMin,uMax,vMax), mProjection (HmdMatrix44_t 64B), mHmdPose (HmdMatrix34_t 48B), flHmdPosePredictionTimeInSecondsFromNow (f32 at offset 144)}`. Depth is optional (`hDepthTexture` may be 0). Called once per layer per frame; `Present` once after all layers. `GetNextSwapTextureSetIndex` is called after `Present` to return next 2 indices.
- **Pre-existing binding shape quirk to be careful with when reading `mHmdPose`:** official C `HmdMatrix34_t` is `float m[3][4]` (3 rows of 4 floats, 48 B; translation at C `m[0][3], m[1][3], m[2][3]` = flat f32 indices **3, 7, 11**). Our `crates/openvr/src/lib.rs` defines `HmdMatrix34_t { pub m: [[f32;3]; 4] }` — total 48 B so outer struct size is right, but indexing is shaped 4×3 instead of 3×4! So `l.mHmdPose.m[0]` in our log is the first **3** floats, not a full C row. When reading translation in Rust, read flat slice via `let a: &[f32; 12] = unsafe { &*( &layer.mHmdPose as *const _ as *const [f32; 12] ) };` and use `a[3], a[7], a[11]` (and rotation elements `a[0..3], a[4..6], a[8..10]`). Fix binding only after checking all callers, or use helper.
- `Present(syncTexture)`: doc sample opens `syncTexture` with `OpenSharedResource` and acquires `IDXGIKeyedMutex` key 0 (`AcquireSync(0, 10)`) / `ReleaseSync(0)` — that is the **compositor sync handshake** ("called after Present returns and after the compositor is aware the driver has acquired the sync texture" for `PostPresent`). **`syncTexture` is not automatically the display image itself** — in `IVRDisplayComponent` mode SteamVR presents to panel itself; in driver DirectMode mode driver must render/present to the HMD display through its own D3D swapchain/DirectComposition/NVAPI path or (if delegating) by calling an underlying component's `Present`. **Never acquire `syncTexture` mutex and also delegate to `real.Present` that acquires it too without understanding reentrancy** — Stage-1 prototype deliberately only opens `syncTexture` without acquiring it.
- `PostPresent`: `Throttling_t` fields from settings `framesToThrottle` and `additionalFramesToPredict` under app key. Header comment: `Set Prop_Hmd_SupportsAppThrottling_Bool to enable throttling / prediction UI in per-app video settings.`
- `GetFrameTiming`: default implementation in official header sets `pFrameTiming->m_nReprojectionFlags = 0` (because `VRCompositor_ReprojectionMotion_XXX` flags `0x100`/`0x200`/`0x400` overlap `ThrottleMask` and will be interpreted as throttling if left set when driver doesn't implement motion smoothing!). `DriverDirectMode_FrameTiming` fields: `m_nSize`, `m_nNumFramePresents`, `m_nNumMisPresented`, `m_nNumDroppedFrames`, `m_nReprojectionFlags`. Stage-1 prototype passes `real`'s values unchanged; if Stage 2 stops delegating `GetFrameTiming` to `real`, **must zero/clear those Motion flags or set `m_nReprojectionFlags` appropriately** so SteamVR doesn't interpret motion-smoothing UI flags as throttling.
- Vsync events: `IVRServerDriverHost` in our bindings has `VsyncEvent(&self, vsyncTimeOffsetSeconds: f64)` (`crates/openvr/src/lib.rs` ~line 2562) and prop `Prop_DriverDirectModeSendsVsyncEvents_Bool` (**2043**) and `Prop_SecondsFromPhotonsToVblank_Float` (**2042**) exist in `openvr` crate. Relationship between 2043 and `VsyncEvent` must be verified empirically (log 2043 startup values first).
- Process context note: OpenVR server drivers are loaded in `vrserver`; `vrcompositor` calls into driver methods via IPC/shared-memory messages (evidence: `VRMsg_ComputeDistortionBatched ... from vrcompositor` in `vrserver.txt`). Our `HmdDriver` lives wherever `GetComponent` is called — check whether `dm009` lines appear in `vrserver.txt` (or if a second `driver_viveVR.dll` copy runs in another process — `info!` writes via our `log.rs` tracing to `vrserver` driver log / `OutputDebugString`? Check `bin/driver-vivevr/src/log.rs` during handoff if logs don't appear in `vrserver.txt` — prototype's `info!` uses same tracing macro as `hmd.rs` logs which do appear in `vrserver.txt`).

## 6. Exact Windows execution steps (PowerShell)

Run from repo root on Windows with headset connected and powered on. Use **elevated PowerShell (Run as Administrator)** for install/service steps; non-elevated is fine for `lens-probe`.

### Step 0 — Pre-flight and preserve baseline state

Record original state before changing anything so we can restore cleanly:

```powershell
$SteamVR = "${env:ProgramFiles(x86)}\Steam\steamapps\common\SteamVR"
& "$SteamVR\bin\win64\vrpathreg.exe" show | Out-File -Encoding utf8 vp2-vrpathreg-before.txt
Get-Content "$env:ProgramFiles(x86)\Steam\config\steamvr.vrsettings" -Raw | Out-File -Encoding utf8 vp2-steamvr-settings-before.txt
Get-Service "VIVE Runtime Service" | Format-List * | Out-File -Encoding utf8 vp2-service-before.txt
git log --oneline -6 | Out-File -Encoding utf8 vp2-git-log.txt
```

Save `OriginalViveVR` path from `vp2-vrpathreg-before.txt` (the `viveVR : <path>` line belonging to HTC before our install — or if ours is currently installed, find HTC's path `...\ViveVRRuntime\ViveVR_openvr_driver\ViveVR` via `Get-ChildItem` / known install).

### Step 1 — Build and install on Windows

Stop SteamVR first if running (installer also stops it):

```powershell
Get-Process vrserver,vrcompositor,vrstartup -ErrorAction SilentlyContinue | Stop-Process -Force
powershell -ExecutionPolicy Bypass -File .\dist\build-windows.ps1
cargo build --release -p lens-probe
powershell -ExecutionPolicy Bypass -File .\dist\install.ps1
```

Check `Get-ChildItem "C:\Program Files\VivePro2-Driver\bin\win64"` (or custom `-Target` passed to `install.ps1`) contains `driver_viveVR.dll` and `lens-distort\LibLensDistortion.dll`. Also check installed `resources\settings\default.vrsettings` contains `"lensBackend": "htc"` and `"directModeBackend": "steamvr"`. Verify `vrpathreg show` lists our target for `viveVR` and VIVE Runtime Service is disabled (`dist\vive-runtime.ps1` no-arg disables it if needed).

Also run the native Windows shared-texture unit test (was ignored under Wine):

```powershell
cargo test -p directmode-util cache_opens_legacy_and_nt_textures -- --ignored --test-threads=1 | Out-File -Encoding utf8 vp2-shared-texture-test.txt
```

Record result (`ok` or failure details) into hand-off log notes.

### Step 2 — Offline `lens-probe` on real factory calibration (safe, non-display)

`LensLibrary` searches `LENS_DISTORT_LIBS` env var or `<exe_dir>\lens-distort`. `target\release\lens-probe.exe` has no sibling `lens-distort`, so set env explicitly to installed lens DLL folder:

```powershell
$TargetDir = 'C:\Program Files\VivePro2-Driver'
$env:LENS_DISTORT_LIBS = "$TargetDir\bin\win64\lens-distort"
& .\target\release\lens-probe.exe 2>&1 | Tee-Object -FilePath vp2-lens-probe-out.txt
```

Interpret:
- `calibration matches stock Config.json: true/false` and grid lines print; bottom lines show builtin projection diff and 21x21 max diff.
- If `built-in Rust lens model failed to load: ...` -> note exact error (unsupported `model_type` vs missing field). If missing/unsupported `model_type`, use `lensBackend="dll"` for the 009 test and report exact model string so `HtcLens` can be extended.
- If max diff small (`< ~1e-4`) -> `HtcLens` verified on real factory calibration.
- If max diff large -> apply §4b sentinel check (corner sentinel vs interior diff) before deciding; do not just trust or discard blindly.

### Step 3 — A/B runs (ONE variable changed per run; fresh log copies per run)

For each run:
1. Stop SteamVR fully (`Get-Process vrserver,vrcompositor,vrstartup -ErrorAction SilentlyContinue | Stop-Process -Force`) before editing `C:\Program Files (x86)\Steam\config\steamvr.vrsettings`.
2. Edit `"vivepro2"` keys with a small PowerShell JSON-safe or careful text edit (PowerShell 5.1 `ConvertFrom-Json` / `ConvertTo-Json` reformat whole file — safer to use targeted string replacement on existing lines or Python on Windows if installed; back up `steamvr.vrsettings` once before edits). Keep other settings unchanged.
3. Start SteamVR, wait for HMD ready, wear headset ~1–2 minutes in a consistent scene (e.g. SteamVR Home or a fixed test app with straight edges/grid). Perform standard motion sequence: slow yaw L/R, fast yaw L/R, pitch up/down, then hold still 10 s.
4. Stop SteamVR cleanly (or copy logs *before* next start, since next start rotates them). Copy `vrserver.txt`, `vrserver.previous.txt`, `vrcompositor.txt` into a per-run folder `C:\Temp\vp2-captures\<run-name>\` and write `notes.txt` with date/time, resolution mode, `lensBackend`, `directModeBackend`, `disableAsync` settings, lensBackend DLL used in log, subjective skew result, and observations:
   - Does yaw-left shear direction flip on yaw-right? Does pitch-up flip on pitch-down?
   - Does shear grow with head angular speed (slow vs fast turns)?
   - At rest between turns is image rock-stable?
   - Any black frame / pink noise / flash / change in latency or smoothness?

Minimum run set (keep `vivepro2.resolution = 5` fixed for this set):
- **Run A (`steamvr` / `htc`)**: `directModeBackend = "steamvr"`, `lensBackend = "htc"`. Baseline. Check `vrserver.txt` has `using built-in pure-Rust HTC lens model`.
- **Run B (`steamvr` / `dll`)**: change only `lensBackend = "dll"`. Check `vrserver.txt` has `using LibLensDistortion.dll lens model`. Is skew identical to A?
- **Run C (`prototype` / `htc`)**: `directModeBackend = "prototype"`, `lensBackend = "htc"` (or chosen backend from A/B). Check `vrserver.txt` for `DirectMode component request: underlying null=...` and `dm009` lines.

Optional extra runs (only after A–C saved):
- Run D: non-DSC **mode 1** — set `resolution = 1` **while SteamVR is stopped and headset/link box in normal non-DSC state** (respect §2 latch caution — if coming off DSC 4/5 session and worried about latch, use mode 1 test before DSC test next time or be prepared for link-box power cycle; never treat post-DSC black low-mode screen as a software regression without noting the known latch). Repeat best lensBackend + `prototype` if A/B indicated 009 active.
- Run E: if live `steamvr.vrsettings` did NOT already have `disableAsync` / `disableAsyncCompositor` true, one run with `"steamvr": { "disableAsync": true, "disableAsyncCompositor": true, "motionSmoothing": false }` to isolate async path (label as correlation workaround, root cause unknown). Record existing `steamvr` section values into `notes.txt` before changing!

Also extract and save matching log lines per run (not just counts):

```powershell
Select-String -Path 'C:\Program Files (x86)\Steam\logs\vrserver.txt' -Pattern 'timing-props|DirectMode component request|dm009|replacing hmd display|lens model|Lens distortion' | Out-File -Encoding utf8 vrserver-key-lines.txt
Select-String -Path 'C:\Program Files (x86)\Steam\logs\vrcompositor.txt' -Pattern 'direct mode|DirectMode|Warp mesh|distortion surfaces|reproj|Reproj|vsync|Vsync|DSC' | Out-File -Encoding utf8 vrcompositor-key-lines.txt
```

### Step 4 — HTC baseline timing comparison (with headset on)

Switch to HTC baseline via scriptable commands (elevated PowerShell) and VIVE Runtime Service enabled:

```powershell
.\dist\vive-runtime.ps1 -Enable
.\dist\install.ps1 -Restore -OriginalDriver '<HTC viveVR path recorded in Step 0>'
```

Start SteamVR with VIVE Console (or as user's normal HTC working baseline flow — ask user if unsure whether their skew-free HTC baseline uses VIVE Console or runtime service alone; do not assume). Capture from HTC session: matching `VSync to Photons`, `Photons to VBlank`, `ATW enabled`, `ASW enabled`, `Set DSC parameter` lines from newest `C:\ProgramData\HTC\ViveSoftware\ViveVRRuntime\logs\vrcompositor_*.txt` into `C:\Temp\vp2-captures\htc-baseline\`, plus SteamVR `vrserver.txt`/`vrcompositor.txt` for that session. Then switch back to our driver (`.\dist\install.ps1 -Target $TargetDir` — or re-run `install.ps1` default which removes other `viveVR` registrations and registers default `C:\Program Files\VivePro2-Driver`, plus `.\dist\vive-runtime.ps1` to disable HTC service).

## 7. Decision matrix — what to do next after capturing results

### Outcome 1: `lens-probe` / `lensBackend` results

- `HtcLens` interior mismatch vs DLL (`>1e-3` in interior UVs): report exact `version`, `model_type`, `resolution`, `scale`, `scale_ratio`, `enlarge_ratio` summary and sample UV->DLL vs Rust pairs (do not post full serial/unique calibration publicly). `HtcLens` model parser/math bug for this unit's config variant — debug offline against `lens-probe` or synthetic replay. Until fixed run tests with `lensBackend="dll"`.
- `HtcLens` matches DLL on interior (or all UVs) and `htc` vs `dll` skew is identical in Run A vs Run B: static lens model and DLL call path are ruled out for the skew. Keep `lensBackend="htc"` (simpler, DLL-free). Proceed to presentation/timing (Outcome 3).

### Outcome 2: `directModeBackend="prototype"` — `underlying null=false` AND `dm009` lines appear in `vrserver.txt`

Our 009 vtable IS on the live presentation path. Analyze captured `dm009` numbers first (record all measured values into handoff notes):
- Average layer count and `>2 layers` frequency (overlays present or scene only?).
- `pose_pred_ms` avg/range vs mode frame interval (8.33 ms @ 120 Hz) and `timing-props` 2001/2042/2043 — is 009 `flHmdPosePredictionTimeInSecondsFromNow` near vsync-to-photons or larger?
- `real.Present` CPU time avg/max and `GetFrameTiming` `in_flags`/`out_flags`/`dropped` during skew vs rest.

**Stage-2a next implementation (minimal, reversible, behind the same `"prototype"` switch):**
1. First log **projection + pose delta** (pure read-only, still delegates): in `SubmitLayer` compare `mProjection` against `HmdDisplay::GetProjectionRaw` values and compute translation/yaw-pitch-roll delta of `mHmdPose` between consecutive layers/frames — tells us whether `SubmitLayer` arrives with per-frame rendered pose and prediction time we can use for two-pose warp. (Use flat `[f32; 12]` pointer read for `mHmdPose` translation at indices 3, 7, 11 — see §5 binding quirk.)
2. Next, **test own two-pose scanout warp into the existing swap set texture (warps ONE real frame; NO frame synthesis) before `real.Present`** (smallest way to test custom warp without owning a DXGI swapchain): since `real` created and presents the swap set textures (`SubmitLayer.hTexture` identifies which texture was queued — track queued handle(s) per frame and next indices from `real.GetNextSwapTextureSetIndex` or cached presented handles), before calling `real.Present(syncTexture)` render our warped image into that swap set texture. **Caution / prerequisites before writing this:**
   - Must synchronize D3D11 contexts: `vrcompositor` renders into those shared textures on its context; our `DirectMode009Prototype` created its own D3D11 device on default adapter. Use same GPU adapter as compositor/HMD (check adapter LUID via DXGI — default adapter matched on single-GPU machine, multi-GPU risk). Open submitted `hTexture` with `SharedTextureCache.open_srv` (or `open` if sampling/writing RTV). Check texture flags / `IDXGIKeyedMutex` on swap set texture — only lock our own offscreen target then blit/copy with `CopySubresourceRegion` if safe, or follow `Present` doc keyed-mutex protocol carefully; **measure first with a simple identity/copy blit on non-DSC mode 1** to confirm zero flicker/black frames before adding distortion/two-pose math. Never write into the texture `real` expects unchanged unless verified — if `real.Present` copies texture internally before returning (during `real.Present`), writing before `real.Present` works, but if `real` reads asynchronously after `Present` returns you must use sync fences/queries or avoid touching it. Validate empirically on mode 1 first.
   - Alternative clean but larger Stage-2b: stop delegating `CreateSwapTextureSet`/`GetNextSwapTextureSetIndex`/`Present` to `real` and own swap sets + our own presentation surface (DXGI swapchain / DirectComposition / NVAPI DirectMode on HMD output) with our own D3D11 lens+timewarp shader (`lens_distortion::HtcLens` is pure Rust and can precompute a 49×49 or 96×96 warp mesh on CPU per frame or sample UV in shader) — full control for two-pose rolling compensation and own Present cadence, but now we own modeset/DSC/present-to-panel correctness. Test only on mode 1 non-DSC first (`resolution=1` set with SteamVR stopped), then mode 5 once stable.

### Outcome 3: `underlying null=true` on Windows (`lighthouse` does not expose 009 on this setup)

Then SteamVR never sees a non-null 009 component — `vrcompositor` owns presentation via our `IVRDisplayComponent` (`ComputeDistortion` mesh warp + compositor DirectMode). That explains both Stage-1 returning null and why per-row pose warping is impossible inside `ComputeDistortion`.

Two routes from here (present recommendation + tradeoff to user before large build if choice changes product direction):
- **Route A (stay in SteamVR, own 009 presentation ourselves):** implement self-contained `IVRDriverDirectModeComponent_009` without `real` — our own D3D11 shared swap texture sets (3 per set; legacy `GetSharedHandle` or NT handles matching `unTextureFlags`), our own `GetNextSwapTextureSetIndex`, our own `Present` rendering two-pose lens/timewarp to HMD display and honoring `syncTexture` keyed-mutex protocol, plus `Prop_DriverDirectModeSendsVsyncEvents_Bool` (2043) / `IVRServerDriverHost::VsyncEvent` and 2042 (`SecondsFromPhotonsToVblank`) set consistently with measured timing. Verify what `IVRDriverDirectModeComponent` docs expect for window/output acquisition (`Present` doc only covers `syncTexture` handshake — investigate how Valve's `driver_lighthouse` or open-source DirectMode drivers create output swapchain/DirectComposition; `driver_lighthouse.dll` is present on Windows SteamVR machine — can inspect its imports/strings there!). Test **strictly on mode 1 non-DSC** first and confirm SteamVR restart recovers cleanly before trying DSC 4/5. Also ensure `GetFrameTiming` clears `0x700` motion flags per official header default so SteamVR doesn't misread throttling.
- **Route B (if timing logs suggest `vrcompositor` can be made to line up without owning presentation):** tune/test the timing properties we just logged (`2042` `SecondsFromPhotonsToVblank`, `2043` vsync events, `2001` vsync-to-photons) against HTC's measured `VSync to Photons` and `Photons to VBlank` values — small property-only A/Bs before any custom presenter. Keep in mind prop changes cannot give per-row pose warp in `vrcompositor`; they can only fix whole-frame scanout/vsync phase timing. If yaw shear persists while whole-frame timing is already aligned and HTC baseline differs, that itself is strong evidence for needing per-row pose warp (Route A) rather than more property tweaks.

### Outcome 4: Unexpected positive — skew improves or disappears in one A/B

- Do not declare fixed on one run. Repeat A/B toggles (at least 3 cycles A→B→A→B) on same mode/scene and verify:
  - static orientation, winding/normals, stereo alignment correct;
  - `vrserver.txt` confirms selected backend actually loaded (`lens model` / `dm009` log lines — beware silent DLL fallback);
  - `vrcompositor.txt` frame timing / dropped frame counts (from `native/diagnostics/frame-timing-probe` if useful — see `native/diagnostics/README.md`, targets `IVRCompositor_029` on SteamVR 2.19 — verify SteamVR version first).
- Record exact `driver_viveVR.dll` SHA256 (`Get-FileHash`), git commit hash, full effective `vivepro2` and `steamvr` settings, and dated result in `agents/motion-skew-resolution.md`.

## 8. Quick reference — where things live in repo

- Lens model: `crates/lens-distortion/src/htc.rs` (`HtcLens`), trait/loader in `crates/lens-distortion/src/lib.rs`.
- Display component & lifecycle, props, `timing-props`, `GetComponent` routing: `bin/driver-vivevr/src/driver/hmd.rs`.
- Old pass-through DirectMode adapter: `bin/driver-vivevr/src/driver/direct_mode.rs`.
- New 009 prototype: `bin/driver-vivevr/src/driver/direct_mode_009.rs`.
- Shared texture cache & D3D11 device helper (`directmode-util` crate, renamed from slimmed `frame-synthesis`): `crates/directmode-util/src/shared.rs` (`create_d3d11_device` at bottom — default adapter, `D3D_FEATURE_LEVEL_11_0`, flags 0); presentation accounting in `crates/directmode-util/src/presentation.rs`. All frame-synthesis compute shaders and CPU synthesis code were **removed from the tree** in the cleanup commit (recoverable from git commit `16b0d56` and earlier if ever needed). Native shared-handle unit test package name is now `directmode-util`.
- Settings: `dist/resources/settings/default.vrsettings`, `dist/resources/settings/settingsschema.vrsettings`.
- Build/install scripts: `dist/build-windows.ps1`, `dist/install.ps1`, `dist/vive-runtime.ps1`, `dist/switch-gui.ps1` (GUI, `-Target` mismatch noted in §1).
- Offline frame-timing probe (OpenVR client side, logs to CSV): `native/diagnostics/README.md` (`frame-timing-probe`).

---

## 9. Windows live session results (2026-12-23, 18:23–18:45 local, Europe/Moscow)

Executed on the Windows HMD machine (`MSVC` toolchain, GPU AMD Radeon RX 7800 XT). All raw captures are under `C:\Temp\vp2-captures\` (NOT in git; summary in `C:\Temp\vp2-captures\summary-2026-12-23.txt`). Nothing pushed or committed.

### Code changes (local, uncommitted at end of session)

- `crates/lens-distortion/src/htc.rs`:
  - `from_inhouse_json` now accepts real factory `{left: <rec>, right: <rec>}` records AND flat root (see §4b for corrected schema and `scale_ratio` integer divisor rule).
  - `scale_div = (scale_ratio as u32).max(1)` for `minor >= 7` else `1.0`; effective `W,H = global_res / scale_div` used for `resolution`, `r = nr/(scale_div*scale)`, `cx_px/cy_px = W/2 + center.x`, `intr[2]/intr[5]` (`center.x/(W*0.5)`), and `distort_uv` outer math (`self.resolution` now holds `eff_w, eff_h`).
  - Added `per_side_factory_records_parse_inactive_fields_zeroed` unit test; removed `#[cfg(not(windows))]` from `matches_lib_lens_distortion_dll` and updated its `scale_ratio` loop to `[1.0, 1.07, 2.0, 2.5]` with sentinel filter (`abs > 3`, `sentinel_count <= 8`).
  - Verification on Windows: `cargo test -p lens-distortion -- --include-ignored` -> **3 passed, 0 failed**; `cargo check -p driver-vivevr` clean (no warnings); MSVC `cargo build --release -p driver-vivevr -p lens-probe` passed. Installed `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll` (SHA256 `98A273DA85F776E0744E7F68AA13FF1627555C1C066C734C08DBA2AE3CDB079F`, built 18:23 before a cosmetic `scale_ratio`->`scale_div` local variable rename — logic identical; Run A verified it loads `HtcLens` live).
- `bin/lens-probe/src/main.rs`: 21x21 comparison now also prints `non-sentinel max`, `interior [0.05,0.95] max`, and DLL sentinel/outlier count (`abs > 3` threshold on red/green coords).
- Native shared-texture unit test on Windows: `cargo test -p directmode-util cache_opens_legacy_and_nt_textures -- --ignored --test-threads=1` -> **`ok. 1 passed`** (`C:\Temp\vp2-captures\preflight\shared-texture-test.txt`).
- `agents/windows-live-handoff.md` §4b and `agents/motion-skew-resolution.md` lens-model notes corrected in place to match measured DLL behavior.

### Pre-flight & state (`C:\Temp\vp2-captures\preflight\`)

- Recorded `vrpathreg` before changes: `viveVR` had THREE entries — ours (`C:\Program Files\VivePro2-Driver`), HTC `...\VIVEDriver\App\ViveVRRuntime\ViveVR_openvr_driver\ViveVR` (has `bin\win64\driver_viveVR.dll` — real HTC driver), and `...\VIVEDriver` (manifest only, no `bin\win64\driver_viveVR.dll`). HTC baseline later worked fine with ONLY `ViveVR_openvr_driver\ViveVR` registered by `install.ps1 -Restore -OriginalDriver '<that path>'`.
- Live `steamvr.vrsettings` before edits: `steamvr` had `disableAsyncCompositor: true`, `motionSmoothing: false`, `preferredRefreshRate: 120` (`disableAsync` NOT set in `steamvr`; a per-tool `openvr.tool.steamvr_environments` section had `disableAsync: true`). `vivepro2` had stale `useStockDisplay: true` (ignored by current code; removed during our run edits). `VIVE Runtime Service` initially Stopped/Disabled.
- Shell runs non-elevated (`ConsentPromptBehaviorAdmin=5`, UAC prompts require user click — `Start-Process powershell -Verb RunAs -Wait` blocks until user answers; can take 2+ minutes if user away). `steamvr.vrsettings` is user-writable without admin. `install.ps1` self-elevation returns immediately (use outer elevated `-Wait` wrapper with `install.ps1` called from an already-elevated child so no nested UAC).

### Runs A, B, C (mode 5 = 4896x2448 @ 120 Hz DSC fixed; logs in `C:\Temp\vp2-captures\<run>\` with `notes.txt`, `vrserver.txt`, `vrcompositor.txt`, key-lines files)

Each launched via `SteamVR\bin\win64\vrstartup.exe` with VIVE Console/HTC service off, became ready (`Warp mesh` + lens model in logs) in 8.0–10.5 s, captured 75 s after ready. Driver DLL SHA256 during runs: `98A273DA...` above.

- **Run A (`A-steamvr-htc`, `steamvr`/`htc`):**
  - `vrserver.txt`: `using built-in pure-Rust HTC lens model (vivepro2.lensBackend=htc)` (no fallback warning — `HtcLens` works live on factory JSON).
  - `timing-props before set_hmd_properties`: `2001=0.000400, 2002=90.000, 2042=0.011000, 2043=err(TrackedProp_UnknownProperty)`.
  - `timing-props after set_hmd_properties`: `2001=0.008333, 2002=120.000, 2042=0.011000, 2043=err(TrackedProp_UnknownProperty)`.
  - `DirectMode component request: underlying null=true (vivepro2.directModeBackend=steamvr)`.
  - `vrcompositor.txt`: `Headset is using direct mode`, `LiquidVR: Driver version 32.0.32031.5009`, `Creating liquidvr display`, `Using LiquidVR display mode 4896x2448 (1543471000/12859704)`, `Updated HMD Prop_DisplayFrequency_Float to 120.023827`, `HMD driver recommended: 2448x2448 120.0Hz HiddenArea(0.00%)`, `HMD is using legacy frame submission mechanism via Prop_Hmd_AllowsClientToControlTextureIndex = false`, `Warp mesh (left/right eye) covers 100.00% of its viewport`. So on our driver SteamVR presents via compositor LiquidVR (AMD DirectMode in `vrcompositor`), NOT driver 009.
- **Run B (`B-steamvr-dll`, `steamvr`/`dll`):** `using LibLensDistortion.dll lens model (vivepro2.lensBackend=dll)`. Presentation path same as A.
- **Run C (`C-proto-htc`, `prototype`/`htc`):** `DirectMode component request: underlying null=true (vivepro2.directModeBackend=prototype)`. Zero `dm009` component lines — prototype never attached because `self.real.GetComponent(IVRDriverDirectModeComponent_009)` is null. Same `timing-props` values as A.
- **Outcome 3 confirmed:** `lighthouse` HMD exposes NO 009 on this machine (`underlying null=true` for both `steamvr` and `prototype` backends). `timing-props` 2043 is `UnknownProperty` (unset) in both.
- **Who `lighthouse` is on this machine:** `vrserver.txt` logs `openhouse 1.0.5-243fe5c: liblh session started ... head-mounted displays: tracked by us, displayed through the stock driver when one is present` and `loading the stock driver for its display`. Source is `D:\openhouse` (`src/openvr/stock_hmd.cpp` line 504 delegates `GetComponent` to `inner_` = Valve stock HMD; Valve stock HMD has no 009 on this AMD LiquidVR path). Monado is also checked out locally at `D:\monado` (`vive_common.c` and `steamvr_lh/device.cpp` available offline).

### Subjective skew status (unmeasured by wearer in A–C)

Agent cannot wear the headset and cannot perceive visual skew. Runs A, B, C produced clean logs and frame stats, **but no wearer-confirmed subjective skew comparison was recorded** (headset motion/wearing not confirmed; `frame-timing-probe` `hmdPose` columns read `pose_valid=0` and all-zero pose/angular velocity). Do NOT mark `htc` vs `dll` skew ruled out until a wearer does an A/B pass. Also note interior `HtcLens` vs DLL diff is <=0.00038 UV and DLL sentinel corners are replaced by smooth polynomial in `HtcLens`; compositor builds a 49x49 static mesh so per-eye UV changes cannot fix rolling/per-row motion shear by themselves.

### `frame-timing-probe` on our driver (`C:\Temp\vp2-captures\ftp-htc-mode5\`)

`lensBackend=htc`, `directModeBackend=steamvr`, mode 5, 50 s capture (`capture.csv`):
- **6,115 rows, every frame `presents=1` (6,115/6,115)**, `mispresented` sum 0, `dropped` counter start 0 end 0 (**net 0 dropped**), `reprojection_flags=0` for all frames; consecutive `frame` index delta always 1.
- `system_time_s` frame-to-frame delta: median **8.332 ms**, p1 **8.22 ms**, p5 **8.292 ms**, p95 **8.372 ms**, p99 **8.446 ms** (max 41.708 ms single outlier).
- `total_render_gpu_ms` p50 **1.042**, p95 **7.492**, p99 **8.789**; `compositor_gpu_ms` p50 **0.838**; `present_call_cpu_ms` p50 **0.144**.
- Built with `native/diagnostics/frame-timing-probe/build.ps1` (MSVC cl); targets `IVRCompositor_029` slot 11, worked on SteamVR 2.19.7.

### Step 4 HTC baseline (`C:\Temp\vp2-captures\htc-baseline\`, 2026-12-23 18:37–18:38)

Switch done elevated via `dist\vive-runtime.ps1 -Enable` + `dist\install.ps1 -Restore -Target 'C:\Program Files\VivePro2-Driver' -OriginalDriver 'C:\Program Files (x86)\Steam\steamapps\common\VIVEDriver\App\ViveVRRuntime\ViveVR_openvr_driver\ViveVR'`; then VIVE Console launched via `ViveSettings.exe /launch_console` (`C:\Program Files (x86)\Steam\steamapps\common\VIVEDriver\App\ViveEyeSettings\ViveSettings.exe`), then `vrstartup.exe`. Machine afterwards restored to our driver via `install.ps1` + `vive-runtime.ps1` (verified `vrpathreg` only `C:\Program Files\VivePro2-Driver`, service Stopped/Disabled, SteamVR stopped).

Measured HTC session facts:
- SteamVR loaded HTC `viveVR` `Version: 1.0.5.4` (`Model number = ViveLH`), device 0 class 5; advertised interfaces include `IVRDisplayComponent_002` and **`IVRDriverDirectModeComponent_007`** (NOT 009). SteamVR `vrcompositor.txt` logged `Headset is using driver direct mode` and `Adding 0.000000ms latency to predicted poses for display redirect 'ViveLH'` — SteamVR hands frames to HTC's `ViveVRCompositor.exe` via display redirect (with recurring `WaitForAcquire timed out (FAILED); rendering the next frame before the driver took the sync texture` warnings and `Aborting WaitForPresent after 1.000000 seconds` once).
- HTC's own `ViveVRCompositor.exe` log (`htc-vrcompositor_20261223.txt`, UTF-16 file): first instance 18:37:12 failed `Failed to find capable AMD DirectMode display after several tries...` (`Request display mode: 0`); second instance 18:37:18 succeeded (`Successfully found capable AMD DirectMode display`, `Successfully enabled AMD DirectMode`). Its panel mode was **`Display Width: 2448, Height: 1224`**, `SwapBuffer Created: fallacious size = (2448, 1224), practical size = (2448, 1224), refresh rate: 120.000000` — HTC ran its **mode 0 (2448x1224 @ 120 Hz non-DSC)** (`ResolutionMode:0, DSC support:1, wireless:0, auto:0 rate:120.000000` in HTC `vrserver`), NOT 5K DSC mode 5.
- **Live SteamVR `IVRProperties` read on HTC HMD device 0** (`read_props.py` via `openvr_api.dll` `IVRProperties_001` `ReadPropertyBatch` slot 0; validated first on our driver returning exact `timing-props` values, `C:\Temp\vp2-captures\props-ours.txt` and `htc-baseline\props.txt`):
  - **HTC:** `2001=0.008333 (e0)`, `2002=120.000 (e0)`, **`2042=0.000000 (e0)`**, `2043` False (`e4` = UnknownProperty, unset).
  - **Ours (Run A–C):** `2001=0.008333`, `2002=120.0` (compositor later updates 2002 to 120.0238), **`2042=0.011000`** (inherited from `lighthouse`), `2043` unset.
  - Note `lighthouse` before our `set_hmd_properties` had `2001=0.0004, 2002=90.0, 2042=0.011` — self-consistent ~90 Hz timing (`0.0004+0.011 = 0.0114 s ≈ 1/90 s`); we override `2001` to `0.008333` and `2002` to `120` while leaving `2042=0.011` (`2001+2042 = 0.019333 s` at 120 Hz where frame period is `0.008333 s`). HTC instead uses `2001=0.008333, 2042=0.0`.
- HTC compositor/server timing lines found in logs: `Display timing params = 0.01, 0.00`, `Additional VsyncToPhoton time = 0.000000 seconds.`, `Flip mode: 1`, `Driver set vsync to photon : 0.008333`, `Use prediction library 0`, `Update predict fps mode 1, time 0.033333`, `Compositor add additional predict time 0.000000`, `ASW compatible 1`, and in 20261219 `vrcompositor` log `UpdateExtParam: DisableATW: 0, ForceFrameRate: 0`. HTC `htcvr.vrsettings` has `ForceClientFrameRate: 1`, `preferFrameRate: 120`, `DisplayResolutionAuto: false`, `BrightnessPercentage: 130`. Handoff's strings `VSync to Photons: ` / `Photons to VBlank: ` / `Set DSC parameter:` were **not** in HTC file logs at `InitialLogLevel=2`.
- HTC `frame-timing-probe` CSV (`htc-baseline\capture.csv`, 2,753 frames): not comparable to compositor-owned present cadence — SteamVR `GetFrameTimings` `dt` median 13.087 ms (p5 4.74, p95 21.46 ms) and `presents` = 1 in 2,131 frames, 2 in 591, 3 in 31; `dropped` end-start = 1. Expected because HTC's separate `ViveVRCompositor` presents to the panel.

### Next steps (awaiting wearer / user direction)

1. **Wearer A/B for skew (needed to close lensBackend question):** wearer runs mode 5 scene with straight edges, toggles `lensBackend` `htc` vs `dll` (`run-step.ps1` in `C:\Temp\vp2-captures` automates stop/edit/start/capture/restore; only pass different `-RunName`/`-LensBackend`). Expected near-identical from static mesh math (<=0.00038 interior UV diff); confirm with wearer.
2. **Route B small property-only A/B (`2042` photons-to-vblank):** candidate `set_hmd_properties` override of `Prop_SecondsFromPhotonsToVblank_Float` (2042) to `0.0` (HTC measured `0.0`, vs inherited `0.011`) — verify with `read_props.py` and `timing-props`, then wearer judges skew. Caveat: `vrcompositor` pose timing may read `2001`/`2042` or derive from LiquidVR vsync itself — must check empirically via wearer, props only affect whole-frame timing, never per-row warp. Optional also `lighthouse`'s untouched `2001=0.0004` vs our `0.008333` A/B (one variable at a time, back up values).
3. **Route A (own 009 presentation + two-pose rolling scanout warp):** larger product-direction change. Since `lighthouse` returns null for 009, our driver must return a non-null self-contained `IVRDriverDirectModeComponent_009` from `HmdDriver::GetComponent` (without `real`), allocate its own 3-per-set D3D11 shared textures (legacy `GetSharedHandle` with `unTextureFlags=0` is simplest and matches official doc sample; `SharedTextureCache` handles both), implement `GetNextSwapTextureSetIndex`/`Present`/`PostPresent`/`GetFrameTiming` (clear `0x700` motion flags in `GetFrameTiming`), render to HMD output via own DXGI swapchain/DirectComposition or LiquidVR (study `driver_lighthouse.dll` / HTC's 007 behavior / AMD LiquidVR `D3D11` path — AMD GPU here uses LiquidVR not NV DirectMode!), handle `syncTexture` keyed-mutex protocol, and set 2043/`VsyncEvent` consistently. Test first in **mode 1 non-DSC (`resolution=1`) set while SteamVR is stopped** — beware DSC 5 -> low mode bridge latch (§2: coming from DSC 5 session, low mode can stay black until link-box power cycle, which needs user's agreement). Two-pose rolling warp warps ONE real app frame at scanout-begin/end poses (NOT frame synthesis — §4e rules out frame synthesis only). Keep Monado BSL-1.0 license notice if porting `calc_scanout_compensation_ns`/two-pose algorithm code from `D:\monado`.

---

## 10. Route B timing-property A/B — results and blind2 completion (2026-12-23)

### Override implementation (uncommitted local changes; installed and active on machine)

- `bin/driver-vivevr/src/driver/hmd.rs`: added `VSYNC_TO_PHOTONS` (`vivepro2.vsyncToPhotons`) and `PHOTONS_TO_VBLANK` (`vivepro2.photonsToVblank`) `Setting<f32>`. In `set_hmd_properties`: `2001` = setting value if `>=0` else `(1/frame_rate + extra_photon_vsync)`; `2042` (`Prop_SecondsFromPhotonsToVblank_Float`) is pushed ONLY when `photonsToVblank >= 0` (else left inherited). Logs `timing-props overrides applied: ...`. Applies on `Activate` and reconnect re-arm.
- `dist/resources/settings/default.vrsettings`: added `"vsyncToPhotons": -1.0`, `"photonsToVblank": -1.0` (defaults preserve prior behavior).
- `WINDOWS.md` timing-diagnostics paragraph updated to document the two override settings and that 2042 is not written by default.
- Built via MSVC + `dist/build-windows.ps1` and installed via `dist/install.ps1 -Target 'C:\Program Files\VivePro2-Driver'`. Installed `driver_viveVR.dll` SHA256 = `39E40A69EB46E13BD114A3AF0BB24BFB84C478E7E95B396DECB80DC1E08F5365`. All A/B runs below used `lensBackend=htc` (`using built-in pure-Rust HTC lens model` confirmed in `vrserver.txt`), mode 5 (`4896x2448` @ 120 Hz DSC), `directModeBackend=steamvr`, and verified live mid-run properties via `C:\Temp\vp2-captures\read_props.py` (`openvr_api.dll` `IVRProperties_001` `ReadPropertyBatch` slot 0 — validated first against our known values; reusable across HTC/ours).
- Run harnesses in `C:\Temp\vp2-captures\`: `run-route-b.ps1` (named runs), `set-vp2.py` (targeted `vivepro2`-only JSON edit preserving other sections; verified on copy that only `vivepro2` changes), `run-blind-one.ps1`/`blind-key.json` (first blind series), `run-blind2-one.ps1`/`blind2-key.json` (second blind series — IN PROGRESS, do not read `blind2-key.json` before completing or deliberately unblinding).

### Disassembly findings explaining `2042` mechanism

`vrcompositor.exe` (SteamVR 2.19.7 at `SteamVR\bin\win64\vrcompositor.exe`), full disassembly snippets saved in `C:\Temp\vp2-captures\vrcomp-*.txt` and `vrcomp-2042-formula.txt`:
- Reads prop `2001` into `[this+0x3390c]` and `2042` (`0x7fa`) into `[this+0x33914]` at VA `0x1400643e9`/`0x140064427` (the ONLY direct `GetFloat` for `2042` in `vrcompositor`; struct base `this+0x33908` holds `[frame_period, 2001, extra_0x33910, 2042, field_0x33918]`). Helper `0x1400805c0` refreshes `2001` before consumers.
- One consumer block (`0x1401220cf..0x1401221c4`, log string `[Compositor] Predicting: %fms %fms`) computes `xmm0 = 2001 + extra_0x33910`, `xmm1 = 0.5 * 2042` (constant at `0x14029c37c` = `0.5`), `xmm6 = (edi+1)*frame_period + base_off + xmm0 + xmm1`, queries pose arrays.
- Separate branch gated on `2042 > 0` (`comiss xmm8, 0.0; jbe 0x140124165` at `0x140124115`, flag `[rbp+0x5b98]`):
  - When `2042 > 0` (and byte `[+0x1bb]==0`), flag set to 1; later at `0x140124712..0x1401247d7` calls `IVRSystem::GetDeviceToAbsoluteTrackingPose` (`vtable +0x60` slot 12, verified arg layout & 80B pose stride) TWICE for 1 HMD pose at times `T1` and `T1 + 2042` into `[rbp+0x7c0]` and `[rbp+0x770]`, then `call 0x140068390(compositor, [rsi+0x228], pose_begin, pose_end)` and logs (verbose-level string) **`[Compositor] Late-latched rolling predicted from: %fms to: %fms`** (`T1*1000` to `(T1+2042)*1000` ms). `T1 = (target - now) + frame_period + (2001 + extra_0x33910)`. Also `[Compositor] Re-predicting( %f ms )` log nearby.
  - So for SteamVR's `vrcompositor`, **`2042` (`Prop_SecondsFromPhotonsToVblank_Float`) acts as the rolling scanout span** for late-latched rolling prediction from `T1` to `T1+2042`. `2042 = 0` skips this path. Inherited `lighthouse` value `0.011` s (11 ms) overstates VP2 mode 5 scanout.

Mode 5 EDID exact scanout span: LiquidVR mode reported pixel clock `1543471000` Hz (`1543471000/12859704` = `120.0238357` Hz, H total `4996`, V total `2574` from `DSC-FIX.md`): `scanout_s = 2448 * 4996 / 1543471000 = 0.007923834 s` (~7.924 ms; matches Monado `frame_period * 2448/2574` formula).

### HTC binaries' timing math (user intuition verified — numbers found in HTC binaries)

Paths under `C:\Program Files (x86)\Steam\steamapps\common\VIVEDriver\App\`:
- `ViveVRRuntime\ViveVR\ViveVRServer\drivers\vive_lh\bin\win64\driver_vive_lh.dll`:
  - Writes `2002` from `[this+0x74]` (freq), and `2001` = `xmm7 / [this+0x74] + [this+0x210]` at `0x18002c7ca..0x18002c7e1` (`xmm7` = `1.0` numerator path; `[this+0x210]` = `extra` set at `0x18002c23d..0x18002c268` from mode ID: default `0`, `0x3b59945b` = **`0.00332` s**, `0x3b42a455` = **`0.00297` s** — exact match to our `VIVE_PRO_2_MODES` `extra_photon_vsync` for modes 2/3!). Logs `ResolutionMode:%d, DSC support:%d, wireless:%d, auto:%d rate:%f` and `Init LDC, width = %d, height = %d`.
  - Also writes `2022` (`Prop_LensCenterLeftU_Float`) and `2023` (`Prop_LensCenterLeftV_Float`).
- `ViveVRRuntime\ViveVR_openvr_driver\ViveVR\bin\win64\driver_viveVR.dll` (HTC OpenVR shim, version `1.0.5.4`, exposes `IVRDisplayComponent_002` + `IVRDriverDirectModeComponent_007`):
  - Reads current `2001` (`xmm7`), computes `1.0/freq` default global, then calls `IVRSettings::GetFloat("htcvr", "SteamVRVsyncToPhotons")`, logs `"Vsync to photon time: %f + %f\n"`, sets `2001 = current_2001 + SteamVRVsyncToPhotons` (`0x1800185ff..0x180018656`). `SteamVRVsyncToPhotons` in HTC `ViveVRServer\config\default.vrsettings` = **`0.0`**. Then reads/re-writes `2042` unchanged (`0x18001865e..0x180018687`).
- `ViveVRRuntime\ViveVR\ViveVRCompositor\ViveVRCompositor.exe`:
  - Reads props `2001` (`0x7d1` -> struct `+0x4c`), `2042` (`0x7fa` -> struct `+0x50`), `2002` (`0x7d2` -> `+0x48`), and int `2097` (`0x831` `Prop_DashboardLinkSupport_Int32` -> `+0x54` via `[+0xa8]` getter — field logged near Flip mode/DashboardLink) at `0x1400fe190..0x1400fe2b9`, and logs **`Display timing params = %.2f, %.2f`** printing `[+0x4c]` (`2001`) and `[+0x50]` (`2042`). Measured log `Display timing params = 0.01, 0.00` is therefore `0.008333, 0.0` rounded to 2 decimals — NOT `0.01` literal!
  - HTC's `ViveVRCompositor` pose timing at `0x14002a87f..0x14002a8d5` also computes **`2001 + 0.5*2042 + extra_a + extra_b`** (`xmm9 + xmm8 + xmm7 + xmm6`) and frame period `1.0 / [dt+0x48]` for pose prediction timer/schedule. HTC's `vive_lh` container has `2001=0.008333`, `2042=0.0`.
  - HTC `ViveVRServer\config\default.vrsettings` `htcvr` defaults: `QuatPredict: True`, `TransPredict: True`, `SteamVRVsyncToPhotons: 0.0`, `EnableRollingCorrection: False` (string only in config JSON, not found in the 4 main binaries checked), `EnableASW: False`, `EnableDepthATW: False`, `ghostCorrection: True`, `ForceClientFrameRate: 0` (user's live `htcvr.vrsettings` overrides `ForceClientFrameRate: 1`, `preferFrameRate: 120`, `DisplayResolutionAuto: false`, `BrightnessPercentage: 130`). `externalPredictPose` default: `{'enable': True, 'disableHMDVel': True, 'disableControllerVel': False, 'diablePredictHMDPose': False, 'diablePredictControllerPose': True}` (misspelled `diable` verbatim).

### Wearer observations recorded (all SteamVR compositor mode 5, `lensBackend=htc`)

1. **R0 control** (`RB-R0-control`: `2001=0.008333, 2042=0.011`): shear present — wearer: yaw L/R diagonal stretching (in rotation direction toward top), pitch up/down vertical stretching; presentation non-compensating top-down. (Wearer felt baseline skew ~2–3 on later 0–3 scale.)
2. **R1** (`RB-R1-2042-0`: `2001=0.008333, 2042=0.0`, unblinded): wearer said "Feels like it's actually gone now."
3. **First blind 6-run series** (`blind-01`..`blind-06`, A = `P2V 0.011`, B = `P2V 0.0`, both at `2001=0.008333`; randomized order B,A,B,B,A,A; key `blind-key.json`, scores `blind-scores.json`, analysis `blind-analysis.txt`):
   - `2042=0.0` runs **1, 3, 4**: shear **0, 0, 0**; SteamVR-menu Home remnants artifact = **Yes in all 3**.
   - `2042=0.011` runs **2, 5, 6**: shear **2–3, 2–3, 2–3**; menu remnants = **No in 5 & 6** (not explicitly reported in 2).
   - Objective CSV in all 6: 100% frames `presents=1`, 0 mispresented, 0 net dropped, `system_time_s` dt p50 8.33 ms; 17 identical warnings per run (16× `Failed to create SRV for texture lod=1/2 layer=0` + 1× `LoadMCImage: Error querying image` — NOT group-dependent). Group log templates identical apart from pipe numbers and one `Recenter action triggered` in run 6.
4. **R2b** (`RB-R2b-2001-0p0004`: `2001=0.0004, 2042=0.011` — lighthouse's original pair): wearer reported shear **2–3**, stretching, **no menu artifacts**. (`2001+0.5*2042` = 5.9 ms — proves `2042=0.011` scanout span mismatch is what hurts, not simply large `2001+0.5*2042`.) Earlier `RB-R2-2001-0p0004` was invalid/unattended (user walked away; kept on disk marked invalid).
5. **R3** (`RB-R3-2042-scanout793`: `2001=0.008333, 2042=0.00793`): wearer reported shear **1** ("less shear, barely noticeable") and **no menu artifacts**.
6. **R4b** (`RB-R4b-2001-0p0004-2042-793`: `2001=0.0004, 2042=0.00793`): wearer reported shear **1 or even 0**, **no menu artifacts**. (First R4 run `RB-R4-2001-0p0004-2042-793` was unobserved — marked excluded.)

Conclusion: **native `Late-latched rolling` (`2042 > 0`) with `2042` set to VP2 mode 5's true EDID scanout span (`~0.007924 s`, tested `0.00793`/`0.007924`) reduces shear to ~0–1 in all 5 runs so far (`R3`, `R4b`, blind2 rounds 1–3) and avoids the consistent menu remnants of `2042=0`.** Overlay background tearing/perf-graph spikes still occur in some runs of both candidate and baseline groups (see blind2 completion and Outcome 4 record below).

### Second blind series (blind2) — COMPLETED 6/6 and unblinded (2026-12-23)

- Candidate B = `vsyncToPhotons=0.0004, photonsToVblank=0.007924` (exact EDID scanout span rounded to 6 decimals); Control A = defaults (`v2p=-1, p2v=-1` -> `2001=0.008333, 2042=0.011`). Random order drawn by `secrets.SystemRandom` into `blind2-key.json` (not read by agent until all 6 scored); unblinded order came out `B,B,B,A,A,A` (indices 1,2,3 = B; 4,5,6 = A). Clustered order limits blind2 alone; interleaved earlier R2b/R3/R4b runs supply interleaved corroboration.
- Results (`blind2-analysis.txt`, `blind2-scores.json`, folders `blindB-01`..`06`):
  - B rounds 1, 2, 3: shear **0–1, 0–1, 0–1**; round 1 reported no artifacts, rounds 2 & 3 reported artifacts (later clarified as background tearing around front menu; round 3 also orange perf-graph spikes).
  - A rounds 4, 5, 6: shear **3 (severe), 3, 3**; all 3 reported background tearing in area behind/around front menu (user clarified it was this tearing rather than static remnants).
- Full dated Outcome 4 record (SHA256, git commit, full `vivepro2`/`steamvr` settings, CSV numbers, limits, overlay processes `XSOverlay`/`openhouse-overlay` factor, next steps) appended to `agents/motion-skew-resolution.md` ("Dated Outcome 4 record — Route B `2042` scanout-span A/B (2026-12-23 evening...)") — canonical record.
- End-of-session live config set to candidate B in `steamvr.vrsettings` `vivepro2` (`vsyncToPhotons: 0.0004`, `photonsToVblank: 0.007924`, `lensBackend: htc`, `directModeBackend: steamvr`, `resolution: 5`) while SteamVR fully stopped; backup of previous config saved at `C:\Temp\vp2-captures\steamvr.vrsettings.before-final-candidate`. `default.vrsettings` driver defaults kept at `-1.0` so non-mode-5 modes are not given mode-5's scanout span until per-mode EDID table is implemented.
- Machine state at end: our driver registered (`vrpathreg` `viveVR` only `C:\Program Files\VivePro2-Driver`), `VIVE Runtime Service` Stopped/Disabled, SteamVR processes all stopped, VIVE Console closed. Repo code/doc changes local uncommitted, nothing pushed.

### Future user requirement noted for 009 component (2026-12-23, user's words)

User asked to keep 009 probe/component in mind because **"we might still want it for automatic brightness to kick in when there's too much light in the scene, as well as motion compensation."**
Keep `DirectMode009Prototype` / `directModeBackend` switch and 009 bindings in tree (do not remove as dead code).
Implementation context if pursued later:
- On this setup `lighthouse` returns null for 009, so pass-through wrapping `real` gets NO `SubmitLayer`/`Present` callbacks. Getting per-frame color textures (`SubmitLayerPerEye_t.hTexture`) inside 009 requires a non-null (self-owned or otherwise invoked) 009 component; once non-null, SteamVR switches from compositor LiquidVR to driver DirectMode (see Outcome 3 / Route A prerequisites in §7).
- Alternative without owning 009 presentation for scene-driven auto-brightness: read composited brightness from SteamVR's compositor mirror output (OpenVR client mirror texture API / desktop capture of mirror window) in a helper process and adjust brightness via `vive-hid` (`set_brightness` / analog gain). Evaluate when user prioritizes this feature; do not build unprompted.
- Prior user decision stands on file regarding frame synthesis (`windows-live-handoff.md` §4e ruled out frame interpolation/ASW shaders); user's mention of "motion compensation" here is recorded verbatim — clarify intended mechanism with user before implementing anything in that area.


---

## 11. Per-mode EDID scanout measurement & per-mode defaults implemented (2026-12-23, late evening)

### User decisions / observations recorded (2026-12-23)

- User chose to make candidate B the driver defaults ("We should set the defaults to B results from last test group"). User observed with B that **"the background tearing is not as often so it should be mostly fine"**, and deferred deeper overlay-artifact isolation (item 1) and real-app verification (item 2) to later ("so 1+2 will follow later"). User noted higher CPU load might make artifacts more apparent and yield more data.
- User also asked to keep 009 component/probe for possible future scene-luminance auto-brightness and motion compensation (recorded verbatim earlier in §10 tail note — keep `DirectMode009Prototype` and `directModeBackend` switch).
- `HtcLens` status confirmed to user with measurements: works on real factory calibration (projection diff 0, non-sentinel/interior UV diff ≤0.00038, native DLL oracle 3/3 pass with `LENS_DISTORT_LIBS` set, loads live without DLL fallback).

### Live per-mode EDID measurements (method & cross-checks)

`ViveDisplayChecker.exe` (`...\VIVEDriver\App\ViveVRRuntime\ViveVR\Utility\ViveDisplayChecker.exe`, run as `-enum_disp d222`) reads live DisplayID EDID AND AMD display timing fields. Two Windows/Vive environment gotchas learned and handled:
1. **`ViveDisplayChecker` fails (`alvrDisplay->Open ... error 2` or `Found 0 displays in Amd direct mode`) while SteamVR holds the AMD LiquidVR display open.** It must run AFTER SteamVR fully releases LiquidVR.
2. **Steam auto-relaunches SteamVR within seconds after `Stop-Process -Force`** (treats kill as crash) — re-grabs LiquidVR before slow `vdc` runs AND re-locks `driver_viveVR.dll` during `install.ps1` copy (caused one failed `install.ps1` `Copy-Item` IOException and left an extra re-registered `viveVR` entry `C:\Program Files (x86)\Steam\steamapps\common\VIVEDriver`). Fixed by tight 100 ms process-exit polling before `vdc`, and a hash-verified retry-copy + `vrpathreg` cleanup installer (`C:\Temp\vp2-captures\elev-install-robust.ps1`). Also Windows registry `DISPLAY\...\EDID` value stays cached and does NOT update on modeset — don't use registry EDID for per-mode values.

Per-mode values measured 2026-12-23, **3-way exact match** on pixel clock, active WxH, and `H_total × V_total` (`H_total*V_total == LiquidVR total_px` and `EDID pc_kHz*1000 == AMD pc == LiquidVR pc` for every mode; summary files in `C:\Temp\vp2-captures\mode-edids-vdc\mode-N\summary.json` and `mode-scanout-table.json`):

| Mode | Active WxH | Pixel clock Hz | H blank / H_total | V blank / V_total | Refresh Hz (pc/tot) | EDID scanout `scanout_time_s` (s) |
|---|---|---|---|---|---|---|
| 0 | 2448x1224 | 432,201,000 | 100 / 2548 | 660 / 1884 | 90.0338 | 0.007215976 |
| 1 | 2448x1224 | 431,901,000 | 100 / 2548 | 188 / 1412 | 120.0467 | 0.007220988 |
| 2 | 3264x1632 | 517,143,000 | 120 / 3384 | 66 / 1698 | 90.0000 | 0.010679228 |
| 3 | 3680x1836 | 632,251,000 | 100 / 3780 | 22 / 1858 | 90.0227 | 0.010976780 |
| 4 (DSC) | 4896x2448 | 1,543,471,000 | 100 / 4996 | 984 / 3432 | 90.0179 | 0.007923834 |
| 5 (DSC) | 4896x2448 | 1,543,471,000 | 100 / 4996 | 126 / 2574 | 120.0238 | 0.007923834 |

All 6 modes initialized `ready=True` (LiquidVR display mode + warp mesh) during measurement loops with NO bridge latch and ended back on mode 5 DSC. Type VII pixel clock formula verified via repo `kernel-patches/merged/drm-edid-type-7-timings.patch`: `(raw_u24 + 1)` kHz (hence `1543470+1 = 1543471 kHz` matching LiquidVR `1543471000` Hz exactly); Type VII fields in 20-byte payload: `pc u24` at 0..2, flags byte at 3, `H_act-1` u16 at 4, `H_blank-1` u16 at 6, 4B H-sync at 8..11, `V_act-1` u16 at 12, `V_blank-1` u16 at 14, 4B V-sync at 16..19.

### Code & default changes (local uncommitted on `f9a4281`)

- `crates/vive-hid/src/lib.rs`: `Mode` gained `pub scanout_time_s: f32` and `VIVE_PRO_2_MODES` carries the exact per-mode values above.
- `bin/driver-vivevr/src/driver/hmd.rs`: `set_hmd_properties` computes `vsync_to_photons` (setting `>=0` else legacy `1/frame_rate + extra_photon_vsync`) and `p2v_value`:
  - `photonsToVblank >= 0.0` -> write explicit override value;
  - `-1.5 < photonsToVblank < 0` (default `-1.0`) -> write `mode.scanout_time_s` (auto per-mode EDID scanout span);
  - `photonsToVblank <= -1.5` (`-2.0` documented) -> do not write `2042` (leave inherited).
  Logs `timing-props values applied: 2001=..., 2042=...` and `set_hmd_properties` runs at `Activate` and reconnect re-arm.
- `dist/resources/settings/default.vrsettings`: `"vsyncToPhotons": 0.0004`, `"photonsToVblank": -1.0`. `WINDOWS.md` updated to document the new defaults and `vrcompositor` `Late-latched rolling` rationale.
- Verification: `cargo test -p lens-distortion -- --include-ignored` -> **3 passed** (with `LENS_DISTORT_LIBS` set), `cargo check -p driver-vivevr` clean. Release MSVC build packaged via `dist/build-windows.ps1` and installed with SHA-verified copy.
- **Newly installed `driver_viveVR.dll` SHA-256:** `2B05F79A41767BFAB272E30C7DFABEB5DCB53A27324FF4A24FAF9EC817DE6C29`.
- **Pure-default live verification (2026-12-23 21:56, `C:\Temp\vp2-captures\verify-permode-defaults\`):** removed `vsyncToPhotons` and `photonsToVblank` keys from live `steamvr.vrsettings` `vivepro2` (left `resolution: 5, lensBackend: htc, directModeBackend: steamvr`). SteamVR run logged `timing-props values applied: 2001=0.000400 ... 2042=0.007924 (photonsToVblank setting=-1.000000)` and `timing-props after ... 2001=0.000400, 2002=120.000, 2042=0.007924`; live mid-run `read_props.py` confirmed `2001=0.000400, 2002=120.024, 2042=0.007924`; `HtcLens` loaded (`using built-in pure-Rust HTC lens model`); `Using LiquidVR display mode 4896x2448`; warp mesh 100% both eyes. SteamVR then stopped cleanly.

### Final state at end (checked 2026-12-23)

- `vrpathreg` `viveVR` = ONLY `C:\Program Files\VivePro2-Driver` (duplicate HTC `...\VIVEDriver` registration removed and verified).
- `VIVE Runtime Service` Stopped / Disabled. SteamVR processes (`vrserver`, `vrcompositor`, `vrstartup`, `vrmonitor`) all stopped. Our driver registered and active.
- `steamvr.vrsettings` `vivepro2` uses driver defaults for timing (no `vsyncToPhotons`/`photonsToVblank` keys), `lensBackend: htc`, `directModeBackend: steamvr`, `resolution: 5`. `steamvr` section unchanged (`disableAsync` unset, `disableAsyncCompositor: true`, `motionSmoothing: false`).
- Still deferred for later: overlay background tearing / orange perf spikes (user reports less frequent on B; external overlays `XSOverlay`, `openhouse-overlay`, and `fpsVR` running on machine — untested with them off); verification in real games/longer wear; per-user low/DSC mode wearer A/Bs (only EDID/modeset verified on other modes, not wearer skew on modes 0–4); local git commit decision (all code changes uncommitted, not pushed).

### IPD HUD false-trigger hysteresis fix + visibility meshes — hand-off for `lvr009` task-resume (2026-12-24)

The user decided that build/install verification for these items will be handled later by the `lvr009` task-resume agent. Do not revert or overwrite the uncommitted files listed below when resuming `lvr009` work.

**Working-tree state left for resume (uncommitted, do NOT `git checkout`/`reset`/`stash` them):**
- `crates/vive-hid/src/lib.rs` — `HmdStatus` gained `pub ipd_adc: u16` (low 16 bits of raw IPD ADC at bytes 4–5; Monado `vp2_status_report` `ipd_adc` field) and `pub report_size: u8` (report `size` byte `data[3]`). Populated in `ViveDevice::read_status` (previously `HmdStatus` fields were only `proximity`, `ipd`, `system`, `volume_up`, `volume_down`, `mute_mic`).
- `bin/driver-vivevr/src/driver/hmd.rs` — contains BOTH the user's uncommitted `liquidvr009` hunks AND the new uncommitted IPD changes (`IpdFilter` + `ipd_hysteresis_lsbs` + `ipd_filter_tests`, wired into `run_status_updater` and its reconnect branch via `ipd_filter.reset()`).
- These sit alongside already-committed commit `b793329` (distortion-derived visibility meshes `hidden_mesh.rs`, property tag 30 IDs 5100–5105, `vivepro2.visibilityMeshes` default `true`, 3-arg `loadJsonStr` `mode=2`, `loadJsonStr` return-code `rc == 0` kept strict). At last check `master` and `mine/master` both pointed at `b793329`.
- Pre-staged build artifact `dist/bin/win64/driver_viveVR.dll` (and `target/release/driver_vivevr.dll`) was built 2026-12-24 11:27 from this working tree; `lvr009.dll` and `lens-distort/` are also in `dist/bin/win64/`. `dist/build-windows.ps1` (resumed agent's script) rebuilds and overwrites `dist/bin/win64/driver_viveVR.dll`, which is fine as long as the uncommitted source files above remain present. Offline check before building: `cargo test -p vive-hid -p driver-vivevr` (12 tests passed at 11:27, including 5 IPD filter tests and `self_009_liquidvr` LUT test).
- Live installed `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll` was still dated **2026-12-23 23:06** during the 11:27 check — none of the IPD/visibility-mesh changes were installed in `C:\Program Files` at that point. Confirm installed DLL hash/timestamp before trusting a test run.

**IPD symptom & measured cause (all measured 2026-12-24):**
- User symptom: SteamVR IPD tuning popup lights up without touching the physical IPD wheel; value looks like it drifts or is too sensitive.
- Caught live in `Steam\logs\vrserver.txt` (session starting `11:15:31`): our driver logged `ipd changed` oscillating between **`0.0662 m` (raw `6620`, 66.2 mm)** and **`0.0663 m` (raw `6630`, 66.3 mm)** in bursts: `11:17:45.541`–`11:17:50.378` (7 flips, 105–158 ms apart), `11:18:53.242`/`53.400`, and `11:21:45.885`/`45.990`, separated by >2 min quiet stretches. No HID reconnect, button press, or status timeout coincided with the bursts. All raw values were multiples of 10 LSBs (`1 LSB = 0.01 mm`; `ipd_meters = raw * 0.00001`).
- Control measurements: a 15 s direct HID sample with SteamVR off (290 reports, ~19.3 Hz) had **0** `status.ipd` LSB changes (`6620` constant; proximity ADC varied `676–682` normally). A 45 s passive OpenVR `VRApplication_Background` client window with SteamVR running saw `Prop_UserIpdMeters_Float` constant `0.0662 m`, **0** `VREvent_IpdChanged` (105) events, and **0** driver `ipd changed` lines — so flicker is intermittent, not constant ADC noise.
- Event chain verified in `vrserver.exe` disassembly (handler at RVA `0xac7f0`): every `Prop_UserIpdMeters_Float` (2003) change posts `VREvent_IpdChanged` (105) and recomputes eye-to-head matrices (unless driver eye-to-head override flag is set). `Prop_MinimumIpdStepMeters_Float` (2060) is **unset** (`TrackedProp_UnknownProperty` error 4) on this HMD and is not read by `vrserver`/`vrcompositor` code; it is currently commented out in `set_hmd_properties`.
- The on-headset popup is **SteamVR's own IPD HUD** in `resources/webinterface/dashboard/systemui.js` (React panel `debug_name: "ipd"` inside shared SystemUI surface — NOT our driver's disabled `run_ipd_overlay` thread). It is gated by `/settings/steamvr/ipdHUD` (default `true` in SteamVR `default.vrsettings`, absent from user's `steamvr.vrsettings` so effectively enabled) and suppressed entirely if property `2108` (`Prop_DriverDisplaysIPDChanges_Bool` / JS enum name `DriverProvidedIPDVisibility_Bool`) is `true`. Its `IPDChanged(e)` callback rounds IPD to **0.1 mm** (`0.1 * Math.round(1e4 * e)`), ignores changes within first 2 s after mount, and shows 1 s hold + 1 s fade (`kFadeDelayMs`/`kFadeDurationMs = 1000`). Thus `66.2` vs `66.3` flips re-light the HUD on every flip. (JS fallback when native callback arg is null/undefined is `0.065` → `65.0 mm`.)
- Co-writer note: Valve's `driver_lighthouse.dll.stock` (wrapped via `self.real`) also writes prop `2003` via its own rate-limited smoother (`UpdateEyeToHead` fn RVA `0x1ee40`, reads same bytes `16–17 × 1e-5` and adds `steamvr.ipdOffset`). Our log lines prove raw HID `status.ipd` itself flipped `6620 ↔ 6630`, independent of `lighthouse`. `lighthouse` also branches on report byte `3` (`size` field) `0x3c` vs `0x10` as two formats (computing IPD from `ipd_adc` formula for `0x10`, from bytes `16–17` for `0x3c`); `vive-hid::read_status` only checks `size >= 18`, `data[0] == 0x03`, `sub_id == 0x2cd0` and does not filter `data[3]`.

**Implemented fix & logging (to verify on live hardware):**
- Hysteresis `IpdFilter` in `hmd.rs` anchored on **last reported** raw IPD, default `IPD_HYSTERESIS_MM = 0.5 mm` = `50` raw LSBs (`1 mm = 100` raw LSBs). Constant in code (not a SteamVR setting; `default.vrsettings` / `settingsschema.vrsettings` unchanged for IPD). `abs(current - last_reported) >= threshold` reports exact current `status.ipd` and re-anchors; smaller movements update only `last_sampled`. `ipd_filter.reset()` on bridge reconnect forces initial report on first nonzero post-reconnect sample. Suppresses the measured `±10` LSB (`0.1 mm`) flicker; `0.5 mm` physical rotation still updates within ~50–150 ms.
- Log lines to grep in `vrserver.txt` byte-offset slice:
  - Startup: `IPD hysteresis: 0.50 mm (50 raw LSBs)`.
  - Accepted: `ipd reported: ... (raw ..., prev_reported=..., delta=... LSB, ipd_adc=..., report_size=0x...)`.
  - Filtered transitions only (no per-tick spam on unchanged samples): `ipd suppressed by hysteresis: ... delta=... LSB, ipd_adc=..., report_size=0x...`.

**Hardware tests for the resume agent (after installing rebuilt DLL and restarting SteamVR cleanly — remember earlier lesson: verify 0 `vrserver` processes before overwriting DLL/writing settings):**
1. **IPD hysteresis A/B** (independent of `directModeBackend`; run with `steamvr` backend if testing separately from blind `lvr009` phases):
   - Confirm new DLL hash/timestamp is loaded and startup line `IPD hysteresis: 0.50 mm (50 raw LSBs)` plus one initial `ipd reported` appear.
   - Idle with hands off wheel (and normal wearing/handling): expect `ipd suppressed by hysteresis` lines during bursts and **zero** `ipd reported` lines and **no** IPD HUD popups during those bursts. Compare against the old log bursts (`66.2 ↔ 66.3`).
   - Physically turn IPD wheel: turning by `>= 0.5 mm` should log `ipd reported` and move SteamVR's IPD property/HUD; check that tracking feels responsive and doesn't lag or drift away from wheel position.
   - Inspect `report_size` and `ipd_adc` on any suppressed lines: if suppressed lines show `report_size=0x10` (instead of `0x3c`) or wild `ipd_adc` swings, investigate filtering `data[3]` (`size` field) in `vive-hid::read_status` (accepting the format(s) whose bytes `16–17` are really `ipd`, matching `lighthouse`'s `0x3c` branch) rather than only widening hysteresis.
   - Non-driver fallback if user wants zero IPD popups regardless of driver fix: set `/settings/steamvr/ipdHUD = false` (hides genuine wheel HUD popups too; not applied by us).
2. **Visibility meshes check** (from commit `b793329`, enabled by default via `visibilityMeshes: true`):
   - Hardware validation still pending. Under default `steamvr` display backend, check `vrcompositor` log for non-zero `HiddenArea(...)` percentage (baseline previously showed `HiddenArea(0.00%)` and `lighthouse` line `Not generating hidden area meshes for unknown hidden area mode 0` before our props were installed), `vrserver` lines `visibility mesh eye=...` and `visibility mesh build finished in ...`, and Pistol Whip corner artifacts. Runtime toggle `/settings/vivepro2/visibilityMeshes` (`false` disables mesh registration after restart).
   - **Confounder warning for `liquidvr009` blind A/B phases:** if any blind `lvr009` comparison runs against baseline behavior where no visibility meshes were present, visibility meshes defaulting to `true` changes stencil/warp masking and could confound visual/jitter impressions. Either set `/settings/vivepro2/visibilityMeshes = false` for blind `lvr009` phases or run visibility-mesh A/B separately on `steamvr` backend, and record which state each phase ran with.

**Bonus eye-to-head finding relevant to IPD (measured live 2026-12-24):**
- Live `IVRSystem.GetEyeToHeadTransform` returned translations Left `(-0.0315, 0, +0.015)` m, Right `(+0.0315, 0, +0.015)` m while `Prop_UserIpdMeters_Float` was `0.0662` m and `Prop_UserHeadToEyeDepthMeters_Float` (2026) was `0.015` m. Half-IPD X `0.0315` corresponds to IPD `0.063` m (SteamVR `default.vrsettings` `steamvr.ipd` default = `0.063`), because `lighthouse` calls `SetDisplayEyeToHead` with its cached IPD and `0.015` m Z depth, setting `vrserver`'s eye-to-head override flag that suppresses auto eye-to-head recompute on `Prop_UserIpdMeters_Float` changes. So physical IPD property updates alone do not change live eye-to-head X spacing here. Z translation `+0.015` confirms OpenVR Z sign/depth convention matches `lighthouse` (and PR #5's `SetDisplayEyeToHead` Z sign), but overriding `lighthouse` via driver `SetDisplayEyeToHead` on IPD changes is intentionally NOT included in this IPD hysteresis change and needs separate hardware verification if pursued.
