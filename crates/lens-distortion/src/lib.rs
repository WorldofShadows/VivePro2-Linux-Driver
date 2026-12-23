use std::{
	env,
	path::PathBuf,
	result,
	sync::{LazyLock, OnceLock},
};

use champagne::{
	override_import,
	unix::{HostThread, VirtualPeb},
	FinishedPeImage, PeImage,
};
use serde_json::Value;
use tracing::info_span;

#[derive(thiserror::Error, Debug)]
pub enum Error {
	#[error("champagne: {0}")]
	Champagne(#[from] champagne::Error),
	#[error("fatal: {0}")]
	Fatal(&'static str),
	#[error("lens library failed to load: {0}")]
	Load(String),
}
type Result<T, E = Error> = result::Result<T, E>;

macro_rules! ensure {
	($($tt:tt)*) => {
		if !$($tt)* {
			return Err(Error::Fatal(stringify!($($tt)*)))
		}
	};
}

#[derive(Debug)]
pub struct DistortOutput {
	pub red: [f32; 2],
	pub green: [f32; 2],
	pub blue: [f32; 2],
}

#[derive(Debug)]
pub struct LeftRightTopBottom {
	pub left: f32,
	pub right: f32,
	pub top: f32,
	pub bottom: f32,
}

#[derive(Debug, Clone, Copy)]
#[repr(u32)]
pub enum Eye {
	Left = 0,
	Right = 1,
}

pub trait LensClient {
	fn project(&self, eye: Eye) -> Result<LeftRightTopBottom>;
	fn matrix_needs_inversion(&self) -> Result<bool>;
	fn distort(&self, eye: Eye, uv: [f32; 2]) -> Result<DistortOutput>;
	fn set_config(&self, config: Value) -> Result<()>;
	fn get_enlarge_ratio(&self) -> Result<f32>;
	fn hidden_mesh_boundary(&self, eye: Eye) -> Result<Vec<[f32; 2]>>;
	fn smart_mesh_points(&self) -> Result<[Vec<[f32; 2]>; 2]>;
}

pub struct LensLibrary(&'static LensLibraryMethods);
struct LensLibraryMethods {
	init: unsafe extern "win64" fn() -> u32,
	set_resolution: unsafe extern "win64" fn(width: u32, height: u32) -> u32,


	// Modded for correct usage of HTC LensLibray Mesh model.
	load_json_str: unsafe extern "win64" fn(
		str: *const u8,
		len: usize,
		mode: u32,
		scale: f32,
	) -> u32,


	distort_uv: unsafe extern "win64" fn(
		eye: u32,
		color: u32,
		u: f32,
		v: f32,
		c1: *mut f32,
		c2: *mut f32,
		mode: i64, // Addition by CGPT and me
	) -> u32,

	// Modded for correct usage of HTC LensLibray Mesh model.
	grow_for_undistort: unsafe extern "win64" fn(
			eye: u32,
			out: *mut [f32; 4],
			scale: f32,
			flags: u32,
		) -> u32,

	intrinsic: unsafe extern "win64" fn(eye: u32, out: *mut [f32; 9]) -> u32,

	// HTC LDC recommended render target scaling factor.
	get_enlarge_ratio: unsafe extern "win64" fn(
		out: *mut f32,
	) -> u32,

	get_smart_mesh_size: unsafe extern "win64" fn(
		left_count: *mut i32,
		right_count: *mut i32,
	) -> u32,

	get_smart_mesh_points: unsafe extern "win64" fn(
		left_x: *mut f32,
		left_y: *mut f32,
		right_x: *mut f32,
		right_y: *mut f32,
	) -> u32,
}
impl LensLibraryMethods {
	fn new(m: FinishedPeImage) -> Result<Self> {
		let init = unsafe { m.exported_fn("init")? };
		let set_resolution = unsafe { m.exported_fn("setResolution")? };
		let load_json_str = unsafe { m.exported_fn("loadJsonStr")? };
		let distort_uv = unsafe { m.exported_fn("distortUV")? };
		let grow_for_undistort = unsafe { m.exported_fn("getGrowForUndistort")? };
		let intrinsic = unsafe { m.exported_fn("getIntrinsic")? };
		let get_enlarge_ratio = unsafe { m.exported_fn("getEnlargeRatio")? };
		let get_smart_mesh_size = unsafe { m.exported_fn("getSmartMeshSize")? };
		let get_smart_mesh_points = unsafe { m.exported_fn("getSmartMeshPoints")? };

	Ok(Self {
	 init,
	 set_resolution,
	 load_json_str,
	 distort_uv,
	 grow_for_undistort,
	 intrinsic,
	 get_enlarge_ratio,
	 get_smart_mesh_size,
	 get_smart_mesh_points,
		})
	}
	fn init(&self) -> Result<()> {
		ensure!(unsafe { (self.init)() } == 0);
		Ok(())
	}
	fn set_resolution(&self, width: u32, height: u32) -> Result<()> {
		ensure!(unsafe { (self.set_resolution)(width, height) } == 0);
		Ok(())
	}


	fn load_json_str(&self, str: &str) -> Result<()> {
		let result = unsafe {
			(self.load_json_str)(
				str.as_ptr(),
								str.len(),
								2,
						8.0,
			)
		};

		match result {
			0 => tracing::info!(
				"[LDC-DIAG] loadJsonStr: calibration loaded successfully"
			),
			0xcf => tracing::warn!(
				"[LDC-DIAG] loadJsonStr: 0xCF - No intrinsics calibration"
			),
			0xd0 => tracing::warn!(
				"[LDC-DIAG] loadJsonStr: 0xD0 - Invalid intrinsics calibration"
			),
			0xd1 => tracing::warn!(
				"[LDC-DIAG] loadJsonStr: 0xD1 - Using default V2 calibration"
			),
			_ => tracing::error!(
				"[LDC-DIAG] loadJsonStr failed: 0x{:X}",
				result
			),
		}

		ensure!(matches!(result, 0 | 0xcf | 0xd0 | 0xd1));

		Ok(())
	}

	fn grow_for_undistort(&self, eye: Eye) -> Result<[f32; 4]> {
		let mut out = [0.0; 4];
		let result = unsafe {
			(self.grow_for_undistort)(
				eye as u32,
				&mut out,
				8.0,
				0,
			)
		};
		ensure!(result == 0);

		Ok(out)
	}

	fn intrinsic(&self, eye: Eye) -> Result<[f32; 9]> {
		let mut out = [0.0; 9];
		ensure!(unsafe { (self.intrinsic)(eye as u32, &mut out) } == 0);
		Ok(out)
	}

	fn get_enlarge_ratio(&self) -> Result<f32> {
		let mut out = 1.0f32;

		let result = unsafe {
			(self.get_enlarge_ratio)(&mut out)
		};

		ensure!(result == 0);

		Ok(out)
	}

	fn smart_mesh_points(&self) -> Result<[Vec<[f32; 2]>; 2]> {
		const EDGE_POINTS: usize = 176;
		const MAX_POINTS: usize = 3997 + EDGE_POINTS;

		let mut left_count = 0i32;
		let mut right_count = 0i32;

		ensure!(unsafe {
			(self.get_smart_mesh_size)(
				&mut left_count,
				&mut right_count,
			)
		} == 0);

		ensure!(
			(EDGE_POINTS as i32..=MAX_POINTS as i32)
			.contains(&left_count)
		);

		ensure!(
			(EDGE_POINTS as i32..=MAX_POINTS as i32)
			.contains(&right_count)
		);

		// Allocate maximum capacity because the DLL does not
		// receive explicit output buffer lengths.
		let mut lx = vec![f32::NAN; MAX_POINTS];
		let mut ly = vec![f32::NAN; MAX_POINTS];
		let mut rx = vec![f32::NAN; MAX_POINTS];
		let mut ry = vec![f32::NAN; MAX_POINTS];

		ensure!(unsafe {
			(self.get_smart_mesh_points)(
				lx.as_mut_ptr(),
										 ly.as_mut_ptr(),
										 rx.as_mut_ptr(),
										 ry.as_mut_ptr(),
			)
		} == 0);

		lx.truncate(left_count as usize);
		ly.truncate(left_count as usize);
		rx.truncate(right_count as usize);
		ry.truncate(right_count as usize);

		let left: Vec<[f32; 2]> = lx
		.into_iter()
		.zip(ly)
		.map(|(x, y)| [x, y])
		.collect();

		let right: Vec<[f32; 2]> = rx
		.into_iter()
		.zip(ry)
		.map(|(x, y)| [x, y])
		.collect();

		ensure!(left.iter().chain(&right).flatten().all(|v| {
			v.is_finite() && (0.0..=1.0).contains(v)
		}));

		Ok([left, right])
	}



	fn distort_uv(&self, eye: Eye, color: u32, uv: [f32; 2]) -> Result<[f32; 2]> {
		let mut a = 0.0;
		let mut b = 0.0;
		// Original ensure!(unsafe { (self.distort_uv)(eye as u32, color, uv[0], uv[1], &mut a, &mut b) } == 0);
		ensure!(
			unsafe {
				(self.distort_uv)(
					eye as u32,
					color,
					uv[0],
					uv[1],
					&mut a,
					&mut b,
					-2,
				)
			} == 0
		);
		Ok([a, b])
	}
}


static PEB: LazyLock<VirtualPeb> = LazyLock::new(VirtualPeb::new);
static LIBRARY: OnceLock<Result<LensLibraryMethods, String>> = OnceLock::new();

thread_local! {
	static GUEST_THREAD: HostThread<'static> = HostThread::attach(&PEB);
}

fn in_guest<T>(f: impl FnOnce() -> T) -> T {
	GUEST_THREAD.with(|thread| {
		let _entered = thread.enter();
		f()
	})
}

fn load_library() -> Result<LensLibraryMethods> {
	let libs = find_libs()
		.unwrap_or_default()
		.to_str()
		.unwrap_or_default()
		.to_owned();

	for lib in ["ucrtbase.dll", "vcruntime140.dll", "msvcp140.dll"] {
		let _span = info_span!("lib", lib = lib).entered();
		let mut m = PeImage::open(dbg!(format!("{libs}/{lib}")))?;
		m.resolve_imports(override_import, &*PEB)?;
		let m = m.finish()?;
		unsafe {
			m.init_static_tls()?;

			m.init_exceptions()?;
			m.call_ep_if_exists()?;
		}
	}
	{
		let _span = info_span!("opencv_world").entered();
		let mut m = PeImage::open(format!("{libs}/opencv_world346.dll"))?;
		m.resolve_imports(override_import, &*PEB)?;
		let m = m.finish()?;
		unsafe {
			m.init_static_tls()?;

			m.init_exceptions()?;
			m.call_ep_if_exists()?;
		}
	}
	let m = {
		let _span = info_span!("libdistort").entered();
		let mut m = PeImage::open(format!("{libs}/LibLensDistortion.dll"))?;
		m.resolve_imports(override_import, &*PEB)?;
		let m = m.finish()?;
		unsafe {
			m.init_static_tls()?;

			m.init_exceptions()?;
			m.call_ep_if_exists()?;
		}

		// unsafe { exercise_lens(&m)? };
		m
	};

	let m = LensLibraryMethods::new(m)?;
	m.init()?;
	m.set_resolution(2448, 2448)?;
	Ok(m)
}

impl LensLibrary {
	pub fn new() -> Result<Self> {
		match LIBRARY.get_or_init(|| in_guest(load_library).map_err(|e| e.to_string())) {
			Ok(m) => Ok(Self(m)),
			Err(e) => Err(Error::Load(e.clone())),
		}
	}
}
impl LensClient for LensLibrary {

	fn project(&self, eye: Eye) -> Result<LeftRightTopBottom> {
		in_guest(|| {
			static LOG_LEFT: std::sync::Once =
			std::sync::Once::new();
			static LOG_RIGHT: std::sync::Once =
			std::sync::Once::new();

			let mut g = self.0.grow_for_undistort(eye)?;

			// Preserve the original HTC grow values for comparison.
			let raw_grow = g;

			for v in g.iter_mut() {
				*v += 1.0;
			}

			let i = self.0.intrinsic(eye)?;

			let result = LeftRightTopBottom {
				left: (-1.0 - i[2]) * g[0] / i[0],
				right: (1.0 - i[2]) * g[1] / i[0],
				top: (1.0 - i[5]) * g[2] / i[4],
				bottom: (-1.0 - i[5]) * g[3] / i[4],
			};

			let log_once = match eye {
				Eye::Left => &LOG_LEFT,
				Eye::Right => &LOG_RIGHT,
			};

			log_once.call_once(|| {
				tracing::info!(
					"[LDC-DIAG] {:?} GrowForUndistort: 	{:.9}, {:.9}, {:.9}, {:.9}",
						eye,
						raw_grow[0],
						raw_grow[1],
						raw_grow[2],
						raw_grow[3],
				);

				tracing::info!(
					"[LDC-DIAG] {:?} Intrinsics: {:?}",
					eye,
					i,
				);

				tracing::info!(
					"[LDC-DIAG] {:?} center offset in pixel: [{:.9}, {:.9}]",
					eye,
					i[2] * 0.5 * 1224.0,
					i[5] * 0.5 * 1224.0,
				);

				tracing::info!(
					"[LDC-DIAG] {:?} RAW LRTB: [{:.9}, {:.9}, {:.9}, {:.9}]",
					eye,
					result.left,
					result.right,
					result.top,
					result.bottom,
				);
			});

			Ok(result)
		})
}


	fn get_enlarge_ratio(&self) -> Result<f32> {
		in_guest(|| self.0.get_enlarge_ratio())
	}

	fn smart_mesh_points(&self) -> Result<[Vec<[f32; 2]>; 2]> {
		in_guest(|| self.0.smart_mesh_points())
	}

	fn hidden_mesh_boundary(&self, eye: Eye) -> Result<Vec<[f32; 2]>> {
 		   in_guest(|| {
		        let intrinsic = self.0.intrinsic(eye)?;

		        let cx = intrinsic[2] * 0.5;
        		let cy = intrinsic[5] * 0.5;

        		let radius = cx.abs() + 0.5;

        		let phase = match eye {
            			Eye::Left => 0.0,
            			Eye::Right => std::f32::consts::PI,
        		};

		        let mut points = Vec::with_capacity(80);

       			 for n in 0..80 {
            			let angle = n as f32 * 0.07853982 + phase;

				let x = angle.cos() * radius + cx + 0.5;
            			let y = angle.sin() * radius + cy + 0.5;

            			points.push([
                			x.clamp(0.0, 1.0),
                			y.clamp(0.0, 1.0),
            			]);
        		}	

        		Ok(points)
    			})
		}

	fn matrix_needs_inversion(&self) -> Result<bool> {
		let v = self.project(Eye::Left)?;
		Ok(v.top > v.bottom)
	}

	fn distort(&self, eye: Eye, uv: [f32; 2]) -> Result<DistortOutput> {
		in_guest(|| {
			Ok(DistortOutput {
				red: self.0.distort_uv(eye, 2, uv)?,
				green: self.0.distort_uv(eye, 1, uv)?,
				blue: self.0.distort_uv(eye, 0, uv)?,
			})
		})
	}
	fn set_config(&self, config: Value) -> Result<()> {
		let config_str =
		serde_json::to_string(&config).expect("serialization of values should not fail");
		in_guest(|| self.0.load_json_str(&config_str))
	}
}

pub struct StubClient;
impl LensClient for StubClient {
	fn project(&self, eye: Eye) -> Result<LeftRightTopBottom> {
		Ok(match eye {
			Eye::Left => LeftRightTopBottom {
				left: -1.667393,
				right: 0.821432,
				top: -1.116938,
				bottom: 1.122846,
			},
			Eye::Right => LeftRightTopBottom {
				left: -0.822435,
				right: 1.635135,
				top: -1.138235,
				bottom: 1.107449,
			},
		})

	}

	fn get_enlarge_ratio(&self) -> Result<f32> {
		Ok(1.0)
	}

	fn smart_mesh_points(&self) -> Result<[Vec<[f32; 2]>; 2]> {
		Ok([Vec::new(), Vec::new()])
	}
	fn hidden_mesh_boundary(&self, _eye: Eye) -> Result<Vec<[f32; 2]>> {
 		 Ok(Vec::new())
	}
	fn matrix_needs_inversion(&self) -> Result<bool> {
		Ok(true)
	}

	fn distort(&self, _eye: Eye, uv: [f32; 2]) -> Result<DistortOutput> {
		Ok(DistortOutput {
			red: uv,
			green: uv,
			blue: uv,
		})
	}

	fn set_config(&self, _config: Value) -> Result<()> {
		Ok(())
	}
}

pub fn find_libs() -> Option<PathBuf> {
	if let Some(path) = env::var_os("LENS_DISTORT_LIBS") {
		return Some(PathBuf::from(path));
	}
	let mut path = process_path::get_dylib_path()?;
	path.pop();
	path.push("lens-distort");
	Some(path)
}
