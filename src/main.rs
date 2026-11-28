// Windows ではコンソールウィンドウを出さず、トレイ常駐で起動する
#![cfg_attr(windows, windows_subsystem = "windows")]

mod analyzer;
mod color;
mod settings;

#[cfg(windows)]
mod win;

#[cfg(not(windows))]
use analyzer::Analyzer;
#[cfg(not(windows))]
use color::ColorEngine;

fn parse_thickness() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let mut t = 28i32;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--thickness" {
            if let Some(v) = args.get(i + 1) {
                if let Ok(n) = v.parse::<i32>() {
                    t = n.clamp(6, 120);
                }
            }
        }
        i += 1;
    }
    t
}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run(parse_thickness()));
}

/// Windows 以外ではパイプラインの自己診断デモを走らせる
/// （55Hzキック＋コード感のある合成音で解析→色決定が動くことを確認する）
#[cfg(not(windows))]
fn main() {
    let sr = 48_000.0f32;
    let mut analyzer = Analyzer::new(sr);
    let mut engine = ColorEngine::new();
    let block = 480usize;
    let dt = block as f32 / sr;
    println!("music-glow self-test (non-Windows build)");
    for step in 0..200 {
        // 0.5秒ごとにキック、持続するシンセパッドを模す
        let mut buf = vec![0.0f32; block];
        for (i, v) in buf.iter_mut().enumerate() {
            let t = (step * block + i) as f32 / sr;
            let kick_env = if (t % 0.5) < 0.12 { 1.0 } else { 0.05 };
            *v = 0.7 * kick_env * (2.0 * std::f32::consts::PI * 55.0 * t).sin()
                + 0.15 * (2.0 * std::f32::consts::PI * 440.0 * t).sin()
                + 0.08 * (2.0 * std::f32::consts::PI * 6_000.0 * t).sin();
        }
        let bands = analyzer.process_block(&buf);
        let c = engine.update(&bands, dt);
        if step % 25 == 0 {
            println!(
                "t={:4.1}s level={:.2} bass={:.2} beat={:.2} -> rgb=({:3},{:3},{:3}) alpha={:3}",
                step as f32 * dt,
                bands.level,
                bands.bass,
                bands.beat,
                c.rgb.r,
                c.rgb.g,
                c.rgb.b,
                c.alpha
            );
        }
    }
    println!("ok");
}
