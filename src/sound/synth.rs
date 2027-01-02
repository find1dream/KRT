//! Makes the sounds of an old terminal, sample by sample.

use std::f32::consts::TAU;

/// Samples per second.
pub const RATE: u32 = 48_000;
const STEP: f32 = 1.0 / RATE as f32;

/// Keys that sound at the same time. Nobody types faster.
const MAX_KEYS: usize = 8;
/// Seconds in which everything fades out at the end.
pub const RELEASE: f32 = 0.03;
/// An input method can report one key twice within this time.
const KEY_GAP: f32 = 0.02;
const KEY_LENGTH: f32 = 0.08;
const START_LENGTH: f32 = 1.8;
/// How fast the hum follows a change: one part in this many seconds.
const HUM_INERTIA: f32 = 0.2;
/// The mains and what a transformer makes of it: multiples of 50 Hz and their strength.
const HUM: [(f32, f32); 5] = [(1.0, 0.3), (2.0, 1.0), (3.0, 0.25), (4.0, 0.4), (6.0, 0.2)];
/// Full volume of each sound, so that they fit together.
const HUM_GAIN: f32 = 0.05;
const KEY_GAIN: f32 = 0.35;
const START_GAIN: f32 = 0.3;

/// What to play, with a volume from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sound {
    /// The tube is switched on.
    Start(f32),
    Key(f32),
    /// Goes on until it is set to 0.
    Hum(f32),
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    age: f32,
    volume: f32,
    /// No two keys sound the same.
    pitch: f32,
}

#[derive(Debug)]
pub struct Synth {
    keys: Vec<Voice>,
    start: Option<Voice>,
    hum: f32,
    wanted_hum: f32,
    /// Position in the slowest oscillation of the hum, from 0 to 1.
    phase: f32,
    noise: u32,
    last_noise: f32,
    /// Time since it was told to end.
    released: Option<f32>,
}

impl Default for Synth {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            start: None,
            hum: 0.0,
            wanted_hum: 0.0,
            phase: 0.0,
            noise: 0x2545_f491,
            last_noise: 0.0,
            released: None,
        }
    }
}

impl Synth {
    pub fn play(&mut self, sound: Sound) {
        match sound {
            Sound::Hum(volume) => self.wanted_hum = volume.clamp(0.0, 1.0),
            Sound::Start(volume) => {
                self.start = Some(Voice {
                    age: 0.0,
                    volume: volume.clamp(0.0, 1.0),
                    pitch: 1.0,
                });
            }
            Sound::Key(volume) => {
                let too_soon = self.keys.iter().any(|key| key.age < KEY_GAP);
                if !too_soon && self.keys.len() < MAX_KEYS {
                    let pitch = 1.0 + 0.12 * self.noise();
                    self.keys.push(Voice {
                        age: 0.0,
                        volume: volume.clamp(0.0, 1.0),
                        pitch,
                    });
                }
            }
        }
    }

    pub fn wanted_hum(&self) -> f32 {
        self.wanted_hum
    }

    /// Lets everything fade out within `RELEASE` seconds, for the end.
    pub fn release(&mut self) {
        self.released = Some(0.0);
    }

    /// Whether only silence follows.
    pub fn is_silent(&self) -> bool {
        self.keys.is_empty() && self.start.is_none() && self.hum == 0.0 && self.wanted_hum == 0.0
    }

    /// The next samples.
    pub fn fill(&mut self, samples: &mut [i16]) {
        for sample in samples {
            // Louder than possible becomes softer instead of cut off.
            *sample = (self.next().tanh() * f32::from(i16::MAX)) as i16;
        }
    }

    fn next(&mut self) -> f32 {
        let noise = self.noise();
        // Without the low part it is a click and not a thump.
        let hiss = noise - self.last_noise;
        self.last_noise = noise;
        let mut sum = self.next_hum();
        for key in &mut self.keys {
            sum += KEY_GAIN * key.volume * key_at(key.age, key.pitch, hiss);
            key.age += STEP;
        }
        self.keys.retain(|key| key.age < KEY_LENGTH);
        if let Some(start) = &mut self.start {
            sum += START_GAIN * start.volume * start_at(start.age, hiss);
            start.age += STEP;
            if start.age >= START_LENGTH {
                self.start = None;
            }
        }
        if let Some(age) = &mut self.released {
            sum *= (1.0 - *age / RELEASE).max(0.0);
            *age += STEP;
        }
        sum
    }

    fn next_hum(&mut self) -> f32 {
        if self.hum == 0.0 && self.wanted_hum == 0.0 {
            return 0.0;
        }
        self.hum += (self.wanted_hum - self.hum) * STEP / HUM_INERTIA;
        if self.wanted_hum == 0.0 && self.hum < 1e-4 {
            self.hum = 0.0;
        }
        self.phase = (self.phase + 50.0 * STEP).fract();
        let wave = HUM.iter().map(|(multiple, strength)| {
            // Whole multiples, so that nothing jumps where the phase starts over.
            strength * (TAU * self.phase * multiple).sin()
        });
        HUM_GAIN * self.hum * wave.sum::<f32>()
    }

