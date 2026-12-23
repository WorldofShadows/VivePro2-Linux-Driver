use std::{
	env,
	error::Error,
	fs, io,
	path::{Path, PathBuf},
};

use lens_distortion::{Eye, HtcLens, LensClient, LensLibrary};
use vive_hid::ViveDevice;

fn find_stock_config(serial: Option<&str>) -> io::Result<PathBuf> {
	let program_data = env::var_os("ProgramData")
		.or_else(|| env::var_os("PROGRAMDATA"))
		.ok_or_else(|| {
			io::Error::new(
				io::ErrorKind::NotFound,
				"ProgramData environment variable is not set",
			)
		})?;
	let root = Path::new(&program_data)
		.join("HTC")
		.join("ViveSoftware")
		.join("ViveVRRuntime")
		.join("config")
		.join("vive_lh");
	let mut configs = Vec::new();
	for entry in fs::read_dir(&root)? {
		let entry = entry?;
		if entry.file_type()?.is_dir() {
			let config_path = entry.path().join("Config.json");
			if config_path.is_file() {
				configs.push(config_path);
			}
		}
	}
	configs.sort();
	if let Some(serial) = serial {
		if let Some(config_path) = configs.iter().find(|config_path| {
			fs::read_to_string(config_path)
				.ok()
				.and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
				.is_some_and(|config| {
					config
						.get("device_serial_number")
						.and_then(|serial| serial.as_str())
						.is_some_and(|found| found.eq_ignore_ascii_case(serial))
				})
		}) {
			return Ok(config_path.clone());
		}
	}
	configs.into_iter().next().ok_or_else(|| {
		io::Error::new(
			io::ErrorKind::NotFound,
			format!(
				"no Config.json found in a subdirectory of {}",
				root.display()
			),
		)
	})
}

fn main() -> Result<(), Box<dyn Error>> {
	let device = ViveDevice::open_first()?;
	let config = device.read_config()?;
	let serial = device.read_devsn().ok();
	let stock_path = find_stock_config(serial.as_deref().map(str::trim))?;
	println!("stock calibration: {}", stock_path.display());
	let stock: serde_json::Value = serde_json::from_str(&fs::read_to_string(stock_path)?)?;
	let stock_lens = &stock["inhouse_lens_correction"];
	println!(
		"calibration matches stock Config.json: {}",
		stock_lens == &config.inhouse_lens_correction
	);

	let lens = LensLibrary::new()?;
	lens.set_config(config.inhouse_lens_correction.clone())?;
	let us: Vec<f32> = (0..=10).map(|i| i as f32 / 10.0).collect();
	let vs: Vec<f32> = (0..=10).map(|i| i as f32 / 10.0).collect();
	for eye in [Eye::Left, Eye::Right] {
		let projection = lens.project(eye)?;
		println!("{eye:?} projection: {projection:?}");
		println!("{eye:?} custom distortion grid (red channel u,v), v\\u:");
		print!("    v\\u");
		for &u in &us {
			print!(" {u:6.2}");
		}
		println!();
		for &v in &vs {
			print!("{v:6.2}");
			for &u in &us {
				let d = lens.distort(eye, [u, v])?;
				print!(" ({:.4},{:.4})", d.red[0], d.red[1]);
			}
			println!();
		}
		println!();
	}

	match HtcLens::from_inhouse_json(config.inhouse_lens_correction.clone()) {
		Ok(builtin) => {
			println!("built-in Rust lens model (HtcLens) comparison vs LibLensDistortion.dll:");
			for eye in [Eye::Left, Eye::Right] {
				let p_r = builtin.project(eye)?;
				let p_d = lens.project(eye)?;
				println!(
					"{eye:?} builtin projection (raw): left={} right={} top={} bottom={} (dll diff max={})",
					p_r.left,
					p_r.right,
					p_r.top,
					p_r.bottom,
					(p_r.left - p_d.left)
						.abs()
						.max((p_r.right - p_d.right).abs())
						.max((p_r.top - p_d.top).abs())
						.max((p_r.bottom - p_d.bottom).abs())
				);
				let mut max_diff = 0.0f32;
				let mut max_diff_non_sentinel = 0.0f32;
				let mut max_diff_interior = 0.0f32;
				let mut sentinel_count = 0u32;
				for i in 0..=20 {
					for j in 0..=20 {
						let uv = [i as f32 / 20.0, j as f32 / 20.0];
						let dr = builtin.distort(eye, uv)?;
						let dd = lens.distort(eye, uv)?;
						let mut sample_diff = 0.0f32;
						for (a, b) in [
							(dr.red[0], dd.red[0]),
							(dr.red[1], dd.red[1]),
							(dr.green[0], dd.green[0]),
							(dr.green[1], dd.green[1]),
							(dr.blue[0], dd.blue[0]),
							(dr.blue[1], dd.blue[1]),
						] {
							sample_diff = sample_diff.max((a - b).abs());
						}
						max_diff = max_diff.max(sample_diff);
						let is_sentinel = dd.red[0].abs() > 3.0
							|| dd.red[1].abs() > 3.0
							|| dd.green[0].abs() > 3.0
							|| dd.green[1].abs() > 3.0;
						if is_sentinel {
							sentinel_count += 1;
						} else {
							max_diff_non_sentinel = max_diff_non_sentinel.max(sample_diff);
							if (0.05..=0.95).contains(&uv[0]) && (0.05..=0.95).contains(&uv[1]) {
								max_diff_interior = max_diff_interior.max(sample_diff);
							}
						}
					}
				}
				println!(
					"{eye:?} builtin vs dll max abs distortion diff over 21x21 grid: {max_diff} (non-sentinel max: {max_diff_non_sentinel}, interior [0.05,0.95] max: {max_diff_interior}, dll sentinel/outlier samples: {sentinel_count}/441)"
				);
			}
		}
		Err(err) => println!("built-in Rust lens model failed to load: {err}"),
	}
	Ok(())
}
