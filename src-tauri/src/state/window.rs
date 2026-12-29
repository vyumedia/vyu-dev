use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{LogicalSize, Manager, PhysicalPosition, PhysicalSize, Position, Size};
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Settings3, ICoreWebView2Settings4};
use windows::core::Interface;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};

use crate::constants::WINDOW_STATE_FILE;
use crate::types::SavedWindowState;

/// WebView2 ships browser affordances (native context menu, print, reload,
/// find, view source, devtools, form autofill) that do not belong in the
/// viewer. Disable them at the host level so they cannot appear on surfaces the
/// app does not cover, such as portalled overlays or the empty state.
pub fn disable_browser_ui(window: &tauri::WebviewWindow) {
    let result = window.with_webview(|webview| unsafe {
        let Ok(core) = webview.controller().CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings4.SetIsGeneralAutofillEnabled(false);
        }
    });
    if let Err(e) = result {
        eprintln!("Failed to disable WebView2 browser UI: {e}");
    }
}

#[derive(Default)]
pub struct Visibility {
    ready: AtomicBool,
    pending_show: AtomicBool,
    deferred_restore: AtomicBool,
    start_minimized: AtomicBool,
    pub reduced_motion: AtomicBool,
}

fn set_cloaked(window: &tauri::WebviewWindow, cloaked: bool) -> bool {
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let value = windows::core::BOOL::from(cloaked);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &value as *const _ as *const _,
            std::mem::size_of_val(&value) as u32,
        )
        .is_ok()
    }
}

fn fade_alpha(opening: bool, progress: f64) -> u8 {
    let t = progress.clamp(0.0, 1.0);
    let opacity = if opening {
        1.0 - (1.0 - t).powi(2)
    } else {
        1.0 - t * t
    };
    (opacity * 255.0).round() as u8
}

// Tao registers CS_OWNDC, which rules out WS_EX_LAYERED. Fade a live DWM
// copy on a temporary, non-activating surface with no opaque backing bitmap.
// The source stays cloaked until the handoff. Never change WebView2 styles.
// The surface is created and destroyed within this call, so every Win32 call
// for it runs on the calling thread. `reveal` calls this on a blocking worker
// thread so the sleep loop never stalls the UI thread.
fn fade(window: &tauri::WebviewWindow, opening: bool) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Dwm::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    if window
        .state::<Visibility>()
        .reduced_motion
        .load(Ordering::Relaxed)
        || window.is_minimized().unwrap_or(true)
        || !window.is_visible().unwrap_or(false)
    {
        return;
    }
    let Ok(hwnd) = window.hwnd() else { return };
    unsafe {
        let mut enabled = windows::core::BOOL::default();
        let mut rect = RECT::default();
        if SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_err()
            || !enabled.as_bool()
            || GetWindowRect(hwnd, &mut rect).is_err()
        {
            return;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let Ok(surface) = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT,
            windows::core::w!("STATIC"),
            None,
            WS_POPUP,
            rect.left,
            rect.top,
            width,
            height,
            None,
            None,
            None,
            None,
        ) else {
            return;
        };
        if let Ok(id) = DwmRegisterThumbnail(surface, hwnd) {
            let mut props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                opacity: fade_alpha(opening, 0.0),
                fVisible: true.into(),
                ..Default::default()
            };
            if DwmUpdateThumbnailProperties(id, &props).is_ok() {
                let _ = ShowWindow(surface, SW_SHOWNOACTIVATE);
                // Keep the proxy at the source's z-order, even for tray quit.
                let _ = SetWindowPos(
                    surface,
                    Some(hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                if opening || set_cloaked(window, true) {
                    let start = std::time::Instant::now();
                    let duration = if opening { 0.12 } else { 0.11 };
                    loop {
                        let t = start.elapsed().as_secs_f64() / duration;
                        props.opacity = fade_alpha(opening, t);
                        if DwmUpdateThumbnailProperties(id, &props).is_err() || t >= 1.0 {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(8));
                    }
                    if opening {
                        set_cloaked(window, false);
                    }
                }
            }
            let _ = DwmUnregisterThumbnail(id);
        }
        let _ = DestroyWindow(surface);
    }
}

