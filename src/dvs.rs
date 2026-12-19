//! Décodage DVS synthétique (Serato, Traktor, VirtualDJ) en Rust pur.
//!
//! Le codec local repose sur une porteuse en quadrature stéréo (deux voies
//! `sin`/`cos`) de fréquence nominale propre à chaque format. Le déphasage
//! instantané donne vitesse et position source ; le pitch est `vitesse - 1`.
//! Ce schéma permet des tests reproductibles sans allocation dans le
//! callback. Les protocoles propriétaires réels et les signaux d'une carte
//! phono ne sont pas validés ici (voir `docs/phase-5-todo.md`).

/// Format de timecode DVS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimecodeFormat {
    /// Serato (porteuse locale 1 kHz).
    Serato,
    /// Traktor (porteuse locale 2 kHz).
    Traktor,
    /// VirtualDJ (porteuse locale 1,5 kHz).
    VirtualDj,
}

impl TimecodeFormat {
    /// Liste des formats.
    pub const ALL: [Self; 3] = [Self::Serato, Self::Traktor, Self::VirtualDj];

    /// Fréquence nominale de la porteuse synthétique (Hz).
    pub fn nominal_frequency(self) -> f32 {
        match self {
            Self::Serato => 1_000.0,
            Self::Traktor => 2_000.0,
            Self::VirtualDj => 1_500.0,
        }
    }

    /// Libellé français.
    pub fn label(self) -> &'static str {
        match self {
            Self::Serato => "Serato",
            Self::Traktor => "Traktor",
            Self::VirtualDj => "VirtualDJ",
        }
    }
}

/// Position et vitesse estimées d'un signal DVS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DvsPosition {
    /// Position source en secondes (intégrale de la vitesse).
    pub seconds: f64,
    /// Vitesse de lecture (`1.0` = piste nominale).
    pub speed: f32,
    /// Pitch relatif (`speed - 1.0`).
    pub pitch: f32,
    /// Confiance `0..1` liée à l'amplitude du signal.
    pub confidence: f32,
    /// Format décodé.
    pub format: TimecodeFormat,
}

/// Générateur synthétique de timecode (hors callback audio).
#[derive(Debug, Clone)]
pub struct TimecodeGenerator {
    format: TimecodeFormat,
    sample_rate: u32,
    amplitude: f32,
    phase: f64,
}

impl TimecodeGenerator {
    /// Crée un générateur à phase nulle.
    pub fn new(format: TimecodeFormat, sample_rate: u32, amplitude: f32) -> Self {
        Self {
            format,
            sample_rate: sample_rate.max(1),
            amplitude: amplitude.clamp(0.0, 1.0),
            phase: 0.0,
        }
    }

    /// Remplit un buffer stéréo entrelacé `left, right`.
    ///
    /// Le buffer est entièrement réécrit sans allocation ; `speed` est borné
    /// à `-4..=4`, `noise` ajoute un bruit déterministe d'amplitude bornée.
    pub fn fill_interleaved(&mut self, buffer: &mut [f32], speed: f32, noise: f32) {
        let speed = if speed.is_finite() {
            speed.clamp(-4.0, 4.0)
        } else {
            0.0
        };
        let noise = if noise.is_finite() {
            noise.clamp(0.0, 0.05)
        } else {
            0.0
        };
        let angular_step =
            std::f64::consts::TAU * f64::from(self.format.nominal_frequency()) * f64::from(speed)
                / f64::from(self.sample_rate);
        for frame in buffer.as_chunks_mut::<2>().0 {
            let phase = self.phase;
            let left = (phase.sin() * f64::from(self.amplitude)) as f32;
            let right = (phase.cos() * f64::from(self.amplitude)) as f32;
            let dither = if noise > 0.0 {
                // Bruit pseudo-aléatoire déterministe borné, sans dépendance.
                let seed = (phase * 12_989.0).sin() * 43_758.547;
                ((seed - seed.floor() - 0.5) * 2.0 * f64::from(noise)) as f32
            } else {
                0.0
            };
            frame[0] = (left + dither).clamp(-1.0, 1.0);
            frame[1] = (right - dither).clamp(-1.0, 1.0);
            self.phase += angular_step;
            if self.phase > std::f64::consts::TAU {
                self.phase -= std::f64::consts::TAU;
            }
        }
    }

    /// Réinitialise la phase de la porteuse.
    pub fn reset_phase(&mut self) {
        self.phase = 0.0;
    }
}

/// Décodeur DVS à état préalloué, sans allocation dans `process_block`.
#[derive(Debug, Clone)]
pub struct DvsDecoder {
    format: TimecodeFormat,
    sample_rate: f32,
    previous_phase: Option<f32>,
    cycles: f64,
    speed_estimate: f32,
    confidence: f32,
    locked: bool,
    frames_seen: u64,
}

