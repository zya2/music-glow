//! Windows 実行ループ: WASAPI取得 → 解析 → 色決定 → 帯へ反映
//!
//! 終了方法: Esc キー（グローバルに GetAsyncKeyState で監視）。
//! 帯はクリック透過＋非アクティブなので、操作を一切邪魔しない。

pub mod audio;
pub mod glow;

use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_QUIT,
};

use crate::analyzer::Analyzer;
use crate::color::ColorEngine;

pub fn run(thickness: i32) -> i32 {
    unsafe {
        let mut audio = match audio::Loopback::new() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("audio init failed: {e}");
                return 1;
            }
        };
        let mut frame = match glow::GlowFrame::new(thickness) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("glow init failed: {e}");
                return 1;
            }
        };

        let mut analyzer = Analyzer::new(audio.sample_rate);
        let mut engine = ColorEngine::new();
        let mut last = Instant::now();
        let mut msg = MSG::default();

        loop {
            // メッセージ処理（帯ウィンドウの最低限の処理）
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return 0;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 {
                return 0;
            }

            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().min(0.1);
            last = now;

            let mut bands = None;
            let drained = audio.drain(|block| {
                bands = Some(analyzer.process_block(block));
            });
            match drained {
                Ok(0) => {
                    // データなし: 色だけ時間で減衰させるため前回値で更新し、少し待つ
                    std::thread::sleep(Duration::from_millis(6));
                }
                Ok(_) => {}
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            let bands = bands.unwrap_or_default();
            let color = engine.update(&bands, dt.max(0.004));
            frame.apply(color);
        }
    }
}
