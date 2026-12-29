// Small Windows helpers: the island window's styles and placement, fullscreen detection and
// hiding the main window to the tray. Window handles are kept as isize so they can be stored freely.
// On other systems these do nothing.

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePolygonRgn, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, MonitorFromWindow, ReleaseDC, SelectObject, SetWindowRgn, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST, SRCCOPY, WINDING};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, TerminateProcess};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn h(v: isize) -> HWND { v as HWND }

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

    pub fn find_window(title: &str) -> isize {
        let t = wide(title);
        unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) as isize }
    }

    // The island never takes focus and never shows in the taskbar or Alt+Tab.
    pub fn style_island(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            let ex = GetWindowLongPtrW(h(hwnd), GWL_EXSTYLE) as u32;
            let want = (ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            if want != ex { SetWindowLongPtrW(h(hwnd), GWL_EXSTYLE, want as isize); }
        }
    }

    // Height (pixels) of the primary monitor's taskbar, when it is along the bottom and can be seen right now. Hidden means: set to hide itself, or covered by a fullscreen or borderless app.
    // `left_side`: which end of the taskbar to look at (the end the island is not on).
    pub fn taskbar_height(left_side: bool) -> Option<i32> {
        unsafe {
            let class = wide("Shell_TrayWnd");
            let tray = FindWindowW(class.as_ptr(), std::ptr::null());
            if tray.is_null() || IsWindowVisible(tray) == 0 { return None; }
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(tray, &mut r) == 0 { return None; }
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            // Along another edge, or slid away (only a pixel or two left on screen).
            if r.right - r.left < sw / 2 || r.top < sh / 2 || sh - r.top < 8 { return None; }
            let p = POINT { x: if left_side { r.left + 12 } else { r.right - 12 }, y: (r.top + sh.min(r.bottom)) / 2 };
            let hit = GetAncestor(WindowFromPoint(p), GA_ROOT);
            if !hit.is_null() && hit != tray {
                // Something else is there. Small things (menus, notifications) don't count, only a window
                // that fills the whole screen.
                let mut w: RECT = std::mem::zeroed();
                if GetWindowRect(hit, &mut w) != 0 && w.left <= 0 && w.top <= 0 && w.right >= sw && w.bottom >= sh { return None; }
            }
            Some(sh - r.top)
        }
    }

    // One column of screen pixels, top to bottom (red, green, blue).
    fn screen_column(x: i32, y: i32, n: i32) -> Option<Vec<[u8; 3]>> {
        if n <= 0 { return None; }
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() { return None; }
            let dc = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, 1, n);
            let mut out = None;
            if !dc.is_null() && !bmp.is_null() {
                let old = SelectObject(dc, bmp);
                let copied = BitBlt(dc, 0, 0, 1, n, screen, x, y, SRCCOPY) != 0;
                SelectObject(dc, old);
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = 1;
                info.bmiHeader.biHeight = -n; // top row first
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                let mut px = vec![[0u8; 4]; n as usize];
                if copied && GetDIBits(dc, bmp, 0, n as u32, px.as_mut_ptr() as *mut _, &mut info, DIB_RGB_COLORS) == n {
                    out = Some(px.iter().map(|p| [p[2], p[1], p[0]]).collect());
                }
            }
            if !bmp.is_null() { DeleteObject(bmp); }
            if !dc.is_null() { DeleteDC(dc); }
            ReleaseDC(std::ptr::null_mut(), screen);
            out
        }
    }

    // What the taskbar looks like just left and right of the pill in it (`left`, `right`: pixels from the left
    // of the island's window). Reading the screen can take a frame or two, so this is not for the UI thread.
    pub fn taskbar_look(island: isize, left: i32, right: i32) -> Option<super::TaskbarLook> {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        if island == 0 || unsafe { GetWindowRect(h(island), &mut r) } == 0 { return None; }
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let n = taskbar_height(r.left > sw / 2)?;
        let col = |x: i32| if x >= 0 && x < sw { screen_column(x, sh - n, n) } else { None };
        super::read_look(col(r.left + left), col(r.left + right))
    }

    // Keeps the island at its place on the primary monitor, above other windows. `x`: 0 = left .. 1 = right.
    // The window touches the top or bottom edge of the screen; the island is drawn at its place inside it.
    pub fn place_island(hwnd: isize, x: f32, bottom: bool) {
        if hwnd == 0 { return; }
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(h(hwnd), &mut r) == 0 { return; }
            let room = (GetSystemMetrics(SM_CXSCREEN) - (r.right - r.left)).max(0);
            let nx = (room as f32 * x.clamp(0.0, 1.0)).round() as i32;
            let ny = if bottom { GetSystemMetrics(SM_CYSCREEN) - (r.bottom - r.top) } else { 0 };
            if r.left != nx || r.top != ny {
                SetWindowPos(h(hwnd), HWND_TOPMOST, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    // Shows or hides the island without ever activating it (winit's own show would take focus).
    pub fn set_shown(hwnd: isize, show: bool) -> bool {
        if hwnd == 0 { return false; }
        unsafe {
            if show {
                ShowWindow(h(hwnd), SW_SHOWNOACTIVATE);
                SetWindowPos(h(hwnd), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            } else {
                ShowWindow(h(hwnd), SW_HIDE);
            }
        }
        true
    }

    // Puts the island back above other topmost windows without activating it or taking focus.
    pub fn keep_on_top(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            SetWindowPos(h(hwnd), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING);
        }
    }

    // Cuts the window to an outline (physical pixels, relative to the window). Everything outside it is
    // neither drawn nor clickable, so the corners can never show up as black boxes. Empty = no outline.
    pub fn set_outline(hwnd: isize, pts: &[(i32, i32)]) {
        if hwnd == 0 { return; }
        unsafe {
            if pts.len() < 3 {
                SetWindowRgn(h(hwnd), std::ptr::null_mut(), 1);
                return;
            }
            let p: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x, y }).collect();
            let rgn = CreatePolygonRgn(p.as_ptr(), p.len() as i32, WINDING);
            if !rgn.is_null() {
                // The window owns the region from here on; it must not be deleted.
                SetWindowRgn(h(hwnd), rgn, 1);
            }
        }
    }

    // (a fullscreen app is in front, a Wulfify window is in front)
    pub fn foreground_state(island: isize) -> (bool, bool) {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() { return (false, false); }
            if fg as isize == island { return (false, false); }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, &mut pid);
            let ours = pid == GetCurrentProcessId();
            if fg == GetDesktopWindow() || fg == GetShellWindow() { return (false, ours); }
            let mut class = [0u16; 64];
            let n = GetClassNameW(fg, class.as_mut_ptr(), class.len() as i32);
            if n > 0 {
                let name = String::from_utf16_lossy(&class[..n as usize]);
                if name == "WorkerW" || name == "Progman" || name == "Shell_TrayWnd" { return (false, ours); }
            }
            if IsZoomed(fg) != 0 { return (false, ours); }
            let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
            if style & WS_CAPTION == WS_CAPTION { return (false, ours); }
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(fg, &mut r) == 0 { return (false, ours); }
            let mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) == 0 { return (false, ours); }
            let m = mi.rcMonitor;
            let full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
            (full, ours)
        }
    }

    // "Hidden to tray": the window stays open (not minimised, not hidden) but is moved far outside every
    // screen and taken out of the taskbar and Alt+Tab. A minimised or hidden window may stop getting the
    // paint messages that drive the app's frames, and then the tray menu, media keys and the next song
    // would wait until something woke it. An open window off screen keeps them all running.
    static TRAY_PLACEMENT: std::sync::Mutex<Option<WINDOWPLACEMENT>> = std::sync::Mutex::new(None);

    pub fn hide_to_tray(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            let w = h(hwnd);
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            let have = GetWindowPlacement(w, &mut wp) != 0;
            if have {
                // A minimised window comes back as it was before it was minimised.
                if wp.showCmd == SW_SHOWMINIMIZED as u32 || wp.showCmd == SW_MINIMIZE as u32 {
                    wp.showCmd = if wp.flags & WPF_RESTORETOMAXIMIZED != 0 { SW_SHOWMAXIMIZED as u32 } else { SW_SHOWNORMAL as u32 };
                }
                if let Ok(mut g) = TRAY_PLACEMENT.lock() { *g = Some(wp); }
            }
            ShowWindow(w, SW_HIDE);
            let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(w, GWL_EXSTYLE, ((ex | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW) as isize);
            // Shown again at its normal size (not maximised or minimised), far to the left of every
            // screen, without being activated.
            // The size it has now (maximised size too), so coming back needs no resize and shows the
            // page that was drawn while it was out of sight.
            let mut cr: RECT = std::mem::zeroed();
            let have_rect = GetWindowRect(w, &mut cr) != 0 && IsIconic(w) == 0;
            let n = wp.rcNormalPosition;
            let width = if have_rect { (cr.right - cr.left).max(200) } else if have { (n.right - n.left).max(200) } else { 1200 };
            let height = if have_rect { (cr.bottom - cr.top).max(200) } else if have { (n.bottom - n.top).max(200) } else { 800 };
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN) - width - 4000;
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let mut off = wp;
            off.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            off.flags = 0;
            off.showCmd = SW_SHOWNOACTIVATE as u32;
            off.rcNormalPosition = RECT { left: x, top: y, right: x + width, bottom: y + height };
            SetWindowPlacement(w, &off);
            if IsZoomed(w) != 0 {
                SetWindowPos(w, HWND_BOTTOM, x, y, width, height, SWP_NOACTIVATE);
            } else {
                SetWindowPos(w, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }

    // Brings an open (or minimised) window to the front.
    pub fn bring_front(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            if IsIconic(h(hwnd)) != 0 { ShowWindow(h(hwnd), SW_RESTORE); }
            SetForegroundWindow(h(hwnd));
        }
    }

    // Asks Windows for a paint of the main window right away, which runs the app's next frame now
    // instead of at the next timer (used by the tray menu).
    pub fn poke(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe { windows_sys::Win32::Graphics::Gdi::RedrawWindow(h(hwnd), std::ptr::null(), std::ptr::null_mut(), windows_sys::Win32::Graphics::Gdi::RDW_INTERNALPAINT); }
    }

    // Windows can move windows back onto a screen (for example when a monitor is added or removed).
    // While in the tray the window is put back out of sight if that happened.
    pub fn keep_off_screen(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            let w = h(hwnd);
            let mut r: RECT = std::mem::zeroed();
            if GetWindowRect(w, &mut r) == 0 { return; }
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            if r.right <= vx { return; }
            let width = (r.right - r.left).max(200);
            SetWindowPos(w, HWND_BOTTOM, vx - width - 4000, GetSystemMetrics(SM_YVIRTUALSCREEN), 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub fn restore_from_tray(hwnd: isize) {
        if hwnd == 0 { return; }
        unsafe {
            let w = h(hwnd);
            ShowWindow(w, SW_HIDE);
            let ex = GetWindowLongPtrW(w, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(w, GWL_EXSTYLE, ((ex & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW) as isize);
            let saved = TRAY_PLACEMENT.lock().ok().and_then(|mut g| g.take());
            match saved {
                Some(mut wp) => {
                    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
                    SetWindowPlacement(w, &wp);
                    if wp.showCmd != SW_SHOWMAXIMIZED as u32 { ShowWindow(w, SW_SHOWNORMAL); }
                }
                None => { ShowWindow(w, SW_RESTORE); }
            }
            SetWindowPos(w, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            SetForegroundWindow(w);
        }
    }

    // ---------------------------------------------------------------------------------------------
    // Taskbar thumbnail buttons (previous / play-pause / next under the preview when hovering the
    // taskbar button), like Spotify. Uses ITaskbarList3 through its function table.

    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::OnceLock;
    use windows_sys::core::GUID;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::CreateBitmap;
    use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, TaskbarList, THUMBBUTTON, THBF_ENABLED, THBN_CLICKED, THB_FLAGS, THB_ICON, THB_TOOLTIP};

    const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
    static THUMB_CB: OnceLock<Box<dyn Fn(u32) + Send + Sync>> = OnceLock::new();
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static NEED_ADD: AtomicBool = AtomicBool::new(true);

    unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        if msg == WM_COMMAND && ((wparam >> 16) & 0xffff) as u32 == THBN_CLICKED {
            if let Some(cb) = THUMB_CB.get() { cb((wparam & 0xffff) as u32); }
            return 0;
        }
        let tc = TASKBAR_CREATED.load(Ordering::Relaxed);
        if tc != 0 && msg == tc {
            // The taskbar button was (re)created, for example after coming back from the tray.
            NEED_ADD.store(true, Ordering::Relaxed);
            if let Some(cb) = THUMB_CB.get() { cb(0); }
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    // A small white icon drawn from a shape test (4x4 samples per pixel for smooth edges).
    fn make_icon(inside: &dyn Fn(f32, f32) -> bool) -> HICON {
        const S: usize = 32;
        let mut bgra = vec![0u8; S * S * 4];
        for y in 0..S {
            for x in 0..S {
                let mut hit = 0;
                for sy in 0..4 { for sx in 0..4 {
                    if inside(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0) { hit += 1; }
                } }
                let a = (hit * 255 / 16) as u8;
                let i = (y * S + x) * 4;
                bgra[i] = a; bgra[i + 1] = a; bgra[i + 2] = a; bgra[i + 3] = a;
            }
        }
        unsafe {
            let color = CreateBitmap(S as i32, S as i32, 1, 32, bgra.as_ptr() as *const _);
            let mask_bits = vec![0u8; S * S / 8];
            let mask = CreateBitmap(S as i32, S as i32, 1, 1, mask_bits.as_ptr() as *const _);
            let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            let icon = CreateIconIndirect(&info);
            DeleteObject(color);
            DeleteObject(mask);
            icon
        }
    }

    fn tri(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
        let s = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1);
        let (d1, d2, d3) = (s(p, a, b), s(p, b, c), s(p, c, a));
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    }

    fn rect(p: (f32, f32), x0: f32, y0: f32, x1: f32, y1: f32) -> bool { p.0 >= x0 && p.0 < x1 && p.1 >= y0 && p.1 < y1 }

    pub struct ThumbBar {
        list: *mut core::ffi::c_void,
        hwnd: isize,
        icons: [HICON; 4], // previous, play, pause, next
        shown_playing: Option<bool>,
        last_try: std::time::Instant,
    }

    impl ThumbBar {
        // `on_click` gets 1 = previous, 2 = play/pause, 3 = next (and 0 just to wake the app).
        pub fn new(hwnd: isize, on_click: Box<dyn Fn(u32) + Send + Sync>) -> Option<Self> {
            if hwnd == 0 { return None; }
            let list = unsafe {
                let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
                let mut list: *mut core::ffi::c_void = std::ptr::null_mut();
                if CoCreateInstance(&TaskbarList, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBARLIST3, &mut list) < 0 || list.is_null() { return None; }
                let vt = *(list as *const *const usize);
                let hr_init: unsafe extern "system" fn(*mut core::ffi::c_void) -> i32 = std::mem::transmute(*vt.add(3));
                hr_init(list);
                let _ = THUMB_CB.set(on_click);
                let name: Vec<u16> = "TaskbarButtonCreated".encode_utf16().chain(std::iter::once(0)).collect();
                TASKBAR_CREATED.store(RegisterWindowMessageW(name.as_ptr()), Ordering::Relaxed);
                SetWindowSubclass(h(hwnd), Some(subclass_proc), 0x5755_4c46, 0);
                list
            };
            let icons = [
                make_icon(&|x, y| rect((x, y), 8.0, 8.0, 11.0, 24.0) || tri((x, y), (24.0, 8.0), (24.0, 24.0), (11.0, 16.0))),
                make_icon(&|x, y| tri((x, y), (10.0, 7.0), (10.0, 25.0), (25.0, 16.0))),
                make_icon(&|x, y| rect((x, y), 9.0, 8.0, 14.0, 24.0) || rect((x, y), 18.0, 8.0, 23.0, 24.0)),
                make_icon(&|x, y| rect((x, y), 21.0, 8.0, 24.0, 24.0) || tri((x, y), (8.0, 8.0), (8.0, 24.0), (21.0, 16.0))),
            ];
            Some(Self { list, hwnd, icons, shown_playing: None, last_try: std::time::Instant::now() - std::time::Duration::from_secs(10) })
        }

        fn buttons(&self, playing: bool) -> [THUMBBUTTON; 3] {
            let tip = |s: &str| { let mut t = [0u16; 260]; for (i, c) in s.encode_utf16().take(259).enumerate() { t[i] = c; } t };
            let b = |id: u32, icon: HICON, text: &str| THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: id, iBitmap: 0, hIcon: icon, szTip: tip(text), dwFlags: THBF_ENABLED };
            [
                b(1, self.icons[0], "Previous"),
                if playing { b(2, self.icons[2], "Pause") } else { b(2, self.icons[1], "Play") },
                b(3, self.icons[3], "Next"),
            ]
        }

        // Called every frame. Talking to the taskbar is a call into Explorer that can take a while (and
        // lets other window messages run in the meantime), so it only happens when something changed,
        // never while Wulfify is in the tray (there is no taskbar button then), and a failed attempt
        // is not repeated for a few seconds.
        pub fn update(&mut self, playing: bool, in_tray: bool) {
            if in_tray { return; }
            let need_add = NEED_ADD.load(Ordering::Relaxed);
            if !need_add && self.shown_playing == Some(playing) { return; }
            if self.last_try.elapsed() < std::time::Duration::from_secs(3) { return; }
            unsafe {
                let vt = *(self.list as *const *const usize);
                let bs = self.buttons(playing);
                let upd: unsafe extern "system" fn(*mut core::ffi::c_void, HWND, u32, *const THUMBBUTTON) -> i32 = std::mem::transmute(*vt.add(16));
                if need_add {
                    let add: unsafe extern "system" fn(*mut core::ffi::c_void, HWND, u32, *const THUMBBUTTON) -> i32 = std::mem::transmute(*vt.add(15));
                    // Buttons can only be added once per taskbar button; after that they are updated instead.
                    let ok = add(self.list, h(self.hwnd), 3, bs.as_ptr()) >= 0 || upd(self.list, h(self.hwnd), 3, bs.as_ptr()) >= 0;
                    if ok {
                        NEED_ADD.store(false, Ordering::Relaxed);
                        self.shown_playing = Some(playing);
                    } else {
                        self.last_try = std::time::Instant::now();
                    }
                    return;
                }
                if upd(self.list, h(self.hwnd), 3, bs.as_ptr()) >= 0 {
                    self.shown_playing = Some(playing);
                } else {
                    self.last_try = std::time::Instant::now();
                }
            }
        }
    }

    // Ends Wulfify at once. A normal exit waits for the audio device and other libraries to shut
    // down, which could take half a minute; everything worth keeping is saved before this is called.
    pub fn kill_now() -> ! {
        unsafe { TerminateProcess(GetCurrentProcess(), 0); }
        std::process::exit(0)
    }

    // Starts a helper program (yt-dlp, ffmpeg, tar) without flashing a console window.
    pub fn no_console(cmd: &mut std::process::Command) {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    // Moves a file to the Recycle Bin (so it can be restored). Returns true when it worked.
    pub fn recycle(path: &std::path::Path) -> bool {
        use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
        // The list of files ends with two zero characters.
        let mut from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
        from.push(0);
        from.push(0);
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE as _;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as _;
        let r = unsafe { SHFileOperationW(&mut op) };
        r == 0 && op.fAnyOperationsAborted == 0 && !path.exists()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn find_window(_title: &str) -> isize { 0 }
    pub fn style_island(_hwnd: isize) {}
    pub fn taskbar_height(_left_side: bool) -> Option<i32> { None }
    pub fn taskbar_look(_island: isize, _left: i32, _right: i32) -> Option<super::TaskbarLook> { None }
    pub fn place_island(_hwnd: isize, _x: f32, _bottom: bool) {}
    pub fn set_shown(_hwnd: isize, _show: bool) -> bool { false }
    pub fn set_outline(_hwnd: isize, _pts: &[(i32, i32)]) {}
    pub fn keep_on_top(_hwnd: isize) {}
    pub fn foreground_state(_island: isize) -> (bool, bool) { (false, false) }
    pub fn hide_to_tray(_hwnd: isize) {}
    pub fn restore_from_tray(_hwnd: isize) {}
    pub fn keep_off_screen(_hwnd: isize) {}
    pub fn poke(_hwnd: isize) {}
    pub fn bring_front(_hwnd: isize) {}
    pub fn no_console(_cmd: &mut std::process::Command) {}
    pub fn recycle(path: &std::path::Path) -> bool { std::fs::remove_file(path).is_ok() }
    pub fn kill_now() -> ! { std::process::exit(0) }
    pub struct ThumbBar;
    impl ThumbBar {
        pub fn new(_hwnd: isize, _on_click: Box<dyn Fn(u32) + Send + Sync>) -> Option<Self> { None }
        pub fn update(&mut self, _playing: bool, _in_tray: bool) {}
    }
}

pub use imp::*;

// The taskbar around the island. `edge`: rows at its top that belong to its lighter border line.
// `colors`: top left, top right, bottom left, bottom right.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TaskbarLook { pub edge: i32, pub colors: [[u8; 3]; 4] }

// From a column of the taskbar's pixels on either side of the island (one may be off the screen).
#[allow(dead_code)]
fn read_look(left: Option<Vec<[u8; 3]>>, right: Option<Vec<[u8; 3]>>) -> Option<TaskbarLook> {
    // Buttons and icons stay clear of the outer rows, so these show the bare taskbar.
    let one = |c: &Vec<[u8; 3]>| {
        let n = c.len();
        if n < 24 { return None; }
        let at = n / 16;
        let (top, bottom) = (c[at], c[n - 1 - n / 24]);
        let far = |p: &[u8; 3]| p.iter().zip(&top).map(|(a, b)| (*a as i32 - *b as i32).abs()).sum::<i32>() > 9;
        let edge = c[..at].iter().rposition(far).map_or(0, |i| i as i32 + 1);
        Some((edge, top, bottom))
    };
    let (l, r) = (left.as_ref().and_then(one), right.as_ref().and_then(one));
    let (l, r) = (l.or(r)?, r.or(l)?);
    Some(TaskbarLook { edge: l.0.min(r.0), colors: [l.1, r.1, l.2, r.2] })
}

// Window handle of the main window, read from eframe at startup.
pub fn root_hwnd(cc: &eframe::CreationContext<'_>) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|w| w.as_raw()) {
        Ok(RawWindowHandle::Win32(w)) => w.hwnd.get(),
        _ => 0,
    }
}
