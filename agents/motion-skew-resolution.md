# Motion-skew investigation — status log

> **Windows live session:** read `agents/windows-live-handoff.md` first (consolidated hand-off for Windows with headset on). Historical log below; superseded items marked inline.

**Date:** 2026-12-21 · **Status:** two A/Bs **falsified** the inversion hypotheses (V-flip
removed alone → upside-down; whole inversion off → **skew unchanged + normals inverted**).
Driver **reverted** to the known-good build; repo cleaned. Skew still present. Investigation
continues.

Companion to `motion-skew-handoff.md` (the fresh-eyes brief). This records what the
fresh-eyes review concluded, the A/B that was run, and the **headset result that
falsified it**.

---

## TL;DR (updated after the headset test)

The first hypothesis — "remove the input-V flip in `ComputeDistortion`" — was built,
installed, and tested. **Result: the view came out upside down.** That falsifies the
hypothesis: the input-V flip is **load-bearing**, not the bug. It is the convention
conversion that pairs with `GetProjectionRaw`'s top/bottom swap; removing it on its own
leaves the projection's vertical inversion uncompensated and the image inverts.

The driver has been **reverted** to the pre-A/B build (`A12B27AE…`, photon-latency build,
V-flip intact). Source `hmd.rs` restored to the original `ComputeDistortion`. The motion
skew is still present (it is the status-quo-ante behavior).

The decisive new evidence is a **live probe of the stock-lighthouse baseline** (the
known-good, skew-free reference):

- The baseline reports the **same `top < bottom` projection** as the wrapper
  (`L: top=-1.107201 bottom=1.125612`). So the inverted-looking projection is **not** the
  differentiator — both use it; only the baseline is skew-free.
- The baseline's `ComputeDistortion` curve is **upright and centered** (center → (0.500,
  0.500), vertical span ≈ 0.88). The wrapper's curve sits at **x≈0.60 (L) / 0.39 (R)** with
  a **vertical span ≈ 1.02** (~4% taller). That parameterization mismatch is the current
  leading suspect for the motion-only skew.

---

## What the A/B proved (and un-proved)

| build | hash | ComputeDistortion | headset result |
|---|---|---|---|
| pre-A/B (photon-latency) | `A12B27AE…` | V-flip when `matrix_needs_inversion` | static correct, **motion skew** |
| A/B (V-flip removed) | `995C8A5A…` | UV passed straight through | **upside down** |

Conclusion: the V-flip is required for a right-side-up image. "Remove the V-flip" trades
the shear for a flipped static image — exactly the failure mode the handoff warned about
(§9.1: "do not change the driver until §6.1 is settled, or you risk trading the shear for
a flipped static image"). §6.1 was *not* correctly settled before the A/B was run.

## Curve comparison (left eye, green channel, center column u=0.5)

Wrapper curve is stated **in the compositor's convention** (the driver's V-flip means the
compositor's `v` maps to the lens library's `1−v`; the table below already applies that).

| v | baseline (good) | wrapper (current) | Δx | Δy |
|---|---|---|---|---|
| 0.0 | (0.482, **0.005**) | (0.588, **−0.013**) | +0.106 | −0.018 |
| 0.5 | (0.500, 0.500) | (0.609, 0.498) | +0.109 | −0.002 |
| 1.0 | (0.483, **0.989**) | (0.587, **1.014**) | +0.104 | +0.025 |

- **x-offset:** wrapper ≈ +0.106 (L) / ≈ −0.11 (R) vs baseline 0.50. Note this is
  **anti-symmetric** across eyes, while the reported skew is **symmetric** (stereo stays
  correct) — so the x-offset alone is probably *not* the shear source.
- **vertical span:** wrapper ≈ 1.027 vs baseline ≈ 0.984 (~4% taller). This is closer to
  symmetric and is a better candidate for the pitch "vertical compression" symptom.

Right-eye sentinel `(-5.2624, 6.6708)` and the u=0/u=1 v-monotonicity reversals are
**unchanged** by all of this and remain unexplained (handoff §4b/§6.3).

## Architecture note (why the wrapper differs from the reference at all)

`HmdDisplay` (`hmd.rs` L170-174) holds only `{ lens, mode }` and computes
`GetProjectionRaw`/`ComputeDistortion` itself from `LibLensDistortion.dll`.
`GetComponent` (L612-622) fetches the **real** (stock-lighthouse) display component but
**discards it** for `IVRDisplayComponent_003`, returning the custom `self.display`. So the
wrapper fully replaces the skew-free reference display path with its own lens-library
path. Everything else (pose, `IVRDriverDirectModeComponent_009`) is passed through.

