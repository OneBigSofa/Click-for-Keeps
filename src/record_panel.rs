//! A topmost, local control strip and a hollow selection frame.
//! Both are serviced by the recorder thread, even with the editor in the tray.
use crate::i18n::tr;
use crate::native::chrome;
use super::{clock,Bounds,Chord,Command,Options,Mode};
use std::{mem::{size_of,zeroed},ptr::{null,null_mut}};
use windows_sys::Win32::{
    Foundation::*,Graphics::Gdi::*,System::LibraryLoader::GetModuleHandleW,
    UI::{WindowsAndMessaging::*,HiDpi::GetDpiForWindow,Input::KeyboardAndMouse::*}
};
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Stage{Selecting,Ready,Starting,Recording,Paused,Saving}
const LEFT:u8=1;
const TOP:u8=2;
const RIGHT:u8=4;
const BOTTOM:u8=8;
fn overlaps(a:Bounds,b:Bounds)->bool{
    a.x<b.x+b.w && b.x<a.x+a.w && a.y<b.y+b.h && b.y<a.y+a.h
}

// Full-screen feedback lives INSIDE each physical display. A single
// outline of the virtual desktop loses edges on staggered monitors.
fn monitor_edges(desk:Bounds, monitor:RECT, b:i32)->[RECT;4]{
    let (l,t,r,d)=(monitor.left-desk.x,monitor.top-desk.y,monitor.right-desk.x,monitor.bottom-desk.y);
    [
        RECT{left:l,top:t,right:r,bottom:t+b},
        RECT{left:l,top:d-b,right:r,bottom:d},
        RECT{left:l,top:t+b,right:l+b,bottom:d-b},
        RECT{left:r-b,top:t+b,right:r,bottom:d-b},
    ]
}
unsafe fn monitor_frame(desk:Bounds,b:i32)->HRGN{
    struct Frame{desk:Bounds, b:i32, region:HRGN, drawn:bool}
    unsafe extern "system" fn add(_:HMONITOR,_:HDC,rect:*mut RECT,data:LPARAM)->BOOL{
        let f=&mut *(data as *mut Frame);
        for edge in monitor_edges(f.desk,*rect,f.b){
            let band=CreateRectRgnIndirect(&edge);
            if band.is_null(){return 0;}
            let ok=CombineRgn(f.region,f.region,band,RGN_OR);
            DeleteObject(band);
            if ok==0{return 0;}
        }
        f.drawn=true;
        1
    }
    let region=CreateRectRgn(0,0,0,0);
    if region.is_null(){return null_mut();}
    let mut f=Frame{desk,b,region,drawn:false};
    if EnumDisplayMonitors(null_mut(),null(),Some(add),&mut f as *mut _ as LPARAM)==0 || !f.drawn{
        DeleteObject(region);
        return null_mut();
    }
    region
}
fn stop_hint(key:Option<Chord>)->String{
    match key{
        Some(k)=>tr_format!("녹화 종료 및 저장: {}", "Stop and save: {}", k.label()),
        None=>tr("‘저장 종료’를 누르면 녹화가 끝나고 저장돼요.", "Click Stop & save to finish the recording.").into(),
    }
}
fn live(stage:Stage)->bool{matches!(stage,Stage::Recording|Stage::Paused)}
fn blink_on(stage:Stage,elapsed_ms:u128)->bool{
    stage==Stage::Paused || (stage==Stage::Recording && elapsed_ms%1600<1000)
}
unsafe fn affinity(window:HWND,wanted:u32)->bool{
    let mut affinity=0;
    SetWindowDisplayAffinity(window,wanted)!=0
        && GetWindowDisplayAffinity(window,&mut affinity)!=0 && affinity==wanted
}

