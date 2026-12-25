#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod config;
mod models;
mod providers;
mod theme;

use app::LuminaApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Lumina")
            .with_inner_size([1280.0, 810.0])
            .with_min_inner_size([940.0, 620.0])
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };

    eframe::run_native(
        "Lumina",
        options,
        Box::new(|cc| {
            apply_os_window_effects(cc);
            Ok(Box::new(LuminaApp::new(cc)))
        }),
    )
}

fn apply_os_window_effects(cc: &eframe::CreationContext<'_>) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmSetWindowAttribute(
                hwnd: isize,
                dw_attribute: u32,
                pv_attribute: *const i32,
                cb_attribute: u32,
            ) -> i32;
        }

        if let Ok(handle) = cc.window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                let hwnd = win32.hwnd.get();
                unsafe {
                    // Windows 11 hardware-antialiased rounded corners + native drop shadow
                    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
                    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
                    const DWMWCP_ROUND: i32 = 2;
                    let dark: i32 = 1;
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        &dark,
                        std::mem::size_of::<i32>() as u32,
                    );
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        &DWMWCP_ROUND,
                        std::mem::size_of::<i32>() as u32,
                    );
                }
            }
        }

        // Deep smoky obsidian Acrylic blur behind the frameless rounded window
        if window_vibrancy::apply_acrylic(cc, Some((9, 10, 15, 170))).is_err() {
            let _ = window_vibrancy::apply_blur(cc, Some((9, 10, 15, 180)));
        }
    }

    #[cfg(target_os = "macos")]
    {
        let _ = window_vibrancy::apply_vibrancy(
            cc,
            window_vibrancy::NSVisualEffectMaterial::UnderWindowBackground,
            None,
            Some(18.0),
        );
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = cc;
    }
}
