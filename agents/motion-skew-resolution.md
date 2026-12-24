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
Real factory calibration WAS later verified on live VP2 on Windows (2026-12-23, native DLL oracle):
see `windows-live-handoff.md` §4b for corrected schema and results — earlier Linux-only notes had
claimed flat-only schema and no `scale_ratio` effect, which real `scale_ratio=2.0` factory data disproved.

Corrections to Monado's `htc_config` / `HtcLens` verified against native Windows `LibLensDistortion.dll` (2026-12-23):
- `loadJsonStr` (and `HtcLens`) accepts TWO layouts: real factory `{left: <eye record L>, right: <eye record R>}`
  (each record has its own `resolution`, `version`, `model_type`, `scale_ratio`, and only that eye's `left`/`right`
  subkeys populated, other side 0/null) AND flat synthetic root (`resolution`, `center {left,right}`, etc. at root).
  `HtcLens` originally failed on real factory layout (`missing resolution.width`); fixed 2026-12-23 (Windows session).
- Model math: `radial_tangential_prism` uses `r2` and `(x, y)` from ORIGINAL pre-warped coordinates
  for radial, tangential, and prism; `strengthen_high_order` polynomial itself matched (ignores WVR/modify on `distortUV`).
- `scale_ratio` IS used by the DLL as an **integer divisor** (`(u32)scale_ratio`, min 1, for `version` minor >= 7):
  `1.07` truncates to 1 (hence earlier false conclusion that `scale_ratio` has no effect), `2.0` and `2.5` truncate to 2.
  Effective `W,H = res/scale_div`; `r = normalizedRadius / (scale_div * scale)`; `cx = center.x / (W*0.5)`;
  `norm_cx = center.x / W + 0.5`; `distortUV` outer math uses `W-1, H-1` and `norm_cx`.
- Verified on this HMD's real calibration: `project` diff = 0 both eyes; non-sentinel/interior max UV diff
  <= 0.00038; outer corner diffs are DLL sentinel/outlier samples (left sentinel `(-4.9794, 6.6904)`).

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

---

## Dated Outcome 4 record — Route B `2042` scanout-span A/B (2026-12-23 evening, Windows + live VP2)

- **Git HEAD commit:** `f9a4281a2da9b5a14130c0aefdf97743fa7bf0f6` (working tree has UNCOMMITTED local changes on top: `crates/lens-distortion/src/htc.rs` factory per-side schema + integer `scale_div` fix and DLL oracle updates, `bin/lens-probe/src/main.rs` sentinel/interior stats, `bin/driver-vivevr/src/driver/hmd.rs` optional `vivepro2.vsyncToPhotons` / `vivepro2.photonsToVblank` overrides, `dist/resources/settings/default.vrsettings` defaults `-1.0`, `WINDOWS.md` doc line, notes in `agents/*.md`). Not pushed.
- **Installed `driver_viveVR.dll` SHA-256 (used in ALL runs below):** `39E40A69EB46E13BD114A3AF0BB24BFB84C478E7E95B396DECB80DC1E08F5365` at `C:\Program Files\VivePro2-Driver\bin\win64\driver_viveVR.dll`.
- **Run settings (every run):** `vivepro2.resolution = 5` (`4896x2448 @ 120 Hz` DSC, EDID V total 2574, pixel clock 1,543,471,000 Hz), `vivepro2.lensBackend = "htc"` (verified `using built-in pure-Rust HTC lens model` in `vrserver.txt` every run — never fell back to DLL), `directModeBackend = "steamvr"` (`underlying null=true` so SteamVR `vrcompositor` presents via LiquidVR). No per-app overrides added. Mode 5 exact EDID scanout span = `2448 * 4996 / 1543471000 = 0.007923834 s`.

### Final live settings after verification (written while SteamVR fully stopped; currently active for next manual SteamVR start)

