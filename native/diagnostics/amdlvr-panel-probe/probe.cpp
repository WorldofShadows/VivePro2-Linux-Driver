#include <windows.h>
#include <d3d11.h>
#include <dxgi1_4.h>
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>
#include <algorithm>

#include "LiquidVR.h"

namespace {

// Vtable slots verified by disassembly of ViveDisplayChecker.exe and vrcompositor.exe
// against this machine's C:\Windows\System32\amdlvr64.dll on 2026-12-23.
// Public ALVR classes come from D:\LiquidVR\inc\LiquidVR.h (AMD LiquidVR SDK header).
template <typename Ret, typename... Args>
Ret vcall(void* obj, size_t slot, Args... args) {
	using Fn = Ret(__fastcall*)(void*, Args...);
	void** vtable = *reinterpret_cast<void***>(obj);
	return reinterpret_cast<Fn>(vtable[slot])(obj, args...);
}

uint32_t release_iface(void* p) {
	return p ? vcall<uint32_t>(p, 2) : 0;
}

void add_ref_iface(void* p) {
	if (p) vcall<uint32_t>(p, 1);
}

// ALVRDisplayMode: 0x58 (88) bytes, offsets verified against ViveDisplayChecker printf calls.
struct AlvrDisplayMode {
	uint32_t sourceW;        // 0x00
	uint32_t sourceH;        // 0x04
	uint64_t pixelClockKHz;  // 0x08
	uint32_t hActive;        // 0x10
	uint32_t hBlank;         // 0x14
	uint32_t hSyncOffset;    // 0x18
	uint32_t hSyncWidth;     // 0x1c
	uint8_t  hPosPolarity;   // 0x20
	uint32_t vActive;        // 0x24
	uint32_t vBlank;         // 0x28
	uint32_t vSyncOffset;    // 0x2c
	uint32_t vSyncWidth;     // 0x30
	uint8_t  vPosPolarity;   // 0x34
	uint32_t colorDepth;     // 0x38
	uint32_t pixelEncoding;  // 0x3c
	uint8_t  scalingEnabled; // 0x40
	uint32_t destW;          // 0x44
	uint32_t destH;          // 0x48
	int32_t  offsetX;        // 0x4c
	int32_t  offsetY;        // 0x50
	uint32_t flag;           // 0x54
};
static_assert(sizeof(AlvrDisplayMode) == 0x58, "AlvrDisplayMode size mismatch");
static_assert(offsetof(AlvrDisplayMode, pixelClockKHz) == 0x08);
static_assert(offsetof(AlvrDisplayMode, hActive) == 0x10);
static_assert(offsetof(AlvrDisplayMode, hBlank) == 0x14);
static_assert(offsetof(AlvrDisplayMode, hSyncOffset) == 0x18);
static_assert(offsetof(AlvrDisplayMode, hSyncWidth) == 0x1c);
static_assert(offsetof(AlvrDisplayMode, vActive) == 0x24);
static_assert(offsetof(AlvrDisplayMode, vBlank) == 0x28);
static_assert(offsetof(AlvrDisplayMode, vSyncOffset) == 0x2c);
static_assert(offsetof(AlvrDisplayMode, vSyncWidth) == 0x30);
static_assert(offsetof(AlvrDisplayMode, flag) == 0x54);

// PresentableSurfaceDesc: 0x14 (20) bytes of 5 uint32 fields.
struct PresentSurfaceDesc {
	uint32_t format;       // 0x00 = ALVR_FORMAT_R8G8B8A8_UNORM (28)
	uint32_t surfaceFlags; // 0x04 = SHADER_INPUT(1)|SHADER_OUTPUT(2)|RENDER_TARGET(4) = 7
	uint32_t apiSupport;   // 0x08 = ALVR_RESOURCE_API_D3D11 (1<<1 = 2)
	uint32_t field3;       // 0x0c = 0
	uint32_t field4;       // 0x10 = 0
};
static_assert(sizeof(PresentSurfaceDesc) == 0x14, "PresentSurfaceDesc size mismatch");

double qpc_seconds(LARGE_INTEGER freq) {
	LARGE_INTEGER q;
	QueryPerformanceFrequency(&freq);
	QueryPerformanceCounter(&q);
	return static_cast<double>(q.QuadPart) / static_cast<double>(freq.QuadPart);
}

void print_hex_prefix(const std::vector<uint8_t>& data, size_t n) {
	size_t count = (std::min)(n, data.size());
	for (size_t i = 0; i < count; ++i) printf("%02x", data[i]);
}

} // namespace

