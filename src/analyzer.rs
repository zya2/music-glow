//! 音声解析コア（プラットフォーム非依存）
//!
//! FFTを使わず、バイクアッドフィルタ3本（低音／中音／高音）＋
//! エンベロープ追従＋低音エネルギーの履歴比較によるビート検出だけで
//! 「色を決めるのに必要な情報」を取り出す。48kHzモノラルでも
//! 1サンプルあたりの演算は数十FLOP程度に収まる。

/// RBJ Audio EQ Cookbook 式のバイクアッドフィルタ（Direct Form I）
#[derive(Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    pub fn lowpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 - cos) / 2.0) / a0,
            b1: (1.0 - cos) / a0,
            b2: ((1.0 - cos) / 2.0) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    pub fn highpass(sample_rate: f32, freq: f32, q: f32) -> Self {
        let w = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos) / 2.0) / a0,
            b1: (-(1.0 + cos)) / a0,
            b2: ((1.0 + cos) / 2.0) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// 攻撃は速く・減衰はゆっくりのエンベロープ追従
#[derive(Clone, Copy)]
struct Envelope {
    value: f32,
    attack: f32,
    release: f32,
}

impl Envelope {
    fn new(attack: f32, release: f32) -> Self {
        Self {
            value: 0.0,
            attack,
            release,
        }
    }
    #[inline]
    fn push(&mut self, x: f32) -> f32 {
        let target = x.abs();
        let coef = if target > self.value {
            self.attack
        } else {
            self.release
        };
        self.value += coef * (target - self.value);
        self.value
    }
}

/// 解析結果（1ブロック分）
#[derive(Clone, Copy, Debug, Default)]
pub struct Bands {
    /// 全体の音量 0.0..=1.0 目安
    pub level: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// ビートのパルス 0.0..=1.0（検出直後に1、指数減衰）
    pub beat: f32,
}

pub struct Analyzer {
    bass_lp: Biquad,
    mid_lp: Biquad,
    treble_hp: Biquad,
    env_level: Envelope,
    env_bass: Envelope,
    env_mid: Envelope,
    env_treble: Envelope,
    /// ビート検出用の低音エネルギー移動平均
    bass_avg: f32,
    beat_pulse: f32,
    /// ビート再検出までの不応期（サンプル数）
    refractory: u32,
    refractory_left: u32,
    /// ブロック内サンプル数カウンタ（パルス減衰を時間ベースにするため）
    sample_rate: f32,
}

impl Analyzer {
    pub fn new(sample_rate: f32) -> Self {
        // エンベロープ係数は「1サンプルあたり」。ブロック単位で push する
        // 前提で、ブロック長に対して効くよう呼び出し側で process_block を使う。
        Self {
            bass_lp: Biquad::lowpass(sample_rate, 140.0, 0.707),
            mid_lp: Biquad::lowpass(sample_rate, 3_200.0, 0.707),
            treble_hp: Biquad::highpass(sample_rate, 3_200.0, 0.707),
            env_level: Envelope::new(0.5, 0.08),
            env_bass: Envelope::new(0.5, 0.08),
            env_mid: Envelope::new(0.5, 0.08),
            env_treble: Envelope::new(0.5, 0.08),
            bass_avg: 0.0,
            beat_pulse: 0.0,
            refractory: (sample_rate * 0.18) as u32,
            refractory_left: 0,
            sample_rate,
        }
    }