impl DvsDecoder {
    /// Crée un décodeur pour un format.
    pub fn new(format: TimecodeFormat, sample_rate: u32) -> Self {
        Self {
            format,
            sample_rate: sample_rate.max(1) as f32,
            previous_phase: None,
            cycles: 0.0,
            speed_estimate: 1.0,
            confidence: 0.0,
            locked: false,
            frames_seen: 0,
        }
    }

    /// Format configuré.
    pub fn format(&self) -> TimecodeFormat {
        self.format
    }

    /// Réinitialise l'état (position, verrouillage).
    pub fn reset(&mut self) {
        self.previous_phase = None;
        self.cycles = 0.0;
        self.speed_estimate = 1.0;
        self.confidence = 0.0;
        self.locked = false;
        self.frames_seen = 0;
    }

    /// Décode un bloc stéréo entrelacé ; retourne `None` sans verrouillage
    /// (silence, signal trop faible ou entrée impaire).
    pub fn process_block(&mut self, interleaved: &[f32]) -> Option<DvsPosition> {
        if interleaved.len() < 2 || !interleaved.len().is_multiple_of(2) {
            return None;
        }
        if interleaved.iter().any(|sample| !sample.is_finite()) {
            self.reset();
            return None;
        }
        let frames = (interleaved.len() / 2) as u64;
        for frame in interleaved.as_chunks::<2>().0 {
            if !frame[0].is_finite() || !frame[1].is_finite() {
                self.drop_lock();
                continue;
            }
            let amplitude = (frame[0] * frame[0] + frame[1] * frame[1]).sqrt();
            if amplitude < 0.01 {
                self.drop_lock();
                continue;
            }
            let phase = frame[0].atan2(frame[1]);
            if let Some(previous) = self.previous_phase {
                let mut delta = phase - previous;
                if delta > std::f32::consts::PI {
                    delta -= std::f32::consts::TAU;
                } else if delta < -std::f32::consts::PI {
                    delta += std::f32::consts::TAU;
                }
                if delta.is_finite() && delta.abs() < 0.9 * std::f32::consts::PI {
                    let delta_cycles = f64::from(delta) / f64::from(std::f32::consts::TAU);
                    self.cycles += delta_cycles;
                    let instant_speed = (delta * self.sample_rate)
                        / (std::f32::consts::TAU * self.format.nominal_frequency());
                    let alpha = if self.locked { 0.02 } else { 0.25 };
                    self.speed_estimate += (instant_speed - self.speed_estimate) * alpha;
                    self.confidence = (amplitude * 2.0).clamp(0.0, 1.0);
                    self.locked = true;
                } else {
                    self.confidence *= 0.5;
                    if self.confidence < 0.05 {
                        self.locked = false;
                    }
                }
            } else {
                self.confidence = (amplitude * 2.0).clamp(0.0, 1.0);
            }
            self.previous_phase = Some(phase);
            self.frames_seen += 1;
        }
        self.current_position(frames)
    }

    fn drop_lock(&mut self) {
        self.previous_phase = None;
        self.confidence *= 0.25;
        if self.confidence < 0.05 {
            self.locked = false;
        }
    }

    fn current_position(&self, frames_in_block: u64) -> Option<DvsPosition> {
        if !self.locked || self.frames_seen == 0 || frames_in_block == 0 {
            return None;
        }
        let seconds = self.cycles / f64::from(self.format.nominal_frequency());
        Some(DvsPosition {
            seconds,
            speed: self.speed_estimate,
            pitch: self.speed_estimate - 1.0,
            confidence: self.confidence,
            format: self.format,
        })
    }

    /// Position estimée sans traiter de nouveau bloc.
    pub fn position(&self) -> Option<DvsPosition> {
        if !self.locked {
            return None;
        }
        Some(DvsPosition {
            seconds: self.cycles / f64::from(self.format.nominal_frequency()),
            speed: self.speed_estimate,
            pitch: self.speed_estimate - 1.0,
            confidence: self.confidence,
            format: self.format,
        })
    }
}

