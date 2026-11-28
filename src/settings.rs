//! ユーザー設定（プラットフォーム非依存）
//!
//! 保存形式は依存ゼロの単純な key=value テキスト。
//! Windows では %APPDATA%\music-glow\settings.txt に置く。

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// 帯の厚み px
    pub thickness: i32,
    /// 明るさ倍率 0.1..=1.0
    pub intensity: f32,
    /// 感度倍率 0.3..=3.0（帯域レベルに掛ける）
    pub sensitivity: f32,
    /// 色相が1周する秒数 5..=240
    pub hue_cycle_sec: f32,
    /// ビートで光を跳ねさせるか
    pub beat_flash: bool,
    /// グロー有効
    pub enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            thickness: 28,
            intensity: 1.0,
            sensitivity: 1.0,
            hue_cycle_sec: 40.0,
            beat_flash: true,
            enabled: true,
        }
    }
}

impl Settings {
    pub fn clamped(mut self) -> Self {
        self.thickness = self.thickness.clamp(6, 120);
        self.intensity = self.intensity.clamp(0.1, 1.0);
        self.sensitivity = self.sensitivity.clamp(0.3, 3.0);
        self.hue_cycle_sec = self.hue_cycle_sec.clamp(5.0, 240.0);
        self
    }

    pub fn serialize(&self) -> String {
        format!(
            "thickness={}\nintensity={:.2}\nsensitivity={:.2}\nhue_cycle_sec={:.0}\nbeat_flash={}\nenabled={}\n",
            self.thickness,
            self.intensity,
            self.sensitivity,
            self.hue_cycle_sec,
            self.beat_flash as u8,
            self.enabled as u8
        )
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "thickness" => s.thickness = v.parse().unwrap_or(s.thickness),
                "intensity" => s.intensity = v.parse().unwrap_or(s.intensity),
                "sensitivity" => s.sensitivity = v.parse().unwrap_or(s.sensitivity),
                "hue_cycle_sec" => s.hue_cycle_sec = v.parse().unwrap_or(s.hue_cycle_sec),
                "beat_flash" => s.beat_flash = v == "1" || v == "true",
                "enabled" => s.enabled = v == "1" || v == "true",
                _ => {}
            }
        }
        s.clamped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let s = Settings {
            thickness: 40,
            intensity: 0.5,
            sensitivity: 2.0,
            hue_cycle_sec: 90.0,
            beat_flash: false,
            enabled: false,
        };
        assert_eq!(Settings::parse(&s.serialize()), s);
    }

    #[test]
    fn garbage_is_default_and_clamped() {
        let s = Settings::parse("thickness=9999\nfoo=bar\nintensity=x\n");
        assert_eq!(s.thickness, 120);
        assert_eq!(s.intensity, 1.0);
    }
}