This raises two concrete, testable directions for the real fix:

1. **Parameterization mismatch.** The wrapper feeds the lens library
   `set_resolution(2448,2448)` + the HID factory calibration; the baseline evidently
   parameterizes the same lens differently (its curve is centered and ~0.88 span). Find the
   mismatch (resolution / enlarge_ratio / grow) and align it, so the wrapper's curve equals
   the baseline's.
2. **§6.2 — timewarp owner in direct mode.** `vrcompositor.txt` says "Headset is using
   direct mode" and the wrapper passes stock-lighthouse
   `IVRDriverDirectModeComponent_009` through. If the final warp/timewarp is done by that
   component using its **own** projection while the app renders through the **replaced**
   display component's projection/distortion, a mismatch shears only under motion. Settle
   who owns the warp before changing geometry.

## Current state / revert

- **Installed DLL:** `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll` =
  `A12B27AEEBACE066211E49AD38A35844D1D2210379ABB2087CFF17F393F565A2` (pre-A/B, verified).
- **Source:** `hmd.rs` `ComputeDistortion` restored to the original V-flip form;
  `cargo check -p driver-vivevr` passes (only pre-existing warnings). The
  `PHOTON_LATENCY_MS` knob remains (default 0 = no change).
- **Backup** of the A/B build kept at `%TEMP%\driver_viveVR.dll.995C8A5A.*` is no longer
  needed; the pre-A/B backup remains at `%TEMP%\driver_viveVR.dll.A12B27AE.pre-VflipAB`.

## Next move (proposed, not yet run)

Do **not** ship another geometry guess blind. First settle, offline/read-only where
possible:

1. Reproduce the baseline's centered/0.88 curve from the lens library offline (extend
   `bin/lens-probe` to vary `set_resolution` / grow / enlarge_ratio) and identify the
   parameterization that matches `%TEMP%\htc_client_probe.txt`.
2. Settle §6.2 (who applies the timewarp in direct mode) from `vrcompositor.txt` /
   `driver_lighthouse.dll.stock` behavior.
3. Only then propose one minimal change + one headset test.

## Remaining items (do not conflate with the skew)

- **x-offset** (L 0.60 / R 0.39 vs 0.50): anti-symmetric; revisit only if horizontal
  misalignment is reported.
- **Right-eye sentinel / v-fold:** real anomaly, eye-dependent, probably not the (symmetric)
  shear; explain later.
- **`ComputeInverseDistortion` returns 0** (never writes output): latent ABI/convention
  risk; also reconcile the repo's `a.hpp` 4-param signature vs the public 5-param one.

---

## Session update (2026-12-21, part 2): resolution + DLL-version falsified; the convention pairing is the crux

### Settled / falsified this session

1. **§6.2 (who owns the warp in direct mode) — SETTLED.** `vrcompositor.txt` shows
   `replacing hmd display` then passthrough of `IVRDriverDirectModeComponent_009`, plus
   repeated `VRMsg_ComputeDistortionBatched from …: vrcompositor`. **vrcompositor itself
   consumes the wrapper's `ComputeDistortion`/projection to build the warp mesh.** So the
   wrapper's curve is what the warp samples; a wrong curve is a wrong warp.

2. **Resolution hypothesis — DEAD.** New `--sweep-res` probe mode re-ran the curve at
   `set_resolution` 1224 / 2448 / 3460 / 4896 / 4896×2448 / 7908. `distortUV` output is
   **bit-identical at every resolution**. `set_resolution(2448,2448)` is not the lever.

3. **DLL-version hypothesis — DEAD.** Three `LibLensDistortion.dll` builds exist (wrapper
   479784 B; HTC `vive_eyes` 305592 B; HTC `vive_lh` 485864 B). Staged the real `vive_lh`
   build with the wrapper's OpenCV/runtime deps and re-ran the probe: **bit-identical curve**
   to the wrapper's build. All share the same export set + `opencv_world346.dll` import. The
   library version is not the cause.

### The curve facts (now exact)

- **Baseline (stock, skew-free), left eye, green, center column u=0.5:**
  v=0 → (0.482, **0.005**), v=0.5 → (0.500, 0.500), v=1 → (0.483, **0.989**). Upright,
  centered, vertical span **0.984**.
- **Wrapper raw `distortUV` (no flip), left eye, green:** v=0 → (0.588, −0.013),
  v=0.5 → (0.609, 0.498), v=1 → (0.587, 1.014). Also **upright**, but x +0.106 (L) / −0.11
  (R), vertical span **1.027** (~4% taller). Resolution/build independent.
