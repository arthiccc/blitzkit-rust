//! Plays one clip at a time.

use std::num::NonZero;

pub struct Output {
    /// playback stops when this goes away
    _device: rodio::MixerDeviceSink,
    player: rodio::Player,
}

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
