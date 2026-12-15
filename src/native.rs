//! The only place that reads desktop pixels. Entry is guarded by a local user action.
use crate::i18n::tr;
use crate::document::Mode;
use image::RgbaImage;
use std::{ffi::{c_void,OsString}, mem::{size_of,zeroed}, os::windows::ffi::OsStringExt,
    path::PathBuf, ptr::{null,null_mut}, sync::mpsc, thread, time::{Duration,Instant}};
use windows_sys::Win32::{
    Foundation::*, Graphics::{Dwm::*,Gdi::*},
    System::{DataExchange::*,LibraryLoader::GetModuleHandleW,Memory::*,SystemInformation::GetLocalTime},
    UI::{Controls::Dialogs::*,HiDpi::*,Input::KeyboardAndMouse::*,WindowsAndMessaging::*}
};
pub type CaptureResult=Result<Option<RgbaImage>,String>;
pub type Job<T>=mpsc::Receiver<Result<Option<T>,String>>;
// Win32 COLORREF is BGR, unlike the RGBA editor. Share one palette between
// the selection outlines, scroll capture and floating recording controls.
pub mod chrome {
    pub const BAR:u32=0x001a1610;
    pub const BUTTON:u32=0x00473b33;
    pub const PRIMARY:u32=0x006f711b;
    pub const MINT:u32=0x00cce17e;
    pub const LABEL:u32=0x00ced9c1;
    pub const STOP:u32=0x003a2da4;
    pub const RECORDING:u32=0x005957ed;
    pub const PAUSED:u32=0x0053bbee;
    pub const GRIP:u32=0x00eff6ed;
}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}

pub fn dpi(){
    unsafe{SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);}
}

// The selection and recorder overlays use Win32 rather than egui. Register
// the same face only for this process and release it when the app exits.
pub struct OverlayFont(HANDLE);
impl OverlayFont {
    pub fn load() -> Self {
        let data=crate::art::BOLD;
        let mut count=0u32;
        Self(unsafe { AddFontMemResourceEx(data.as_ptr().cast(),data.len() as u32,null(),&raw mut count) })
    }
}
impl Drop for OverlayFont {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { RemoveFontMemResourceEx(self.0); } }
    }
}
pub fn stamp()->(String,String){
    unsafe{
        let mut t:SYSTEMTIME=zeroed();
        GetLocalTime(&mut t);
        (format!("{:02}:{:02}:{:02}",t.wHour,t.wMinute,t.wSecond),
         format!("{}_{:04}{:02}{:02}_{:02}{:02}{:02}_{:03}.png",crate::brand::FILE_PREFIX,t.wYear,t.wMonth,t.wDay,t.wHour,t.wMinute,t.wSecond,t.wMilliseconds))
    }
}
pub fn dialog(owner:isize,save:bool)->Result<Option<PathBuf>,String>{
    let mut buf=vec![0u16;32768];
    if save{let name=wide(&stamp().1);buf[..name.len()].copy_from_slice(&name);}
    let filter=wide(tr("PNG 이미지 (*.png)\0*.png\0", "PNG image (*.png)\0*.png\0"));
    let title=wide(if save{tr("PNG 다른 이름으로 저장", "Save PNG as")}else{tr("PNG 이미지 열기", "Open PNG image")});
    let ext=wide("png");
    unsafe{
        let mut of:OPENFILENAMEW=zeroed();
        of.lStructSize=size_of::<OPENFILENAMEW>() as u32;
        of.hwndOwner=owner as HWND;
        of.lpstrFilter=filter.as_ptr();
        of.nFilterIndex=1;
        of.lpstrFile=buf.as_mut_ptr();
        of.nMaxFile=buf.len() as u32;
        of.lpstrTitle=title.as_ptr();
        of.lpstrDefExt=ext.as_ptr();
        of.Flags=OFN_EXPLORER|OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST|OFN_HIDEREADONLY|
            if save{OFN_NOTESTFILECREATE}else{OFN_FILEMUSTEXIST};
        let ok=if save{GetSaveFileNameW(&mut of)}else{GetOpenFileNameW(&mut of)};
        if ok==0 {
            if CommDlgExtendedError()!=0{return Err(tr("파일 선택 창을 열지 못했어요.", "Could not open the file dialog.").into());}
            return Ok(None)
        }
    }
    let len=buf.iter().position(|&v|v==0).unwrap_or(buf.len());
    let mut path=PathBuf::from(OsString::from_wide(&buf[..len]));
    if save && !path.extension().is_some_and(|e|e.eq_ignore_ascii_case("png")){
        path.as_mut_os_string().push(".png");
    }
    Ok(Some(path))
}