- **Wrapper driver output (V-flip applied):** `ComputeDistortion(u,v) = raw(u, 1−v)`, i.e. the
  raw curve **vertically flipped** (driver v=0 → y≈1.014) relative to both the raw and the
  baseline.

### The convention tension (THE CRUX — unresolved)

- The raw lens output is already **upright**, matching the baseline's orientation.
- Yet the driver's V-flip turns it into a flipped curve, and the earlier A/B (remove the
  flip) came out **upside down** in-headset → the flip is load-bearing.
- But the baseline reports the **same `top<bottom` projection** and an **upright (un-flipped)
  distortion**, and is skew-free. If `top<bottom` inverted the render target, the baseline's
  un-flipped distortion would also be upside down — it is not.
- **Reconciliation requires** that the wrapper and the stock driver do **not** share the same
  effective render-target orientation, or that the stock driver compensates the convention
  somewhere the wrapper does not. One of these assumptions is wrong and has not been pinned
  down. **Do not land a geometry change until this is resolved** — otherwise the fix can trade
  the shear for a flipped/wrong static image (the exact §9.1 failure mode).

### Stock-driver reverse-engineering (where the feed differs)

- Stock `ComputeDistortion` → internal worker → calls **`distortUV`** — the *same* export the
  wrapper calls. Not a different export on the warp path.
- Stock `InitLDC` additionally calls: `setResolution(w/2, h)`, `getGrowForUndistort` (both
  eyes), `getIntrinsic` (both eyes), **`getEnlargeRatio`**, **`getSmartMeshSize`**,
  **`getSmartMeshPoints`**. The wrapper uses **none** of the smart-mesh / enlarge exports.
  There is also a `No intrinsics calibration. Use default golden val` fallback in stock.
- So the warp-path export and the library are cleared; any difference is in the **feed**
  (calibration preprocessing / which params get latched) or a **pre/post transform** around
  `distortUV`.

### Housekeeping (verified this session)

- Installed `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll` = `A12B27AE…`
  (known-good, V-flip intact). SteamVR not running.
- **Repo `dist\bin\win64\driver_viveVR.dll` still holds the failed A/B build `995C8A5A…`** —
  restore/rebuild from source before any release.
- `cargo check -p driver-vivevr -p lens-probe -p lens-distortion` passes (pre-existing
  warnings only). Diagnostic `LensLibrary::set_resolution` passthrough + `--sweep-res` are in
  place; the driver never calls `set_resolution` at runtime.
- `PHOTON_LATENCY_MS` knob remains (default 0 = no behavior change); sweep done, skew
  unaffected — decide keep vs revert.

### Next move (proposed, offline-first)

The warp-path export and the library are cleared. The remaining lever is the **feed /
convention**. Two concrete options, both offline/read-only first:

1. **Pin the convention.** From the stock driver or a reference, determine whether
   `top<bottom` + un-flipped distortion (baseline) or `top<bottom` + V-flip (wrapper) is the
   self-consistent pairing, and what the stock render-target orientation actually is. This
   decides whether the wrapper's V-flip is correct-at-rest-but-wrong-under-timewarp.
2. **Match the baseline feed.** Reproduce the baseline's centered/0.984 curve from the lens
   library by varying the *feed* (calibration variant / `getGrowForUndistort` /
   `getEnlargeRatio` / `getSmartMeshPoints` latching), **not** the resolution (cleared).

Only after one of these reproduces the baseline curve should a minimal driver change be
proposed and headset-tested.

---

## Session update (2026-12-21, part 3): whole-inversion OFF A/B — skew unchanged, normals inverted

### The change

`matrix_needs_inversion` (`crates/lens-distortion/src/lib.rs`) was forced to `Ok(false)`,
which disables **both** coupled behaviours in one reversible spot:

- the top/bottom projection swap in `GetProjectionRaw` (`hmd.rs`), and
- the input-V flip in `ComputeDistortion` (`hmd.rs`).

**Rationale.** The raw `distortUV` curve is already upright and matches the HTC baseline's
orientation (see "The curve facts" above). The part-1 A/B removed *only* the V-flip and left
the projection swap in place — an inconsistent pairing that came out upside-down. This A/B
drops both together: the self-consistent "no inversion" configuration.

### Build / install

- Fresh build `target\release\driver_vivevr.dll`, SHA256
  `046A8A02C99620D4A876B2DAB637777A9E8B1EE7807A4820F46F1CC388F36391` (distinct from the
  known-good `A12B27AE…` and the part-1 A/B `995C8A5A…`).