Effective `vivepro2` section (with `vsyncToPhotons = 0.0004` and `photonsToVblank = 0.007924` — candidate B from blind2, both `>=0` so driver writes `2001 = 0.0004` and `2042 = 0.007924` explicitly; compositor later updates `2002` to `120.024` from LiquidVR mode):
```json
{
  "basestationPowerManagement": 0,
  "directModeBackend": "steamvr",
  "lensBackend": "htc",
  "micMuted": false,
  "photonsToVblank": 0.007924,
  "resolution": 5,
  "soundBoost": false,
  "volume": 80,
  "volumeLimit": true,
  "volumeLimitPercent": 80,
  "vsyncToPhotons": 0.0004
}
```

Effective `steamvr` section (unchanged from user's pre-existing config — `disableAsync` remains unset in `steamvr`, `disableAsyncCompositor: true`, `motionSmoothing: false`, `showPerfGraph: true`):
```json
{
  "allowSupersampleFiltering": false,
  "analogGain": 1,
  "disableAsyncCompositor": true,
  "enableHomeApp": true,
  "environmentMode": 1,
  "guidedTourPopup_steam-library": true,
  "guidedTourPopup_steam-playspace": true,
  "guidedTourPopup_steamframe-quick-access-menu": true,
  "haveStartedTutorialForNativeChaperoneDriver": true,
  "installID": "13250057484192899872",
  "lastVersionNotice": "2.19.7",
  "lastVersionNoticeDate": "1797033738",
  "motionSmoothing": false,
  "preferredRefreshRate": 120,
  "showAdvancedSettings": true,
  "showMirrorView": false,
  "showPerfGraph": true,
  "supersampleScale": 0.9800000190734863
}
```

To revert timing overrides to previous defaults without reinstalling: with SteamVR stopped, set `vivepro2.vsyncToPhotons` and `vivepro2.photonsToVblank` to `-1.0` (or remove those two keys) in `steamvr.vrsettings`.

### Mechanism established from `vrcompositor.exe` (SteamVR 2.19.7) disassembly (2026-12-23)

- `vrcompositor` reads `2042` (`Prop_SecondsFromPhotonsToVblank_Float`) once at init into timing struct field `this+0x33914` (struct base `this+0x33908`: `[frame_period, 2001, extra, 2042, ...]`).
- When **`2042 > 0`**, `vrcompositor` enables its native **`Late-latched rolling`** path (log string `[Compositor] Late-latched rolling predicted from: %fms to: %fms` at VA `0x1401247d7`): calls `IVRSystem::GetDeviceToAbsoluteTrackingPose` (`vtable +0x60`, slot 12, 80-byte pose struct) twice for 1 HMD pose at `T1` and `T1 + 2042`, passing them to `0x140068390(compositor, ..., pose_begin, pose_end)` — i.e., **two-pose rolling scanout compensation** where `2042` is used as the **scanout time span**.
- When **`2042 = 0`** (`jbe` at `0x140124119`), that branch is skipped. Another branch computes `2001 + 0.5*2042` (`const 0.5` at `0x14029c37c`) in its `Predicting` time.
- Inherited `lighthouse` (OpenHouse wrapping Valve stock display driver) left `2042 = 0.011` s (11 ms). At mode 5's 120 Hz frame period (8.33 ms), an 11 ms scanout span makes the native rolling compensator predict the end-of-scanout pose ~3.1 ms too late, producing wrong per-row warp / shear.
- HTC's own runtime does NOT rely on this SteamVR path: HTC `viveVR` (`1.0.5.4`) uses `IVRDriverDirectModeComponent_007` + display redirect `ViveLH` into HTC `ViveVRCompositor.exe` (which reads `2001`/`2042` from `vive_lh` and computes `2001 + 0.5*2042 + extras` itself, with `vive_lh` leaving `2042 = 0`). HTC `vive_lh` sets `2001 = 1/freq + extra` with `extra` = `0` (modes 0/1/4/5), `0.00297` (mode 2), `0.00332` (mode 3) — matching our `extra_photon_vsync` table — plus `htcvr.SteamVRVsyncToPhotons` (default `0.0`) added in HTC's `driver_viveVR.dll`.

### Wearer A/B and blinded results (all dated 2026-12-23, wearer scoring on 0–3 scale)

| Run / group | `2001` live | `2042` live | Wearer shear | Overlay / menu artifacts reported |
|---|---|---|---|---|
| R0 (`RB-R0-control`) | 0.008333 | 0.011 | shear baseline (~2–3): yaw diagonal stretch, pitch vertical stretch, none at rest | baseline |
| R1 (`RB-R1-2042-0`, unblind) | 0.008333 | 0.0 | 0 ("gone now") | not checked in R1 |
| Blind1 `2042=0.0` (runs 1, 3, 4; random order B,A,B,B,A,A) | 0.008333 | 0.0 | **0, 0, 0** (3/3) | Yes in all 3 |
| Blind1 `2042=0.011` (runs 2, 5, 6) | 0.008333 | 0.011 | **2–3, 2–3, 2–3** | No in runs 5, 6 (n/r in 2) |
| R2b (`RB-R2b-2001-0p0004`) | 0.0004 | 0.011 | **2–3**, stretching | No menu artifacts (first R2 unattended, excluded) |
| R3 (`RB-R3-2042-scanout793`) | 0.008333 | 0.00793 | **1** (barely noticeable) | No menu artifacts |
| R4b (`RB-R4b-2001-0p0004-2042-793`) | 0.0004 | 0.00793 | **0–1** | No menu artifacts (first R4 unobserved, excluded) |
| Blind2 group B (rounds 1, 2, 3; key shuffled, came out B,B,B,A,A,A) | 0.0004 | 0.007924 | **0–1, 0–1, 0–1** (3/3) | Round 1: none. Rounds 2 & 3: artifacts noticed (later described as background tearing around front menu; round 3 also orange perf-graph spikes) |
| Blind2 group A (rounds 4, 5, 6) | 0.008333 | 0.011 | **3 (severe), 3, 3** (3/3) | All 3: background tearing in area behind/around brought-up front menu |

### Verification of loaded settings & frame stats

- Every blind run (`blindB-01`..`06`, and `blind-01`..`06`) passed script assertions that `HtcLens` loaded and that **both** `timing-props after` at Activate and live mid-run `read_props.py` (`IVRProperties.ReadPropertyBatch` via `openvr_api.dll`) matched the assigned group's expected `2001` and `2042` values — zero silent setting failures.
- `frame-timing-probe` CSV in all blind2 runs: `presents=1` on every row (3,120–3,125 rows per 25 s window), `mispresented=0`, `reprojection_flags=0`, net `dropped` delta = 0, `system_time_s` dt median 8.332–8.333 ms (p99 8.442–8.452 ms). So shear removal was NOT caused by dropped-frame or repeated-present count changes.
- `total_render_gpu_ms` > 8.333 ms counts per 25 s window varied run to run without clean group separation: Blind2 B rounds 1–3 = 26, 16, 80 (max GPU 13.09, 10.69, 25.46 ms); A rounds 4–6 = 234, 5, 53 (max GPU 12.75, 9.53, 41.30 ms). E.g. round 5 had only 5 over-budget GPU frames yet wearer reported tearing — overlay tearing is not explained by `total_render_gpu_ms` spikes alone.

### Status of conclusion and limits

1. **`2042` scanout span fix for motion shear: strongly supported (5/5 runs at `2042 ≈ 0.007924` s scored 0–1 shear vs 2–3 or 3 at `0.011` s), including interleaved non-clustered observations.** All of R3, R4b, and blind2 B rounds 1–3 had shear ≤1 while `2042=0.011` runs (including R2b with the SAME `2001=0.0004`) had 2–3 or 3 — isolating `2042` (not `2001`) as the active variable. `2042 = 0` also removed shear (4/4) but disabled SteamVR's native `Late-latched rolling` path and consistently produced overlay artifacts when menu was used in blind1 (3/3).
2. **Limits of blind2 alone:** the computer-shuffled order happened to come out clustered (`B,B,B,A,A,A`), so blind2 in isolation cannot rule out a monotonic session drift; however interleaved earlier runs (R2b at `0.011` -> 2–3, then R3 at `0.00793` -> 1, R4b at `0.00793` -> 0–1, plus blind1's non-monotonic order B,A,B,B,A,A) counter a pure time-trend explanation. Sample size is 3 per group in each blind series — report as strong A/B correlation, not exhaustive across all apps.
3. **Overlay background tearing and perf-graph spikes are NOT solved by `2042=0.007924`:** observed in some runs of BOTH groups in blind2 (rounds 2 & 3 of B reported artifacts; R3 and R4b earlier reported none; 3/3 A rounds reported background tearing when front menu was up). Overlay tearing is not explained by `total_render_gpu_ms` alone.
4. **Environmental overlay factor found in logs:** `XSOverlay.exe` (`...\common\XSOverlay_Beta\...`) and OpenHouse's `openhouse-overlay.exe` connect to `vrcompositor` as external overlays in all runs, with varying `Overlay mips` rebuild counts (blind2 round 1: 4 built, round 3: 203 built, round 5: 163 built). Untested with overlays disabled — overlay processes left running (user's tools). An A/B with overlays closed is an optional next isolation test if user agrees.
5. **Generalized per-mode default (implemented and verified later on 2026-12-23 — supersedes earlier `-1.0`-off note):** all 6 modes' EDID scanout spans were measured live on Windows (cross-checked 3-way: DisplayID Type VII EDID bytes from `ViveDisplayChecker`, `ViveDisplayChecker` AMD fields, and SteamVR LiquidVR mode line — exact pixel clock and H/V total match on every mode). `Mode.scanout_time_s` added to `crates/vive-hid/src/lib.rs`; `photonsToVblank` default `-1.0` now means **auto per-mode `scanout_time_s`** (`>=0` = explicit override, `-2.0` = leave inherited unwritten); `vsyncToPhotons` default set to `0.0004`. Verified with override keys removed from live `steamvr.vrsettings` (`2001=0.0004`, `2042=0.007924` on mode 5). Full table and hashes in `windows-live-handoff.md` §11.

## PR #5 review oracle findings (measured 2026-12-24, native Windows `LibLensDistortion.dll`)

Method: static disassembly (capstone) of `dist/bin/win64/lens-distort/LibLensDistortion.dll` (SHA-256 `5e4528c3…`, byte-identical to the `linux64` copy) plus native `ctypes` calls on this HMD's factory `inhouse_lens_correction` (`version 1.10`, `strengthen_high_order`, `scale_ratio 2.0`). Measured before committing salvaged parts of `XeonDead/VivePro2-Driver` PR #5 (by WorldofShadows). Original PR head reviewed: `e55f2ec`.

- **`loadJsonStr` has a 3rd parameter `mode` (`r8d` → `r13d`).** `mode == 3` (`edi = 3`) replaces `intrinsics` with `intrinsics2` and `grow_for_undistort` with `grow_for_undistort2` ("replace intrinsics by version 3"). `mode = 2` takes the normal version path and returns `0` on real calibration. Baseline's 2-arg Rust FFI left `r8d` undefined. `loadJsonStr` never reads `xmm3`, so PR's 4th argument `scale = 8.0` is ignored.
- **`distortUV` takes 6 args, `getGrowForUndistort` takes 2 args.** Stack reads at `[rsp+0xa0]`/`[rsp+0xa8]` in `distortUV` are the 5th/6th out-pointers (`c1`, `c2`); `getGrowForUndistort` never reads `xmm2` or `r8`. PR's extra `mode = -2_i64`, `scale = 8.0, flags = 0` args are harmless on Win64 but ignored — not salvaged. Verified `cargo test -p lens-distortion -- --include-ignored` (native DLL `matches_lib_lens_distortion_dll`) passes with 3-arg `load_json_str(..., 2)`.
- **`getEnlargeRatio(float*)` returns `(left_er + right_er) * 0.5`** (multiplier constant `0.5`), `rc = 0`. On this HMD calibration = `1.7893`. PR multiplied `GetRecommendedRenderTargetSize` by enlarge ratio by default (`HtcLens` used `max` = `1.79209` → `4386×4386` per eye vs `2448×2448`, ~3.21× pixels). Not salvaged.
- **`getSmartMeshSize` / `getSmartMeshPoints` signatures in PR are correct:** `(int* n0, int* n1)` writes counts (`interior + 176` edge points, cap 3997; max coord `0x98f` = 2447), `(x0, y0, x1, y1)` writes `x/2447.0` and `(2447 - y)/2447.0` (Y pre-flipped). Real calibration gave 2679 points per eye.
- **Smart Distortion left-eye corruption root cause = sentinel UV vertices.** PR's `build_smart_distortion_mesh` checked only `is_finite()`. On real calibration 696/2679 left-eye mesh points produce out-of-`[0,1]` `distortUV` outputs including exact sentinel `(-4.97937, 6.69036)`; right eye had 699 out-of-range vertices with milder values (e.g. `(-0.41, 1.50)`). Barycentric triangles spanning sentinel vertices pull interior UVs outside `[0,1]`. Even on channels where both are in `[0,1]`, a 64×64 grid simulation had max interpolation error 10.8 px (left) / 16.2 px (right) at 2448 px. Not salvaged.
- **Visibility mesh property plumbing confirmed:** `Prop_DisplayHiddenArea_Binary_Start + type*2 + eye` (5100–5105; left standard is 5100 `Prop_DisplayHiddenArea_Binary_Start`), tag `k_unHiddenAreaPropertyTag` = 30, 8 bytes per `HmdVector2_t` — matches `CVRHiddenAreaHelpers` in `a.hpp` / `openvr_driver.h`.
- **PR's circle boundary vs distortion-derived contour (90,000-point grid per eye, 300×300 cell midpoints, compared against `ComputeDistortion` mapping `distort(eye, u, inverse ? 1-v : v)` all RGB in `[0,1]`):**
  - PR's circle (`cx = intrinsic[2]*0.5`, `radius = |cx|+0.5`, `cy = intrinsic[5]*0.5`) covers 90.81% left / 90.10% right visible UV area, ignores focal length/grow/distortion; `phase` π for right eye only permutes vertex order. It left 7,619 (left) / 7,021 (right) out-of-range points unmasked and masked 327 / 275 valid points.
  - Salvaged boundary traces rays from `[0.5,0.5]` (256 angles, 48 coarse steps + 12 bisections, `1/2448` inward margin) to where any RGB `lens.distort` output leaves `[0,1]`. Measured on the same grids in Python before porting to Rust: **0 out-of-range points left unmasked** on either eye, 126 (left) / 128 (right) valid points masked (~17.4% UV area hidden). Ported to `hidden_mesh.rs` with runtime toggle `vivepro2.visibilityMeshes` (default true) and unchanged render-target size; hardware validation still pending.
- **PR's Linux timing note vs Windows blind tests:** PR author reported heavy motion/discomfort on Arch Linux with `2001=0.0004`, `2042≈0.007924` (auto) and relief with `vsyncToPhotons=-1.0` (`2001≈0.011111`), `photonsToVblank=-2.0` (`2042≈0.011`). In Windows blind2 above, group A at `2001=0.008333` / `2042=0.011` scored shear 3/3/3 — the exact higher-photon-to-vblank region that relieved the Linux reporter. Points to platform/compositor differences, so timing defaults were left untouched.
- **Also not salvaged from PR #5:** `SetDisplayEyeToHead` override with hardcoded `HEAD_TO_EYE_DEPTH_METERS = 0.015` Z translation (overrides server default eye-to-head depth without live stock `GetEyeToHeadTransform` A/B), `projectionNegateY` (no-op when `!inverse`), `ComputeDistortion` fallback to pre-flipped input `uv` (kept baseline `StubClient` fallback), `0xCF/0xD0/0xD1` `loadJsonStr` acceptance (kept strict `rc == 0` so `prepare_hmd` falls back to `HtcLens` on invalid calibration), and debug logging / CSV temp exports / debug `CHANGELOG.md`. Salvaged for IPD: `last_ipd = 0` on bridge reconnect so `Prop_UserIpdMeters_Float` is re-pushed from fresh status reports.
