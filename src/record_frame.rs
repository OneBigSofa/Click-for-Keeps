//! Geometry of the adjustable frame. The selected pixels never include the chrome.
//! Use screen coordinates for pointer hits and translate only for GDI.
use super::{chrome, fill, wide, Bounds, BOTTOM, LEFT, RIGHT, TOP};
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub window: Bounds,
    pub badge: Bounds,
    outline: Bounds,
    corner: i32,
    depth: i32,
    scale: f32,
}

fn contains(r: Bounds, (x, y): (i32, i32)) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

// No grips or badge after preparation. The entire live border must lie
// outside the rectangle passed to the recorder, even at a display edge.
pub(super) unsafe fn recording_region(w: i32, h: i32, b: i32) -> HRGN {
    let outer = CreateRectRgn(0, 0, w, h);
    if outer.is_null() { return outer; }
    let inner = CreateRectRgn(b, b, w-b, h-b);
    let ok = !inner.is_null() && CombineRgn(outer, outer, inner, RGN_DIFF) != 0;
    if !inner.is_null() { DeleteObject(inner); }
    if !ok {
        DeleteObject(outer);
        return std::ptr::null_mut();
    }
    outer
}

impl Selection {
    pub fn new(outline: Bounds, work: Bounds, scale: f32) -> Self {
        let px = |n: i32| (n as f32 * scale).round() as i32;
        let r = outline;
        let (w, h, gap) = (px(148), px(30), px(5));
        let x = (r.x + (r.w - w) / 2).clamp(work.x, (work.x + work.w - w).max(work.x));
        // Prefer the top, then the underside for selections against a screen edge.
        // If neither fits, stay inside the screen, clear of the top resize bar.
        let y = if r.y - gap - h >= work.y && r.y <= work.y + work.h {
            r.y - gap - h
        } else if r.y + r.h + gap + h <= work.y + work.h && r.y + r.h >= work.y {
            r.y + r.h + gap
        } else {
            (r.y + px(19)).clamp(work.y + px(14), (work.y + work.h - h).max(work.y + px(14)))
        };
        let badge = Bounds { x, y, w, h };
        let (left, top) = (r.x.min(x), r.y.min(y));
        let window = Bounds {
            x: left, y: top,
            w: (r.x + r.w).max(x + w) - left,
            h: (r.y + r.h).max(y + h) - top,
        };
        let corner = px(26).min(r.w.min(r.h) / 4);
        let depth = px(17).min(corner - 2);
        Self { window, badge, outline, corner, depth, scale }
    }

    fn px(self, n: i32) -> i32 { (n as f32 * self.scale).round() as i32 }

    // Only the dotted size badge moves the selection. Every point on the
    // surrounding band resizes, including the space between the marked grips.
    pub fn edge(self, pt: (i32, i32)) -> u8 {
        if contains(self.badge, pt) { return 0; }
        let r = self.outline;
        let axis = |v, len, low, high| {
            if v < self.corner { low } else if v >= len - self.corner { high } else { 0 }
        };
        axis(pt.0 - r.x, r.w, LEFT, RIGHT) | axis(pt.1 - r.y, r.h, TOP, BOTTOM)
    }

    // Corner brackets and mid-edge bars share the same dimensions for painting
    // and hit testing. Keep separate grips even at the 64 px minimum and 200% DPI.
    fn grips(self, inset: i32) -> [Bounds; 12] {
        let r = self.outline.local(self.window);
        let mut parts = [Bounds::default(); 12];
        for (side, (x, y, w, h)) in [(r.x, r.y, r.w, r.h), (r.y, r.x, r.h, r.w)].into_iter().enumerate() {
            let len = self.px(36).min(w - self.corner * 2 - 8);
            for (end, top) in [y, y + h - self.depth].into_iter().enumerate() {
                for (i, (left, width)) in [(x, self.corner), (x + (w - len) / 2, len),
                        (x + w - self.corner, self.corner)].into_iter().enumerate() {
                    let (a, b) = (left + inset, top + inset);
                    let (u, v) = (width - 2 * inset, self.depth - 2 * inset);
                    parts[side * 6 + end * 3 + i] = if side == 0 {
                        Bounds { x:a, y:b, w:u, h:v }
                    } else {
                        Bounds { x:b, y:a, w:v, h:u }
                    };
                }
            }
        }
        parts
    }

    // The window is actually hollow: no invisible input target over the subject.
    pub unsafe fn region(self) -> HRGN {
        let r = self.outline.local(self.window);
        let inset = self.px(7);
        let region = CreateRectRgn(r.x, r.y, r.x + r.w, r.y + r.h);
        if region.is_null() { return region; }
        let combine = |part: HRGN, op| {
            if part.is_null() { return false; }
            let ok = CombineRgn(region, region, part, op) != 0;
            DeleteObject(part);
            ok
        };
        let b = self.badge.local(self.window);
        let radius = self.px(15);
        if !combine(CreateRectRgn(r.x+inset, r.y+inset, r.x+r.w-inset, r.y+r.h-inset), RGN_DIFF)
            || !combine(CreateRoundRectRgn(b.x,b.y,b.x+b.w+1,b.y+b.h+1,radius,radius), RGN_OR)
            || !self.grips(0).iter().all(|g| combine(CreateRectRgn(g.x,g.y,g.x+g.w,g.y+g.h), RGN_OR)) {
            DeleteObject(region);
            return std::ptr::null_mut();
        }
        region
    }

