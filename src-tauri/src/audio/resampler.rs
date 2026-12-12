use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

use crate::audio::TARGET_SAMPLE_RATE;
use crate::error::AppError;

const DEFAULT_CHUNK_SIZE: usize = 1024;

/// High-quality resampler converting any input sample rate to 16 kHz mono `f32`.
pub struct AudioResampler {
    input_rate: u32,
    resampler: Option<SincFixedIn<f32>>,
    pending: Vec<f32>,
    chunk_size: usize,
}

impl AudioResampler {
    pub fn new(input_rate: u32) -> Result<Self, AppError> {
        if input_rate == 0 {
            return Err(AppError::Audio(
                "La frecuencia de muestreo de entrada no puede ser 0 Hz.".to_string(),
            ));
        }

        if input_rate == TARGET_SAMPLE_RATE {
            return Ok(Self {
                input_rate,
                resampler: None,
                pending: Vec::new(),
                chunk_size: DEFAULT_CHUNK_SIZE,
            });
        }

        let ratio = f64::from(TARGET_SAMPLE_RATE) / f64::from(input_rate);
        let params = SincInterpolationParameters {
            sinc_len: 128,
            f_cutoff: 0.95,
            interpolation: SincInterpolationType::Linear,
            oversampling_factor: 128,
            window: WindowFunction::BlackmanHarris2,
        };

        let resampler = SincFixedIn::<f32>::new(ratio, 1.0, params, DEFAULT_CHUNK_SIZE, 1).map_err(
            |err| {
                AppError::Audio(format!(
                    "No se pudo inicializar el remuestreador de {input_rate} Hz a 16 kHz ({err})."
                ))
            },
        )?;

        let chunk_size = resampler.input_frames_next();

        Ok(Self {
            input_rate,
            resampler: Some(resampler),
            pending: Vec::with_capacity(chunk_size * 2),
            chunk_size,
        })
    }

    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    /// Resamples mono `f32` samples to 16 kHz mono `f32` clamped to `[-1.0, 1.0]`.
    pub fn process_mono(&mut self, input: &[f32]) -> Result<Vec<f32>, AppError> {
        if input.is_empty() {
            return Ok(Vec::new());
        }

        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(input.iter().map(|&s| clamp_finite(s)).collect());
        };

        self.pending.extend(input.iter().map(|&s| clamp_finite(s)));

        let mut output = Vec::new();
        let mut offset = 0usize;

        while self.pending.len().saturating_sub(offset) >= self.chunk_size {
            let next_needed = resampler.input_frames_next();
            if self.pending.len().saturating_sub(offset) < next_needed {
                break;
            }
            let slice = &self.pending[offset..offset + next_needed];
            let resampled = resampler.process(&[slice], None).map_err(|err| {
                AppError::Audio(format!("Error durante el remuestreo de audio ({err})."))
            })?;

            if let Some(channel_out) = resampled.first() {
                output.extend(channel_out.iter().map(|&s| clamp_finite(s)));
            }
            offset += next_needed;
        }

        if offset > 0 {
            self.pending.drain(..offset);
        }

        Ok(output)
    }

    /// Downmixes interleaved multi-channel `f32` samples to mono and resamples to 16 kHz.
    pub fn process_interleaved(
        &mut self,
        interleaved: &[f32],
        channels: usize,
    ) -> Result<Vec<f32>, AppError> {
        let mono = downmix_interleaved_to_mono(interleaved, channels);
        self.process_mono(&mono)
    }

    /// Flushes any remaining buffered frames through the resampler.
    pub fn flush(&mut self) -> Result<Vec<f32>, AppError> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(Vec::new());
        };

        if self.pending.is_empty() {
            return Ok(Vec::new());
        }

        let remaining = std::mem::take(&mut self.pending);
        let expected_out = ((remaining.len() as f64) * f64::from(TARGET_SAMPLE_RATE)
            / f64::from(self.input_rate))
        .round() as usize;
        let resampled = resampler
            .process_partial(Some(&[remaining.as_slice()]), None)
            .map_err(|err| {
                AppError::Audio(format!("Error al vaciar el buffer de remuestreo ({err})."))
            })?;

        let out = resampled
            .first()
            .map(|ch| {
                ch.iter()
                    .take(expected_out.min(ch.len()))
                    .map(|&s| clamp_finite(s))
                    .collect()
            })
            .unwrap_or_default();

        Ok(out)
    }
}

