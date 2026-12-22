use std::collections::VecDeque;

const MAX_PENDING_FRAMES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PresentedFrame {
	pub id: u64,
	pub generation: u64,
	pub layers: u32,
	pub sync_texture: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FrameTiming {
	pub presents: u32,
	pub mispresented: u32,
	pub dropped: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AccountingSnapshot {
	pub present_calls: u64,
	pub submitted_layers: u64,
	pub empty_presents: u64,
	pub observed_frame_presents: u64,
	pub observed_mispresents: u64,
	pub observed_dropped: u64,
	pub discarded_pending_frames: u64,
	pub pending_frames: usize,
	pub generation: u64,
	pub motion_flags: u32,
	pub frames_to_throttle: u32,
	pub additional_frames_to_predict: u32,
}

#[derive(Debug, Default)]
pub struct PresentationAccounting {
	next_frame_id: u64,
	generation: u64,
	queued_layers: u32,
	pending: VecDeque<PresentedFrame>,
	present_calls: u64,
	submitted_layers: u64,
	empty_presents: u64,
	observed_frame_presents: u64,
	observed_mispresents: u64,
	observed_dropped: u64,
	discarded_pending_frames: u64,
	motion_flags: u32,
	frames_to_throttle: u32,
	additional_frames_to_predict: u32,
}

impl PresentationAccounting {
	pub fn submit_layer(&mut self) {
		self.queued_layers = self.queued_layers.saturating_add(1);
		self.submitted_layers = self.submitted_layers.saturating_add(1);
	}

	pub fn present(&mut self, sync_texture: u64) -> Option<PresentedFrame> {
		self.present_calls = self.present_calls.saturating_add(1);
		if self.queued_layers == 0 {
			self.empty_presents = self.empty_presents.saturating_add(1);
			return None;
		}
		let frame = PresentedFrame {
			id: self.next_frame_id,
			generation: self.generation,
			layers: std::mem::take(&mut self.queued_layers),
			sync_texture,
		};
		self.next_frame_id = self.next_frame_id.wrapping_add(1);
		self.pending.push_back(frame);
		if self.pending.len() > MAX_PENDING_FRAMES {
			self.pending.pop_front();
			self.discarded_pending_frames = self.discarded_pending_frames.saturating_add(1);
		}
		Some(frame)
	}

	pub fn observe_timing(&mut self, timing: FrameTiming) -> Option<PresentedFrame> {
		self.observed_frame_presents = self
			.observed_frame_presents
			.saturating_add(timing.presents as u64);
		self.observed_mispresents = self
			.observed_mispresents
			.saturating_add(timing.mispresented as u64);
		self.observed_dropped = self.observed_dropped.saturating_add(timing.dropped as u64);
		self.pending.pop_front()
	}

	pub fn post_present(&mut self, frames_to_throttle: u32, additional_frames_to_predict: u32) {
		self.frames_to_throttle = frames_to_throttle;
		self.additional_frames_to_predict = additional_frames_to_predict;
	}

	pub fn set_motion_flags(&mut self, flags: u32) {
		self.motion_flags = flags;
	}

	pub fn reset_history(&mut self) {
		self.queued_layers = 0;
		self.discarded_pending_frames = self
			.discarded_pending_frames
			.saturating_add(self.pending.len() as u64);
		self.pending.clear();
		self.generation = self.generation.wrapping_add(1);
	}

	pub fn snapshot(&self) -> AccountingSnapshot {
		AccountingSnapshot {
			present_calls: self.present_calls,
			submitted_layers: self.submitted_layers,
			empty_presents: self.empty_presents,
			observed_frame_presents: self.observed_frame_presents,
			observed_mispresents: self.observed_mispresents,
			observed_dropped: self.observed_dropped,
			discarded_pending_frames: self.discarded_pending_frames,
			pending_frames: self.pending.len(),
			generation: self.generation,
			motion_flags: self.motion_flags,
			frames_to_throttle: self.frames_to_throttle,
			additional_frames_to_predict: self.additional_frames_to_predict,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn accounts_layers_presents_and_timing() {
		let mut accounting = PresentationAccounting::default();
		assert_eq!(accounting.present(0), None);
		accounting.submit_layer();
		accounting.submit_layer();
		let frame = accounting.present(42).expect("queued frame");
		assert_eq!(frame.layers, 2);
		assert_eq!(frame.sync_texture, 42);
		assert_eq!(accounting.snapshot().pending_frames, 1);
		accounting.set_motion_flags(0x100);
		accounting.post_present(2, 1);
		assert_eq!(
			accounting.observe_timing(FrameTiming {
				presents: 1,
				mispresented: 1,
				dropped: 2,
			}),
			Some(frame)
		);
		let snapshot = accounting.snapshot();
		assert_eq!(snapshot.present_calls, 2);
		assert_eq!(snapshot.empty_presents, 1);
		assert_eq!(snapshot.observed_frame_presents, 1);
		assert_eq!(snapshot.observed_mispresents, 1);
		assert_eq!(snapshot.observed_dropped, 2);
		assert_eq!(snapshot.pending_frames, 0);
		assert_eq!(snapshot.motion_flags, 0x100);
		assert_eq!(snapshot.frames_to_throttle, 2);
		assert_eq!(snapshot.additional_frames_to_predict, 1);
	}

	#[test]
	fn history_reset_discards_pending_frames() {
		let mut accounting = PresentationAccounting::default();
		accounting.submit_layer();
		accounting.present(1);
		accounting.reset_history();
		let snapshot = accounting.snapshot();
		assert_eq!(snapshot.generation, 1);
		assert_eq!(snapshot.pending_frames, 0);
		assert_eq!(snapshot.discarded_pending_frames, 1);
		accounting.submit_layer();
		assert_eq!(accounting.present(2).expect("new frame").generation, 1);
	}
}
