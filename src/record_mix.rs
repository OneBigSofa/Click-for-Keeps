/// 48 kHz 스테레오 PCM의 같은 위치끼리 더해 i16 범위로 제한한다.
/// 좌우 순서(L, R, L, R, …)를 유지하며 부족한 입력은 무음으로 처리한다.
pub fn mix_pcm(system: &[i16], mic: &[i16], out: &mut [i16]) {
    for (i, sample) in out.iter_mut().enumerate() {
        let system_sample = system.get(i).copied().unwrap_or(0);
        let mic_sample = mic.get(i).copied().unwrap_or(0);
        *sample = system_sample.saturating_add(mic_sample);
    }
}

#[cfg(test)]
mod tests {
    use super::mix_pcm;

    #[test]
    fn silence_overwrites_previous_output() {
        let mut out = [123; 4];
        mix_pcm(&[], &[], &mut out);
        assert_eq!(out, [0; 4]);

        out.fill(-123);
        mix_pcm(&[0; 4], &[0; 4], &mut out);
        assert_eq!(out, [0; 4]);
    }

    #[test]
    fn either_source_can_play_alone() {
        let input = [i16::MIN, i16::MAX, 100, -200];
        let mut out = [0; 4];
        mix_pcm(&input, &[], &mut out);
        assert_eq!(out, input);

        out.fill(0);
        mix_pcm(&[], &input, &mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn missing_samples_are_silent_even_mid_frame() {
        let long = [10, -20, 30, -40];
        let short = [1, 2, 3];
        let mut out = [99; 6];
        mix_pcm(&long, &short, &mut out);
        assert_eq!(out, [11, -18, 33, -40, 0, 0]);

        out.fill(99);
        mix_pcm(&short, &long, &mut out);
        assert_eq!(out, [11, -18, 33, -40, 0, 0]);
    }

    #[test]
    fn clips_at_both_limits_without_wrapping() {
        let mut out = [0; 4];
        mix_pcm(
            &[i16::MAX, i16::MIN, 30_000, -30_000],
            &[1, -1, 10_000, -10_000],
            &mut out,
        );
        assert_eq!(out, [i16::MAX, i16::MIN, i16::MAX, i16::MIN]);
    }

    #[test]
    fn preserves_left_and_right_across_frames() {
        let mut out = [0; 4];
        mix_pcm(&[100, 0, 0, -200], &[0, 30, 40, 50], &mut out);
        assert_eq!(out, [100, 30, 40, -150]);
    }

    #[test]
    fn writes_only_the_requested_samples() {
        let mut out = [99; 4];
        mix_pcm(&[1, 2, 3, 4], &[10, 20, 30, 40], &mut out[..3]);
        assert_eq!(out, [11, 22, 33, 99]);

        mix_pcm(&[1, 2], &[3, 4], &mut out[..0]);
        assert_eq!(out, [11, 22, 33, 99]);
    }
}