    /// モノラルサンプルのブロックを解析する。ブロックは 5〜25ms 程度を想定。
    pub fn process_block(&mut self, mono: &[f32]) -> Bands {
        if mono.is_empty() {
            return self.current();
        }
        let mut peak_level = 0.0f32;
        let mut peak_bass = 0.0f32;
        let mut peak_mid = 0.0f32;
        let mut peak_treble = 0.0f32;

        for &s in mono {
            let s = s.clamp(-1.0, 1.0);
            let low = self.bass_lp.process(s);
            let below_treble = self.mid_lp.process(s);
            let mid = below_treble - low;
            let high = self.treble_hp.process(s);
            peak_level = peak_level.max(s.abs());
            peak_bass = peak_bass.max(low.abs());
            peak_mid = peak_mid.max(mid.abs());
            peak_treble = peak_treble.max(high.abs());
        }

        self.env_level.push(peak_level);
        self.env_bass.push(peak_bass);
        self.env_mid.push(peak_mid);
        self.env_treble.push(peak_treble);

        // --- ビート検出: 低音エンベロープが移動平均を明確に上回ったら発火 ---
        let bass = self.env_bass.value;
        // 移動平均はゆっくり追従（ブロック≒10ms想定で時定数 約300ms）
        self.bass_avg += 0.03 * (bass - self.bass_avg);
        if self.refractory_left > 0 {
            self.refractory_left = self.refractory_left.saturating_sub(mono.len() as u32);
        } else if bass > 0.12 && bass > self.bass_avg * 1.35 + 0.02 {
            self.beat_pulse = 1.0;
            self.refractory_left = self.refractory;
        }

        // パルスの減衰: 約250msでほぼ消える
        let dt = mono.len() as f32 / self.sample_rate;
        self.beat_pulse *= (-dt / 0.09).exp();

        self.current()
    }

    fn current(&self) -> Bands {
        Bands {
            level: self.env_level.value.min(1.0),
            bass: self.env_bass.value.min(1.0),
            mid: self.env_mid.value.min(1.0),
            treble: self.env_treble.value.min(1.0),
            beat: self.beat_pulse.min(1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_sine(a: &mut Analyzer, freq: f32, seconds: f32) -> Bands {
        let sr = 48_000.0f32;
        let total = (sr * seconds) as usize;
        let block = 480usize; // 10ms
        let mut out = Bands::default();
        let mut t = 0usize;
        while t < total {
            let mut buf = [0.0f32; 480];
            for (i, v) in buf.iter_mut().enumerate() {
                let phase = 2.0 * std::f32::consts::PI * freq * (t + i) as f32 / sr;
                *v = 0.8 * phase.sin();
            }
            out = a.process_block(&buf[..block.min(total - t)]);
            t += block;
        }
        out
    }

    #[test]
    fn silence_is_dark() {
        let mut a = Analyzer::new(48_000.0);
        let b = a.process_block(&[0.0; 480]);
        assert!(b.level < 0.01 && b.beat < 0.01);
    }

    #[test]
    fn bass_tone_lights_bass_band() {
        let mut a = Analyzer::new(48_000.0);
        let b = feed_sine(&mut a, 60.0, 1.0);
        assert!(b.bass > 0.3, "bass={}", b.bass);
        assert!(b.bass > b.treble, "bass={} treble={}", b.bass, b.treble);
    }

    #[test]
    fn treble_tone_lights_treble_band() {
        let mut a = Analyzer::new(48_000.0);
        let b = feed_sine(&mut a, 6_000.0, 1.0);
        assert!(b.treble > 0.2, "treble={}", b.treble);
        assert!(b.treble > b.bass, "treble={} bass={}", b.treble, b.bass);
    }

    #[test]
    fn kick_triggers_beat() {
        let mut a = Analyzer::new(48_000.0);
        // まず「小さな」低音で移動平均を落ち着かせる（キックは無音/小音からの立ち上がり）
        let sr = 48_000.0f32;
        for blk in 0..50 {
            let buf: Vec<f32> = (0..480)
                .map(|i| {
                    0.15 * (2.0 * std::f32::consts::PI * 55.0 * (blk * 480 + i) as f32 / sr).sin()
                })
                .collect();
            a.process_block(&buf);
        }
        // 強いキックを叩く
        let buf: Vec<f32> = (0..480)
            .map(|i| 0.95 * (2.0 * std::f32::consts::PI * 55.0 * i as f32 / sr).sin())
            .collect();
        let mut fired = false;
        for _ in 0..6 {
            if a.process_block(&buf).beat > 0.5 {
                fired = true;
            }
        }
        assert!(fired, "beat did not fire");
    }
}
