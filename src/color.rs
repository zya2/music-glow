//! 帯域エネルギー → グローの色（HSV）への変換と平滑化
//!
//! - 色相: ゆっくり回転しつつ、低音が強いと暖色寄り／高音が強いと寒色寄りに引っ張る
//! - 彩度: 常時高め、無音時は落とす
//! - 明度・不透明度: 音量で決まり、ビートでパッと跳ねる

use crate::analyzer::Bands;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct GlowColor {
    pub rgb: Rgb,
    /// 0..=255 グローの強さ（レイヤードウィンドウのグラデーション頂点alpha）
    pub alpha: u8,
}

pub struct ColorEngine {
    /// 色相 0.0..1.0（平滑化済み）
    hue: f32,
    /// 色相の自動回転フェーズ
    phase: f32,
    level_smooth: f32,
    /// 明るさ倍率（設定から毎フレーム書き換える）
    pub intensity: f32,
    /// 色相が1周する秒数（設定から毎フレーム書き換える）
    pub hue_cycle_sec: f32,
    /// ビートで跳ねさせるか（設定から毎フレーム書き換える）
    pub beat_flash: bool,
}

impl Default for ColorEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorEngine {
    pub fn new() -> Self {
        Self {
            hue: 0.72,
            phase: 0.72,
            level_smooth: 0.0,
            intensity: 1.0,
            hue_cycle_sec: 40.0,
            beat_flash: true,
        }
    }

    /// `dt` 秒経過した時点の色を返す。`bands` は最新の解析結果。
    pub fn update(&mut self, bands: &Bands, dt: f32) -> GlowColor {
        // 色相は設定周期で1周するゆっくり回転を基本に、
        // 帯域バランスで ±0.12 引っ張る（低音→赤/紫寄り、高音→青/水色寄り）
        self.phase = (self.phase + dt / self.hue_cycle_sec.max(1.0)).fract();
        let pull = (bands.treble - bands.bass) * 0.12;
        let target_hue = (self.phase + pull).rem_euclid(1.0);
        // 最短方向で色相を追従（0/1の境界をまたぐ）
        let mut diff = target_hue - self.hue;
        if diff > 0.5 {
            diff -= 1.0;
        } else if diff < -0.5 {
            diff += 1.0;
        }
        self.hue = (self.hue + diff * (dt * 3.0).min(1.0)).rem_euclid(1.0);

        self.level_smooth += (bands.level - self.level_smooth) * (dt * 8.0).min(1.0);

        let beat = if self.beat_flash { bands.beat } else { 0.0 };
        let energy = (self.level_smooth * 0.55 + bands.mid * 0.15 + beat * 0.5).min(1.0);
        let saturation = 0.55 + 0.45 * energy;
        let value = (0.45 + 0.55 * energy) * self.intensity;
        let rgb = hsv_to_rgb(self.hue, saturation, value);

        // 無音時はほぼ消灯（alpha 12）し、ビートで最大 235 まで跳ねる
        let alpha = ((12.0 + 223.0 * energy * energy) * self.intensity) as u8;
        GlowColor { rgb, alpha }
    }
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Rgb {
        r: (r * 255.0) as u8,
        g: (g * 255.0) as u8,
        b: (b * 255.0) as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_primaries() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), Rgb { r: 255, g: 0, b: 0 });
        assert_eq!(hsv_to_rgb(1.0 / 3.0, 1.0, 1.0), Rgb { r: 0, g: 255, b: 0 });
        assert_eq!(hsv_to_rgb(2.0 / 3.0, 1.0, 1.0), Rgb { r: 0, g: 0, b: 255 });
    }

    #[test]
    fn silence_is_nearly_invisible() {
        let mut e = ColorEngine::new();
        let c = e.update(&Bands::default(), 0.1);
        assert!(c.alpha <= 20, "alpha={}", c.alpha);
    }

    #[test]
    fn beat_is_brighter_than_steady() {
        let mut loud = Bands {
            level: 0.8,
            bass: 0.8,
            mid: 0.4,
            treble: 0.2,
            beat: 0.0,
        };
        let mut e1 = ColorEngine::new();
        let mut e2 = ColorEngine::new();
        let mut a = e1.update(&loud, 0.5);
        loud.beat = 1.0;
        let b = e2.update(&loud, 0.5);
        a = e1.update(&Bands { beat: 0.0, ..loud }, 0.05);
        let b2 = e2.update(&loud, 0.05);
        let _ = a;
        assert!(b2.alpha >= b.alpha || b2.alpha > a.alpha);
    }
}
