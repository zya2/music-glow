//! トレイ（通知領域）アイコン＋右クリックメニュー＋詳細設定ウィンドウ
//!
//! - 非表示のメッセージ専用ウィンドウがトレイ通知を受ける
//! - 右クリック: メニュー（詳細設定… / 有効チェック / 終了）
//! - 詳細設定: 数値入力＋チェックボックスの小さなウィンドウ。OKで即反映し
//!   %APPDATA%\music-glow\settings.txt に保存する
//! - 設定の実体は `STATE` にあり、実行ループは毎フレーム読みに行く

use std::sync::{Mutex, OnceLock};

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::settings::Settings;

pub const WM_TRAY: u32 = WM_APP + 1;

const ID_SETTINGS: usize = 1001;
const ID_TOGGLE: usize = 1002;
const ID_EXIT: usize = 1003;

const ID_EDIT_THICK: i32 = 2001;
const ID_EDIT_INTENSITY: i32 = 2002;
const ID_EDIT_SENSITIVITY: i32 = 2003;
const ID_EDIT_HUE: i32 = 2004;
const ID_CHK_BEAT: i32 = 2005;
const ID_CHK_ENABLED: i32 = 2006;

pub struct Shared {
    pub settings: Settings,
    pub quit: bool,
}

static STATE: OnceLock<Mutex<Shared>> = OnceLock::new();

fn state() -> &'static Mutex<Shared> {
    STATE.get_or_init(|| {
        Mutex::new(Shared {
            settings: Settings::default(),
            quit: false,
        })
    })
}

pub fn init_state(settings: Settings) {
    let mut s = state().lock().unwrap();
    s.settings = settings;
}

pub fn current_settings() -> Settings {
    state().lock().unwrap().settings
}

pub fn quit_requested() -> bool {
    state().lock().unwrap().quit
}

fn set_settings(settings: Settings) {
    let mut s = state().lock().unwrap();
    s.settings = settings.clamped();
    drop(s);
    save_settings();
}

pub fn settings_path() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("music-glow").join("settings.txt")
}

pub fn load_settings() -> Option<Settings> {
    let text = std::fs::read_to_string(settings_path()).ok()?;
    Some(Settings::parse(&text))
}

pub fn save_settings() {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, current_settings().serialize());
}

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// トレイ用の非表示ウィンドウを作り、アイコンを登録する
pub unsafe fn create_tray_window() -> Result<HWND> {
    let instance = GetModuleHandleW(None)?;
    let hinst = windows::Win32::Foundation::HINSTANCE(instance.0);

    let tray_class = w!("MusicGlowTrayWnd");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wndproc),
        hInstance: hinst,
        lpszClassName: tray_class,
        ..Default::default()
    };
    RegisterClassW(&wc);

    let settings_class = w!("MusicGlowSettingsWnd");
    let wc2 = WNDCLASSW {
        lpfnWndProc: Some(settings_wndproc),
        hInstance: hinst,
        lpszClassName: settings_class,
        ..Default::default()
    };
    RegisterClassW(&wc2);

    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        tray_class,
        w!("music-glow"),
        WINDOW_STYLE(0),
        0,
        0,
        0,
        0,
        HWND_MESSAGE,
        None,
        hinst,
        None,
    )?;

    let icon = LoadIconW(None, IDI_APPLICATION)?;
    let mut tip = [0u16; 128];
    for (i, u) in "music-glow".encode_utf16().enumerate() {
        tip[i] = u;
    }
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        szTip: tip,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_ADD, &data);
    Ok(hwnd)
}

pub unsafe fn remove_tray(hwnd: HWND) {
    let data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    let _ = DestroyWindow(hwnd);
}

unsafe extern "system" fn tray_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TRAY {
        let event = (lparam.0 & 0xFFFF) as u32;
        if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
            show_menu(hwnd);
            return LRESULT(0);
        }
        if event == WM_LBUTTONDBLCLK {
            open_settings(hwnd);
            return LRESULT(0);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn show_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else { return };
    let settings_text = wstr("詳細設定...");
    let enabled = current_settings().enabled;
    let toggle_text = wstr("有効");
    let exit_text = wstr("終了");
    let toggle_flags = if enabled {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING
    };
    let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, PCWSTR(settings_text.as_ptr()));
    let _ = AppendMenuW(menu, toggle_flags, ID_TOGGLE, PCWSTR(toggle_text.as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, PCWSTR(exit_text.as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    match cmd.0 as usize {
        ID_SETTINGS => open_settings(hwnd),
        ID_TOGGLE => {
            let mut s = current_settings();
            s.enabled = !s.enabled;
            set_settings(s);
        }
        ID_EXIT => {
            state().lock().unwrap().quit = true;
        }
        _ => {}
    }
}

// ---------- 詳細設定ウィンドウ ----------

unsafe fn set_font(hwnd: HWND) {
    let font = GetStockObject(DEFAULT_GUI_FONT);
    SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
}

unsafe fn add_label(parent: HWND, x: i32, y: i32, w_: i32, text: &str) {
    let t = wstr(text);
    if let Ok(c) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("STATIC"),
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE,
        x,
        y,
        w_,
        20,
        parent,
        None,
        None,
        None,
    ) {
        set_font(c);
    }
}

unsafe fn add_edit(parent: HWND, id: i32, x: i32, y: i32, value: &str) {
    let t = wstr(value);
    if let Ok(c) = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        w!("EDIT"),
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        x,
        y,
        80,
        24,
        parent,
        HMENU(id as *mut core::ffi::c_void),
        None,
        None,
    ) {
        set_font(c);
    }
}