    /// From -1 to 1.
    fn noise(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// Fades the end out, which would be a click otherwise.
fn fade(age: f32, length: f32) -> f32 {
    ((length - age) / (0.2 * length)).clamp(0.0, 1.0)
}

/// A key cap that hits the plate of a heavy keyboard.
fn key_at(age: f32, pitch: f32, hiss: f32) -> f32 {
    let ring =
        |frequency: f32, decay: f32| (TAU * frequency * pitch * age).sin() * (-age / decay).exp();
    let click = 0.5 * hiss * (-age / 0.002).exp();
    let sound =
        click + 0.35 * ring(2300.0, 0.004) + 0.3 * ring(900.0, 0.008) + 0.7 * ring(190.0, 0.014);
    sound * fade(age, KEY_LENGTH)
}

/// A switch, the coil that demagnetizes the tube, and the high voltage behind it.
fn start_at(age: f32, hiss: f32) -> f32 {
    let switch = hiss * (-age / 0.003).exp() + (TAU * 140.0 * age).sin() * (-age / 0.02).exp();
    let buzz = |multiple: f32| (TAU * 50.0 * multiple * age).sin();
    let coil = (1.6 * (buzz(2.0) + 0.5 * buzz(4.0) + 0.3 * buzz(6.0))).tanh();
    let coil = coil * (age / 0.03).min(1.0) * (-age / 0.35).exp();
    // It gets higher while the voltage rises: 1 kHz at first, 7 kHz in the end.
    let turns = 1000.0 * age + 6000.0 * (age + 0.4 * (-age / 0.4).exp() - 0.4);
    let whine = 0.02 * (TAU * turns).sin() * (age / 0.3).min(1.0);
    (0.8 * switch + 0.8 * coil + whine) * fade(age, START_LENGTH)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn seconds(synth: &mut Synth, seconds: f32) -> Vec<i16> {
        let mut samples = vec![0; (seconds * RATE as f32) as usize];
        synth.fill(&mut samples);
        samples
    }

    fn loudest(samples: &[i16]) -> i32 {
        samples
            .iter()
            .map(|sample| i32::from(*sample).abs())
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn nothing_is_silence() {
        let mut synth = Synth::default();
        assert!(synth.is_silent());
        assert_eq!(loudest(&seconds(&mut synth, 0.1)), 0);
    }

    #[test]
    fn a_key_is_short_and_heard_at_once() {
        let mut synth = Synth::default();
        synth.play(Sound::Key(1.0));
        assert!(!synth.is_silent());
        assert!(loudest(&seconds(&mut synth, 0.005)) > 2000);
        seconds(&mut synth, 0.1);
        assert!(synth.is_silent());
        assert_eq!(loudest(&seconds(&mut synth, 0.1)), 0);
    }

    #[test]
    fn keys_differ_and_one_key_sounds_once() {
        let mut synth = Synth::default();
        synth.play(Sound::Key(1.0));
        synth.play(Sound::Key(1.0));
        assert_eq!(synth.keys.len(), 1);
        let first = seconds(&mut synth, 0.1);
        synth.play(Sound::Key(1.0));
        assert_ne!(first, seconds(&mut synth, 0.1));
    }

    #[test]
    fn the_start_ends() {
        let mut synth = Synth::default();
        synth.play(Sound::Start(1.0));
        assert!(loudest(&seconds(&mut synth, 0.2)) > 3000);
        seconds(&mut synth, 2.0);
        assert!(synth.is_silent());
    }

    #[test]
    fn the_hum_fades_in_and_out() {
        let mut synth = Synth::default();
        synth.play(Sound::Hum(1.0));
        let first = loudest(&seconds(&mut synth, 0.02));
        seconds(&mut synth, 2.0);
        let later = loudest(&seconds(&mut synth, 0.1));
        assert!(first < later / 4 && later > 1000, "{first} {later}");
        synth.play(Sound::Hum(0.0));
        assert!(!synth.is_silent());
        seconds(&mut synth, 4.0);
        assert!(synth.is_silent());
    }

    #[test]
    fn nothing_ends_with_a_click() {
        for (sound, length) in [
            (Sound::Key(1.0), KEY_LENGTH),
            (Sound::Start(1.0), START_LENGTH),
        ] {
            let mut synth = Synth::default();
            synth.play(sound);
            let samples = seconds(&mut synth, length);
            let end = &samples[samples.len() - 20..];
            assert!(loudest(end) < 10, "{sound:?}: {}", loudest(end));
        }
        let mut synth = Synth::default();
        synth.play(Sound::Hum(1.0));
        seconds(&mut synth, 2.0);
        synth.play(Sound::Start(1.0));
        seconds(&mut synth, 0.1);
        synth.release();
        let samples = seconds(&mut synth, RELEASE);
        assert!(loudest(&samples) > 500 && loudest(&samples[samples.len() - 20..]) < 200);
        assert_eq!(loudest(&seconds(&mut synth, 0.1)), 0);
    }

    /// A jump would be a click.
    #[test]
    fn the_hum_is_smooth() {
        let mut synth = Synth::default();
        synth.play(Sound::Hum(1.0));
        let samples = seconds(&mut synth, 3.0);
        let steps = samples
            .windows(2)
            .map(|pair| (i32::from(pair[1]) - i32::from(pair[0])).abs());
        assert!(steps.max().unwrap() < 200);
    }

    proptest! {
        #[test]
        fn anything_ends_in_silence(
            sounds in prop::collection::vec((0..3u8, -1.0..2.0f32, 0..2000usize), 0..60),
        ) {
            let mut synth = Synth::default();
            for (kind, volume, samples) in sounds {
                synth.play(match kind {
                    0 => Sound::Start(volume),
                    1 => Sound::Key(volume),
                    _ => Sound::Hum(volume),
                });
                synth.fill(&mut vec![0; samples]);
                prop_assert!(synth.keys.len() <= MAX_KEYS);
            }
            synth.play(Sound::Hum(0.0));
            seconds(&mut synth, 5.0);
            prop_assert!(synth.is_silent());
        }
    }
}