#[derive(Clone,Copy)]
struct Drag{pos:(i32,i32),rect:Bounds,edges:u8}
impl Drag{
    fn moved(self,desk:Bounds,pt:(i32,i32))->Bounds{
        let (dx,dy)=(pt.0-self.pos.0,pt.1-self.pos.1);
        let mut r=self.rect;
        if self.edges==0{
            r.x=(r.x+dx).clamp(desk.x,desk.x+desk.w-r.w);
            r.y=(r.y+dy).clamp(desk.y,desk.y+desk.h-r.h);
        }else{
            if self.edges&LEFT!=0{let right=r.x+r.w;r.x=(r.x+dx).clamp(desk.x,right-64);r.w=right-r.x;}
            if self.edges&TOP!=0{let bottom=r.y+r.h;r.y=(r.y+dy).clamp(desk.y,bottom-64);r.h=bottom-r.y;}
            if self.edges&RIGHT!=0{r.w=(r.w+dx).clamp(64,desk.x+desk.w-r.x);}
            if self.edges&BOTTOM!=0{r.h=(r.h+dy).clamp(64,desk.y+desk.h-r.y);}
        }
        r
    }
}
pub struct Panel{
    key:Option<Chord>, blink_start:std::time::Instant, border_on:bool, resume_blocked:bool,
    phase:super::Arc<super::AtomicU8>,
    bar:HWND,frame:HWND,font:HFONT,owner:HWND,main_front:bool,english:bool,
    pub area:Bounds,desk:Bounds,options:Options,
    strip:Bounds,scale:f32,border:i32,
    stage:Stage,seconds:u64,drag:Option<Drag>,bar_drag:Option<Drag>,manual:bool,excluded:bool
}
impl Drop for Panel{
    fn drop(&mut self){unsafe{
        if !GetCapture().is_null(){ReleaseCapture();}
        if !self.bar.is_null(){DestroyWindow(self.bar);}
        if !self.frame.is_null(){DestroyWindow(self.frame);}
        if !self.font.is_null(){DeleteObject(self.font);}
    }}
}

