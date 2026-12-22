//! Plays one clip at a time. The Android app has no sound files, so it has no player.

use std::num::NonZero;

#[cfg(not(target_os = "android"))]
pub struct Output {
    /// playback stops when this goes away
    _device: rodio::MixerDeviceSink,
    player: rodio::Player,
}

#[cfg(not(target_os = "android"))]
impl Output {
    pub fn open() -> Result<Self, String> {
        let mut device = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| format!("Couldn't open your speakers: {e}"))?;
        device.log_on_drop(false);
        let player = rodio::Player::connect_new(device.mixer());
        Ok(Output { _device: device, player })
    }
    pub fn play(&self, samples: Vec<f32>, rate: NonZero<u32>, volume: f32) {
        self.player.stop();
        self.player.set_volume(volume);
        self.player.append(rodio::buffer::SamplesBuffer::new(NonZero::<u16>::MIN, rate, samples));
        self.player.play();
    }
    pub fn busy(&self) -> bool {
        !self.player.empty()
    }
    pub fn stop(&self) {
        self.player.stop();
    }
    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }
}

#[cfg(target_os = "android")]
pub struct Output;

#[cfg(target_os = "android")]
impl Output {
    pub fn open() -> Result<Self, String> {
        Err("Crew voices are only in the desktop app".into())
    }
    pub fn play(&self, _: Vec<f32>, _: NonZero<u32>, _: f32) {}
    pub fn busy(&self) -> bool {
        false
    }
    pub fn stop(&self) {}
    pub fn set_volume(&self, _: f32) {}
}