/// Détecte le format en supposant une vitesse nominale proche de `1.0` :
/// choisit la fréquence nominale la plus proche de la fréquence estimée.
pub fn detect_format(interleaved: &[f32], sample_rate: u32) -> Option<TimecodeFormat> {
    if interleaved.len() < 128 || !interleaved.len().is_multiple_of(2) || sample_rate == 0 {
        return None;
    }
    let first = &interleaved[..128];
    let mut cycles = 0.0_f64;
    let mut previous = None;
    let mut energy = 0.0_f32;
    for frame in first.as_chunks::<2>().0 {
        let amplitude = (frame[0] * frame[0] + frame[1] * frame[1]).sqrt();
        energy += amplitude;
        if amplitude < 0.01 {
            previous = None;
            continue;
        }
        let phase = frame[0].atan2(frame[1]);
        if let Some(prev) = previous {
            let mut delta = phase - prev;
            if delta > std::f32::consts::PI {
                delta -= std::f32::consts::TAU;
            } else if delta < -std::f32::consts::PI {
                delta += std::f32::consts::TAU;
            }
            cycles += f64::from(delta) / f64::from(std::f32::consts::TAU);
        }
        previous = Some(phase);
    }
    if energy < 0.5 {
        return None;
    }
    let frames = (first.len() / 2 - 1) as f64;
    let frequency = (cycles / frames * f64::from(sample_rate)) as f32;
    TimecodeFormat::ALL.into_iter().min_by(|a, b| {
        (a.nominal_frequency() - frequency)
            .abs()
            .total_cmp(&(b.nominal_frequency() - frequency).abs())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn synthesize(format: TimecodeFormat, seconds: f32, speed: f32, noise: f32) -> Vec<f32> {
        let frames = (seconds * SAMPLE_RATE as f32).round() as usize;
        let mut buffer = vec![0.0_f32; frames * 2];
        let mut generator = TimecodeGenerator::new(format, SAMPLE_RATE, 0.5);
        generator.fill_interleaved(&mut buffer, speed, noise);
        buffer
    }

    #[test]
    fn three_formats_decode_position_speed_and_pitch() {
        for (format, speed) in [
            (TimecodeFormat::Serato, 1.0_f32),
            (TimecodeFormat::Traktor, 0.5),
            (TimecodeFormat::VirtualDj, 1.5),
        ] {
            let buffer = synthesize(format, 1.0, speed, 0.0);
            let mut decoder = DvsDecoder::new(format, SAMPLE_RATE);
            let position = decoder.process_block(&buffer).expect("verrouillé");
            let expected_seconds =
                speed as f64 * (buffer.len() / 2 - 1) as f64 / f64::from(SAMPLE_RATE);
            assert_eq!(position.format, format);
            assert!(
                (position.seconds - expected_seconds).abs() <= 0.001,
                "{} : {} vs {}",
                format.label(),
                position.seconds,
                expected_seconds
            );
            assert!(
                (position.speed - speed).abs() < 0.01,
                "{} vitesse {} vs {}",
                format.label(),
                position.speed,
                speed
            );
            assert!((position.pitch - (speed - 1.0)).abs() < 0.01);
            assert!(position.confidence > 0.5);
            let detected = detect_format(&buffer, SAMPLE_RATE).expect("détection");
            if (speed - 1.0).abs() < 0.1 {
                assert_eq!(detected, format);
            }
        }
    }

    #[test]
    fn streaming_blocks_match_whole_buffer_and_are_precision_bounded() {
        let buffer = synthesize(TimecodeFormat::Serato, 2.0, 1.0, 0.0);
        let mut whole = DvsDecoder::new(TimecodeFormat::Serato, SAMPLE_RATE);
        let whole_position = whole.process_block(&buffer).expect("whole");
        let mut streamed = DvsDecoder::new(TimecodeFormat::Serato, SAMPLE_RATE);
        let mut position = None;
        for block in buffer.chunks(256 * 2) {
            if let Some(value) = streamed.process_block(block) {
                position = Some(value);
            }
        }
        let position = position.expect("streamed");
        assert!((position.seconds - whole_position.seconds).abs() < 1e-9);
        let expected = (buffer.len() / 2 - 1) as f64 / f64::from(SAMPLE_RATE);
        assert!((position.seconds - expected).abs() <= 0.001);
        assert!((position.speed - 1.0).abs() < 0.01);
    }

    #[test]
    fn silence_and_nan_drop_the_lock() {
        let mut decoder = DvsDecoder::new(TimecodeFormat::VirtualDj, SAMPLE_RATE);
        assert!(decoder.process_block(&[0.0; 4_800]).is_none());
        let signal = synthesize(TimecodeFormat::VirtualDj, 0.5, 1.0, 0.0);
        assert!(decoder.process_block(&signal).is_some());
        let silent = vec![0.0_f32; 2 * 480];
        assert!(decoder.process_block(&silent).is_none());
        let mut nan = signal.clone();
        nan[10] = f32::NAN;
        let mut decoder = DvsDecoder::new(TimecodeFormat::VirtualDj, SAMPLE_RATE);
        assert!(decoder.process_block(&nan).is_none());
        assert!(decoder.process_block(&[0.1; 3]).is_none());
    }

    #[test]
    fn deterministic_noise_keeps_tracking_within_tolerance() {
        let buffer = synthesize(TimecodeFormat::Traktor, 1.0, 1.0, 0.02);
        let mut decoder = DvsDecoder::new(TimecodeFormat::Traktor, SAMPLE_RATE);
        let position = decoder.process_block(&buffer).expect("bruit");
        let expected = (buffer.len() / 2 - 1) as f64 / f64::from(SAMPLE_RATE);
        assert!((position.seconds - expected).abs() <= 0.003);
        assert!((position.speed - 1.0).abs() < 0.05);
        assert!(position.confidence > 0.5);
        assert_eq!(detect_format(&[0.0; 128], SAMPLE_RATE), None);
    }
}