- Installed (elevated) to `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll`;
  installed hash verified == the new build. Known-good `A12B27AE…` backed up to
  `%TEMP%\opencode\driver_viveVR.dll.A12B27AE.pre-inversion-off`.

### Headset result (the user's one test)

> "Skew is still there, but it seems all normals in games and overlays got inverted, I see
> only backfaces."

- **Motion skew: unchanged.** Removing the inversion did **not** touch the shear.
- **Normals / winding: inverted.** With the inversion off the user saw only backfaces in
  games/overlays — the flip is load-bearing for correct triangle orientation.

### Verdict — decisive negative

The inversion coupling (projection swap + V-flip) is **required for a correctly-oriented,
correctly-wound image**, but it is **not the source of the motion-only skew**. Both
"remove the V-flip" (part 1) and "remove the whole inversion" (part 3) leave the skew
intact. The skew remains **unresolved**; the leading suspects (parameterization / feed
mismatch and the §6.2 warp-owner convention) stand. Do **not** re-attempt removing the
inversion as a skew fix.

### Current state (wrap-up)

- **Reverted.** Working tree clean at `2aec61c`: no inversion change, no `PHOTON_LATENCY_MS`
  knob, no diagnostics remain in the source.
- Diagnostic probes (`bin/hid-probe/`, `bin/lens-probe/`) removed from the repo (moved to
  `%TEMP%\opencode\removed-probes`).
- These docs are committed on the **`motion-skew`** branch and pushed to the fork.
- **Driver DLL:** the experimental inversion-off build (`046A8A02…`) was the last thing
  installed; the **user will reinstall the driver** to restore the known-good build.

## PR #4 analysis (2026-12-22)

PR #4 (`fixed openhouse fork dependency and stock driver use`) adds a stock-display
wrapper with custom native viewports, stock projection, and an input-V flip. It removes the
openhouse identification gate and improves stock-config discovery, but does not alter the
custom projection or lens math. Its own description says motion skew persists.

The PR's review comment says stock output appears zoomed in. That matches the headset A/B:
stock and custom paths have identical calibration JSON but different parameterization. Stock
left-eye center X is about 0.500 versus 0.609 for custom, and stock vertical span is about
0.984 versus 1.027. An input-V flip changes orientation only; it cannot correct those grid
scale/offset differences.

Treat PR #4 as a diagnostic stock-lens path, not as a projection/distortion fix or a merge
candidate. The next comparison must use full 2D grids from both paths at identical UVs and
separate orientation, eye mapping, horizontal offset/scale, vertical scale, and convergence.


## Lighthouse display delegation — REMOVED (2026-12-23, do not re-add)

Earlier PR #4 / commits added a `useStockDisplay` switch wrapping the underlying HMD's
`IVRDisplayComponent_003`. It was briefly renamed to `useLighthouseDisplay` during cleanup, then
**removed entirely** (code, wrapper, grid dump, setting, schema/docs) on 2026-12-23 by decision of
the user: we do not need or want the lighthouse display path. `HmdDriver::GetComponent` now always
returns our custom `HmdDisplay` for `IVRDisplayComponent_003` (lens model chosen by `lensBackend`).

Measured facts that led to removal (kept as reference, do not repeat the experiment blindly):
- The delegated display belongs to Valve's `driver_lighthouse` (SteamVR `lighthouse` directly, or
  OpenHouse hybrid HMD via `stock_hmd.cpp` loading `driver_lighthouse.dll.stock`), NOT VIVE Console /
  HTC's `vive_lh` (`driver_vive_lh.dll` manifest has `"resourceOnly": true` and belongs to HTC's
  standalone `ViveVRServer.exe`). Earlier `InitLDC`/`distortUV` RE notes referred to HTC's driver —
  a different component from what the switch called.
- For this VP2, Valve's display component reports VP1/Index-class geometry and lens parameters:

| | Valve lighthouse display | VP2 mode 5 actual |
|---|---|---|
| Window bounds | 2880x1600 (= 2x1440x1600) | 4896x2448 |
| Recommended RT size (per eye) | 2016x2240 (= 1.4x of 1440x1600) | 2448x2448 (mode native) |
| Eye viewport | 1440x1600 (offset 0 for L, 1440 for R) | 2448x2448 |