/// Averages interleaved multi-channel `f32` samples into mono `f32`.
pub fn downmix_interleaved_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if interleaved.is_empty() || channels == 0 {
        return Vec::new();
    }

    if channels == 1 {
        return interleaved.iter().map(|&s| clamp_finite(s)).collect();
    }

    let inv = 1.0 / (channels as f32);
    interleaved
        .chunks_exact(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().copied().map(clamp_finite).sum();
            (sum * inv).clamp(-1.0, 1.0)
        })
        .collect()
}

#[inline]
fn clamp_finite(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    fn dft_magnitude(samples: &[f32], target_freq_hz: f64, sample_rate: f64) -> f64 {
        let n = samples.len() as f64;
        if n == 0.0 {
            return 0.0;
        }
        let mut re = 0.0_f64;
        let mut im = 0.0_f64;
        for (idx, &s) in samples.iter().enumerate() {
            let angle = TAU * target_freq_hz * (idx as f64) / sample_rate;
            re += f64::from(s) * angle.cos();
            im -= f64::from(s) * angle.sin();
        }
        (re * re + im * im).sqrt() / n
    }

    #[test]
    fn resamples_48khz_stereo_to_16khz_mono_without_clipping() {
        let input_rate = 48_000_u32;
        let duration_secs = 1usize;
        let total_frames = input_rate as usize * duration_secs;
        let freq_hz = 440.0_f64;
        let amplitude = 0.8_f32;

        let mut stereo = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let sample = amplitude * ((TAU * freq_hz * (i as f64) / f64::from(input_rate)).sin() as f32);
            stereo.push(sample);
            stereo.push(sample);
        }

        let mut resampler = AudioResampler::new(input_rate).expect("resampler init");
        let mut out = Vec::new();
        // Process in 10 ms stereo chunks (480 frames * 2 channels = 960 samples).
        for chunk in stereo.chunks(960) {
            out.extend(
                resampler
                    .process_interleaved(chunk, 2)
                    .expect("chunk resample succeeds"),
            );
        }
        out.extend(resampler.flush().expect("flush succeeds"));

        assert!(
            (15_700..=16_300).contains(&out.len()),
            "expected ~16000 samples, got {}",
            out.len()
        );

        let max_abs = out.iter().fold(0.0_f32, |acc, &s| acc.max(s.abs()));
        assert!(max_abs <= 1.0, "clipping detected: max_abs={max_abs}");
        assert!(
            (0.72..=0.88).contains(&max_abs),
            "unexpected peak amplitude: {max_abs}"
        );

        let rms = (out.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>()
            / (out.len() as f64))
            .sqrt();
        assert!(
            rms > 0.45 && rms < 0.65,
            "unexpected RMS for 0.8 sine wave: {rms}"
        );

        // Check spectral content around 440 Hz vs 1000 Hz (skip filter lead-in transient).
        let steady = &out[1_000..out.len().saturating_sub(500)];
        let mag_440 = dft_magnitude(steady, 440.0, 16_000.0);
        let mag_1000 = dft_magnitude(steady, 1_000.0, 16_000.0);
        assert!(
            mag_440 > mag_1000 * 10.0,
            "440 Hz tone energy ({mag_440}) should dominate 1000 Hz ({mag_1000})"
        );
    }

    #[test]
    fn resamples_44100hz_stereo_to_16khz_mono_cleanly() {
        let input_rate = 44_100_u32;
        let total_frames = input_rate as usize;
        let mut stereo = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let sample = 0.6_f32 * ((TAU * 523.25 * (i as f64) / f64::from(input_rate)).sin() as f32);
            stereo.push(sample);
            stereo.push(sample);
        }

        let mut resampler = AudioResampler::new(input_rate).expect("resampler init");
        let mut out = resampler
            .process_interleaved(&stereo, 2)
            .expect("resample 44.1 kHz succeeds");
        out.extend(resampler.flush().expect("flush succeeds"));

        assert!((15_700..=16_300).contains(&out.len()));
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn passthrough_16khz_mono_preserves_samples() {
        let mut resampler = AudioResampler::new(16_000).expect("passthrough init");
        let input = vec![0.0_f32, 0.5, -0.5, 1.2, -1.4];
        let out = resampler.process_mono(&input).expect("passthrough succeeds");
        assert_eq!(out, vec![0.0, 0.5, -0.5, 1.0, -1.0]);
        assert!(resampler.flush().expect("flush").is_empty());
    }

    #[test]
    fn downmix_six_channels_averages_without_clipping() {
        let frame = [0.6_f32, 0.6, 0.0, 0.0, 0.3, 0.3];
        let mono = downmix_interleaved_to_mono(&frame, 6);
        assert_eq!(mono.len(), 1);
        assert!((mono[0] - 0.3).abs() < 0.001);
    }
}
