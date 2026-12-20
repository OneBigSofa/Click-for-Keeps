//! Give the frameless main window native Windows resizing and resize cursors.
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{HiDpi::GetDpiForWindow, Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
         WindowsAndMessaging::*},
};

pub fn install(owner: isize) {
    // Called on the window thread. The callback owns no application state.
    unsafe { SetWindowSubclass(owner as HWND, Some(frame), 1, 0); }
}

unsafe extern "system" fn frame(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM,
                               id: usize, _: usize) -> LRESULT {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(frame), id);
    } else if msg == WM_NCHITTEST && IsZoomed(hwnd) == 0 {
        let mut r = std::mem::zeroed::<RECT>();
        if GetWindowRect(hwnd, &mut r) != 0 {
            // Signed screen coordinates also work on monitors left of the primary.
            let x = l as i16 as i32;
            let y = (l >> 16) as i16 as i32;
            let border = (6 * GetDpiForWindow(hwnd).max(96) as i32 + 48) / 96;
            if let Some(hit) = edge(&r, x, y, border) { return hit as LRESULT; }
        }
    }
    DefSubclassProc(hwnd, msg, w, l)
}

fn edge(r: &RECT, x: i32, y: i32, b: i32) -> Option<u32> {
    if !(r.left..r.right).contains(&x) || !(r.top..r.bottom).contains(&y) {
        return None;
    }
    let left = x - r.left < b;
    let right = r.right - x <= b;
    let top = y - r.top < b;
    let bottom = r.bottom - y <= b;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(HTTOPLEFT),
        (true, _, _, true) => Some(HTBOTTOMLEFT),
        (_, true, true, _) => Some(HTTOPRIGHT),
        (_, true, _, true) => Some(HTBOTTOMRIGHT),
        (true, ..) => Some(HTLEFT),
        (_, true, ..) => Some(HTRIGHT),
        (_, _, true, _) => Some(HTTOP),
        (_, _, _, true) => Some(HTBOTTOM),
        _ => None,
    }
}

#[test]
fn eight_handles_leave_client_area_alone() {
    let r = RECT { left: -900, top: -50, right: 0, bottom: 550 };
    for (x, y, hit) in [
        (-900,-50,HTTOPLEFT), (-1,-50,HTTOPRIGHT), (-900,549,HTBOTTOMLEFT),
        (-1,549,HTBOTTOMRIGHT), (-895,100,HTLEFT), (-6,100,HTRIGHT),
        (-300,-45,HTTOP), (-300,544,HTBOTTOM),
    ] { assert_eq!(edge(&r,x,y,6), Some(hit)); }
    assert_eq!(edge(&r,-894,-44,6), None);
    assert_eq!(edge(&r,-894,-44,9), Some(HTTOPLEFT));
    assert_eq!(edge(&r,0,100,6), None);
}
