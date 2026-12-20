//! Shows the first image before the real window is ready.
//!
//! Loading the graphics driver takes about half a second, much longer than decoding a photo. So a
//! plain Windows window covers the screen right away and gets the image painted at exactly the
//! place where the real window, appearing on top of it a moment later, will show it.

use crate::app::{BACKGROUND, BAR, BAR_HEIGHT, GAP};
use crate::config::Config;
use egui::ColorImage;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{
        BI_BITFIELDS, BITMAPINFO, BITMAPV4HEADER, CreateSolidBrush, DIB_RGB_COLORS, DeleteObject, FillRect,
        GetDC, HDC, ReleaseDC, SetDIBitsToDevice,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext},
        Input::KeyboardAndMouse::VK_ESCAPE,
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetSystemMetrics, IDC_ARROW,
            LoadCursorW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, WM_KEYDOWN,
            WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
        },
    },
};

/// Closes the window when dropped.
pub struct Splash(Arc<AtomicBool>);

impl Drop for Splash {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn show(config: &Config, image: Receiver<ColorImage>) -> Splash {
    let done = Arc::new(AtomicBool::new(false));
    let (config, stop) = (config.clone(), done.clone());
    // SAFETY: the window and everything belonging to it stay on this one thread.
    std::thread::spawn(move || unsafe { run(&config, image, &stop) });
    Splash(done)
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_KEYDOWN && w == VK_ESCAPE as usize {
        std::process::exit(0);
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn colour(c: egui::Color32) -> u32 {
    u32::from_le_bytes([c.r(), c.g(), c.b(), 0])
}

unsafe fn fill(dc: HDC, rect: [i32; 4], color: egui::Color32) {
    let [left, top, right, bottom] = rect;
    unsafe {
        let brush = CreateSolidBrush(colour(color));
        FillRect(dc, &RECT { left, top, right, bottom }, brush);
        DeleteObject(brush);
    }
}

unsafe fn run(config: &Config, image: Receiver<ColorImage>, done: &AtomicBool) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class: Vec<u16> = "MostrazoSplash\0".encode_utf16().collect();
        let instance = GetModuleHandleW(std::ptr::null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(handle),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: CreateSolidBrush(colour(BACKGROUND)),
            ..std::mem::zeroed()
        });
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW, // not in the taskbar
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return;
        }

        // The same layout as in app.rs
        let scale = GetDpiForWindow(window) as f32 / 96.0;
        let pixels = |points: f32| (points * scale).round() as i32;
        let top = if config.show_info { pixels(BAR_HEIGHT) } else { 0 };
        let thumb = pixels(config.thumb_height) as f32 / scale;
        let bottom = if config.show_thumbs { h - pixels(thumb + 2.0 * GAP) } else { h };

        let started = Instant::now();
        let mut message: MSG = std::mem::zeroed();
        let mut bars_drawn = false;
        while !done.load(Ordering::Relaxed) && started.elapsed() < Duration::from_secs(10) {
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
            if !bars_drawn {
                bars_drawn = true;
                let dc = GetDC(window);
                fill(dc, [0, 0, w, top], BAR);
                fill(dc, [0, bottom, w, h], BAR);
                ReleaseDC(window, dc);
            }
            if let Ok(image) = image.recv_timeout(Duration::from_millis(3)) {
                let [iw, ih] = image.resolution().map(|v| v as i32);
                let x = (w - iw).div_euclid(2);
                let y = top + (bottom - top - ih).div_euclid(2);
                let dc = GetDC(window);
                paint(dc, &image, x, y);
                ReleaseDC(window, dc);
            } else {
                // Returns at once when no image will come any more.
                std::thread::sleep(Duration::from_millis(3));
            }
        }
        DestroyWindow(window);
    }
}

unsafe fn paint(dc: HDC, image: &ColorImage, x: i32, y: i32) {
    let [w, h] = image.resolution();
    unsafe {
        let mut header: BITMAPV4HEADER = std::mem::zeroed();
        header.bV4Size = size_of::<BITMAPV4HEADER>() as u32;
        header.bV4Width = w as i32;
        header.bV4Height = -(h as i32); // rows from top to bottom
        header.bV4Planes = 1;
        header.bV4BitCount = 32;
        header.bV4V4Compression = BI_BITFIELDS;
        header.bV4RedMask = 0x0000_00FF;
        header.bV4GreenMask = 0x0000_FF00;
        header.bV4BlueMask = 0x00FF_0000;
        SetDIBitsToDevice(
            dc,
            x,
            y,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            image.as_raw().as_ptr().cast(),
            (&raw const header).cast::<BITMAPINFO>(),
            DIB_RGB_COLORS,
        );
    }
}
