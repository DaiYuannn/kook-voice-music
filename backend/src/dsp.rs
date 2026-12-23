//! 音频 DSP：10 段参量均衡（RBJ peaking）+ 低频搁架增强。
//! 纯 Rust 逐样本 biquad，48kHz stereo；预设与自定义增益来自 AudioSettings。

use crate::state::AudioSettings;

pub const BAND_FREQS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

pub const PRESETS: [(&str, &str); 7] = [
    ("flat", "原声"),
    ("pop", "流行"),
    ("rock", "摇滚"),
    ("vocal", "人声"),
    ("bass", "重低音"),
    ("live", "现场"),
    ("electronic", "电子"),
];

pub fn preset_gains(name: &str) -> [f32; 10] {
    match name {
        "pop" => [-1.0, 0.0, 1.0, 2.0, 1.5, 0.0, -1.0, 1.0, 2.0, 2.0],
        "rock" => [3.0, 2.0, 1.0, 0.0, -1.0, 1.0, 2.0, 3.0, 3.0, 2.0],
        "vocal" => [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.0],
        "bass" => [6.0, 5.0, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        "live" => [1.5, 1.0, 0.0, 1.0, 1.5, 1.5, 2.0, 2.0, 1.0, 0.5],
        "electronic" => [3.0, 2.5, 1.0, 0.0, -1.0, 1.0, 2.0, 2.5, 3.0, 3.0],
        _ => [0.0; 10],
    }
}

#[derive(Clone, Debug)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn identity() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }

    fn peaking(freq: f32, gain_db: f32, q: f32, sr: f32) -> Self {
        if gain_db.abs() < 0.05 {
            return Self::identity();
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq / sr;
        let cw = w0.cos();
        let sw = w0.sin();
        let alpha = sw / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        let b0 = (1.0 + alpha * a) / a0;
        let b1 = (-2.0 * cw) / a0;
        let b2 = (1.0 - alpha * a) / a0;
        let a1 = (-2.0 * cw) / a0;
        let a2 = (1.0 - alpha / a) / a0;
        Self { b0, b1, b2, a1, a2, z1: 0.0, z2: 0.0 }
    }

    fn low_shelf(freq: f32, gain_db: f32, sr: f32) -> Self {
        if gain_db.abs() < 0.05 {
            return Self::identity();
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq / sr;
        let cw = w0.cos();
        let sw = w0.sin();
        let alpha = sw / 2.0 * (2.0f32).sqrt();
        let sq = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cw + sq;
        let b0 = (a * ((a + 1.0) - (a - 1.0) * cw + sq)) / a0;
        let b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cw)) / a0;
        let b2 = (a * ((a + 1.0) - (a - 1.0) * cw - sq)) / a0;
        let a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cw)) / a0;
        let a2 = ((a + 1.0) + (a - 1.0) * cw - sq) / a0;
        Self { b0, b1, b2, a1, a2, z1: 0.0, z2: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if !y.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            return 0.0;
        }
        y
    }
}

pub struct Chain {
    left: Vec<Biquad>,
    right: Vec<Biquad>,
    pub flat: bool,
}

impl Chain {
    pub fn new(settings: &AudioSettings, sr: f32) -> Self {
        let mut left = Vec::with_capacity(11);
        let mut right = Vec::with_capacity(11);
        for (i, f) in BAND_FREQS.iter().enumerate() {
            let g = settings.eq_gains[i];
            if g.abs() >= 0.05 {
                left.push(Biquad::peaking(*f, g, 1.4, sr));
                right.push(Biquad::peaking(*f, g, 1.4, sr));
            }
        }
        if settings.bass_boost.abs() >= 0.05 {
            left.push(Biquad::low_shelf(90.0, settings.bass_boost, sr));
            right.push(Biquad::low_shelf(90.0, settings.bass_boost, sr));
        }
        let flat = left.is_empty();
        Self { left, right, flat }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let mut xl = l;
        let mut xr = r;
        for f in &mut self.left {
            xl = f.process(xl);
        }
        for f in &mut self.right {
            xr = f.process(xr);
        }
        (xl, xr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_and_biquad_finite() {
        let mut s = AudioSettings::default();
        s.eq_preset = "bass".into();
        s.eq_gains = preset_gains("bass");
        s.bass_boost = 6.0;
        let mut chain = Chain::new(&s, 48000.0);
        assert!(!chain.flat);
        let mut peak: f32 = 0.0;
        for i in 0..48000 {
            let x = (2.0 * std::f32::consts::PI * 60.0 * i as f32 / 48000.0).sin() * 8000.0;
            let (l, r) = chain.process(x, x);
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs());
        }
        // 60Hz 附近应被增强（> 输入 8000 的 1.2 倍）
        assert!(peak > 9600.0, "peak={peak}");
    }
}