pub fn hide(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    if !window.state::<Visibility>().ready.load(Ordering::Acquire) {
        return window.hide();
    }
    fade(window, false);
    let result = window.hide();
    set_cloaked(window, false);
    result
}

pub fn show(window: &tauri::WebviewWindow) {
    let state = window.state::<Visibility>();
    if !state.ready.load(Ordering::Acquire) {
        state.pending_show.store(true, Ordering::Release);
        return;
    }
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    let _ = window.show();
    let _ = window.set_focus();
}

pub fn show_at_startup(window: &tauri::WebviewWindow, skip: &Arc<AtomicBool>, minimized: bool) {
    // Maximizing can itself show a hidden HWND.
    let cloaked = set_cloaked(window, true);
    if cloaked {
        restore_window_state(window, skip);
        let _ = window.show();
        if minimized {
            let _ = window.minimize();
        }
    } else {
        let state = window.state::<Visibility>();
        state.start_minimized.store(minimized, Ordering::Relaxed);
        state.deferred_restore.store(true, Ordering::Release);
    }

    // Recovery only. Slow WebView2 or database initialization can exceed 4s.
    let window = window.clone();
    std::thread::spawn(move || loop {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::ERROR_TIMEOUT;
        use windows::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDRETRY, MB_ICONERROR, MB_RETRYCANCEL,
        };

        std::thread::sleep(Duration::from_secs(30));
        let state = window.state::<Visibility>();
        if state.ready.load(Ordering::Acquire) {
            break;
        }
        // Never reveal a blank renderer. Use the localized Windows timeout
        // message and buttons since the frontend itself failed to start.
        let error = std::io::Error::from_raw_os_error(ERROR_TIMEOUT.0 as i32);
        let title = HSTRING::from(window.app_handle().package_info().name.as_str());
        let choice = unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(error.to_string()),
                &title,
                MB_ICONERROR | MB_RETRYCANCEL,
            )
        };
        if state.ready.load(Ordering::Acquire) {
            break;
        }
        if choice != IDRETRY {
            window.app_handle().exit(1);
            break;
        }
        let _ = window.reload();
    });
}

pub async fn reveal(window: &tauri::WebviewWindow, reduced_motion: bool) {
    let window = window.clone();
    if let Err(e) = tauri::async_runtime::spawn_blocking(move || {
        reveal_blocking(&window, reduced_motion);
    })
    .await
    {
        eprintln!("Window reveal failed: {e}");
    }
}

fn reveal_blocking(window: &tauri::WebviewWindow, reduced_motion: bool) {
    let state = window.state::<Visibility>();
    if state.ready.swap(true, Ordering::AcqRel) {
        return;
    }
    state
        .reduced_motion
        .store(reduced_motion, Ordering::Relaxed);
    let deferred = state.deferred_restore.load(Ordering::Acquire);
    if deferred {
        restore_window_state(window, &Arc::new(AtomicBool::new(true)));
        let _ = window.show();
        if state.start_minimized.load(Ordering::Relaxed) {
            let _ = window.minimize();
        }
    }
    if state.pending_show.swap(false, Ordering::AcqRel) {
        show(window);
    }
    if !window.is_minimized().unwrap_or(true) {
        if !window.is_visible().unwrap_or(false) {
            let _ = window.show();
        }
        if !deferred {
            fade(window, true);
        }
    }
    set_cloaked(window, false);
    if !window.is_minimized().unwrap_or(true) {
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod fade_tests {
    use super::fade_alpha;

    #[test]
    fn fades_reach_both_endpoints_without_reversing() {
        for opening in [true, false] {
            let values: Vec<_> = (0..=100)
                .map(|i| fade_alpha(opening, i as f64 / 100.0))
                .collect();
            assert_eq!(values[0], if opening { 0 } else { 255 });
            assert_eq!(values[100], if opening { 255 } else { 0 });
            assert!(values
                .windows(2)
                .all(|p| if opening { p[0] <= p[1] } else { p[0] >= p[1] }));
        }
    }
}

/// Set while the window is in picture-in-picture mode. The mini geometry must
/// never replace the user's real window geometry on disk.
#[derive(Default)]
pub struct PipActive(pub AtomicBool);

/// Generation counter for window geometry animations. A newer request
/// supersedes a running one so overlapping PiP moves never fight for the frame.
#[derive(Default, Clone)]
pub struct WindowAnimation(pub Arc<AtomicU64>);

impl WindowAnimation {
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }
}

pub fn is_pip_active(app: &tauri::AppHandle) -> bool {
    app.try_state::<PipActive>()
        .map(|state| state.0.load(Ordering::Relaxed))
        .unwrap_or(false)
}

pub fn window_state_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(WINDOW_STATE_FILE))
}

