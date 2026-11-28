//! Windows 実行ループ: WASAPI取得 → 解析 → 色決定 → 帯へ反映
//!
//! コンソールは出ない（windows_subsystem="windows"）。
//! 常駐操作はトレイアイコンから：右クリックでメニュー（詳細設定／有効／終了）、
//! ダブルクリックでも詳細設定が開く。Escキーでも終了できる。

pub mod audio;
pub mod glow;
pub mod tray;

use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_QUIT,
};

use crate::analyzer::Analyzer;
use crate::color::{ColorEngine, GlowColor, Rgb};
use crate::settings::Settings;

pub fn run(thickness_arg: i32) -> i32 {
    unsafe {
        // 設定: 保存済みファイル優先、なければ既定値＋CLIの厚み
        let mut settings = tray::load_settings().unwrap_or_default();
        if tray::load_settings().is_none() {
            settings.thickness = thickness_arg;
        }
        settings = settings.clamped();
        tray::init_state(settings);

        let tray_hwnd = match tray::create_tray_window() {
            Ok(h) => h,
            Err(_) => return 1,
        };

        let mut audio = match audio::Loopback::new() {
            Ok(a) => a,
            Err(_) => {
                tray::remove_tray(tray_hwnd);
                return 1;
            }
        };
        let mut frame = match glow::GlowFrame::new(settings.thickness) {
            Ok(f) => f,
            Err(_) => {
                tray::remove_tray(tray_hwnd);
                return 1;
            }
        };
        let mut frame_thickness = settings.thickness;
        let mut was_enabled = settings.enabled;

        let mut analyzer = Analyzer::new(audio.sample_rate);
        let mut engine = ColorEngine::new();
        let mut last = Instant::now();
        let mut msg = MSG::default();

        let exit_code = loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if msg.message == WM_QUIT || tray::quit_requested() {
                break 0;
            }
            if GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 {
                break 0;
            }

            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().min(0.1);
            last = now;

            // 設定のライブ反映
            let s: Settings = tray::current_settings();
            if s.thickness != frame_thickness {
                if let Ok(new_frame) = glow::GlowFrame::new(s.thickness) {
                    frame = new_frame;
                    frame_thickness = s.thickness;
                }
            }
            if was_enabled && !s.enabled {
                // 消灯を一度だけ反映
                frame.apply(GlowColor {
                    rgb: Rgb { r: 0, g: 0, b: 0 },
                    alpha: 0,
                });
            }
            was_enabled = s.enabled;

            let mut bands = None;
            let drained = audio.drain(|block| {
                bands = Some(analyzer.process_block(block));
            });
            match drained {
                Ok(0) => std::thread::sleep(Duration::from_millis(6)),
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }

            if s.enabled {
                let mut bands = bands.unwrap_or_default();
                bands.level = (bands.level * s.sensitivity).min(1.0);
                bands.bass = (bands.bass * s.sensitivity).min(1.0);
                bands.mid = (bands.mid * s.sensitivity).min(1.0);
                bands.treble = (bands.treble * s.sensitivity).min(1.0);
                engine.intensity = s.intensity;
                engine.hue_cycle_sec = s.hue_cycle_sec;
                engine.beat_flash = s.beat_flash;
                let color = engine.update(&bands, dt.max(0.004));
                frame.apply(color);
            }
        };

        tray::remove_tray(tray_hwnd);
        exit_code
    }
}