fn fill(dc:HDC,x:i32,y:i32,w:i32,h:i32,color:u32){
    unsafe{
        SetDCBrushColor(dc,color);
        FillRect(dc,&RECT{left:x,top:y,right:x+w,bottom:y+h},GetStockObject(DC_BRUSH));
    }
}
impl Panel{
    pub fn new(owner:HWND,desk:Bounds,area:Bounds,options:Options,phase:super::Arc<super::AtomicU8>,key:Option<Chord>)->Result<Self,String>{
        unsafe{
            let module=GetModuleHandleW(null());
            let name=wide("ClickForKeeps.Recorder.Panel");
            let wc=WNDCLASSW{lpfnWndProc:Some(DefWindowProcW),hInstance:module,lpszClassName:name.as_ptr(),..zeroed()};
            RegisterClassW(&wc);
            let create=|label:&str,style|CreateWindowExW(WS_EX_TOPMOST|style,name.as_ptr(),
                wide(label).as_ptr(),WS_POPUP,area.x,area.y,1,1,null_mut(),null_mut(),module,null());
            // The full-screen edge must never consume clicks on other apps.
            let edge_style=if options.mode==Mode::Full{WS_EX_LAYERED|WS_EX_TRANSPARENT}else{0};
            let mut s=Self{phase,key,blink_start:std::time::Instant::now(),border_on:false,resume_blocked:false,
                bar:create(&tr_format!("{} · 녹화 제어", "{} · Recording controls",crate::brand::NAME),WS_EX_APPWINDOW),
                frame:create(&tr_format!("{} · 녹화 범위", "{} · Recording area",crate::brand::NAME),WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE|edge_style),desk,options,owner,main_front:false,
                area,strip:Bounds::default(),scale:1.,border:0,font:null_mut(),stage:Stage::Ready,seconds:0,english:crate::i18n::english(),
                drag:None,bar_drag:None,manual:false,excluded:false};
            if s.bar.is_null()||s.frame.is_null(){return Err(tr("녹화 표시창을 만들 수 없어요.", "Could not open recording controls.").into());}
            s.scale=(GetDpiForWindow(s.bar) as f32/96.).clamp(1.,2.);
            s.font=CreateFontW(-s.px(14),0,0,0,600,0,0,0,1,0,0,5,0,wide("NanumGothic").as_ptr());
            // Ready must be visible, including over remote displays.
            s.layout();
            s.phase.store(Stage::Ready as u8,super::Ordering::Release);
            SetForegroundWindow(s.bar);
            Ok(s)
        }
    }
    fn px(&self,n:i32)->i32{(self.scale*n as f32).round() as i32}
    pub fn set_shortcut(&mut self,key:Option<Chord>){
        if self.key!=key{
            self.key=key;
            unsafe{self.paint();}
        }
    }
    fn ready(&self)->bool{self.stage==Stage::Ready}
    fn full(&self)->bool{self.options.mode==Mode::Full}
    fn show_hint(&self)->bool{self.full() && (self.ready() || live(self.stage))}
    // Display affinity also affects remote desktop clients. Only expose the
    // strip and edge after record_to has suspended both video and audio.
    unsafe fn full_protection(&mut self,protect:bool)->bool{
        let wanted=if protect{WDA_EXCLUDEFROMCAPTURE}else{WDA_NONE};
        let edge_ok=affinity(self.frame,wanted);
        let bar_ok=affinity(self.bar,wanted);
        if bar_ok{self.excluded=protect;}
        edge_ok && bar_ok
    }
    // Exclude both top-level windows before the first frame is read. Never
    // silently substitute WDA_MONITOR (a black rectangle) for exclusion.
    pub fn start(&mut self)->Result<(),String>{
        if self.full(){
            unsafe{
                // Topology changes end the recording. Compute the hollow region
                // once while the window is hidden, not on every pulse or focus change.
                let region=monitor_frame(self.desk,self.px(3));
                if region.is_null() || SetWindowRgn(self.frame,region,0)==0{
                    self.fail_frame(region,null_mut());
                    return Err(tr("녹화 테두리를 만들 수 없어 시작하지 않았어요.", "Could not create the recording border.").into());
                }
                if SetLayeredWindowAttributes(self.frame,0,255,LWA_ALPHA)==0
                    || !self.full_protection(true){
                    return Err(tr("녹화 안내를 영상에서 제외할 수 없어 시작하지 않았어요. 영역 녹화를 이용해 주세요.",
                        "Windows could not exclude the controls. Try recording an area instead.").into());
                }
            }
        }
        self.status(Stage::Starting,0);
        Ok(())
    }
    // Called on the recorder thread before restarting either clock. If the
    // compositor cannot exclude both windows, stay paused and allow saving.
    pub fn prepare_resume(&mut self)->bool{
        if !self.full(){return true;}
        unsafe{
            self.resume_blocked=!self.full_protection(true);
            if self.resume_blocked{
                self.full_protection(false);
                self.paint();
                return false;
            }
            if !self.owner.is_null() && IsWindowVisible(self.owner)!=0{
                ShowWindow(self.owner,SW_HIDE);
            }
        }
        self.sync_controls();
        crate::native::wait_for_desktop();
        true
    }
    fn customizable(&self)->bool{self.ready() && self.options.mode!=Mode::Full}
    fn color(&self)->u32{match self.stage{Stage::Ready=>chrome::MINT,Stage::Recording=>chrome::RECORDING,Stage::Paused=>chrome::PAUSED,_=>chrome::BUTTON}}
    // One regular taskbar window always owns the controls. When the editor is
    // in front, never lay the strip or the hit-testable frame over its buttons.
    pub fn sync_controls(&mut self){
        unsafe{
            let front=GetForegroundWindow()==self.owner && IsIconic(self.owner)==0
                && IsWindowVisible(self.owner)!=0;
            let english=crate::i18n::english();
            if english!=self.english{
                self.english=english;
                SetWindowTextW(self.bar,wide(&format!("{} · {}",crate::brand::NAME,tr("녹화 제어","Recording controls"))).as_ptr());
                SetWindowTextW(self.frame,wide(&format!("{} · {}",crate::brand::NAME,tr("녹화 범위","Recording area"))).as_ptr());
                self.paint();
            }
            if front!=self.main_front{
                self.main_front=front;
                self.layout();
            }
        }
    }
    fn handles(&self)->Vec<(i32,i32,i32,u8)>{
        if !self.customizable(){return Vec::new();}
        let b=self.border;
        let (w,h)=(self.area.w+2*b,self.area.h+2*b);
        let radius=self.px(6).min(self.area.w.min(self.area.h)/8);
        let mut dots=vec![];
        for (x,dx) in [(b+radius,LEFT),(w/2,0),(w-b-radius,RIGHT)]{
            for (y,dy) in [(b+radius,TOP),(h/2,0),(h-b-radius,BOTTOM)]{
                let edges=dx|dy;
                dots.push((x,y,if edges==0{radius*2}else{radius},edges));
            }
        }
        dots
    }
    unsafe fn layout(&mut self){
        let r=self.area;
        let b=if self.ready(){self.px(5)}else{self.px(3)};
        self.border=b;
        let (x,y,w,h)=(r.x-b,r.y-b,r.w+2*b,r.h+2*b);
        if self.full(){
            self.layout_full_frame();
        }else{
            self.layout_selection(x,y,w,h,b);
        }
        self.layout_strip(r,y,h);
        self.paint();
    }
    unsafe fn layout_full_frame(&mut self){
        if !live(self.stage){
            ShowWindow(self.frame,SW_HIDE);
            return;
        }
        let r=self.desk;
        self.border_on=blink_on(self.stage,self.blink_start.elapsed().as_millis());
        SetLayeredWindowAttributes(self.frame,0,if self.border_on{255}else{0},LWA_ALPHA);
        SetWindowPos(self.frame,HWND_TOPMOST,r.x,r.y,r.w,r.h,SWP_NOACTIVATE|SWP_SHOWWINDOW);
    }
    unsafe fn layout_selection(&mut self,x:i32,y:i32,w:i32,h:i32,b:i32){
        let region=CreateRectRgn(0,0,w,h);
        let inset=if self.ready(){b+self.px(2)}else{b};
        let inner=CreateRectRgn(inset,inset,w-inset,h-inset);
        if region.is_null()||inner.is_null(){self.fail_frame(region,inner);return;}
        CombineRgn(region,region,inner,RGN_DIFF);
        DeleteObject(inner);
        // The eight resize handles and the centre grip exist only in Ready.
        for (cx,cy,t,_) in self.handles(){
            let handle=CreateRectRgn(cx-t,cy-t,cx+t,cy+t);
            CombineRgn(region,region,handle,RGN_OR);
            DeleteObject(handle);
        }
        if SetWindowRgn(self.frame,region,1)==0{self.fail_frame(region,null_mut());return;}
        let layer=if self.main_front{
            SetWindowPos(self.frame,HWND_NOTOPMOST,0,0,0,0,SWP_NOMOVE|SWP_NOSIZE|SWP_NOACTIVATE);
            self.owner
        }else{HWND_TOPMOST};
        SetWindowPos(self.frame,layer,x,y,w,h,SWP_NOACTIVATE|SWP_SHOWWINDOW);
    }
    unsafe fn layout_strip(&mut self,r:Bounds,y:i32,h:i32){
        let height=self.px(if self.show_hint(){78}else{48});
        if !self.manual{
            let mut mi:MONITORINFO=zeroed();
            mi.cbSize=size_of::<MONITORINFO>() as u32;
            let screen=MonitorFromRect(&RECT{left:r.x,top:r.y,right:r.x+r.w,bottom:r.y+r.h},MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(screen,&mut mi);
            let work=mi.rcWork;
            let width=self.px(476);
            let left=(r.x+(r.w-width)/2).clamp(work.left,(work.right-width).max(work.left));
            let top=if y-height-6>=work.top{y-height-6}
                else if y+h+6+height<=work.bottom{y+h+6}
                else{work.top+8};
            self.strip=Bounds{x:left,y:top.clamp(work.top,(work.bottom-height).max(work.top)),w:width,h:height};
        }else if self.strip.h!=height{
            self.strip.h=height;
            self.strip.y=self.strip.y.min(self.desk.y+self.desk.h-height);
        }
        self.place_strip();
    }
    unsafe fn fail_frame(&mut self,outer:HRGN,inner:HRGN){
        if !outer.is_null(){DeleteObject(outer);}
        if !inner.is_null(){DeleteObject(inner);}
        ShowWindow(self.frame,SW_HIDE);
    }
    unsafe fn place_strip(&mut self){
        let p=self.strip;
        if self.main_front{ShowWindow(self.bar,SW_HIDE);}
        else{
            // Never remove the full-screen strip's protection when dragging it.
            // Full-screen affinity belongs to the recording transitions only.
            // Moving a paused strip must not hide it from a remote viewer.
            let protect=!self.ready() && overlaps(p,self.area);
            if !self.full() && protect && !self.excluded{
                self.excluded=SetWindowDisplayAffinity(self.bar,WDA_EXCLUDEFROMCAPTURE)!=0;
            }
            SetWindowPos(self.bar,HWND_TOPMOST,p.x,p.y,p.w,p.h,SWP_NOACTIVATE|SWP_SHOWWINDOW);
            if !self.full() && !protect && self.excluded && SetWindowDisplayAffinity(self.bar,WDA_NONE)!=0{self.excluded=false;}
        }
    }
    pub fn status(&mut self,stage:Stage,seconds:u64){
        if self.full() && live(stage) && self.stage==stage{
            let on=blink_on(stage,self.blink_start.elapsed().as_millis());
            if on!=self.border_on{
                // Change only the frame's alpha, never hide or blink the controls.
                unsafe{SetLayeredWindowAttributes(self.frame,0,if on{255}else{0},LWA_ALPHA);}
                self.border_on=on;
            }
        }
        if self.stage==stage && self.seconds==seconds{return;}
        let changed=self.stage!=stage;
        self.stage=stage; self.seconds=seconds;
        self.phase.store(stage as u8,super::Ordering::Release);
        unsafe{
            if changed{
                self.drag=None;
                self.blink_start=std::time::Instant::now();
                if stage==Stage::Starting{
                    self.main_front=false;
                }
                if stage==Stage::Paused && self.full(){
                    self.full_protection(false);
                }
                self.layout();
            }else{self.paint();}
        }
    }
    fn edge(&self,(x,y):(i32,i32))->u8{
        let r=self.area;
        for (cx,cy,t,edge) in self.handles(){
            if (x-r.x+self.border-cx).abs()<=t && (y-r.y+self.border-cy).abs()<=t{return edge;}
        }
        let near=self.px(13);
        let mut edge=0;
        if x<=r.x+near{edge|=LEFT;}else if x>=r.x+r.w-near{edge|=RIGHT;}
        if y<=r.y+near{edge|=TOP;}else if y>=r.y+r.h-near{edge|=BOTTOM;}
        edge
    }

    fn text(&self,dc:HDC,x:i32,y:i32,s:&str,c:u32){
        unsafe{let t=wide(s);SetTextColor(dc,c);TextOutW(dc,self.px(x),self.px(y),t.as_ptr(),(t.len()-1) as i32);}
    }
    unsafe fn paint(&self){
        let r=self.area;
        let b=self.border;
        let f=GetDC(self.frame);
        if !f.is_null(){
            let (w,h)=if self.full(){(r.w,r.h)}else{(r.w+2*b,r.h+2*b)};
            fill(f,0,0,w,h,self.color());
            for (cx,cy,t,edges) in self.handles(){
                fill(f,cx-t,cy-t,2*t,2*t,chrome::BAR);
                fill(f,cx-t+1,cy-t+1,2*t-2,2*t-2,chrome::GRIP);
                if edges==0{
                    fill(f,cx-1,cy-t+3,2,2*t-6,chrome::BAR);
                    fill(f,cx-t+3,cy-1,2*t-6,2,chrome::BAR);
                    for j in 0..4{
                        for dir in [-1,1]{
                            fill(f,cx-j,cy+dir*(t-4-j),j*2+1,1,chrome::BAR);
                            fill(f,cx+dir*(t-4-j),cy-j,1,j*2+1,chrome::BAR);
                        }
                    }
                }
            }
            ReleaseDC(self.frame,f);
        }
        let dc=GetDC(self.bar);
        if dc.is_null(){return;}
        let old=SelectObject(dc,self.font);
        SetBkMode(dc,TRANSPARENT as i32);
        let p=|x|self.px(x);
        fill(dc,0,0,self.strip.w,self.strip.h,chrome::BAR);
        fill(dc,0,0,p(5),self.strip.h,self.color());
        let (name,primary,secondary)=match self.stage{
            Stage::Ready=>(format!("{} × {}",r.w,r.h),tr("녹화 시작", "Record"),tr("취소", "Cancel")),
            Stage::Selecting|Stage::Starting=>(tr("준비 중", "Preparing").into(),tr("잠시만요", "Please wait"),""),
            Stage::Recording=>(tr_format!("녹화 중  {}", "REC  {}",clock(self.seconds)),tr("일시 정지", "Pause"),tr("저장 종료", "Stop & save")),
            Stage::Paused=>(tr_format!("일시 정지  {}", "Paused  {}",clock(self.seconds)),tr("계속 녹화", "Resume"),tr("저장 종료", "Stop & save")),
            Stage::Saving=>(tr("저장 중", "Saving").into(),tr("잠시만요", "Please wait"),"")
        };
        let sound=match (self.options.system,self.options.mic){
            (true,true)=>tr("PC + 마이크", "PC + mic"),(true,false)=>tr("PC 소리", "PC audio"),(false,true)=>tr("마이크", "Mic"),_=>tr("무음", "Muted")
        };
        self.text(dc,16,6,&name,0xffffff);
        self.text(dc,159,6,sound,chrome::MINT);
        let hint=if self.customizable(){tr("가운데로 이동  ·  테두리로 크기 조절", "Drag to move · Resize at edges")}
            else if self.ready(){tr("전체 화면  ·  시작 전 범위를 확인하세요", "Full screen · Check the area")}
            else if self.full() && self.stage==Stage::Paused{tr("지금은 녹화되지 않아요", "Nothing is being recorded")}
            else if !self.full() && !self.excluded && overlaps(self.strip,r){tr("제어창이 영상에 나올 수 있어요", "Controls may appear in video")}
            else{tr("여기를 끌어 제어창 이동", "Drag here to move controls")};
        self.text(dc,16,25,hint,chrome::LABEL);
        fill(dc,p(268),p(6),p(102),p(36),if self.ready(){chrome::PRIMARY}else{chrome::BUTTON});
        let centered=|x:i32,w:i32,s:&str|{
            let t=wide(s);
            let mut extent:SIZE=zeroed();
            let count=(t.len()-1) as i32;
            GetTextExtentPoint32W(dc,t.as_ptr(),count,&mut extent);
            SetTextColor(dc,0xffffff);
            TextOutW(dc,p(x)+(p(w)-extent.cx)/2,(p(48)-extent.cy)/2,t.as_ptr(),count);
        };
        centered(268,102,primary);
        if !secondary.is_empty(){
            fill(dc,p(377),p(6),p(92),p(36),if self.ready(){chrome::BUTTON}else{chrome::STOP});
            centered(377,92,secondary);
        }
        if self.show_hint(){
            fill(dc,p(5),p(48),self.strip.w-p(5),self.strip.h-p(48),chrome::BUTTON);
            let mut rect=RECT{left:p(8),top:p(48),right:self.strip.w-p(4),bottom:self.strip.h};
            SetTextColor(dc,chrome::MINT);
            let mut hint=if self.resume_blocked{
                wide(tr("표시를 숨길 수 없어요. 다시 시도하거나 저장 종료하세요.", "Cannot hide controls. Retry or choose Stop & save."))
            }else{wide(&stop_hint(self.key))};
            DrawTextW(dc,hint.as_mut_ptr(),-1,&mut rect,DT_CENTER|DT_VCENTER|DT_SINGLELINE|DT_NOPREFIX);
        }
        SelectObject(dc,old);
        ReleaseDC(self.bar,dc);
    }

    pub fn pump(&mut self)->Option<Command>{
        self.sync_controls();
        unsafe{
            let mut m:MSG=zeroed();
            while PeekMessageW(&mut m,null_mut(),0,0,PM_REMOVE)!=0{
                if m.message==WM_QUIT{return Some(Command::Stop);}
                if m.hwnd!=self.frame && m.hwnd!=self.bar{
                    TranslateMessage(&m);DispatchMessageW(&m);continue;
                }
                let pt=(m.pt.x,m.pt.y);
                let bar=m.hwnd==self.bar;
                match m.message{
                    WM_CLOSE=>return Some(Command::Stop),
                    WM_KEYDOWN if self.ready() && m.wParam==VK_ESCAPE as _=>return Some(Command::Stop),
                    WM_PAINT=>{ValidateRect(m.hwnd,null());self.paint();}
                    WM_LBUTTONDOWN=>{
                        let x=pt.0-self.strip.x;
                        let buttons=bar && pt.1-self.strip.y<self.px(48);
                        if buttons && x>=self.px(377){return Some(Command::Stop);}
                        if buttons && x>=self.px(268){
                            return Some(if self.ready(){Command::Toggle}else{Command::Pause});
                        }
                        if !bar && self.customizable(){
                            self.drag=Some(Drag{pos:pt,rect:self.area,edges:if bar{0}else{self.edge(pt)}});
                            SetCapture(m.hwnd);
                        }else if bar{
                            self.bar_drag=Some(Drag{pos:pt,rect:self.strip,edges:0});
                            SetCapture(m.hwnd);
                        }
                    }

                    WM_MOUSEMOVE=>{
                        let cursor=if bar{if pt.1-self.strip.y<self.px(48) && pt.0-self.strip.x>=self.px(268){IDC_HAND}else{IDC_SIZEALL}}
                            else if !self.customizable(){IDC_ARROW}
                            else{match self.edge(pt){0=>IDC_SIZEALL,1|4=>IDC_SIZEWE,2|8=>IDC_SIZENS,3|12=>IDC_SIZENWSE,_=>IDC_SIZENESW}};
                        SetCursor(LoadCursorW(null_mut(),cursor));
                        if let Some(d)=self.drag{
                            self.area=d.moved(self.desk,pt);self.layout();
                        }else if let Some(d)=self.bar_drag{
                            self.manual=true;
                            self.strip=d.moved(self.desk,pt);
                            self.place_strip();
                            self.paint();
                        }
                    }
                    WM_LBUTTONUP|WM_CANCELMODE|WM_CAPTURECHANGED=>{
                        self.drag=None;self.bar_drag=None;
                        if m.message!=WM_CAPTURECHANGED{ReleaseCapture();}
                    }
                    _=>{TranslateMessage(&m);DispatchMessageW(&m);}
                }
            }
            if IsWindow(self.bar)==0{Some(Command::Stop)}else{None}
        }
    }
}

#[cfg(test)]
#[path="record_overlay_test.rs"]
mod overlay_test;

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn only_recording_pulses_pause_is_steady(){
        for t in [0,999,1000,1599,1600,60_000]{
            assert!(blink_on(Stage::Paused,t));
            for stage in [Stage::Ready,Stage::Selecting,Stage::Starting,Stage::Saving]{
                assert!(!blink_on(stage,t));
            }
        }
        assert!([0,999,1600,2500].iter().all(|&t|blink_on(Stage::Recording,t)));
        assert!([1000,1599,2600,3199].iter().all(|&t|!blink_on(Stage::Recording,t)));
    }
    #[test]
    fn each_monitor_has_four_inside_edges(){
        let desk=Bounds{x:-1280,y:-180,w:3200,h:1360};
        for (rect,x,y,w,h) in [
            (RECT{left:-1280,right:0,top:50,bottom:1074},0,230,1280,1024),
            (RECT{left:0,right:1920,top:-180,bottom:900},1280,0,1920,1080)
        ]{
            let edges=monitor_edges(desk,rect,3);
            let covered=|a,b|edges.iter().any(|r|r.left<=a && a<r.right && r.top<=b && b<r.bottom);
            for (a,b) in [(x,y),(x+w-1,y+h-1),(x+2,y+40),(x+w-3,y+40),(x+40,y+2),(x+40,y+h-3)]{
                assert!(covered(a,b));
            }
            for (a,b) in [(x-1,y),(x+w,y),(x,y-1),(x,y+h),(x+3,y+3),(x+w-4,y+h-4)]{
                assert!(!covered(a,b));
            }
        }
    }
    #[test]
    fn stop_text_follows_registered_key_and_language(){
        use crate::{i18n::{self,Language},resident::{Prefs,COUNT,SHORTCUTS}};
        let slot=SHORTCUTS.len();
        let mut prefs=Prefs::default();
        let mut registered=[true;COUNT];
        let label=|p:Prefs,reg|stop_hint(p.recording_key(reg));
        assert!(label(prefs,registered).contains("Ctrl + Shift + R"));
        prefs.keys[slot]=Chord::input(eframe::egui::Key::F11,eframe::egui::Modifiers::CTRL);
        for lang in [Language::Korean,Language::English]{
            i18n::TEST_LANGUAGE.set(Some(lang));
            registered[slot]=true;
            let s=label(prefs,registered);
            assert!(s.contains("Ctrl + F11") && s.contains(tr("종료 및 저장","Stop and save")));
            assert!(!s.contains("Shift") && !s.contains(tr("시작","start")));
            registered[slot]=false;
            let off=label(prefs,registered);
            assert!(off.contains(tr("저장 종료","Stop & save")) && !off.contains("Ctrl"));
            let mut disabled=prefs;
            disabled.keys[slot]=None;
            assert_eq!(label(disabled,[true;COUNT]),off);
        }
        i18n::TEST_LANGUAGE.set(None);
    }
    #[test]
    fn outside_strip_is_visible(){
        let area=Bounds{x:1450,y:280,w:320,h:180};
        let strip=Bounds{x:1372,y:223,w:476,h:48};
        assert!(!overlaps(strip,area));
        assert!(!overlaps(Bounds{y:232,..strip},area));
        assert!(overlaps(Bounds{y:233,..strip},area));
    }
    #[test]
    fn drag_edges_and_negative_monitor(){
        let desk=Bounds{x:-1600,y:-200,w:3520,h:1280};
        let r=Bounds{x:100,y:100,w:700,h:400};
        let moved=|edges,pt|Drag{edges,pos:(0,0),rect:r}.moved(desk,pt);
        assert_eq!(moved(0,(-1800,-450)),Bounds{x:-1600,y:-200,..r});
        assert_eq!(moved(TOP|LEFT,(900,700)),Bounds{x:736,y:436,w:64,h:64});
        assert_eq!(moved(BOTTOM|RIGHT,(5000,1000)),Bounds{w:1820,h:980,..r});
    }
}