- Stock left frustum was `left=-1.3502/right=1.1961` vs custom `-1.6709/+0.8068`; stock curve is
  centered near UV (0.500, 0.500) with vertical span ~0.984 vs custom ~1.027. It is Valve's generic
  VP1-class fallback for an HMD Valve's display path does not model natively — not VP2 optics scaled
  down. Monado independently bypasses stock `ComputeDistortion` and viewport sizes for VP2
  (`monado/src/xrt/drivers/steamvr_lh/device.cpp:1116-1131, 1529-1543`).
- Geometry passthrough + UV remap cannot turn Valve's VP1-class fallback component into a native
  VP2 display, so refining `lighthouse_uv_remap` is cancelled along with the code.

---

## Session update (2026-12-23): built-in pure-Rust lens model + settled UV conventions

The `useStockDisplay` lighthouse-display switch (briefly renamed `useLighthouseDisplay` on
2026-12-23) was removed completely on 2026-12-23; see "Lighthouse display delegation — REMOVED".
Only `lensBackend` selects the lens model for `HmdDisplay`.

### Built-in lens model (`HtcLens`)

`crates/lens-distortion/src/htc.rs` adds `HtcLens`, a pure-Rust implementation over factory
`inhouse_lens_correction` (Monado `htc_config` lineage, corrected against `LibLensDistortion.dll`).
It is now the default lens backend via `vivepro2.lensBackend = "htc"` (`"dll"` selects legacy
`LibLensDistortion.dll` for A/B; unsupported `model_type` or parse failure falls back to the DLL).
`HtcLens` supports `traditional_simple`, `traditional_with_tangential`, `radial_tangential_prism`,
and `strengthen_high_order` (the same 4 modern models Monado supports; Monado's VP2 driver uses this
parser). `HmdDisplay` caches per-eye projections and `inverse` once at `create_display` instead of
calling `project()` / `matrix_needs_inversion()` per distortion sample.

Verified offline (2026-12-23, Linux + champagne running `LibLensDistortion.dll` from
`dist/bin/linux64/lens-distort`): `HtcLens::distort` matches `distortUV` to **< 2e-5 max abs UV error**
(actual ~3.6e-7, i.e. f32 rounding) over 21x21 grids x both eyes x all 3 RGB channels, for all 4
models, config `version` `1.8` and `1.10`, `scale_ratio` `1.0` and `1.07`, `grow_for_undistort3` 0 and
nonzero, and `project` matches `LensLibrary::project` (< 1e-4). Test:
`LENS_DISTORT_LIBS=dist/bin/linux64/lens-distort cargo test -p lens-distortion -- --include-ignored`.
Real factory calibration still needs on-hardware check via `lens-probe.exe` (now prints built-in vs
DLL max diff). No HMD is attached to the Linux build host, so this was not run on live VP2 optics.

Corrections to Monado's `htc_config` required to match the real DLL (do not "revert" them to Monado):
- JSON layout of `inhouse_lens_correction` passed to `loadJsonStr` is flat at root: `center`,
  `scale`, `enlarge_ratio`, `intrinsics`, `grow_for_undistort{,2,3,4}` are `{left, right}` maps at
  root; `resolution` = `{width, height}`; `model_type` and `version` at root;
  `distortion_coeff` = `{left: {red, green, blue}, right: ...}`. Monado nests `inhouse_lens_correction.left`
  with inner `left`/`right` subkeys — wrong for what `hmd.rs` passes to `loadJsonStr`.
