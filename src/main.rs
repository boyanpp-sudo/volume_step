#![windows_subsystem = "windows"]

use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, Rect as TrayRect, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_VOLUME_DOWN, VK_VOLUME_UP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CreatePopupMenu, DestroyMenu, FindWindowW, GetCursorPos,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, SetWindowsHookExW, ShowWindow, TrackPopupMenu, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOPMOST, KBDLLHOOKSTRUCT, MF_STRING, MSG, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_CENTERALIGN,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WH_KEYBOARD_LL, WM_KEYDOWN, WS_CAPTION,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
    WS_THICKFRAME,
};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

static STEP: AtomicI32 = AtomicI32::new(1);
static SENDER: OnceLock<Sender<f32>> = OnceLock::new();
static POPUP_OPEN: AtomicBool = AtomicBool::new(false);

const MENU_QUIT_ID: usize = 1;

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let key = (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode;
        let size = STEP.load(Ordering::Relaxed) as f32 / 100.0;

        let mut step = 0.0;
        if key == VK_VOLUME_UP.0 as u32 {
            step = size;
        } else if key == VK_VOLUME_DOWN.0 as u32 {
            step = -size;
        }

        if code >= 0 && step != 0.0 {
            if wparam.0 as u32 == WM_KEYDOWN
                && let Some(sender) = SENDER.get()
            {
                let _ = sender.send(step);
            }
            return LRESULT(1); // blocks the normal step of 2
        }

        CallNextHookEx(None, code, wparam, lparam)
    }
}

fn change_volume(step: f32) -> windows::core::Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;

        let speaker = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = speaker.Activate(CLSCTX_ALL, None)?;
        let level = volume.GetMasterVolumeLevelScalar()?;

        let new_level = (level + step).clamp(0.0, 1.0);

        volume.SetMasterVolumeLevelScalar(new_level, std::ptr::null())?;
        let percent = (new_level * 100.0).round();
        println!("Volume: {percent}%");
    }
    Ok(())
}

fn start_volume_keys() -> windows::core::Result<()> {
    unsafe {
        let (sender, receiver) = channel();
        let _ = SENDER.set(sender);

        thread::spawn(move || {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            for step in receiver {
                if let Err(error) = change_volume(step) {
                    println!("Error: {error}");
                }
            }
        });

        SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), None, 0)?;
        println!("Press a volume key. Ctrl+C stops.");

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {}
    }
    Ok(())
}

fn find_app_hwnd() -> Option<HWND> {
    unsafe {
        FindWindowW(None, w!("Volume Step"))
            .ok()
            .filter(|h| *h != HWND::default())
    }
}

fn strip_window_chrome(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let cleaned = (style
            & !(WS_CAPTION.0 as isize
                | WS_THICKFRAME.0 as isize
                | WS_MINIMIZEBOX.0 as isize
                | WS_MAXIMIZEBOX.0 as isize
                | WS_SYSMENU.0 as isize))
            | (WS_POPUP.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_STYLE, cleaned);

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let cleaned_ex = (ex_style & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_TOOLWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, cleaned_ex);

        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn show_popup_hwnd(hwnd: HWND, rect: Option<TrayRect>) {
    strip_window_chrome(hwnd);

    unsafe {
        let mut win_rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut win_rect);
        let width = win_rect.right - win_rect.left;
        let height = win_rect.bottom - win_rect.top;

        if let Some(icon_rect) = rect {
            let icon_left = icon_rect.position.x;
            let icon_top = icon_rect.position.y;
            let icon_width = icon_rect.size.width as f64;

            let x = (icon_left + (icon_width / 2.0) - (width as f64 / 2.0)).round() as i32;
            let y = (icon_top - height as f64 - 8.0).round() as i32;

            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        } else {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn hide_popup_hwnd(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn cursor_in_popup(hwnd: HWND, pad_px: i32) -> bool {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        pt.x >= rect.left - pad_px
            && pt.x <= rect.right + pad_px
            && pt.y >= rect.top - pad_px
            && pt.y <= rect.bottom + pad_px
    }
}

fn show_right_click_quit_menu(owner: Option<HWND>, rect: TrayRect) -> bool {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return false;
        };

        let label: Vec<u16> = "Quit\0".encode_utf16().collect();
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT_ID, PCWSTR(label.as_ptr()));

        let x = (rect.position.x + (rect.size.width as f64 / 2.0)).round() as i32;
        let y = (rect.position.y - 4.0).round() as i32;

        let target_hwnd = owner.unwrap_or_else(|| {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            HWND::default()
        });

        if target_hwnd != HWND::default() {
            let _ = SetForegroundWindow(target_hwnd);
        }

        let cmd = TrackPopupMenu(
            menu,
            TPM_BOTTOMALIGN | TPM_CENTERALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            x,
            y,
            0,
            target_hwnd,
            None,
        );

        let _ = DestroyMenu(menu);
        cmd.0 as usize == MENU_QUIT_ID
    }
}

struct App {
    step: i32,
    autostart: bool,
    chrome_stripped: bool,
    first_frame: bool,
    popup_open: bool,
    opened_at: Option<Instant>,
    hover_entered: bool,
    left_at: Option<Instant>,
    status: String,
    _tray: TrayIcon,
}