pub fn load_window_state(app: &tauri::AppHandle) -> Option<SavedWindowState> {
    let path = window_state_path(app)?;
    let contents = fs::read_to_string(path).ok()?;
    serde_json::from_str(&contents).ok()
}

pub fn persist_window_state(window: &tauri::WebviewWindow, skip: &Arc<AtomicBool>) {
    if skip.load(Ordering::Relaxed)
        || is_pip_active(&window.app_handle())
        || window.is_minimized().unwrap_or(false)
    {
        return;
    }

    let Some(path) = window_state_path(&window.app_handle()) else {
        return;
    };

    let maximized = window.is_maximized().unwrap_or(false);
    let Ok(size) = window.inner_size() else {
        return;
    };

    // Kept while maximized too, so the window returns to the same monitor.
    let Ok(pos) = window.outer_position() else {
        return;
    };
    let (x, y) = (pos.x, pos.y);

    let state = SavedWindowState {
        x,
        y,
        width: size.width.max(400),
        height: size.height.max(300),
        maximized,
    };

    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    if let Ok(serialized) = serde_json::to_string_pretty(&state) {
        let _ = fs::write(path, serialized);
    }
}

/// Keep the window's top-left on a connected monitor's work area so the
/// title bar stays reachable after monitor layout changes.
fn position_on_monitor(window: &tauri::WebviewWindow, x: i32, y: i32) -> bool {
    const SLACK: i64 = 16;
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.iter().any(|monitor| {
        let area = monitor.work_area();
        let left = area.position.x as i64;
        let top = area.position.y as i64;
        let right = left + area.size.width as i64;
        let bottom = top + area.size.height as i64;
        let wx = x as i64;
        let wy = y as i64;
        wx >= left - SLACK && wx < right + SLACK && wy >= top - SLACK && wy < bottom + SLACK
    })
}

/// Restores the normal geometry persisted when PiP started. A webview reload
/// leaves the PiP-sized window behind with the guard still set, so the
/// frontend calls this on startup to land back on the user's real bounds.
pub fn recover_pip_window(window: &tauri::WebviewWindow) -> bool {
    let Some(state) = window.app_handle().try_state::<PipActive>() else {
        return false;
    };
    if !state.0.load(Ordering::Relaxed) {
        return false;
    }

    let skip = Arc::new(AtomicBool::new(false));
    restore_window_state(window, &skip);
    // Clear the guard only after the geometry is back so the restore frames are
    // not persisted in between.
    state.0.store(false, Ordering::Relaxed);

    // PiP lowers the limit while it is active. Mirrors tauri.conf.json.
    let _ = window.set_min_size(Some(Size::Logical(LogicalSize::new(400.0, 300.0))));
    let _ = window.set_background_color(None);
    true
}

pub fn restore_window_state(window: &tauri::WebviewWindow, skip: &Arc<AtomicBool>) {
    skip.store(true, Ordering::Relaxed);

    let Some(state) = load_window_state(&window.app_handle()) else {
        skip.store(false, Ordering::Relaxed);
        return;
    };

    let position_valid = position_on_monitor(window, state.x, state.y);

    if state.maximized {
        if state.width > 0 && state.height > 0 {
            let _ = window.set_size(Size::Physical(PhysicalSize::new(state.width, state.height)));
        }
        if position_valid {
            let _ =
                window.set_position(Position::Physical(PhysicalPosition::new(state.x, state.y)));
        }
        let _ = window.maximize();
    } else {
        let valid_size = state.width >= 400 && state.height >= 300;

        if valid_size {
            let _ = window.set_size(Size::Physical(PhysicalSize::new(state.width, state.height)));
        }

        if position_valid {
            let _ =
                window.set_position(Position::Physical(PhysicalPosition::new(state.x, state.y)));
        }
    }

    skip.store(false, Ordering::Relaxed);
}