pub fn clipboard_pixels(img:&RgbaImage,dst:&mut [u8]){
    for (src,out) in img.rows().rev().flatten().zip(dst.chunks_exact_mut(4)){
        let a=src[3] as u32;
        let color=|x:u8| (255-((255-x as u32)*a+127)/255) as u8;
        out.copy_from_slice(&[color(src[2]),color(src[1]),color(src[0]),255]);
    }
}
pub fn copy(owner:isize,img:&RgbaImage)->Result<(),String>{
    // CF_DIB in bottom-up BGRX format, with transparency composited on white.
    unsafe{
        let n=size_of::<BITMAPINFOHEADER>();
        let handle=GlobalAlloc(GMEM_MOVEABLE,n+img.as_raw().len());
        if handle.is_null(){return Err(tr("클립보드용 메모리가 부족해요.", "Not enough memory to copy the image.").into())}
        let mem=GlobalLock(handle) as *mut u8;
        if mem.is_null(){GlobalFree(handle);return Err(tr("이미지를 복사할 수 없어요.", "Could not copy the image.").into())}
        let header=BITMAPINFOHEADER{biSize:n as _,biWidth:img.width() as _,biHeight:img.height() as _,
            biPlanes:1,biBitCount:32,biCompression:BI_RGB,..zeroed()};
        (mem as *mut BITMAPINFOHEADER).write(header);
        let dst=std::slice::from_raw_parts_mut(mem.add(n),img.as_raw().len());
        clipboard_pixels(img,dst);
        GlobalUnlock(handle);
        let mut open=false;
        for _ in 0..8{
            if OpenClipboard(owner as HWND)!=0 {open=true;break}
            thread::sleep(Duration::from_millis(12));
        }
        let ok=open && EmptyClipboard()!=0 && !SetClipboardData(8,handle).is_null();
        if open{CloseClipboard();}
        if !ok {GlobalFree(handle);return Err(tr("클립보드를 사용할 수 없어요. 잠시 후 다시 시도하세요.", "Clipboard unavailable. Try again shortly.").into());}
    }
    Ok(())
}

#[derive(Clone,Copy,Default,Debug,PartialEq,Eq)]
pub(crate) struct Bounds {pub x:i32,pub y:i32,pub w:i32,pub h:i32}
impl Bounds {
    pub fn between(a:(i32,i32),b:(i32,i32))->Self{
        Self{x:a.0.min(b.0),y:a.1.min(b.1),w:(a.0-b.0).abs(),h:(a.1-b.1).abs()}
    }
    pub fn clip(self,area:Self)->Self {
        let x=self.x.max(area.x);let y=self.y.max(area.y);
        Self{x,y,w:((self.x+self.w).min(area.x+area.w)-x).max(0),h:((self.y+self.h).min(area.y+area.h)-y).max(0)}
    }
    pub fn local(self,screen:Self)->Self{Self{x:self.x-screen.x,y:self.y-screen.y,..self}}
    fn contains(self,(x,y):(i32,i32))->bool{x>=self.x && y>=self.y && x<self.x+self.w && y<self.y+self.h}
    fn nonempty(self)->bool{self.w>0 && self.h>0}
}

pub fn begin<T:Send+'static>(owner:isize,notify:isize,mode:Mode,delay:u32,
    on_capture:impl FnOnce(RgbaImage)->T+Send+'static)->Result<Job<T>,String>{
    let hwnd=owner as HWND;
    if hwnd.is_null() || unsafe{IsWindow(hwnd)}==0 {return Err(tr("앱 창을 찾지 못했어요.", "App window not found.").into());}
    let (tx,rx)=mpsc::channel();
    let started=thread::Builder::new().name("capture".into()).spawn(move||{
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||unsafe{
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            // Only a completed capture reaches clipboard / disk. Keep PNG
            // compression on this worker even when the editor is hidden.
            capture(owner as HWND,mode,delay).map(|image|image.map(on_capture))
        })).unwrap_or_else(|_|Err(tr("캡처 중 문제가 생겼어요.", "An error occurred during capture.").into()));
        let _=tx.send(result);
        // Wake the native message loop even when winit is not painting.
        unsafe{ PostMessageW(notify as HWND,crate::resident::FINISHED,0,0); }
    });
    if started.is_err(){
        return Err(tr("캡처를 시작할 수 없어요.", "Could not start capture.").into());
    }
    Ok(rx)
}