unsafe fn add_check(parent: HWND, id: i32, x: i32, y: i32, text: &str, checked: bool) {
    let t = wstr(text);
    if let Ok(c) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        x,
        y,
        280,
        22,
        parent,
        HMENU(id as *mut core::ffi::c_void),
        None,
        None,
    ) {
        set_font(c);
        SendMessageW(
            c,
            BM_SETCHECK,
            WPARAM(if checked { 1 } else { 0 }),
            LPARAM(0),
        );
    }
}

unsafe fn add_button(parent: HWND, id: i32, x: i32, y: i32, text: &str) {
    let t = wstr(text);
    if let Ok(c) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("BUTTON"),
        PCWSTR(t.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        x,
        y,
        90,
        28,
        parent,
        HMENU(id as *mut core::ffi::c_void),
        None,
        None,
    ) {
        set_font(c);
    }
}

unsafe fn read_edit(parent: HWND, id: i32) -> String {
    let Ok(ctrl) = GetDlgItem(parent, id) else {
        return String::new();
    };
    let mut buf = [0u16; 64];
    let len = GetWindowTextW(ctrl, &mut buf);
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

unsafe fn read_check(parent: HWND, id: i32) -> bool {
    let Ok(ctrl) = GetDlgItem(parent, id) else {
        return false;
    };
    SendMessageW(ctrl, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1
}

unsafe fn open_settings(owner: HWND) {
    // 既に開いていれば前面に出すだけ
    let class = w!("MusicGlowSettingsWnd");
    if let Ok(existing) = FindWindowW(class, None) {
        if !existing.is_invalid() {
            let _ = SetForegroundWindow(existing);
            return;
        }
    }
    let s = current_settings();
    let title = wstr("music-glow 詳細設定");
    let Ok(win) = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        class,
        PCWSTR(title.as_ptr()),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        360,
        330,
        owner,
        None,
        None,
        None,
    ) else {
        return;
    };
    set_font(win);

    add_label(win, 16, 14, 200, "帯の厚み (px, 6-120)");
    add_edit(win, ID_EDIT_THICK, 240, 12, &s.thickness.to_string());
    add_label(win, 16, 52, 200, "明るさ (%, 10-100)");
    add_edit(
        win,
        ID_EDIT_INTENSITY,
        240,
        50,
        &((s.intensity * 100.0) as i32).to_string(),
    );
    add_label(win, 16, 90, 200, "感度 (%, 30-300)");
    add_edit(
        win,
        ID_EDIT_SENSITIVITY,
        240,
        88,
        &((s.sensitivity * 100.0) as i32).to_string(),
    );
    add_label(win, 16, 128, 220, "色の回転周期 (秒, 5-240)");
    add_edit(
        win,
        ID_EDIT_HUE,
        240,
        126,
        &(s.hue_cycle_sec as i32).to_string(),
    );
    add_check(
        win,
        ID_CHK_BEAT,
        16,
        166,
        "ビートで光を跳ねさせる",
        s.beat_flash,
    );
    add_check(win, ID_CHK_ENABLED, 16, 194, "グロー有効", s.enabled);
    add_button(win, IDOK.0, 130, 240, "OK");
    add_button(win, IDCANCEL.0, 232, 240, "キャンセル");
    let _ = SetForegroundWindow(win);
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            if id == IDOK.0 {
                let cur = current_settings();
                let mut s = cur;
                if let Ok(v) = read_edit(hwnd, ID_EDIT_THICK).parse::<i32>() {
                    s.thickness = v;
                }
                if let Ok(v) = read_edit(hwnd, ID_EDIT_INTENSITY).parse::<i32>() {
                    s.intensity = v as f32 / 100.0;
                }
                if let Ok(v) = read_edit(hwnd, ID_EDIT_SENSITIVITY).parse::<i32>() {
                    s.sensitivity = v as f32 / 100.0;
                }
                if let Ok(v) = read_edit(hwnd, ID_EDIT_HUE).parse::<i32>() {
                    s.hue_cycle_sec = v as f32;
                }
                s.beat_flash = read_check(hwnd, ID_CHK_BEAT);
                s.enabled = read_check(hwnd, ID_CHK_ENABLED);
                set_settings(s);
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            if id == IDCANCEL.0 {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