- Model math: `radial_tangential_prism` uses `r2` and `(x, y)` from ORIGINAL pre-warped coordinates
  for radial, tangential, and prism (`u = x*radial + p2*(2x^2+r2) + 2*p1*x*y + r2*s1`, similarly `v`
  with `s2`); Monado recomputed `r2` after each step, mutated x before computing y, and its
  `apply_prism` added both s-terms to x only. `strengthen_high_order` polynomial itself matched
  Monado (and ignores WVR/modify on `distortUV`, matching Monado's unused WVR/modify fields).
- `r` in `warp.pre/post` = `normalizedRadius / scale` (NO `scale_ratio`); `cx/cy` in `getIntrinsic`
  = `center / (res/2)` (NO `scale_ratio`). Measured 2026-12-23: `scale_ratio` (even non-integer `1.07`)
  does NOT affect `project` or `distortUV` for config versions 1.8/1.10.

### Conventions settled (from docs + binary + Monado bridge)

- **`GetProjectionRaw` top/bottom — SETTLED, not a bug.** OpenVR's `Driver_API_Documentation.md`
  (lines 1132-1156) explicitly specifies `*pfTop = -1, *pfBottom = 1` for 90-deg FOV: `pfTop` is the
  tangent to the bottom (-Y) plane and `pfBottom` to the top (+Y) plane ("bottom and top are
  backwards"). Our post-swap `pfTop = project.bottom` (negative), `pfBottom = project.top`
  (positive) follows the doc. `motion-skew-handoff.md` §5's "top < bottom is the prime anomaly"
  hypothesis is falsified by the official spec.
- **DLL vs Monado vertical flips:** DLL `distortUV(u, v)` converts pixel input with `py=(1-v)*(H-1)`
  AND returns output `y' = 1 - tmp_y` (then `grow_remap` on that flipped y). Monado `htc_config`
  converts input with `1-v` but leaves output `tmp_y` unflipped — matching OpenVR's
  `ComputeDistortion` convention directly (confirmed via Monado's `ovrd_driver.cpp` which passes
  OpenVR `fV` straight to `compute_distortion` and returns `d` unchanged). Our `HmdDisplay` keeps
  calling `HtcLens.distort(u, 1 - fV)` (= DLL `distortUV` convention), preserving the known
  right-side-up static orientation.
- Earlier `distortUV` curve shape was already DLL-exact; pure polynomial model also avoids relying
  on OpenCV/DLL per-call state. (Right-eye sentinel `(-5.2624, 6.6708)` came from DLL `distortUV` on
  extreme UVs; whether it appeared inside the sampled mesh UVs is still worth checking via
  `lens-probe` vs `vrserver` batched mesh calls.)

### Motion compensation / async reprojection — what is still NOT known

The cause of SteamVR async reprojection's frame-timing issues (documented in `WINDOWS.md` as worked
around by `steamvr.disableAsync` + `disableAsyncCompositor` + `motionSmoothing: false`) was **not**
root-caused. Recent `ViveVRCompositor.exe` findings concern HTC's separate compositor stack (see
`motion-compensation-handoff.md` §14) and do NOT explain SteamVR `vrcompositor` scheduling. With
`lensBackend=htc`, next on-hardware A/B is one variable at a time against known-good static image:
(1) `lensBackend` `htc` vs `dll` at same settings; (2) confirm `steamvr.disableAsync` true vs false
effect separately from lens model. Do not merge lens model equivalence with a claim that motion
skew is fixed until tested in headset.

---

## Session update (2026-12-23, part 2): timing props 2042/2043 startup log, Monado rolling model, compositor paths

### Startup timing log added for Windows test

`HmdDriver::Activate` in `bin/driver-vivevr/src/driver/hmd.rs` now logs `timing-props` lines (search
`vrserver.txt` for `timing-props`) **twice** — `before set_hmd_properties` (what `lighthouse` /
underlying driver set during `self.real.Activate`) and `after set_hmd_properties` (our overrides):
- `2001` = `Prop_SecondsFromVsyncToPhotons_Float`
- `2002` = `Prop_DisplayFrequency_Float`
- `2042` = `Prop_SecondsFromPhotonsToVblank_Float` (driver does NOT write 2042 — shows inherited/default value)
- `2043` = `Prop_DriverDirectModeSendsVsyncEvents_Bool` (driver does NOT write 2043 — shows inherited/default)