struct Surface { dc:HDC, bitmap:HBITMAP, previous:HGDIOBJ, bits:*mut u8, w:i32,h:i32 }
impl Drop for Surface{
    fn drop(&mut self){unsafe{SelectObject(self.dc,self.previous);DeleteObject(self.bitmap);DeleteDC(self.dc);}}
}
impl Surface{
    unsafe fn new(w:i32,h:i32)->Result<Self,String>{
        if w<=0 || h<=0 || (w as i64*h as i64)>64_000_000{return Err(tr("화면 크기가 지원 범위를 벗어났어요.", "Unsupported screen size.").into());}
        let dc=CreateCompatibleDC(null_mut());
        if dc.is_null(){return Err(tr("화면을 준비하지 못했어요.", "Could not prepare the display.").into());}
        let mut info:BITMAPINFO=zeroed();
        info.bmiHeader=BITMAPINFOHEADER{biSize:size_of::<BITMAPINFOHEADER>() as u32,biWidth:w,
            biHeight:-h,biPlanes:1,biBitCount:32,biCompression:BI_RGB,..zeroed()};
        let mut ptr:*mut c_void=null_mut();
        let bitmap=CreateDIBSection(dc,&info,DIB_RGB_COLORS,&mut ptr,null_mut(),0);
        if bitmap.is_null()||ptr.is_null(){
            if !bitmap.is_null(){DeleteObject(bitmap);}
            DeleteDC(dc);return Err(tr("화면을 담을 메모리가 부족해요.", "Not enough memory to capture the screen.").into());
        }
        let previous=SelectObject(dc,bitmap);
        if previous.is_null(){DeleteObject(bitmap);DeleteDC(dc);return Err(tr("화면 준비에 실패했어요.", "Could not set up the capture.").into());}
        Ok(Self{dc,bitmap,previous,bits:ptr as _,w,h})
    }
    unsafe fn grab(r:Bounds)->Result<Self,String>{
        let frame=Self::new(r.w,r.h)?;
        let desk=GetDC(null_mut());
        if desk.is_null(){return Err(tr("Windows 화면에 접근할 수 없어요.", "Could not access the Windows desktop.").into());}
        let ok=BitBlt(frame.dc,0,0,r.w,r.h,desk,r.x,r.y,SRCCOPY|CAPTUREBLT);
        ReleaseDC(null_mut(),desk);
        GdiFlush();
        if ok==0 {return Err(tr("화면을 읽을 수 없어요. 잠금을 확인하세요.", "Could not read the screen. Check if it is locked.").into());}
        Ok(frame)
    }
    unsafe fn image(&self,sel:Bounds)->RgbaImage{
        let r=sel.clip(Bounds{x:0,y:0,w:self.w,h:self.h});
        let mut out=RgbaImage::new(r.w as _,r.h as _);
        for (y,row) in out.as_mut().chunks_exact_mut(4*r.w as usize).enumerate(){
            let start=((y+r.y as usize)*self.w as usize+r.x as usize)*4;
            row.copy_from_slice(std::slice::from_raw_parts(self.bits.add(start),row.len()));
            for p in row.chunks_exact_mut(4){p.swap(0,2);p[3]=255;}
        }
        out
    }
    unsafe fn dim(&self)->Result<Self,String>{
        let dark=Self::new(self.w,self.h)?;
        let len=(self.w*self.h) as usize;
        let src=std::slice::from_raw_parts(self.bits.cast::<u32>(),len);
        let dst=std::slice::from_raw_parts_mut(dark.bits.cast::<u32>(),len);
        for (out,&pixel) in dst.iter_mut().zip(src){
            *out=((pixel&0xfefefe)>>1)+((pixel&0xf8f8f8)>>3)+0x06090a;
        }
        Ok(dark)
    }
}

pub fn wait_for_desktop(){unsafe{let _=DwmFlush();}}
pub fn desktop()->Bounds{
    unsafe{Bounds{x:GetSystemMetrics(SM_XVIRTUALSCREEN),y:GetSystemMetrics(SM_YVIRTUALSCREEN),
        w:GetSystemMetrics(SM_CXVIRTUALSCREEN),h:GetSystemMetrics(SM_CYVIRTUALSCREEN)}}
}

/// Pick a visible portion of the desktop, without sending an image to the editor or clipboard.
pub fn pick_recording(mode:Mode)->Result<Option<Bounds>,String>{
    unsafe{
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        thread::sleep(Duration::from_millis(140));
        let _=DwmFlush();
        let desk=desktop();
        if mode==Mode::Full{return Ok(Some(desk));}
        let frame=Surface::grab(desk)?;
        let mut wins=Vec::<(HWND,Bounds)>::new();
        if mode==Mode::Window{EnumWindows(Some(gather),&mut wins as *mut _ as isize);}
        let choice=select(&frame,desk,mode,&wins,&mut vec![],true)?;
        Ok(choice.map(|(rect,_)|rect))
    }
}

/// A single reusable, top-down DIB, independent of the length of the movie.
pub struct Screen(Surface);
impl Screen{
    pub fn new(w:i32,h:i32)->Result<Self,String>{unsafe{Surface::new(w,h).map(Self)}}
    pub fn read(&mut self,area:Bounds,cursor:bool)->Result<&[u8],String>{
        unsafe{
            let dc=GetDC(null_mut());
            if dc.is_null(){return Err(tr("화면을 읽을 수 없어 녹화를 멈췄어요.", "Recording stopped. Could not read the display.").into());}
            let result=self.read_from(dc,area,cursor);
            ReleaseDC(null_mut(),dc);
            result
        }
    }
    #[cfg(test)]
    pub fn synthetic(&mut self,w:i32,h:i32)->Result<&[u8],String>{
        unsafe{
            let fake=Surface::new(w,h)?;
            fill(fake.dc,0,0,w,h,0xffffff);
            fill(fake.dc,0,0,w,h/2,0x0000ff);
            self.read_from(fake.dc,Bounds{x:0,y:0,w,h},false)
        }
    }
    unsafe fn read_from(&mut self,dc:HDC,area:Bounds,cursor:bool)->Result<&[u8],String>{
            let f=&self.0;
            let ok=if f.w==area.w && f.h==area.h{
                BitBlt(f.dc,0,0,f.w,f.h,dc,area.x,area.y,SRCCOPY|CAPTUREBLT)
            }else{
                SetStretchBltMode(f.dc,HALFTONE);
                SetBrushOrgEx(f.dc,0,0,null_mut());
                StretchBlt(f.dc,0,0,f.w,f.h,dc,area.x,area.y,area.w,area.h,SRCCOPY|CAPTUREBLT)
            };
            if ok==0{return Err(tr("화면을 읽을 수 없어 녹화를 멈췄어요.", "Recording stopped. Could not read the display.").into());}
            if cursor{
                let mut c=CURSORINFO{cbSize:size_of::<CURSORINFO>() as _,..zeroed()};
                if GetCursorInfo(&mut c)!=0 && c.flags==CURSOR_SHOWING && area.contains((c.ptScreenPos.x,c.ptScreenPos.y)){
                    let mut icon:ICONINFO=zeroed();
                    if GetIconInfo(c.hCursor,&mut icon)!=0{
                        let scale=|v:i32,out:i32,src:i32|v*out/src;
                        let x=scale(c.ptScreenPos.x-area.x-icon.xHotspot as i32,f.w,area.w);
                        let y=scale(c.ptScreenPos.y-area.y-icon.yHotspot as i32,f.h,area.h);
                        DrawIconEx(f.dc,x,y,c.hCursor,scale(GetSystemMetrics(SM_CXCURSOR),f.w,area.w),
                            scale(GetSystemMetrics(SM_CYCURSOR),f.h,area.h),0,null_mut(),DI_NORMAL);
                        for bm in [icon.hbmColor,icon.hbmMask]{if !bm.is_null(){DeleteObject(bm);}}
                    }
                }
            }
            GdiFlush();
            Ok(std::slice::from_raw_parts(f.bits,(f.w*f.h*4) as usize))
    }
}

