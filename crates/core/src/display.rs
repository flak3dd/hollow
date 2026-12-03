//! Host display work-area detection and physical browser window fitting.
//!
//! A profile's configured `screen_width` × `screen_height` (for example
//! `1920×1080` on a Windows blueprint or `412×915` on an Android blueprint)
//! defines the virtual screen exposed to JavaScript and CSS media queries.
//! The physical Chromium OS window, however, must always fit inside the host
//! display's usable work area (excluding macOS menu bar & Dock or Windows
//! taskbar) so controls, scrollbars, sticky footers, and the Co-Pilot side
//! panel never clip off-screen.

/// Usable desktop work-area rectangle in logical screen points / DIPs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostWorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl HostWorkArea {
    /// Creates a validated work-area rectangle, returning `None` if degenerate.
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        let w = right.saturating_sub(left);
        let h = bottom.saturating_sub(top);
        if w >= 320 && h >= 320 {
            Some(Self {
                left,
                top,
                right,
                bottom,
            })
        } else {
            None
        }
    }

    pub fn width(&self) -> u32 {
        (self.right - self.left).max(320) as u32
    }

    pub fn height(&self) -> u32 {
        (self.bottom - self.top).max(320) as u32
    }

    /// Returns `true` when `(left, top, width, height)` extends outside any
    /// edge of this usable work area.
    pub fn overflows(&self, left: i32, top: i32, width: u32, height: u32) -> bool {
        let right = left.saturating_add(width as i32);
        let bottom = top.saturating_add(height as i32);
        left < self.left || top < self.top || right > self.right || bottom > self.bottom
    }
}

/// Fitted physical window rectangle guaranteed to lie within a [`HostWorkArea`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FittedWindowRect {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl FittedWindowRect {
    pub fn right(&self) -> i32 {
        self.left.saturating_add(self.width as i32)
    }

    pub fn bottom(&self) -> i32 {
        self.top.saturating_add(self.height as i32)
    }
}

/// Approximate vertical Chrome top UI chrome (tab strip + address bar) in DIPs.
pub const CHROME_TOP_UI_HEIGHT: u32 = 88;

/// Queries the primary host display's usable work area in logical points / DIPs.
///
/// Falls back to a conservative `1512×886` laptop work area if running headless
/// without an active display server.
pub fn primary_host_work_area() -> HostWorkArea {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGMainDisplayID() -> u32;
            fn CGDisplayPixelsWide(display: u32) -> usize;
            fn CGDisplayPixelsHigh(display: u32) -> usize;
        }
        // SAFETY: Pure read-only CoreGraphics queries returning scalar logical dimensions.
        let (raw_w, raw_h) = unsafe {
            let id = CGMainDisplayID();
            (CGDisplayPixelsWide(id), CGDisplayPixelsHigh(id))
        };
        if raw_w >= 640 && raw_h >= 480 {
            let w = raw_w.min(i32::MAX as usize) as i32;
            let h = raw_h.min(i32::MAX as usize) as i32;
            // Account for macOS menu bar (~38pt on notched MacBooks) and Dock (~58pt).
            let top = 38;
            let bottom = (h - 58).max(top + 420);
            if let Some(area) = HostWorkArea::new(0, top, w, bottom) {
                return area;
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct WinRect {
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
        }
        #[link(name = "user32")]
        extern "system" {
            fn SystemParametersInfoW(
                ui_action: u32,
                ui_param: u32,
                pv_param: *mut WinRect,
                f_win_ini: u32,
            ) -> i32;
        }
        const SPI_GETWORKAREA: u32 = 0x0030;
        let mut rect = WinRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `SPI_GETWORKAREA` writes four 32-bit integers into `rect`.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rect as *mut WinRect, 0)
        };
        if ok != 0 {
            if let Some(area) = HostWorkArea::new(rect.left, rect.top, rect.right, rect.bottom) {
                return area;
            }
        }
    }

    HostWorkArea {
        left: 0,
        top: 38,
        right: 1512,
        bottom: 924,
    }
}

