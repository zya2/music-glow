//! 画面端グロー: 薄いレイヤードウィンドウ × 4本（上／下／左／右）
//!
//! 画面全体のウィンドウは作らない。各帯は「厚み 28px × 画面の辺の長さ」だけの
//! 32bit DIB を1枚持ち、UpdateLayeredWindow で差し替える。
//! 1920x1080 でも総バッファは約 0.6MB、描画コストも帯の面積分だけ。
//! WS_EX_TRANSPARENT でクリックは素通り、WS_EX_NOACTIVATE でフォーカスも奪わない。

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, RegisterClassW, ShowWindow, UpdateLayeredWindow,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::color::GlowColor;

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// 最小のウィンドウプロシージャ（帯は入力を受けないので既定処理へ流すだけ）
unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam)
}

struct Strip {
    hwnd: HWND,
    edge: Edge,
    pos_x: i32,
    pos_y: i32,
    width: i32,
    height: i32,
    mem_dc: HDC,
    dib: HBITMAP,
    bits: *mut u32,
    last: Option<(u8, u8, u8, u8)>, // (r,g,b,alpha) 前回値（無変化なら描かない）
}

impl Strip {
    unsafe fn new(edge: Edge, x: i32, y: i32, width: i32, height: i32) -> Result<Self> {
        let instance = GetModuleHandleW(None)?;
        let hinst = windows::Win32::Foundation::HINSTANCE(instance.0);
        let class_name = w!("MusicGlowStrip");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc); // 2本目以降は失敗するが問題ない

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_NOACTIVATE.0
                    | WS_EX_TOOLWINDOW.0,
            ),
            class_name,
            PCWSTR::null(),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            hinst,
            None,
        )?;

        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen_dc = windows::Win32::Graphics::Gdi::GetDC(None);
        let mem_dc = CreateCompatibleDC(screen_dc);
        let dib = CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)?;
        windows::Win32::Graphics::Gdi::ReleaseDC(None, screen_dc);
        SelectObject(mem_dc, dib);

        let strip = Self {
            hwnd,
            edge,
            pos_x: x,
            pos_y: y,
            width,
            height,
            mem_dc,
            dib,
            bits: bits_ptr as *mut u32,
            last: None,
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(strip)
    }

    /// 色を反映する。前回と実質同じなら何もしない（負荷ゼロ）。
    unsafe fn apply(&mut self, color: GlowColor) {
        let key = (color.rgb.r, color.rgb.g, color.rgb.b, color.alpha);
        if self.last == Some(key) {
            return;
        }
        self.last = Some(key);

        let (r, g, b, top_alpha) = (
            color.rgb.r as u32,
            color.rgb.g as u32,
            color.rgb.b as u32,
            color.alpha as u32,
        );
        let thickness = match self.edge {
            Edge::Top | Edge::Bottom => self.height,
            Edge::Left | Edge::Right => self.width,
        } as u32;

        let pixels = std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                // 画面端からの距離 0..thickness-1（0=画面の縁）
                let dist = match self.edge {
                    Edge::Top => y as u32,
                    Edge::Bottom => (self.height - 1 - y) as u32,
                    Edge::Left => x as u32,
                    Edge::Right => (self.width - 1 - x) as u32,
                };
                let t = dist as f32 / thickness as f32;
                let falloff = (1.0 - t) * (1.0 - t);
                let a = (top_alpha as f32 * falloff) as u32;
                // プレマルチプライド BGRA
                let pr = r * a / 255;
                let pg = g * a / 255;
                let pb = b * a / 255;
                pixels[(y * self.width + x) as usize] = (a << 24) | (pr << 16) | (pg << 8) | pb;
            }
        }

        let win_pos = POINT {
            x: self.pos_x,
            y: self.pos_y,
        };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            self.hwnd,
            None,
            Some(&win_pos),
            Some(&size),
            self.mem_dc,
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.mem_dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// プライマリモニタの4辺に帯を配置する
pub struct GlowFrame {
    strips: Vec<Strip>,
}

impl GlowFrame {
    pub unsafe fn new(thickness: i32) -> Result<Self> {
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        let t = thickness;
        let strips = vec![
            Strip::new(Edge::Top, 0, 0, w, t)?,
            Strip::new(Edge::Bottom, 0, h - t, w, t)?,
            Strip::new(Edge::Left, 0, 0, t, h)?,
            Strip::new(Edge::Right, w - t, 0, t, h)?,
        ];
        Ok(Self { strips })
    }

    pub unsafe fn apply(&mut self, color: GlowColor) {
        for s in &mut self.strips {
            s.apply(color);
        }
    }
}