unsafe fn capture(owner:HWND,mode:Mode,delay:u32)->CaptureResult{
    let time=Instant::now()+Duration::from_millis(115+delay as u64*1000);
    while Instant::now()<time{
        if GetAsyncKeyState(VK_ESCAPE as i32)<0 {return Ok(None)}
        thread::sleep(Duration::from_millis(12));
    }
    let _=DwmFlush();
    if IsWindowVisible(owner)!=0 && IsIconic(owner)==0 {return Err(tr("앱 창을 숨길 수 없어 캡처를 중지했어요.", "Capture stopped because the app could not hide its window.").into());}
    let r=Bounds{x:GetSystemMetrics(SM_XVIRTUALSCREEN),y:GetSystemMetrics(SM_YVIRTUALSCREEN),
        w:GetSystemMetrics(SM_CXVIRTUALSCREEN),h:GetSystemMetrics(SM_CYVIRTUALSCREEN)};
    let frame=Surface::grab(r)?;
    if mode==Mode::Full{return Ok(Some(frame.image(r.local(r))))}
    let mut windows=Vec::<(HWND,Bounds)>::new();
    if matches!(mode,Mode::Window|Mode::Unit) {
        EnumWindows(Some(gather),&mut windows as *mut _ as isize);
    }
    if let Mode::Fixed(w,h)=mode {
        if w<1 || h<1 || w>r.w || h>r.h {return Err(tr("캡처 크기가 화면을 벗어나요. 더 작은 값을 지정해 주세요.", "Selection exceeds the display. Try a smaller size.").into());}
    }
    let mut path=vec![];
    let Some((area,win))=select(&frame,r,mode,&windows,&mut path,false)? else{return Ok(None)};
    if mode==Mode::Free{
        return lasso(frame.image(area.local(r)),area,&path).map(Some)
    }
    if mode==Mode::Scroll{
        let img=frame.image(area.local(r));
        drop(frame);
        return scroll_capture(area,img)
    }
    if !win.is_null() {
        // Prefer the complete selected window when it can be brought forward.
        if IsWindow(win)!=0 && IsIconic(win)==0 && SetForegroundWindow(win)!=0 {
            thread::sleep(Duration::from_millis(80));let _=DwmFlush();
            if GetForegroundWindow()==win && (IsWindowVisible(owner)==0 || IsIconic(owner)!=0) {
                if let Some(bounds)=window_bounds(win) {
                    let fresh=bounds.clip(r);
                    if fresh.nonempty(){
                        if let Ok(bitmap)=Surface::grab(fresh){return Ok(Some(bitmap.image(fresh.local(fresh))))}
                    }
                }
            }
        }
    }
    Ok(Some(frame.image(area.local(r))))
}
unsafe fn window_bounds(hwnd:HWND)->Option<Bounds>{
    let mut rect:RECT=zeroed();
    if DwmGetWindowAttribute(hwnd,DWMWA_EXTENDED_FRAME_BOUNDS as u32,&mut rect as *mut _ as _,size_of::<RECT>() as _)<0
        && GetWindowRect(hwnd,&mut rect)==0{return None}
    Some(Bounds{x:rect.left,y:rect.top,w:rect.right-rect.left,h:rect.bottom-rect.top})
}
unsafe extern "system" fn gather(hwnd:HWND,lp:LPARAM)->BOOL{
    if IsWindowVisible(hwnd)==0 || IsIconic(hwnd)!=0 || hwnd==GetShellWindow() ||
        GetWindowLongW(hwnd,GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT !=0 {return 1;}
    let mut cloaked=0u32;
    DwmGetWindowAttribute(hwnd,DWMWA_CLOAKED as _,&mut cloaked as *mut _ as _,4);
    if cloaked!=0{return 1;}
    if let Some(b)=window_bounds(hwnd){
        if b.w>8 && b.h>8 {(*(lp as *mut Vec<(HWND,Bounds)>)).push((hwnd,b));}
    }
    1
}

// Still capture and recording draw one reticle on the temporary surface. Mouse
// capture can suppress WM_SETCURSOR, leaving the previous app's busy cursor.
unsafe extern "system" fn selection_picker(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    if msg==WM_SETCURSOR{
        SetCursor(null_mut());
        return 1;
    }
    DefWindowProcW(hwnd,msg,w,l)
}
struct Overlay{ hwnd:HWND,font:HFONT }
impl Drop for Overlay{
    fn drop(&mut self){unsafe{
        ReleaseCapture();
        DestroyWindow(self.hwnd);
        SetCursor(LoadCursorW(null_mut(),IDC_ARROW));
        if !self.font.is_null(){DeleteObject(self.font);}
    }}
}
unsafe fn fill(dc:HDC,x:i32,y:i32,w:i32,h:i32,color:u32){
    let brush=GetStockObject(DC_BRUSH);
    SetDCBrushColor(dc,color);
    FillRect(dc,&RECT{left:x,top:y,right:x+w,bottom:y+h},brush);
}

unsafe fn reticle(dc:HDC,x:i32,y:i32,radius:i32,edge:i32){
    // A light core with a dark rim stays legible on both black and white.
    let gap=2*edge;
    for (pad,color) in [(edge,0x00131313),(0,0x00ffffff)]{
        let half=edge-1+pad;
        for offset in [-radius-pad,gap+1-pad]{
            let len=radius-gap+2*pad;
            fill(dc,x+offset,y-half,len,2*half+1,color);
            fill(dc,x-half,y+offset,2*half+1,len,color);
        }
    }
}

#[test]
fn selection_reticle_has_clear_center_and_contrast(){
    unsafe{
        let canvas=Surface::new(96,96).unwrap();
        for (bg,scale) in [(0,1),(0xffffff,2)]{
            let dc=canvas.dc;
            fill(dc,0,0,96,96,bg);
            reticle(dc,48,48,15*scale,scale);
            assert_eq!(GetPixel(dc,48,48),bg);
            for d in [-8*scale,8*scale]{
                assert_eq!(GetPixel(dc,48+d,48),0xffffff);
                assert_eq!(GetPixel(dc,48,48+d),0xffffff);
                assert_eq!(GetPixel(dc,48+d,48+scale),0x131313);
                assert_eq!(GetPixel(dc,48-scale,48+d),0x131313);
            }
        }
    }
}

unsafe fn select(frame:&Surface,desk:Bounds,mode:Mode,windows:&[(HWND,Bounds)],path:&mut Vec<(i32,i32)>,record:bool)
    -> Result<Option<(Bounds,HWND)>,String> {
    let dark=frame.dim()?;
    let back=Surface::new(desk.w,desk.h)?;
    let class=wide("ClickForKeeps.Local.Selection");
    let module=GetModuleHandleW(null());
    let wc=WNDCLASSW{lpfnWndProc:Some(selection_picker),hInstance:module,
        hCursor:null_mut(),lpszClassName:class.as_ptr(),..zeroed()};
    RegisterClassW(&wc);
    let title = wide(&format!("{} · {}",crate::brand::NAME,mode.title()));
    let hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_APPWINDOW,class.as_ptr(),title.as_ptr(),WS_POPUP,
        desk.x,desk.y,desk.w,desk.h,null_mut(),null_mut(),module,null());
    if hwnd.is_null(){return Err(tr("선택 창을 만들지 못했어요.", "Could not open the selection window.").into());}
    let scale=(GetDpiForWindow(hwnd) as f32/96.).max(1.);
    let px=|n:i32|(n as f32*scale).round() as i32;
    let font=CreateFontW(-px(16),0,0,0,600,0,0,0,1,0,0,5,0,wide("NanumGothic").as_ptr());
    let _overlay=Overlay{hwnd,font};
    let old_font=SelectObject(back.dc,font);
    SetTextColor(back.dc,0xffffff);
    SetBkMode(back.dc,TRANSPARENT as i32);
    ShowWindow(hwnd,SW_SHOW);
    SetWindowPos(hwnd,HWND_TOPMOST,desk.x,desk.y,desk.w,desk.h,SWP_SHOWWINDOW);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
    SetCapture(hwnd);
    SetCursor(null_mut());
    let started=Instant::now();
    let mut anchor=None;
    let mut cursor:POINT=zeroed();
    GetCursorPos(&mut cursor);
    let mut pos=(cursor.x,cursor.y);
    let mut dirty=true;
    let choose=|pt:(i32,i32),a:Option<(i32,i32)>|->(Bounds,HWND){
        if let Mode::Fixed(w,h)=mode{
            return (fixed(desk,pt,w,h),null_mut())
        }else if matches!(mode,Mode::Window|Mode::Unit) {
            if let Some(&(handle,r))=windows.iter().find(|(_,r)|r.contains(pt)){
                if mode==Mode::Unit{return (unit_bounds(handle,r.clip(desk),pt),null_mut());}
                return (r.clip(desk),handle)
            }
        }else if let Some(start)=a{
            return (Bounds::between(start,pt).clip(desk),null_mut())
        }
        (Bounds::default(),null_mut())
    };
    let chosen='events:loop {
        let mut msg:MSG=zeroed();
        while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0 {
            match msg.message{
                WM_QUIT|WM_CLOSE|WM_RBUTTONDOWN|WM_CANCELMODE=>break 'events None,
                WM_KEYDOWN|WM_SYSKEYDOWN if msg.wParam==VK_ESCAPE as usize=>break 'events None,
                WM_LBUTTONDOWN|WM_LBUTTONUP|WM_MOUSEMOVE=>{
                    // Posted mouse events carry physical screen coordinates, including negative origins.
                    pos=(msg.pt.x,msg.pt.y);
                    if msg.message==WM_LBUTTONDOWN{anchor=Some(pos);path.clear();}
                    if mode==Mode::Free && anchor.is_some() && path.last()!=Some(&pos)&&path.len()<20_000{path.push(pos);}
                    if msg.message==WM_LBUTTONUP && anchor.is_some() {
                        if mode==Mode::Free{
                            if path.len()>2{break 'events Some((outline(path).clip(desk),null_mut()));}
                            path.clear();anchor=None;dirty=true;continue;
                        }
                        let hit=choose(pos,anchor);
                        if hit.0.nonempty(){break 'events Some(hit)}
                        anchor=None;
                    }
                    dirty=true;
                }
                WM_PAINT=>{ValidateRect(hwnd,null());dirty=true;}
                _=>{TranslateMessage(&msg);DispatchMessageW(&msg);}
            }
        }
        if GetAsyncKeyState(VK_ESCAPE as i32)<0 || IsWindow(hwnd)==0 ||
           (started.elapsed()>Duration::from_millis(320) && GetForegroundWindow()!=hwnd) {
            break None;
        }
        if dirty{
            let r=if mode==Mode::Free{outline(path).clip(desk).local(desk)}else{choose(pos,anchor).0.local(desk)};
            let dc=back.dc;
            BitBlt(dc,0,0,desk.w,desk.h,dark.dc,0,0,SRCCOPY);
            if mode==Mode::Free && path.len()>=2{
                let pen=SelectObject(dc,GetStockObject(DC_PEN));
                SetDCPenColor(dc,chrome::MINT);
                let points:Vec<_>=path.iter().chain(path.first()).map(|(x,y)|POINT{x:x-desk.x,y:y-desk.y}).collect();
                Polyline(dc,points.as_ptr(),points.len() as i32);
                SelectObject(dc,pen);
            }else if r.nonempty(){
                BitBlt(dc,r.x,r.y,r.w,r.h,frame.dc,r.x,r.y,SRCCOPY);
                let n=px(2);
                let edge=chrome::MINT;
                fill(dc,r.x,r.y,r.w,n,edge);fill(dc,r.x,r.y+r.h-n,r.w,n,edge);
                fill(dc,r.x,r.y,n,r.h,edge);fill(dc,r.x+r.w-n,r.y,n,r.h,edge);
                for x in [r.x,r.x+r.w] {for y in [r.y,r.y+r.h]{
                    fill(dc,x-px(3),y-px(3),px(6),px(6),0xffffff);
                }}
            }
            let hint=match (mode,r.nonempty()){
                (Mode::Window,true) if record=>tr_format!("창 위치 선택   {} × {} px    ·    클릭 후 녹화 준비    ·    Esc 취소", "Window   {} × {} px   ·   Click to select   ·   Esc to cancel",r.w,r.h),
                (_,false) if record && mode==Mode::Area=>tr("녹화할 곳을 드래그하세요    ·    Esc 취소", "Drag to select a recording area   ·   Esc to cancel").into(),
                (Mode::Fixed(..),_)=>tr_format!("{} × {} px    ·    클릭하여 캡처    ·    Esc 취소", "{} × {} px   ·   Click to capture   ·   Esc to cancel",r.w,r.h),
                (Mode::Unit,_)=>tr_format!("단위 영역   {} × {} px    ·    클릭하여 캡처    ·    Esc 취소", "Element   {} × {} px   ·   Click to capture   ·   Esc to cancel",r.w,r.h),
                (Mode::Free,_)=>tr("마우스로 테두리를 그리고 놓으세요    ·    Esc 취소", "Draw an outline and release   ·   Esc to cancel").into(),
                (Mode::Scroll,false)=>tr("세로로 움직이는 내용만 드래그 (고정 메뉴 제외)    ·    Esc 취소", "Select only scrolling content, not fixed menus   ·   Esc to cancel").into(),
                (Mode::Window,true)=>tr_format!("창 선택    {} × {} px     ·     클릭하여 캡처     ·     Esc 취소", "Window   {} × {} px   ·   Click to capture   ·   Esc to cancel",r.w,r.h),
                (Mode::Window,false)=>tr("캡처할 창을 클릭하세요     ·     Esc 취소", "Click a window to capture it   ·   Esc to cancel").into(),
                (_,false)=>tr("드래그해서 영역 지정     ·     Esc 취소", "Drag to select an area   ·   Esc to cancel").into(),
                _=>tr_format!("{} × {} px     ·     Esc 취소", "{} × {} px   ·   Esc to cancel",r.w,r.h)
            };
            let text=wide(&hint);
            let mut ext:SIZE=zeroed();
            let count=text.len() as i32-1;
            GetTextExtentPoint32W(dc,text.as_ptr(),count,&mut ext);
            let (bw,bh)=(ext.cx+px(32),ext.cy+px(22));
            let mut mon:MONITORINFO=zeroed();
            mon.cbSize=size_of::<MONITORINFO>() as _;
            let display=MonitorFromPoint(POINT{x:pos.0,y:pos.1},MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(display,&mut mon);
            let m=mon.rcMonitor;
            let mut x=pos.0+px(20);
            let mut y=pos.1+px(26);
            if x+bw>m.right {x=pos.0-bw-px(12)}
            if y+bh>m.bottom {y=pos.1-bh-px(18)}
            x=x.max(m.left)-desk.x;y=y.max(m.top)-desk.y;
            fill(dc,x,y,bw,bh,chrome::BAR);
            fill(dc,x,y,px(3),bh,chrome::MINT);
            TextOutW(dc,x+px(16),y+px(11),text.as_ptr(),count);
            SetCursor(null_mut());
            reticle(dc,pos.0-desk.x,pos.1-desk.y,px(15),px(1));
            let target=GetDC(hwnd);
            if !target.is_null() {
                BitBlt(target,0,0,desk.w,desk.h,dc,0,0,SRCCOPY);
                ReleaseDC(hwnd,target);
            }
            dirty=false;
        }
        MsgWaitForMultipleObjectsEx(0,null(),16,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
    };
    SelectObject(back.dc,old_font);
    Ok(chosen)
}

fn fixed(d:Bounds,(x,y):(i32,i32),w:i32,h:i32)->Bounds{
    Bounds{x:(x-w/2).clamp(d.x,d.x+d.w-w),y:(y-h/2).clamp(d.y,d.y+d.h-h),w,h}
}
unsafe fn unit_bounds(mut hwnd:HWND,mut rect:Bounds,pt:(i32,i32))->Bounds{
    for _ in 0..24{
        let mut p=POINT{x:pt.0,y:pt.1};
        if ScreenToClient(hwnd,&mut p)==0 {break}
        let child=ChildWindowFromPointEx(hwnd,p,CWP_SKIPINVISIBLE|CWP_SKIPTRANSPARENT);
        if child.is_null()||child==hwnd{break}
        let mut cr:RECT=zeroed();
        if GetWindowRect(child,&mut cr)==0{break}
        let clipped=Bounds{x:cr.left,y:cr.top,w:cr.right-cr.left,h:cr.bottom-cr.top}.clip(rect);
        if !clipped.contains(pt){break;}
        hwnd=child;rect=clipped;
    }
    rect
}
fn outline(path:&[(i32,i32)])->Bounds{
    let Some(&(mut left,mut top))=path.first() else{return Bounds::default()};
    let (mut right,mut bottom)=(left,top);
    for &(x,y) in path{
        left=left.min(x);top=top.min(y);right=right.max(x);bottom=bottom.max(y);
    }
    Bounds{x:left,y:top,w:right-left+1,h:bottom-top+1}
}

fn lasso(mut img:RgbaImage,r:Bounds,path:&[(i32,i32)])->Result<RgbaImage,String>{
    let mut b=tiny_skia::PathBuilder::new();
    let invalid=||tr("자유형 영역을 조금 더 넓게 그려 주세요.", "Draw a larger outline.").to_string();
    for (i,&(x,y)) in path.iter().enumerate(){
        let (x,y)=((x-r.x) as f32,(y-r.y) as f32);
        if i==0{b.move_to(x,y);}else{b.line_to(x,y);}
    }
    b.close();
    let mut mask=tiny_skia::Mask::new(img.width(),img.height()).ok_or_else(invalid)?;
    mask.fill_path(&b.finish().ok_or_else(invalid)?,tiny_skia::FillRule::EvenOdd,true,tiny_skia::Transform::identity());
    if !mask.data().iter().any(|&x|x>0){return Err(invalid());}
    for (p,&a) in img.pixels_mut().zip(mask.data()){
        if a==0{p.0=[0;4];}else{p[3]=a;}
    }
    Ok(img)
}

// Only explicit "추가" clicks read another page. No injected scroll, hooks or background polling of pixels.
unsafe fn scroll_capture(area:Bounds, mut img:RgbaImage)->CaptureResult{
    if area.h<48 || area.w<16{return Err(tr("스크롤 영역을 더 넓게 지정해 주세요.", "Select a larger scrolling area.").into())}
    let midpoint=POINT{x:area.x+area.w/2,y:area.y+area.h/2};
    let _=DwmFlush();
    let target=GetAncestor(WindowFromPoint(midpoint),GA_ROOT);
    if target.is_null(){return Err(tr("스크롤할 창을 찾지 못했어요.", "No window found to scroll.").into());}
    let mut info:MONITORINFO=zeroed();
    info.cbSize=size_of::<MONITORINFO>() as _;
    GetMonitorInfoW(MonitorFromPoint(midpoint,MONITOR_DEFAULTTONEAREST),&mut info);
    let screen=info.rcWork;
    let scale=GetDpiForWindow(target).max(96) as f32/96.;
    let px=|v:i32|(v as f32*scale) as i32;
    let (width,height)=(px(530).min(screen.right-screen.left),px(84));
    let x=(midpoint.x-width/2).clamp(screen.left,(screen.right-width).max(screen.left));
    let y=if area.y-height-5>=screen.top{area.y-height-5}else{(area.y+area.h+5).min(screen.bottom-height)};
    // The scroll toolbar has real buttons, not a selection reticle.
    let class=wide("ClickForKeeps.Local.ScrollBar");
    let module=GetModuleHandleW(null());
    RegisterClassW(&WNDCLASSW{lpfnWndProc:Some(DefWindowProcW),hInstance:module,
        hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..zeroed()});
    let hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,class.as_ptr(),
        wide(&tr_format!("{} · 스크롤 이어붙이기", "{} · Scrolling capture",crate::brand::NAME)).as_ptr(),WS_POPUP,x,y,width,height,null_mut(),null_mut(),module,null());
    if hwnd.is_null(){return Err(tr("스크롤 도구를 열지 못했어요.", "Could not open scrolling capture.").into());}

    let font=CreateFontW(-px(15),0,0,0,600,0,0,0,1,0,0,5,0,wide("NanumGothic").as_ptr());
    let _bar=Overlay{hwnd,font};
    let paint=|n:usize,text:&str|{
        let dc=GetDC(hwnd);
        if dc.is_null(){return}
        fill(dc,0,0,width,height,chrome::BAR);
        SetBkMode(dc,TRANSPARENT as i32);
        SetTextColor(dc,0xffffff);
        let old=SelectObject(dc,font);
        let write=|left:i32,top:i32,s:&str|{let line=wide(s);TextOutW(dc,left,top,line.as_ptr(),(line.len()-1) as i32);};
        write(px(13),px(9),&tr_format!("{}장  ·  {}", "Count: {}  ·  {}",n,text));
        for (i,name) in [tr("다음 장 추가", "Add next"),tr("완료", "Done"),tr("취소 (Esc)", "Cancel (Esc)")].into_iter().enumerate(){
            let start=width*i as i32/3;
            fill(dc,start+px(4),px(40),width/3-px(8),px(39),[chrome::PRIMARY,chrome::BUTTON,chrome::BUTTON][i]);
            write(start+px(15),px(49),name);
        }
        SelectObject(dc,old);ReleaseDC(hwnd,dc);
    };
    let mut n=1;
    let mut status=tr("휠로 반 화면씩 내려서 추가하세요. 끝나면 완료", "Scroll half a page, then click Add next or Done.").to_string();
    ShowWindow(hwnd,SW_SHOWNOACTIVATE);
    paint(n,&status);
    let mut clicked=None;
    loop{
        let mut msg:MSG=zeroed();
        while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0{
            match msg.message{
                WM_QUIT|WM_CLOSE|WM_RBUTTONDOWN=>return Ok(None),
                WM_PAINT=>{ValidateRect(hwnd,null());paint(n,&status);}

                WM_LBUTTONDOWN|WM_LBUTTONUP=>{
                    let col=(msg.pt.x-x)*3/width;
                    let hit=if msg.pt.y-y>=px(40)&&msg.pt.y-y<px(79){Some(col)}else{None};
                    if msg.message==WM_LBUTTONDOWN{clicked=hit;continue;}
                    if clicked.take()!=hit{continue;}
                    match hit{
                        Some(2)=>return Ok(None),
                        Some(1)=>return Ok(Some(img)),
                        Some(0)=>{
                            ShowWindow(hwnd,SW_HIDE);
                            thread::sleep(Duration::from_millis(120));let _=DwmFlush();
                            if GetAncestor(WindowFromPoint(midpoint),GA_ROOT)!=target || IsWindowVisible(target)==0{
                                status=tr("처음 선택한 창을 원래 위치로 가져오세요.", "Move the original window back into place.").into();
                            }else{
                                let next=Surface::grab(area)?.image(area.local(area));
                                match crate::stitch::append(&img,&next){
                                    Ok(joined)=>{img=joined;n+=1;status=tr_format!("{} × {} px  ·  더 내려서 추가하거나 완료", "{} × {} px  ·  Scroll and add more or click Done",img.width(),img.height());}
                                    Err(e)=>{status=e.chars().take(32).collect();}
                                }
                            }
                            ShowWindow(hwnd,SW_SHOWNOACTIVATE);
                            paint(n,&status);
                        }
                        _=>{}
                    }
                }
                _=>{TranslateMessage(&msg);DispatchMessageW(&msg);}
            }
        }
        if IsWindow(hwnd)==0 || GetAsyncKeyState(VK_ESCAPE as i32)<0{return Ok(None)}
        MsgWaitForMultipleObjectsEx(0,null(),65,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
    }
}
#[test]
fn fixed_and_freehand(){
    let desk=Bounds{x:-100,y:-100,w:200,h:200};
    assert_eq!(fixed(desk,(-99,95),70,30),Bounds{x:-100,y:70,w:70,h:30});
    let pts=[(-50,-80),(-10,-80),(-50,-40)];
    let r=outline(&pts);
    let img=RgbaImage::from_pixel(41,41,image::Rgba([255,33,11,255]));
    let masked=lasso(img,r,&pts).unwrap();
    assert_eq!(masked.get_pixel(6,6).0,[255,33,11,255]);
    assert_eq!(masked.get_pixel(36,36).0,[0,0,0,0]);
}
#[test]
fn crop_and_convert_bgr() {
    unsafe{
        let f=Surface::new(640,360).unwrap();
        fill(f.dc,0,0,320,360,0x00553311);
        fill(f.dc,320,0,320,180,0x00886644);
        fill(f.dc,320,180,320,180,0x00bb9977);
        GdiFlush();
        let img=f.image(Bounds{x:310,y:170,w:20,h:20});
        assert_eq!(img.dimensions(),(20,20));
        assert_eq!(img.get_pixel(9,9).0,[17,51,85,255]);
        assert_eq!(img.get_pixel(10,9).0,[68,102,136,255]);
        assert_eq!(img.get_pixel(10,10).0,[119,153,187,255]);
        assert_eq!(img.get_pixel(9,10).0,[17,51,85,255]);
        assert!(Surface::new(0,360).is_err());
        assert!(Surface::new(40000,30000).is_err());
    }
}