impl App {
    fn open_popup(&mut self, ui: &egui::Ui, rect: Option<TrayRect>) {
        self.popup_open = true;
        POPUP_OPEN.store(true, Ordering::Relaxed);
        self.opened_at = Some(Instant::now());
        self.hover_entered = false;
        self.left_at = None;

        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(true));
        if let Some(hwnd) = find_app_hwnd() {
            show_popup_hwnd(hwnd, rect);
        }
        ui.ctx().request_repaint();
    }

    fn hide_popup(&mut self, ui: &egui::Ui) {
        self.popup_open = false;
        POPUP_OPEN.store(false, Ordering::Relaxed);
        self.opened_at = None;
        self.hover_entered = false;
        self.left_at = None;

        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
        if let Some(hwnd) = find_app_hwnd() {
            hide_popup_hwnd(hwnd);
        }
        ui.ctx().request_repaint();
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if !self.chrome_stripped
            && let Some(hwnd) = find_app_hwnd()
        {
            strip_window_chrome(hwnd);
            self.chrome_stripped = true;
            if self.first_frame {
                self.first_frame = false;
                hide_popup_hwnd(hwnd);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    rect,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    rect,
                    ..
                } => {
                    if self.popup_open {
                        self.hide_popup(ui);
                    } else {
                        self.open_popup(ui, Some(rect));
                    }
                }
                TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Up,
                    rect,
                    ..
                } => {
                    self.hide_popup(ui);
                    if show_right_click_quit_menu(find_app_hwnd(), rect) {
                        std::process::exit(0);
                    }
                }
                _ => {}
            }
        }

        if ui.input(|i| i.viewport().close_requested()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_popup(ui);
        }

        if self.popup_open {
            let inside = find_app_hwnd()
                .map(|hwnd| cursor_in_popup(hwnd, 12))
                .unwrap_or(false);
            let any_down = ui.input(|i| i.pointer.any_down());

            if inside {
                self.hover_entered = true;
                self.left_at = None;
            } else if !any_down {
                let stale_unhovered = !self.hover_entered
                    && self
                        .opened_at
                        .map(|t| t.elapsed() > Duration::from_secs(5))
                        .unwrap_or(false);

                if self.hover_entered {
                    let left = self.left_at.get_or_insert_with(Instant::now);
                    if left.elapsed() > Duration::from_millis(250) {
                        self.hide_popup(ui);
                    }
                } else if stale_unhovered {
                    self.hide_popup(ui);
                }
            }
        }

        egui::Frame::central_panel(ui.style()).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.horizontal(|ui| {
                ui.heading("Volume Step");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Quit").clicked() {
                        std::process::exit(0);
                    }
                });
            });

            ui.add(egui::Slider::new(&mut self.step, 1..=10).text("Volume step"));
            STEP.store(self.step, Ordering::Relaxed);

            ui.checkbox(&mut self.autostart, "Start with Windows");

            if ui.button("Save").clicked() {
                let path = settings_path();
                let text = format!("{}\n{}", self.step, self.autostart);

                let file_result = path
                    .parent()
                    .map(std::fs::create_dir_all)
                    .unwrap_or(Ok(()))
                    .and_then(|_| std::fs::write(&path, text));
                let reg_result = set_autostart(self.autostart);

                self.status = match (file_result, reg_result) {
                    (Ok(()), Ok(())) => format!("Saved to {}", path.display()),
                    (Err(e), _) => format!("File error: {e}"),
                    (Ok(()), Err(e)) => format!("Registry error: {e}"),
                };
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
        });

        ui.ctx().request_repaint_after(Duration::from_millis(40));
    }
}

fn settings_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata)
            .join("VolumeStep")
            .join("settings.txt");
    }

    std::env::current_exe()
        .unwrap_or_else(|_| PathBuf::from("."))
        .with_file_name("settings.txt")
}

fn load_settings() -> (i32, bool) {
    let text = std::fs::read_to_string(settings_path()).unwrap_or_default();
    let mut lines = text.lines();

    let step = lines.next().and_then(|line| line.parse().ok()).unwrap_or(1);
    let autostart = lines.next() == Some("true");

    (step, autostart)
}

fn load_tray_icon() -> Icon {
    const PNG_BYTES: &[u8] = include_bytes!("../assets/icon.png");

    if let Ok(img) = image::load_from_memory(PNG_BYTES) {
        let mut rgba = img
            .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();

        for px in rgba.chunks_exact_mut(4) {
            if px[0] < 18 && px[1] < 18 && px[2] < 18 {
                px[3] = 0;
            }
        }

        if let Ok(icon) = Icon::from_rgba(rgba.into_raw(), 32, 32) {
            return icon;
        }
    }

    let fallback = vec![80u8, 160, 255, 255].repeat(16 * 16);
    Icon::from_rgba(fallback, 16, 16).expect("valid tray icon")
}

fn set_autostart(enabled: bool) -> std::io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = user.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;

    if enabled {
        let exe = std::env::current_exe()?;
        run.set_value("VolumeStep", &format!("\"{}\"", exe.display()))?;
    } else {
        let _ = run.delete_value("VolumeStep");
    }
    Ok(())
}

fn main() -> eframe::Result {
    let (step, autostart) = load_settings();
    STEP.store(step, Ordering::Relaxed);

    thread::spawn(|| {
        if let Err(error) = start_volume_keys() {
            println!("Error: {error}");
        }
    });

    let tray = TrayIconBuilder::new()
        .with_tooltip("Volume Step")
        .with_icon(load_tray_icon())
        .build()
        .expect("tray icon");

    let app = App {
        step,
        autostart,
        chrome_stripped: false,
        first_frame: true,
        popup_open: false,
        opened_at: None,
        hover_entered: false,
        left_at: None,
        status: String::new(),
        _tray: tray,
    };

    eframe::run_native(
        "Volume Step",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([340.0, 180.0])
                .with_decorations(false)
                .with_window_level(egui::WindowLevel::AlwaysOnTop)
                .with_visible(true),
            ..Default::default()
        },
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}