Each entry logs `=<value>` on `TrackedProp_Success` or `=err(...)` otherwise (never silently 0 on error).
Also note `set_hmd_properties` sets 2001 = `1/frame_rate + mode.extra_photon_vsync` (mode 5 = 0.008333 s,
matches HTC per `WINDOWS.md`; mode 4 = 0.011111 s — compare against what `before set_hmd_properties`
showed `lighthouse` had for mode 4 vs HTC's logs).

### Monado models VP2 as rolling scanout — and its compositor compensates it

Verified in `/mnt/android/monado` (BSL-1.0 license):
- `src/xrt/auxiliary/vive/vive_common.c` (`vive_variant_scanout_info`): `VIVE_VARIANT_PRO2` =>
  `panel_refresh_type = XRT_PANEL_REFRESH_TYPE_ROLLING`, `scanout_direction = XRT_SCANOUT_DIRECTION_TOP_TO_BOTTOM`,
  `scanout_time_ns = frame_period_ns * 2448.0 / 2574.0`. **2574 is the exact V Total of VP2 mode 5 EDID**
  (`DSC-FIX.md`: mode 5 V total 2574 @ ~120 Hz). At 120 Hz (8.333 ms frame) scanout time ≈ **7.93 ms**
  — ~95% of the frame period. Other modes have other V Totals, so `scanout_time` should scale per-mode.
- `src/xrt/compositor/main/comp_renderer.c`: `calc_scanout_compensation_ns` returns `scanout_time_ns`
  for ROLLING + TOP_TO_BOTTOM; `calc_pose_data` queries poses at `predicted_display_time` (scanout
  begin) and `predicted_display_time + scanout_time_ns` (scanout end) and produces
  `world_pose_scanout_begin` / `world_pose_scanout_end` per eye; `comp_render_cs.c` / `comp_render_gfx.c`
  pass both pose sets to the GPU warp shader for row-dependent pose interpolation.
- Monado's `steamvr_lh` HMD driver also independently bypasses Valve stock distortion for VP2
  (`device.cpp:1116`) and overrides VP2 viewport/screen sizes from HID mode (`:1529`), matching our
  findings. Its `device.cpp:885` notes a caveat: `vsync_to_photon_ns` is used where Monado wants
  `first_pixel_out` time (`@todo Monado times based on first pixel out, not vsync`).

This matches the user's symptom geometry: ~7.9 ms top-to-bottom row-time spread at 100°/s yaw gives
~0.79° (~19 px on 2448 px eye) differential horizontal offset — top vs bottom moving differently,
pitch compressing/stretching, zero at rest. Still a hypothesis until confirmed on hardware; rival is
whole-frame pose-prediction offset, distinguished by direction-reversal / speed-scaling observations
and timing logs.

### Can rolling compensation live in our current `IVRDisplayComponent` wrapper? No

`IVRDisplayComponent::ComputeDistortion` is a pure UV->UV map with **no pose or scanline-time argument**;
`vrcompositor` samples it once to build its warp mesh (`Creating/Updating distortion surfaces`,
mesh resolution 49) and applies timewarp rotation on GPU. A driver behind `IVRDisplayComponent` alone
cannot vary warp pose per row. Rolling scanout compensation requires owning the final warp/present
stage (or running a different compositor/runtime).

### Compositor paths evaluated (Monado step-in vs our own Rust presentation) — decision still OPEN

User raised two ideas on 2026-12-23: (a) our own Windows Rust compositor using modern APIs; (b) Monado
as a step-in `vrcompositor`. Neither is decided by the user yet; agent evaluation/recommendation below:

- **Monado as a drop-in `vrcompositor` on Windows: not feasible as-is.**
  1. SteamVR's `vrcompositor.exe` is Valve's closed binary with closed IPC — Monado does not plug into
     it as its compositor. Monado's OpenVR driver `steamvr_drv` (`ovrd_driver.cpp`) exposes Monado HMDs
     *to SteamVR's* `vrcompositor` — which would put SteamVR's warp/present back in control and defeat
     the purpose of using Monado's rolling-scanout compositor. To use Monado's compositor, apps must
     run against Monado's OpenXR runtime directly.
  2. Monado's VP2-capable headset drivers are Linux-only: `XRT_BUILD_DRIVER_STEAMVR_LIGHTHOUSE`
     (`monado/CMakeLists.txt:382`) and `XRT_BUILD_DRIVER_VIVE` (`:387`) both `DEPENDS XRT_HAVE_LINUX`.
     `drv_vp2` builds as a dependency of those targets. `doc/winbuild.md` explicitly describes Monado's
     Windows port as work-in-progress with "rough edges and lack of drivers".
- **Own full replacement of `vrcompositor.exe` on Windows: high cost, not a drop-in target.**
  Apps talk to SteamVR's runtime DLL and `vrcompositor` via closed IPC; replacing the whole compositor
  means reimplementing layer submission, overlays, dashboard integration, DirectMode/NVAPI modesets,
  and reprojection. Also custom compositor alone does not fix shear unless the cause is presentation
  timing/warp ownership.
- **Middle path recommended if Windows timing tests confirm scanout/timewarp ownership issue:
  implement our own `IVRDriverDirectModeComponent_009` in Rust on `HmdDriver`** (public OpenVR API for
  "a driver's own compositor to interface with the runtime" / driver-owned direct mode;
  `Driver_API_Documentation.md:1195+`). Driver owns `CreateSwapTextureSet`, receives per-layer color,
  `mProjection`, `mHmdPose`, optional `hDepthTexture` in `SubmitLayer`, and runs `Present` — giving us
  a place to implement per-row two-pose (scanout begin/end) warp in our own D3D11 shader inside
  SteamVR (keeping SteamVR apps/overlays/dashboard and `lighthouse`/OpenHouse tracking). Caveats to
  verify on hardware: whether SteamVR accepts our non-null component from `HmdDriver::GetComponent`
  (currently `lighthouse` returns null and `vrcompositor` presents), DSC/modeset interplay with
  driver-owned Present, and `SubmitLayerPerEye_t` has **no app motion vectors** — and frame synthesis
  (motion smoothing, ASW, depth/pose interpolation) is **ruled out entirely for us** (user confirmed
  tears; hardware estimator shutdown; no live interception point — see `windows-live-handoff.md` §4e).
  Two-pose rolling scanout warp warps ONE real frame and is NOT frame synthesis. Modern OpenXR APIs (`XR_EXT_frame_synthesis`)
  would apply naturally on a custom OpenXR runtime, not directly on OpenVR DirectMode 009.

### Next steps MUST run on Windows with headset on/connected

1. Build on Windows (`dist/build-windows.ps1`; `cargo build --release -p lens-probe`).
2. Run `target\release\lens-probe.exe` offline (headset on): check built-in vs DLL max diff and
   `model_type` compatibility; confirm `HtcLens` matches real factory calibration.
3. Boot SteamVR on native mode 5 (and mode 1 for non-DSC reference); grep `vrserver.txt` for
   `timing-props` (before/after values of 2001, 2002, 2042, 2043).
4. Headset observations: `lensBackend` `htc` vs `dll` (one at a time); direction-reversal of shear on
   left vs right yaw; speed scaling; check `steamvr` `disableAsync` state in live `steamvr.vrsettings`.
5. Collect HTC baseline logs (`C:\ProgramData\HTC\ViveSoftware\ViveVRRuntime\logs\vrcompositor_*.txt`:
   `VSync to Photons:`, `Photons to VBlank:`, `ATW enabled:`, `ASW enabled:`) and SteamVR
   `vrcompositor.txt` / `vrserver.txt` from our run for side-by-side timing comparison.

### DirectMode 009 Stage-1 prototype with A/B switch (user request 2026-12-23)

User asked to start the 009 component prototype behind an A/B switch like `lensBackend`, so later
iterations improve from live headset findings. Implemented as `vivepro2.directModeBackend` =
`"steamvr"` (default, current `DirectModeAdapter` path) or `"prototype"`.

`DirectMode009Prototype` (`bin/driver-vivevr/src/driver/direct_mode_009.rs`, Windows-only module)
is our own `IVRDriverDirectModeComponent_009` implementation/vtable on `HmdDriver` (cached in
`HmdDriver.direct_mode_009`). Stage-1 design is deliberately **passive/instrumented delegation** to
`real` (the underlying 009 component): all 8 methods forward unchanged, so picture/panel presentation
cannot regress from a half-built presenter. It measures/logs `dm009` events into `vrserver.txt`:
- `GetComponent` logs `DirectMode component request: underlying null=...` for BOTH modes — resolves
  contradiction between old notes (`lighthouse` implementing 009 in `motion-skew-handoff.md` §2 vs
  returning null in `motion-compensation-handoff.md` §13) on the user's live setup.
- `CreateSwapTextureSet` sizes/formats/handles/flags (first 8); per-frame layer counts and frames
  with >2 layers; `flHmdPosePredictionTimeInSecondsFromNow` avg/min/max (in ms); `real.Present` CPU
  duration avg/max; `PostPresent` `nFramesToThrottle`/`nAdditionalFramesToPredict` counters;
  `GetFrameTiming` in/out flags and counters. Window summary every 300 presents (`dm009 window`).
- `syncTexture` is opened via our `SharedTextureCache` (`OpenSharedResource`) and checked for
  `IDXGIKeyedMutex` WITHOUT acquiring its mutex (avoids double-acquire contention with `real.Present`).

Stage-2 decision depends on Windows `vrserver.txt` evidence (must be run with HMD on):
- If `underlying null=false` and `dm009` calls arrive from `vrcompositor`: our 009 vtable IS invoked on
  live path — Stage 2 can hook `SubmitLayer`/`Present` here, and can either keep delegating Present or
  take over warp with two-pose scanout compensation once we know who renders/presents in `real.Present`.
- If `underlying null=true` (likely per handoff §13): SteamVR never gets a driver-owned 009 component
  today — Stage 2 must allocate D3D11 shared swap sets itself, implement `GetNextSwapTextureSetIndex`,
  and present/warp layers itself in `Present` (custom D3D11 render target/swapchain on HMD or DXGI/NVAPI
  DirectMode path), validating on non-DSC mode 1 first (per `WINDOWS.md` DSC latch caution) before DSC 4/5.
