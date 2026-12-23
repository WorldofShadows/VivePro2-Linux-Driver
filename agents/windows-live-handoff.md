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

- Synthetic JSON oracle test (`htc::tests::matches_lib_lens_distortion_dll`) passed with `< 2e-5` asserted max diff (observed **~3.6e-7**) on 21x21 grids x both eyes x RGB, for all 4 models, `version` 1.8 and 1.10, `scale_ratio` 1.0 and 1.07, `grow_for_undistort3` 0 and nonzero; `project` matched `< 1e-4`.
- **Exact `inhouse_lens_correction` JSON schema** expected by `loadJsonStr` (and `HtcLens`): flat root with `version`, `model_type`, `hmd_model_name`, `resolution` `{width, height}`, `scale` `{left,right}`, `scale_ratio`, `center` `{left:{x,y}, right:{x,y}}`, `enlarge_ratio` `{left,right}` (or number), `normalizedRadius`, `grow_for_undistort` and `grow_for_undistort2/3/4` `{left,right}`, `intrinsics` `{left: [[3x3]], right: ...}`, `distortion_coeff` `{left:{red,green,blue}, right:...}` (`k1..`, `p1..`, `s1..`). Monado's parser nests `left`/`right` differently — do not revert to Monado's parser.
- **Monado math bugs corrected in `HtcLens` (verified against DLL):**
  - `radial_tangential_prism` uses `k1..k5` and evaluates tangential and prism on **original pre-warped `(x, y)` and `r2`** (`u = x*radial + p2*(2x^2+r2) + 2*p1*x*y + r2*s1`, `v = y*radial + p1*(2y^2+r2) + 2*p2*x*y + r2*s2`). Monado recomputed `r2` and sequentially mutated `x` into `y`, and its `apply_prism` added both `s` terms to `x`.
  - `strengthen_high_order` uses 12 radial terms in `r` (`k[0..12]` polynomial in `r`), 6 `p`, `s1..s4` prism `r2*s1 + r4*s2` for u and `r2*s3 + r4*s4` for v; WVR and `distortion_coeff_modify` are parsed but not used by `distortUV` (matches DLL).
  - `warp.post` scale `r = normalizedRadius / scale` (`scale` per-eye `scale.left/right`; **no `scale_ratio`**); `r` is divisor in `pre`. `getIntrinsic` `cx = center.x / (res.width/2)`, `cy = -center.y / (res.height/2)` (**no `scale_ratio`**). Measured `scale_ratio` (even non-integer) does not affect `project` or `distortUV` for versions 1.8/1.10.
  - `version == 1.8` focal special case: `t1 = f32(f32((14882.25293 for L / 14861.04102 for R) as f32 / scale as f32) / 1000.0)` in f64->f32 sequence: exact Rust code in `htc.rs` (uses `global_res.0 * 0.5`, no `scale_ratio`) — matched DLL `fx` to last digit. `minor == 5` halves fx/fy; `minor < 8` zeros `grow2..4`.
  - `getGrowForUndistort` (used by `project`): if raw `grow_for_undistort3 == 0` returns `[g1_side; 4]`; else returns `[g1, g2, g3, g4]` with first two swapped for right eye (`[g2_right, g1_right, ...]`).
  - DLL `distortUV(u, v)` outer math: pixel input `px = u*(W-1)`, `py = (1-v)*(H-1)`; model polynomial `pre`->poly->`post`; output `x' = (norm_cx*(er-1) + out_x/(W-1))/er`, `y' = 1 - ((norm_cy*(er-1) + out_y/(H-1))/er)`; then `grow_remap` (ported register-exact from DLL `0x180011250`) if `grow3 != 0`. Monado `htc_config` omits the `1 - y` output flip and applies its grow remap on `tmp_y` — that is why `HmdDisplay` calls `HtcLens.distort(fU, 1 - fV)` (DLL `distortUV` semantics) to keep existing right-side-up convention, matching `ovrd` bridge convention within ~0.0002 UV. Channel order in DLL color index is `0=blue, 1=green, 2=red`; `HtcLens::distort` maps `red` from `coeffs` parsed from `"red"` into slot index 2 — verified in oracle test with distinct channel coefficients.
- **Real-calibration sentinel caveat for `lens-probe` on Windows:** the `(-5.2624, 6.6708)` right-eye sentinel and outer v-fold were observed from **DLL `distortUV`** at outer UVs in earlier probes (`motion-skew-handoff.md` §4b). Our synthetic oracle coefficients did not trigger that region. On real factory JSON, if `builtin vs dll max abs distortion diff` is **large**, it may be because `HtcLens` returns smooth polynomial values where the DLL clamps/sentinels, OR a real interior mismatch. **Do not assume either.** Next step is a finer interior-vs-corner comparison (e.g. check UVs in `[0.05, 0.95]` vs corners `[0, 1]`, and inspect whether DLL samples sit at exact constant sentinel `(-5.2624, 6.6708)`). Interior diff `> ~1e-3` = real model discrepancy -> use `lensBackend="dll"` while investigating. Corner-only difference at sentinel coordinates is explainable by smooth polynomial replacing sentinel, and `vrcompositor.txt` (`Warp mesh ... covers 100.00% of its viewport`) tells whether outer UVs are sampled.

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
