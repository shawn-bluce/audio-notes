//! Development aids, enabled only by environment variables:
//! `AN_SCRIPT="step;step;..."` drives the UI and `AN_SNAPSHOT_DIR` receives
//! PNG captures of the app's own window (no screen-recording permission is
//! needed to capture your own windows).

use std::ffi::c_void;
use std::path::Path;

use core_foundation::base::TCFType;
use core_foundation::string::CFString;
use core_foundation::url::CFURL;

#[repr(C)]
#[derive(Clone, Copy)]
#[cfg_attr(feature = "snapshot", allow(dead_code))]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[cfg_attr(feature = "snapshot", allow(dead_code))]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCreateImage(
        bounds: CGRect,
        list_option: u32,
        window_id: u32,
        image_option: u32,
    ) -> *mut c_void;
    fn CGImageRelease(img: *mut c_void);
}
#[cfg_attr(feature = "snapshot", allow(dead_code))]
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithURL(
        url: *const c_void,
        ty: *const c_void,
        count: usize,
        opts: *const c_void,
    ) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, img: *mut c_void, props: *const c_void);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
}
#[cfg_attr(feature = "snapshot", allow(dead_code))]
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

/// Window number of the app's largest visible window.
#[cfg_attr(feature = "snapshot", allow(dead_code))]
fn main_window_number() -> Option<u32> {
    let mtm = objc2::MainThreadMarker::new()?;
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let mut best: Option<(f64, isize)> = None;
    for w in app.windows().iter() {
        if !w.isVisible() {
            continue;
        }
        let f = w.frame();
        let area = f.size.width * f.size.height;
        if best.is_none_or(|(a, _)| area > a) {
            best = Some((area, w.windowNumber()));
        }
    }
    best.map(|(_, n)| n as u32)
}

/// Saves a PNG of the main window to `path` (window-server capture; needs the
/// window to be on screen and the display awake).
#[cfg_attr(feature = "snapshot", allow(dead_code))]
pub fn snapshot(path: &Path) -> bool {
    let Some(id) = main_window_number() else {
        return false;
    };
    const INCLUDING_WINDOW: u32 = 1 << 3;
    const BOUNDS_IGNORE_FRAMING: u32 = 1;
    let null = CGRect {
        x: f64::INFINITY,
        y: f64::INFINITY,
        w: 0.,
        h: 0.,
    };
    unsafe {
        let img = CGWindowListCreateImage(null, INCLUDING_WINDOW, id, BOUNDS_IGNORE_FRAMING);
        if img.is_null() {
            return false;
        }
        let Some(url) = CFURL::from_path(path, false) else {
            CGImageRelease(img);
            return false;
        };
        let ty = CFString::new("public.png");
        let dest = CGImageDestinationCreateWithURL(
            url.as_concrete_TypeRef() as *const c_void,
            ty.as_concrete_TypeRef() as *const c_void,
            1,
            std::ptr::null(),
        );
        if dest.is_null() {
            CGImageRelease(img);
            return false;
        }
        CGImageDestinationAddImage(dest, img, std::ptr::null());
        let ok = CGImageDestinationFinalize(dest);
        CFRelease(dest);
        CGImageRelease(img);
        ok
    }
}

/// Saves a PNG of `window`. With the `snapshot` feature the frame is drawn and
/// rasterised offscreen, so it works while the display sleeps or the window is
/// covered; without it, falls back to a window-server capture.
#[cfg(feature = "snapshot")]
pub fn snapshot_window(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App, path: &Path) -> bool {
    window.draw(cx).clear(cx);
    match window.render_to_image() {
        Ok(img) => img
            .save(path)
            .map_err(|e| eprintln!("snapshot save: {e}"))
            .is_ok(),
        Err(e) => {
            eprintln!("snapshot render: {e}");
            false
        }
    }
}

#[cfg(not(feature = "snapshot"))]
pub fn snapshot_window(
    _window: &mut gpui_kit::Window,
    _cx: &mut gpui_kit::App,
    path: &Path,
) -> bool {
    snapshot(path)
}