int main(int argc, char** argv) {
	setvbuf(stdout, nullptr, _IONBF, 0);
	double run_seconds = 4.0;
	double warmup_seconds = 3.0;
	bool no_present = false;
	for (int i = 1; i < argc; ++i) {
		std::string a = argv[i];
		if (a == "--seconds" && i + 1 < argc) run_seconds = std::atof(argv[++i]);
		else if (a == "--warmup" && i + 1 < argc) warmup_seconds = std::atof(argv[++i]);
		else if (a == "--no-present") no_present = true;
	}
	if (warmup_seconds < 0 || warmup_seconds > 15) warmup_seconds = 3.0;
	if (run_seconds <= 0) run_seconds = 4.0;
	if (run_seconds > 30) run_seconds = 30;

	printf("amdlvr-panel-probe starting (SteamVR must be fully stopped; VIVE Runtime Service disabled/stopped).\n");
	fflush(stdout);

	HMODULE hLvr = LoadLibraryA("amdlvr64.dll");
	if (!hLvr) {
		printf("FAIL LoadLibraryA(amdlvr64.dll): win32 error %lu\n", GetLastError());
		return 2;
	}
	auto fnQueryVer = reinterpret_cast<ALVRQueryVersion_Fn>(GetProcAddress(hLvr, "ALVRQueryVersion"));
	auto fnDisplayInit = reinterpret_cast<ALVRInit_Fn>(GetProcAddress(hLvr, "ALVRDisplayInit"));
	auto fnAlvrInit = reinterpret_cast<ALVRInit_Fn>(GetProcAddress(hLvr, "ALVRInit"));
	if (!fnDisplayInit || !fnAlvrInit) {
		printf("FAIL missing exports ALVRDisplayInit/ALVRInit\n");
		return 2;
	}
	if (fnQueryVer) {
		uint64_t ver = 0;
		int r = fnQueryVer(&ver);
		printf("ALVRQueryVersion ret=%d raw=0x%llx (major=%llu minor=%llu release=%llu build=%llu)\n",
			r, (unsigned long long)ver,
			(unsigned long long)(ver >> 48), (unsigned long long)((ver >> 32) & 0xffff),
			(unsigned long long)((ver >> 16) & 0xffff), (unsigned long long)(ver & 0xffff));
	}

	void* displayFactory = nullptr;
	const uint64_t version11 = (1ull << 48) | (11ull << 16);
	int ret = fnDisplayInit(version11, &displayFactory);
	printf("ALVRDisplayInit(1.0.11.0) ret=%d factory=%p\n", ret, displayFactory);
	if (ret != ALVR_OK || !displayFactory) {
		printf("FAIL ALVRDisplayInit\n");
		return 3;
	}

	void* alvrFactoryRaw = nullptr;
	ret = fnAlvrInit(version11, &alvrFactoryRaw);
	printf("ALVRInit(1.0.11.0) ret=%d factory=%p\n", ret, alvrFactoryRaw);
	if (ret != ALVR_OK || !alvrFactoryRaw) {
		printf("FAIL ALVRInit\n");
		return 3;
	}
	ALVRFactory* alvrFactory = reinterpret_cast<ALVRFactory*>(alvrFactoryRaw);

	void* manager = nullptr;
	ret = vcall<int32_t>(displayFactory, 0, (void*)nullptr, &manager);
	printf("displayFactory->CreateManager(NULL, &manager) slot0 ret=%d manager=%p\n", ret, manager);
	if (ret != ALVR_OK || !manager) {
		printf("FAIL CreateManager\n");
		return 4;
	}

	void* enumerator = nullptr;
	ret = vcall<int32_t>(manager, 9, uint32_t{2}, &enumerator);
	printf("manager->EnumerateDisplays(visibility=2 hidden, &enum) slot9 ret=%d enum=%p\n", ret, enumerator);
	if (ret != ALVR_OK || !enumerator) {
		printf("FAIL EnumerateDisplays\n");
		release_iface(manager);
		return 4;
	}

	struct DisplayCandidate {
		void* info;
		uint64_t sessionId;
		uint64_t luidRaw;
		std::vector<uint8_t> edid;
	};
	std::vector<DisplayCandidate> candidates;
	for (int idx = 0; idx < 32; ++idx) {
		void* info = nullptr;
		vcall<void>(enumerator, 4, &info);
		if (!info) break;
		uint64_t sessionId = vcall<uint64_t>(info, 3);
		uint32_t edidSize = 0;
		int r1 = vcall<int32_t>(info, 5, &edidSize, (void*)nullptr);
		std::vector<uint8_t> edid;
		if (edidSize > 0 && edidSize <= 65536) {
			edid.resize(edidSize);
			int r2 = vcall<int32_t>(info, 5, &edidSize, edid.data());
			(void)r2;
		}
		uint8_t adapterInfo[16] = {0};
		int ar = vcall<int32_t>(info, 6, adapterInfo);
		(void)ar;
		uint64_t luidRaw = 0;
		std::memcpy(&luidRaw, adapterInfo, 8);

		bool isVive = false;
		std::string edidText(edid.begin(), edid.end());
		if (edidText.find("VIVE") != std::string::npos) isVive = true;
		printf("candidate #%d: info=%p session=%llu getEdidFirstRet=%d edidSize=%u luidRaw=0x%llx isVive=%d edid16=",
			(int)candidates.size(), info, (unsigned long long)sessionId, r1, edidSize,
			(unsigned long long)luidRaw, isVive ? 1 : 0);
		print_hex_prefix(edid, 16);
		printf("\n");
		candidates.push_back({info, sessionId, luidRaw, edid});
	}

	int chosenIdx = -1;
	for (size_t i = 0; i < candidates.size(); ++i) {
		std::string edidText(candidates[i].edid.begin(), candidates[i].edid.end());
		if (edidText.find("VIVE") != std::string::npos) { chosenIdx = (int)i; break; }
	}
	if (chosenIdx < 0 && !candidates.empty()) chosenIdx = 0;
	if (chosenIdx < 0) {
		printf("FAIL no display candidates enumerated\n");
		release_iface(enumerator);
		release_iface(manager);
		return 5;
	}

	DisplayCandidate chosen = candidates[chosenIdx];
	for (size_t i = 0; i < candidates.size(); ++i) release_iface(candidates[i].info);
	release_iface(enumerator);
	printf("Chosen candidate session=%llu\n", (unsigned long long)chosen.sessionId);

	IDXGIAdapter* dxgiAdapter = nullptr;
	if (chosen.luidRaw != 0) {
		IDXGIFactory1* factory1 = nullptr;
		if (SUCCEEDED(CreateDXGIFactory1(__uuidof(IDXGIFactory1), reinterpret_cast<void**>(&factory1)))) {
			IDXGIFactory4* factory4 = nullptr;
			if (SUCCEEDED(factory1->QueryInterface(__uuidof(IDXGIFactory4), reinterpret_cast<void**>(&factory4)))) {
				LUID luid;
				std::memcpy(&luid, &chosen.luidRaw, sizeof(luid));
				HRESULT hr = factory4->EnumAdapterByLuid(luid, __uuidof(IDXGIAdapter), reinterpret_cast<void**>(&dxgiAdapter));
				printf("EnumAdapterByLuid hr=0x%08lx adapter=%p\n", hr, dxgiAdapter);
				factory4->Release();
			}
			factory1->Release();
		}
	}

	ID3D11Device* d3dDevice = nullptr;
	ID3D11DeviceContext* d3dCtx = nullptr;
	D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_0};
	D3D_FEATURE_LEVEL chosenLevel = D3D_FEATURE_LEVEL_11_0;
	if (dxgiAdapter) {
		DXGI_ADAPTER_DESC ad{};
		if (SUCCEEDED(dxgiAdapter->GetDesc(&ad))) {
			printf("Adapter vendorId=0x%x deviceId=0x%x desc=%ls\n", ad.VendorId, ad.DeviceId, ad.Description);
		}
	}
	HRESULT dhr = D3D11CreateDevice(dxgiAdapter, dxgiAdapter ? D3D_DRIVER_TYPE_UNKNOWN : D3D_DRIVER_TYPE_HARDWARE,
		nullptr, D3D11_CREATE_DEVICE_BGRA_SUPPORT, levels, 1, D3D11_SDK_VERSION,
		&d3dDevice, &chosenLevel, &d3dCtx);
	printf("D3D11CreateDevice hr=0x%08lx device=%p ctx=%p\n", dhr, d3dDevice, d3dCtx);
	if (dxgiAdapter) dxgiAdapter->Release();
	if (FAILED(dhr) || !d3dDevice || !d3dCtx) {
		printf("FAIL D3D11CreateDevice\n");
		release_iface(manager);
		return 6;
	}

	ALVRDeviceExD3D11* deviceEx = nullptr;
	int dr = alvrFactory->CreateALVRDeviceExD3D11(d3dDevice, nullptr, &deviceEx);
	printf("CreateALVRDeviceExD3D11 ret=%d deviceEx=%p\n", dr, deviceEx);
	if (dr != ALVR_OK || !deviceEx) {
		printf("FAIL CreateALVRDeviceExD3D11\n");
		d3dCtx->Release();
		d3dDevice->Release();
		release_iface(manager);
		return 6;
	}

	void* display = nullptr;
	ret = vcall<int32_t>(manager, 10, chosen.sessionId, &display);
	printf("manager->CreateHiddenDisplay(session, &display) slot10 ret=%d display=%p\n", ret, display);
	if (ret != ALVR_OK || !display) {
		printf("FAIL CreateHiddenDisplay\n");
		deviceEx->Release();
		d3dCtx->Release();
		d3dDevice->Release();
		release_iface(manager);
		return 7;
	}

	uint32_t openDesc[4] = {0, 0, 0, 0};
	ret = vcall<int32_t>(display, 9, deviceEx, openDesc);
	printf("display->Open(deviceEx, &desc=0) slot9 ret=%d\n", ret);
	if (ret != ALVR_OK) {
		printf("FAIL Open (refusing present); cleaning up.\n");
		release_iface(display);
		deviceEx->Release();
		d3dCtx->Release();
		d3dDevice->Release();
		release_iface(manager);
		return 9;
	}

	AlvrDisplayMode mode = {};
	ret = vcall<int32_t>(display, 11, &mode);
	uint64_t hTotal = (uint64_t)mode.hActive + mode.hBlank;
	uint64_t vTotal = (uint64_t)mode.vActive + mode.vBlank;
	printf("display->GetDisplayMode slot11 ret=%d\n", ret);
	printf("  source %ux%u, pixelClockKHz=%llu, refreshFromPc=%.6f Hz\n",
		mode.sourceW, mode.sourceH, (unsigned long long)mode.pixelClockKHz,
		(double)mode.pixelClockKHz * 1000.0 / (double)(hTotal * vTotal));
	printf("  H active=%u blank=%u syncOffset=%u syncWidth=%u pol=%u -> Htotal=%llu\n",
		mode.hActive, mode.hBlank, mode.hSyncOffset, mode.hSyncWidth, (unsigned)mode.hPosPolarity, (unsigned long long)hTotal);
	printf("  V active=%u blank=%u syncOffset=%u syncWidth=%u pol=%u -> Vtotal=%llu\n",
		mode.vActive, mode.vBlank, mode.vSyncOffset, mode.vSyncWidth, (unsigned)mode.vPosPolarity, (unsigned long long)vTotal);
	double pcHz = (double)mode.pixelClockKHz * 1000.0;
	double scanoutS = (pcHz > 0 && vTotal > 0) ? ((double)mode.vActive * (double)hTotal / pcHz) : 0.0;
	printf("  EDID-type scanout span (vActive*hTotal/pc) = %.9f s (%.4f ms), Flag=0x%x\n", scanoutS, scanoutS * 1000.0, mode.flag);

	bool layoutSane = (ret == ALVR_OK && mode.sourceW == mode.hActive && mode.sourceH == mode.vActive &&
		mode.pixelClockKHz > 100000 && mode.hBlank > 0 && mode.vBlank > 0);
	printf("GetDisplayMode layout sanity check: %s\n", layoutSane ? "PASS" : "FAIL");

	if (!layoutSane) {
		printf("Aborting before surfaces/present due to mode struct mismatch.\n");
		release_iface(display);
		deviceEx->Release();
		d3dCtx->Release();
		d3dDevice->Release();
		release_iface(manager);
		return 8;
	}

	ALVRFence* fence = nullptr;
	int fr = deviceEx->CreateFence(&fence);
	printf("deviceEx->CreateFence ret=%d fence=%p\n", fr, fence);
	if (fr != ALVR_OK || !fence) {
		printf("FAIL CreateFence\n");
		release_iface(display);
		deviceEx->Release();
		d3dCtx->Release();
		d3dDevice->Release();
		release_iface(manager);
		return 9;
	}

	PresentSurfaceDesc presentDesc{28u, 7u, 2u, 0u, 0u};
	ALVRSurface* surfaces[2] = {nullptr, nullptr};
	ID3D11RenderTargetView* rtvs[2] = {nullptr, nullptr};
	ID3D11Device* renderDevice = nullptr;
	ID3D11DeviceContext* renderCtx = nullptr;
	bool surfacesOk = true;
	for (int i = 0; i < 2; ++i) {
		ret = vcall<int32_t>(display, 13, &presentDesc, &surfaces[i]);
		printf("display->CreatePresentableSurface #%d slot13 ret=%d surface=%p\n", i, ret, surfaces[i]);
		if (ret != ALVR_OK || !surfaces[i]) { surfacesOk = false; break; }
		ALVRResourceD3D11 res{nullptr};
		int gr = surfaces[i]->GetApiResource(ALVR_RENDER_API_D3D11, &res);
		printf("  surface->GetApiResource(D3D11=1) ret=%d ID3D11Resource=%p\n", gr, res.pResource);
		if (gr != ALVR_OK || !res.pResource) { surfacesOk = false; break; }
		res.pResource->GetDevice(&renderDevice);
		printf("  resource owner ID3D11Device=%p (our D3D device=%p, match=%d)\n", renderDevice, d3dDevice, renderDevice == d3dDevice ? 1 : 0);
		if (!renderDevice) { surfacesOk = false; break; }
		renderDevice->GetImmediateContext(&renderCtx);
		ID3D11Texture2D* tex = nullptr;
		HRESULT qhr = res.pResource->QueryInterface(__uuidof(ID3D11Texture2D), reinterpret_cast<void**>(&tex));
		if (SUCCEEDED(qhr) && tex) {
			D3D11_TEXTURE2D_DESC td{};
			tex->GetDesc(&td);
			printf("  texture desc: %ux%u fmt=%u mip=%u sampleCount=%u bind=0x%x misc=0x%x colorDepth=%u pixelEnc=%u\n",
				td.Width, td.Height, (unsigned)td.Format, td.MipLevels, td.SampleDesc.Count, td.BindFlags, td.MiscFlags, mode.colorDepth, mode.pixelEncoding);
			tex->Release();
		}
		D3D11_RENDER_TARGET_VIEW_DESC rtvDesc{};
		rtvDesc.Format = DXGI_FORMAT_R8G8B8A8_UNORM;
		rtvDesc.ViewDimension = D3D11_RTV_DIMENSION_TEXTURE2D;
		rtvDesc.Texture2D.MipSlice = 0;
		HRESULT rhr = renderDevice->CreateRenderTargetView(res.pResource, &rtvDesc, &rtvs[i]);
		printf("  CreateRenderTargetView (on resource owner device) hr=0x%08lx rtv=%p\n", rhr, rtvs[i]);
		if (renderCtx) renderCtx->Release();
		renderCtx = nullptr;
		if (renderDevice) { renderDevice->Release(); renderDevice = nullptr; }
		if (FAILED(rhr) || !rtvs[i]) { surfacesOk = false; break; }
	}
	// Use first surface's owning device/context for rendering all present surfaces.
	if (surfacesOk) {
		ALVRResourceD3D11 res0{nullptr};
		surfaces[0]->GetApiResource(ALVR_RENDER_API_D3D11, &res0);
		res0.pResource->GetDevice(&renderDevice);
		renderDevice->GetImmediateContext(&renderCtx);
		printf("Shared render context for loop: device=%p ctx=%p (renderDevice ref kept until cleanup)\n", renderDevice, renderCtx);
	}

	HANDLE vsyncEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
	bool vsyncEnabled = false;
	if (vsyncEvent) {
		ret = vcall<int32_t>(display, 21, vsyncEvent, uint32_t{0}, uint8_t{1});
		printf("display->SetOsEventOnVsync(event, 0, true) slot21 ret=%d\n", ret);
		vsyncEnabled = (ret == ALVR_OK);
	}

	int presentErrors = 0, vsyncTimeouts = 0, fenceTimeouts = 0;
	uint32_t firstErrs[8] = {0};
	int firstErrCount = 0;
	std::vector<double> vsyncIntervalsMs;
	std::vector<double> presentCallMs;
	LARGE_INTEGER qpf{};
	QueryPerformanceFrequency(&qpf);

	if (no_present) {
		printf("--no-present: skipped Present loop (Open, GetDisplayMode and surface creation verified above).\n");
	}
	if (surfacesOk && !no_present) {
		const float palette[6][4] = {
			{0.25f, 0.0f, 0.0f, 1.0f},
			{0.0f, 0.25f, 0.0f, 1.0f},
			{0.0f, 0.0f, 0.25f, 1.0f},
			{0.25f, 0.25f, 0.0f, 1.0f},
			{0.0f, 0.25f, 0.25f, 1.0f},
			{0.25f, 0.0f, 0.25f, 1.0f},
		};
		const char* paletteNames[6] = {"Red", "Green", "Blue", "Yellow", "Cyan", "Magenta"};
		const float blackWarm[4] = {0.0f, 0.0f, 0.0f, 1.0f};
		uint64_t warmFrame = 0;
		double tWarm0 = qpc_seconds(qpf);
		printf("Starting %.1f s black warm-up phase (continuously presenting black)...\n", warmup_seconds);
		while ((qpc_seconds(qpf) - tWarm0) < warmup_seconds) {
			int idx = (int)(warmFrame & 1u);
			renderCtx->ClearRenderTargetView(rtvs[idx], blackWarm);
			renderCtx->Flush();
			int pr = vcall<int32_t>(display, 15, surfaces[idx], uint32_t{1}, fence);
			if (pr != ALVR_OK) ++presentErrors;
			if (vsyncEnabled) {
				DWORD w = WaitForSingleObject(vsyncEvent, 50);
				if (w == WAIT_OBJECT_0) ResetEvent(vsyncEvent);
				else ++vsyncTimeouts;
			}
			if (fence) fence->Wait(20);
			++warmFrame;
		}
		printf("Black warm-up done: warmFrames=%llu, presentErrors so far=%d, vsyncTimeouts so far=%d.\n",
			(unsigned long long)warmFrame, presentErrors, vsyncTimeouts);
		int lastColorIdx = -1;
		double tStart = qpc_seconds(qpf);
		double tLastVsync = 0;
		uint64_t frame = 0;
		printf("Starting %.1f s present loop on current HMD mode (no modeset performed)...\n", run_seconds);
		fflush(stdout);
		while ((qpc_seconds(qpf) - tStart) < run_seconds) {
			int idx = (int)(frame & 1u);
			double t0 = qpc_seconds(qpf);
			int colorIdx = (int)(t0 - tStart);
			if (colorIdx > 5) colorIdx = 5;
		if (colorIdx != lastColorIdx) {
			lastColorIdx = colorIdx;
			printf("  [color change] t_rel=%.3f s color=%s (frame %llu)\n", (qpc_seconds(qpf) - tStart), paletteNames[colorIdx], (unsigned long long)frame);
		}
		renderCtx->ClearRenderTargetView(rtvs[idx], palette[colorIdx]);
			renderCtx->Flush();
			double tCall0 = qpc_seconds(qpf);
			int pr = vcall<int32_t>(display, 15, surfaces[idx], uint32_t{1}, fence);
			double tCall1 = qpc_seconds(qpf);
			presentCallMs.push_back((tCall1 - tCall0) * 1000.0);
			if (pr != ALVR_OK) {
				++presentErrors;
				if (firstErrCount < 8) firstErrs[firstErrCount++] = (uint32_t)pr;
			}
			if (vsyncEnabled) {
				DWORD w = WaitForSingleObject(vsyncEvent, 50);
				double tV = qpc_seconds(qpf);
				if (w == WAIT_OBJECT_0) {
					ResetEvent(vsyncEvent);
					if (tLastVsync > 0) vsyncIntervalsMs.push_back((tV - tLastVsync) * 1000.0);
					tLastVsync = tV;
				} else {
					++vsyncTimeouts;
				}
			}
			if (fence && fr == ALVR_OK) {
				int wr = fence->Wait(20);
				if (wr != ALVR_OK) ++fenceTimeouts;
			}
			++frame;
			if ((qpc_seconds(qpf) - t0) < 0.002) {
				// Avoid spinning if no vsync synchronization is available at all.
				if (!vsyncEnabled) Sleep(6);
			}
		}
		printf("Present loop finished: frames=%llu presentErrors=%d vsyncTimeouts=%d fenceTimeouts=%d\n",
			(unsigned long long)frame, presentErrors, vsyncTimeouts, fenceTimeouts);
		if (firstErrCount > 0) {
			printf("First present error codes:");
			for (int i = 0; i < firstErrCount; ++i) printf(" %u", firstErrs[i]);
			printf("\n");
		}
		if (vsyncIntervalsMs.size() >= 10) {
			std::sort(vsyncIntervalsMs.begin(), vsyncIntervalsMs.end());
			size_t n = vsyncIntervalsMs.size();
			double sum = 0;
			for (double v : vsyncIntervalsMs) sum += v;
			double meanMs = sum / n;
			printf("Vsync intervals (n=%zu): min=%.3f p5=%.3f p50=%.3f p95=%.3f max=%.3f mean=%.3f ms -> median rate %.3f Hz\n",
				n, vsyncIntervalsMs[0], vsyncIntervalsMs[n/20], vsyncIntervalsMs[n/2],
				vsyncIntervalsMs[(n*95)/100], vsyncIntervalsMs[n-1], meanMs, 1000.0 / vsyncIntervalsMs[n/2]);
		}
		if (presentCallMs.size() >= 10) {
			std::sort(presentCallMs.begin(), presentCallMs.end());
			size_t n = presentCallMs.size();
			printf("Present call CPU ms (n=%zu): p50=%.3f p95=%.3f max=%.3f\n",
				n, presentCallMs[n/2], presentCallMs[(n*95)/100], presentCallMs[n-1]);
		}

		const float black[4] = {0.0f, 0.0f, 0.0f, 1.0f};
		for (int i = 0; i < 4; ++i) {
			renderCtx->ClearRenderTargetView(rtvs[i & 1], black);
			renderCtx->Flush();
			vcall<int32_t>(display, 15, surfaces[i & 1], uint32_t{1}, fence);
			fence->Wait(20);
			if (vsyncEnabled) {
				WaitForSingleObject(vsyncEvent, 50);
				ResetEvent(vsyncEvent);
			}
		}
		printf("Presented black cleanup frames.\n");
	}

	if (vsyncEvent) {
		ret = vcall<int32_t>(display, 21, (void*)nullptr, uint32_t{0}, uint8_t{0});
		printf("SetOsEventOnVsync(NULL, 0, false) best-effort disable ret=%d\n", ret);
	}
	for (int i = 0; i < 2; ++i) {
		if (rtvs[i]) rtvs[i]->Release();
		if (surfaces[i]) surfaces[i]->Release();
	}
	release_iface(display);
	if (vsyncEvent) CloseHandle(vsyncEvent);
	if (renderCtx) renderCtx->Release();
	if (renderDevice) renderDevice->Release();
	deviceEx->Release();
	d3dCtx->Release();
	d3dDevice->Release();
	release_iface(manager);
	printf("Cleanup complete; probe exiting.\n");
	return surfacesOk ? 0 : 10;
}