/// Clamps and positions a desired `(width, height)` browser window so it fits
/// cleanly inside `work`.
///
/// - When `desired_w` or `desired_h` exceeds `work`, the overflowing dimension
///   is reduced to fit inside `work` with a subtle breathing margin so window
///   edges and resize handles remain accessible.
/// - When `preferred_origin` already keeps the window inside `work`, that
///   origin is preserved; otherwise the window is shifted/centered inside `work`.
pub fn fit_window_to_work_area(
    desired_w: u32,
    desired_h: u32,
    preferred_origin: Option<(i32, i32)>,
    work: HostWorkArea,
) -> FittedWindowRect {
    let work_w = work.width();
    let work_h = work.height();
    let min_w = 320.min(work_w);
    let min_h = 480.min(work_h);

    let margin_x = if work_w > 960 { 24 } else { 0 };
    let margin_y = if work_h > 700 { 12 } else { 0 };

    let width = if desired_w > work_w {
        work_w.saturating_sub(margin_x).max(min_w)
    } else {
        desired_w.max(min_w).min(work_w)
    };

    let height = if desired_h > work_h {
        work_h.saturating_sub(margin_y).max(min_h)
    } else {
        desired_h.max(min_h).min(work_h)
    };

    let default_origin = (work.left.saturating_add(80), work.top.max(60));
    let (pref_x, pref_y) = preferred_origin.unwrap_or(default_origin);

    let left = if desired_w > work_w {
        // Center horizontally when clamping an oversized blueprint (e.g. 1920 wide on 1512 screen).
        work.left + ((work_w.saturating_sub(width)) / 2) as i32
    } else if pref_x >= work.left && pref_x.saturating_add(width as i32) <= work.right {
        pref_x
    } else if width >= work_w.saturating_sub(40) {
        work.left + ((work_w.saturating_sub(width)) / 2) as i32
    } else {
        pref_x
            .max(work.left)
            .min(work.right.saturating_sub(width as i32))
    };

    let top = if desired_h > work_h {
        work.top + ((work_h.saturating_sub(height)) / 2) as i32
    } else if pref_y >= work.top && pref_y.saturating_add(height as i32) <= work.bottom {
        pref_y
    } else if height >= work_h.saturating_sub(32) {
        work.top + ((work_h.saturating_sub(height)) / 2) as i32
    } else {
        pref_y
            .max(work.top)
            .min(work.bottom.saturating_sub(height as i32))
    };

    FittedWindowRect {
        left,
        top,
        width,
        height,
    }
}

/// Computes the visible CSS viewport `(width, height)` to pass to
/// `Emulation.setDeviceMetricsOverride` for mobile/tablet blueprints so the
/// emulated viewport never clips below the bottom of a shorter laptop screen,
/// while keeping `screenWidth` / `screenHeight` at the full blueprint values.
pub fn fit_mobile_emulation_viewport(
    screen_w: u32,
    screen_h: u32,
    work: HostWorkArea,
) -> (u32, u32) {
    let max_outer_w = work.width().saturating_sub(16).max(320);
    let max_outer_h = work.height().saturating_sub(12).max(480);
    let max_content_h = max_outer_h.saturating_sub(CHROME_TOP_UI_HEIGHT).max(400);

    let vp_w = screen_w.min(max_outer_w).max(320);
    let vp_h = screen_h.min(max_content_h).max(400.min(screen_h));
    (vp_w, vp_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_1920x1080_windows_blueprint_into_1512x896_macbook_work_area() {
        let work = HostWorkArea::new(0, 33, 1512, 929).unwrap();
        let fitted = fit_window_to_work_area(1920, 1080, Some((80, 60)), work);
        assert_eq!(fitted.width, 1488);
        assert_eq!(fitted.height, 884);
        assert!(fitted.left >= work.left);
        assert!(fitted.top >= work.top);
        assert!(fitted.right() <= work.right);
        assert!(fitted.bottom() <= work.bottom);
        assert!(!work.overflows(fitted.left, fitted.top, fitted.width, fitted.height));
    }

    #[test]
    fn fits_1512x982_mac_blueprint_without_right_or_bottom_overflow() {
        let work = HostWorkArea::new(0, 33, 1512, 929).unwrap();
        let fitted = fit_window_to_work_area(1512, 982, Some((80, 60)), work);
        assert_eq!(fitted.left, 0);
        assert_eq!(fitted.width, 1512);
        assert!(fitted.top >= 33);
        assert!(fitted.bottom() <= 929);
    }

    #[test]
    fn preserves_origin_when_mobile_window_already_fits_work_area() {
        let work = HostWorkArea::new(0, 25, 1512, 982).unwrap();
        let fitted = fit_window_to_work_area(390, 844, Some((80, 60)), work);
        assert_eq!(fitted.left, 80);
        assert_eq!(fitted.top, 60);
        assert_eq!(fitted.width, 390);
        assert_eq!(fitted.height, 844);
    }

    #[test]
    fn fits_tall_mobile_emulation_viewport_to_laptop_screen_without_changing_width() {
        let laptop = HostWorkArea::new(0, 33, 1512, 929).unwrap();
        let (vw, vh) = fit_mobile_emulation_viewport(412, 915, laptop);
        assert_eq!(vw, 412);
        assert!(vh <= 896 - CHROME_TOP_UI_HEIGHT);
        assert!(vh >= 780);

        let desktop_2k = HostWorkArea::new(0, 25, 2560, 1415).unwrap();
        let (vw2, vh2) = fit_mobile_emulation_viewport(412, 915, desktop_2k);
        assert_eq!((vw2, vh2), (412, 915));
    }
}