    // The region clips all fills. The caller selects the overlay font.
    pub unsafe fn paint(self, dc: HDC, area: Bounds) {
        let px = |n| self.px(n);
        let r = self.outline.local(self.window);
        fill(dc, 0, 0, self.window.w, self.window.h, chrome::BAR);
        let line = px(2);
        let pad = px(4);
        for x in [r.x+pad, r.x+r.w-pad-line] {
            fill(dc, x, r.y+pad, line, r.h-2*pad, chrome::MINT);
        }
        for y in [r.y+pad, r.y+r.h-pad-line] {
            fill(dc, r.x+pad, y, r.w-2*pad, line, chrome::MINT);
        }
        for g in self.grips(px(5).min((self.depth-4)/2)) {
            fill(dc, g.x, g.y, g.w, g.h, chrome::MINT);
        }

        let b = self.badge.local(self.window);
        fill(dc,b.x,b.y,b.w,b.h,chrome::BAR);
        for x in [12,18] {
            for y in [8,14,20] {
                fill(dc,b.x+px(x),b.y+px(y),px(3),px(3),chrome::MINT);
            }
        }
        fill(dc,b.x+px(31),b.y+px(7),px(1),px(16),chrome::BUTTON);
        let mut text = wide(&format!("{} × {}",area.w,area.h));
        let mut rect = windows_sys::Win32::Foundation::RECT {
            left:b.x+px(31), top:b.y, right:b.x+b.w, bottom:b.y+b.h
        };
        SetBkMode(dc,TRANSPARENT as i32);
        SetTextColor(dc,chrome::GRIP);
        DrawTextW(dc,text.as_mut_ptr(),-1,&mut rect,DT_CENTER|DT_VCENTER|DT_SINGLELINE|DT_NOPREFIX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_targets_and_move_badge_are_in_the_actual_window_region() {
        let work = Bounds { x:-1920, y:-120, w:1920, h:1080 };
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            let b = (scale*5.).round() as i32;
            for area in [
                work,
                Bounds { x:-1920, y:-120, w:64, h:64 },
                Bounds { x:-64, y:896, w:64, h:64 },
                Bounds { x:-1350, y:300, w:640, h:360 },
                Bounds { x:-120, y:-120, w:64, h:1080 },
            ] {
                let Bounds { x, y, w, h } = area;
                let outer = Bounds { x:x-b, y:y-b, w:w+2*b, h:h+2*b };
                let s = Selection::new(outer, work, scale);
                let tag = s.badge;
                assert_eq!(tag.clip(work), tag);
                if y == work.y && h == 64 { assert!(tag.y >= y+h+b); }
                if y >= 300 { assert!(tag.y+tag.h <= y-b); }
                let region = unsafe { s.region() };
                assert!(!region.is_null());
                let hit = |a, b| unsafe { PtInRegion(region, a-s.window.x, b-s.window.y) != 0 };
                let (cx, cy) = (x+w/2, y+h/2);
                assert!(!hit(cx,cy));
                for (a,b,edge) in [
                    (tag.x+tag.w/2,tag.y+tag.h/2,0),
                    (x,y,LEFT|TOP), (x+w-1,y,RIGHT|TOP),
                    (x,y+h-1,LEFT|BOTTOM), (x+w-1,y+h-1,RIGHT|BOTTOM),
                    (cx,y,TOP), (cx,y+h-1,BOTTOM), (x,cy,LEFT), (x+w-1,cy,RIGHT),
                ] {
                    assert!(hit(a,b), "missing target at {a}, {b}, {scale}x");
                    assert_eq!(s.edge((a,b)),edge);
                }
                unsafe { DeleteObject(region); }
            }
        }
    }

    #[test]
    fn live_border_does_not_cover_a_single_recorded_pixel() {
        for (w,h,b) in [(64,64,3), (801,605,4), (1920,1080,6)] {
            unsafe {
                let region = recording_region(w+2*b,h+2*b,b);
                assert!(!region.is_null());
                let area = windows_sys::Win32::Foundation::RECT {
                    left:b, top:b, right:b+w, bottom:b+h,
                };
                assert_eq!(RectInRegion(region, &area), 0);
                for (x,y) in [(0,b), (b-1,h), (b+w,b), (w,b+h), (w,b-1)] {
                    assert_ne!(PtInRegion(region,x,y),0);
                }
                DeleteObject(region);
            }
        }
    }
}
