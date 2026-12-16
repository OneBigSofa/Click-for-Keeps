//! Follow the user's own wheel by default; optional auto advance is scoped
//! to the exact window the user selected.
//! No global input, focus changes, pointer moves or background retry jobs.
use super::*;
use crate::stitch::Sequence;

const MAX_STEPS:usize=250;
const MAX_TIME:Duration=Duration::from_secs(90);

struct Target {
    root: HWND,
    receiver: HWND,
    area: Bounds,
    original: Bounds,
    midpoint: POINT,
}

impl Target {
    unsafe fn bind(area:Bounds, windows:&[(HWND,Bounds)])->Result<Self,String>{
        let midpoint=POINT{x:area.x+area.w/2,y:area.y+area.h/2};
        let receiver=WindowFromPoint(midpoint);
        let root=GetAncestor(receiver,GA_ROOT);
        let missing=tr("선택한 창을 찾지 못해 첫 화면만 캡처했어요.", "Couldn’t find the selected window. Only the first screen was captured.");
        let original=window_bounds(root).ok_or(missing)?;
        // The user drew on a frozen frame. Never redirect to a replacement
        // window that appeared at these coordinates while selecting.
        let expected=windows.iter().find(|(_,b)|b.contains((midpoint.x,midpoint.y)));
        if root.is_null() || expected.map(|p|p.0)!=Some(root) {
            return Err(missing.into());
        }
        if original.clip(area)!=area{
            return Err(tr("선택한 범위가 창 밖까지 걸쳐 있어 첫 화면만 캡처했어요.", "The selection extends outside one window. Only the first screen was captured.").into());
        }
        Ok(Self{root,receiver,area,original,midpoint})
    }

    unsafe fn in_place(&self)->bool {
        IsWindowVisible(self.root)!=0 && IsIconic(self.root)==0 && window_bounds(self.root)==Some(self.original)
    }
    unsafe fn current(&self)->bool{
        // Scrolling may replace a child control (e.g. a sticky header).
        // Manual capture only depends on the original top-level window.
        if !self.in_place(){return false;}
        let a=self.area;
        for y in [a.y+1,a.y+a.h/2,a.y+a.h-2] {
            for x in [a.x+1,a.x+a.w/2,a.x+a.w-2]{
                if GetAncestor(WindowFromPoint(POINT{x,y}),GA_ROOT)!=self.root{return false;}
            }
        }
        true
    }

    unsafe fn can_send(&self)->bool {
        self.current() && WindowFromPoint(self.midpoint)==self.receiver && GetAncestor(self.receiver,GA_ROOT)==self.root
    }
    unsafe fn down(&self,notches:i32)->bool{
        if !self.can_send(){return false;}
        // Standard Windows document controls may ignore wheel messages
        // when unfocused. Use their own vertical scroll bar without focus.
        let mut scroll:SCROLLINFO=zeroed();
        scroll.cbSize=size_of::<SCROLLINFO>() as _;
        scroll.fMask=SIF_RANGE|SIF_PAGE|SIF_POS;
        if GetWindowLongW(self.receiver,GWL_STYLE) as u32 & WS_VSCROLL!=0
            && GetScrollInfo(self.receiver,SB_VERT,&mut scroll)!=0 && scroll.nPage>0
            && scroll.nMax>scroll.nMin {
            let lines=(scroll.nPage/4).clamp(1,5);
            for _ in 0..lines{
                if !self.can_send() || SendMessageTimeoutW(self.receiver,WM_VSCROLL,SB_LINEDOWN as usize,0,
                        SMTO_ABORTIFHUNG|SMTO_BLOCK|SMTO_ERRORONEXIT,150,null_mut())==0{return false;}
            }
            return true;
        }
        // A bounded, signed WM_MOUSEWHEEL addressed only to the chosen child.
        let p=self.midpoint;
        let coords=(p.x as u16 as usize)|((p.y as u16 as usize)<<16);
        let delta=(-120*notches) as i16 as u16 as usize;
        self.can_send() && SendMessageTimeoutW(self.receiver,WM_MOUSEWHEEL,delta<<16,coords as isize,
            SMTO_ABORTIFHUNG|SMTO_BLOCK|SMTO_ERRORONEXIT,180,null_mut())!=0
    }
}

struct Toolbar {
    window: Overlay,
    rect: Bounds,
    scale: f32,
    overlaps: bool,
    pressed: Option<usize>,
    status: String,
    auto:bool,
    preview:Vec<u32>,
    preview_size:(i32,i32),
    preview_height:usize,
}

#[derive(PartialEq,Eq,Copy,Clone,Debug)]
enum Action { Finish, Cancel, Toggle, Continue }

fn place(area:Bounds,screen:Bounds,w:i32,h:i32)->Bounds {
    let x=(area.x+(area.w-w)/2).clamp(screen.x,screen.x+screen.w-w);
    let y=(area.y+(area.h-h)/2).clamp(screen.y,screen.y+screen.h-h);
    let candidates=[
        (x,area.y-h-6),(x,area.y+area.h+6),
        (area.x+area.w+6,y),(area.x-w-6,y),
        (x,screen.y+screen.h-h),
    ];
    candidates.into_iter().map(|(x,y)|Bounds{x,y,w,h})
        .find(|r|r.clip(screen)==*r).unwrap()
}

impl Toolbar {
    unsafe fn open(target:&Target)->Result<Self,String>{
        let mut info:MONITORINFO=zeroed();
        info.cbSize=size_of::<MONITORINFO>() as _;
        if GetMonitorInfoW(MonitorFromPoint(target.midpoint,MONITOR_DEFAULTTONEAREST),&mut info)==0 {
            return Err(tr("화면 정보를 읽을 수 없어요.", "Could not read display information.").into());
        }
        let work=info.rcWork;
        let screen=Bounds{x:work.left,y:work.top,w:work.right-work.left,h:work.bottom-work.top};
        if screen.w<=0 || screen.h<=0 {return Err("No display".into());}
        let scale=(GetDpiForWindow(target.root).max(96) as f32/96.)
            .min(screen.w as f32/508.).min(screen.h as f32/112.);
        let px=|v:i32|(v as f32*scale).round() as i32;
        let rect=place(target.area,screen,px(508),px(112));
        let class=wide("ClickForKeeps.Local.ScrollBar");
        let module=GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW{lpfnWndProc:Some(DefWindowProcW),hInstance:module,
            hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..zeroed()});
        let hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,class.as_ptr(),
            wide(&tr_format!("{} · 스크롤 캡처", "{} · Scroll capture",crate::brand::NAME)).as_ptr(),
            WS_POPUP,rect.x,rect.y,rect.w,rect.h,null_mut(),null_mut(),module,null());
        if hwnd.is_null(){return Err(tr("스크롤 도구를 열지 못했어요.", "Could not open scrolling capture.").into());}
        disable_transitions(hwnd);
        let font=CreateFontW(-px(15),0,0,0,600,0,0,0,1,0,0,5,0,wide("NanumGothic").as_ptr());
        let window=Overlay{hwnd,font};
        let overlaps=rect.clip(target.area).nonempty();
        Ok(Self{window,rect,scale,overlaps,pressed:None,status:String::new(),
            auto:false,preview:Vec::new(),preview_size:(0,0),preview_height:0})
    }

    fn px(&self,v:i32)->i32{(v as f32*self.scale).round() as i32}
    fn update_preview(&mut self,sequence:&Sequence,width:i32){
        if self.preview_height==sequence.height(){return;}
        self.preview_height=sequence.height();
        let scale=(self.px(68) as f32/width as f32).min(self.px(74) as f32/self.preview_height as f32);
        let w=((width as f32*scale) as i32).max(1);
        let h=((self.preview_height as f32*scale) as i32).max(1);
        self.preview_size=(w,h);
        self.preview=sequence.thumbnail(w as usize,h as usize);
    }
    unsafe fn paint(&self){
        let hwnd=self.window.hwnd;
        let dc=GetDC(hwnd);
        if dc.is_null(){return;}
        let (w,h)=(self.rect.w,self.rect.h);
        fill(dc,0,0,w,h,chrome::BAR);
        SetBkMode(dc,TRANSPARENT as i32);
        SetTextColor(dc,0xffffff);
        let old=SelectObject(dc,self.window.font);
        let write=|x,y,s:&str|{let line=wide(s);TextOutW(dc,x,y,line.as_ptr(),(line.len()-1) as i32);};
        let x0=self.px(88);
        fill(dc,self.px(7),self.px(7),self.px(74),h-self.px(14),chrome::BUTTON);
        let (pw,ph)=self.preview_size;
        if !self.preview.is_empty(){
            let mut info:BITMAPINFO=zeroed();
            info.bmiHeader=BITMAPINFOHEADER{biSize:size_of::<BITMAPINFOHEADER>() as _,biWidth:pw,biHeight:-ph,
                biPlanes:1,biBitCount:32,biCompression:BI_RGB,..zeroed()};
            StretchDIBits(dc,(x0-pw)/2,(h-ph)/2,pw,ph,0,0,pw,ph,self.preview.as_ptr().cast(),&info,DIB_RGB_COLORS,SRCCOPY);
        }
        let (title,detail)=self.status.split_once('\n').unwrap_or((&self.status,""));
        write(x0+self.px(5),self.px(10),title);
        SetTextColor(dc,chrome::LABEL);
        write(x0+self.px(5),self.px(33),detail);
        SetTextColor(dc,0xffffff);
        let toggle=if self.auto{tr("직접 스크롤","Manual")}else{tr("자동 스크롤","Auto scroll")};
        for (i,title) in [toggle,tr("완료","Done"),tr("취소 (Esc)","Cancel (Esc)")].into_iter().enumerate(){
            let x=x0+i as i32*(w-x0)/3;
            fill(dc,x+self.px(4),self.px(62),(w-x0)/3-self.px(9),h-self.px(71),
                if i==1{chrome::PRIMARY}else{chrome::BUTTON});
            let text=wide(title);
            let mut size:SIZE=zeroed();
            GetTextExtentPoint32W(dc,text.as_ptr(),text.len() as i32-1,&mut size);
            write(x+((w-x0)/3-size.cx)/2,self.px(82)-size.cy/2,title);
        }
        SelectObject(dc,old);
        ReleaseDC(hwnd,dc);
    }
    unsafe fn show(&mut self,status:String){
        self.status=status;
        ShowWindow(self.window.hwnd,SW_SHOWNOACTIVATE);
        self.paint();
    }
    unsafe fn events(&mut self)->Action{
        let hwnd=self.window.hwnd;
        let mut m:MSG=zeroed();
        while PeekMessageW(&mut m,null_mut(),0,0,PM_REMOVE)!=0{
            if m.hwnd!=hwnd && m.message!=WM_QUIT{
                TranslateMessage(&m);
                DispatchMessageW(&m);
                continue;
            }
            match m.message{
                WM_QUIT|WM_CLOSE=>return Action::Finish,
                WM_PAINT=>{ValidateRect(hwnd,null()); self.paint();}
                WM_LBUTTONDOWN|WM_LBUTTONUP=>{
                    let x=m.pt.x-self.rect.x-self.px(88);
                    if m.message==WM_LBUTTONUP && self.pressed.is_none(){continue;}
                    let y=m.pt.y-self.rect.y;
                    let hit=if self.rect.contains((m.pt.x,m.pt.y)) && x>=0 && y>=self.px(62) && y<self.rect.h-self.px(9){
                        (0..3).find(|i|{
                            let col=*i as i32*(self.rect.w-self.px(88))/3;
                            x>=col+self.px(4) && x<col+(self.rect.w-self.px(88))/3-self.px(5)
                        })
                    }else{None};
                    if m.message==WM_LBUTTONDOWN{
                        self.pressed=hit;
                        if hit.is_some(){SetCapture(hwnd);}
                    }else{
                        ReleaseCapture();
                        if self.pressed.take()==hit{
                            match hit{Some(0)=>return Action::Toggle,Some(1)=>return Action::Finish,Some(2)=>return Action::Cancel,_=>{}}
                        }
                    }
                }
                WM_CAPTURECHANGED=>self.pressed=None,
                _=>{TranslateMessage(&m);DispatchMessageW(&m);}
            }
        }
        if IsWindow(hwnd)==0 {Action::Finish}
        else if GetAsyncKeyState(VK_ESCAPE as i32)<0 {Action::Cancel}
        else{Action::Continue}
    }
}

fn progress(height:usize,auto:bool)->String{
    if auto {tr_format!("자동으로 아래로 스크롤하고 있어요.  ·  {height} px\n원하는 곳에서 ‘완료’를 누르세요.", "Scrolling down automatically  ·  {height} px\nClick Done when you have what you need.")}
    else {tr_format!("위아래로 스크롤하세요.  ·  {height} px\n다 찍었으면 ‘완료’를 누르세요.", "Scroll up or down  ·  {height} px\nClick Done when you have what you need.")}
}

fn next_notches(height:i32,added:usize,previous:i32)->i32{
    // Start with one notch and never aim for more than half a viewport.
    ((height as i64*previous as i64)/(2*added.max(1) as i64)).clamp(1,3) as i32
}

pub(super) unsafe fn run(area:Bounds,first:RgbaImage,stamped:Option<RgbaImage>,windows:&[(HWND,Bounds)])->CaptureResult{
    follow(area,first,stamped,windows,false)
}

unsafe fn follow(area:Bounds,first:RgbaImage,stamped:Option<RgbaImage>,windows:&[(HWND,Bounds)],automatic:bool)->CaptureResult{
    capture_loop(area,first,stamped,windows,automatic,|bar|bar.events())
}

fn scroll_photo(image:RgbaImage,notice:Option<String>)->CaptureResult {
    Ok(Some(Shot{mode:Mode::Scroll,image,notice}))
}

fn complete(mut sequence:Sequence,reason:Option<String>)->CaptureResult {
    let limit=sequence.commit_pending().err();
    let notice=limit.or(reason).or_else(||sequence.approximate.then(||
        tr("두 화면을 맞추지 못한 곳은 내용이 겹치거나 빠졌을 수 있어요.",
           "Some screens didn’t line up. Check for repeated or missing content.").into()));
    scroll_photo(sequence.finish(),notice)
}

unsafe fn capture_loop(area:Bounds,first:RgbaImage,stamped:Option<RgbaImage>,windows:&[(HWND,Bounds)],
    automatic:bool, mut read_action:impl FnMut(&mut Toolbar)->Action)->CaptureResult{
    // We already have a valid picture, even if we cannot follow its window.
    if area.h<48 || area.w<16{
        return scroll_photo(stamped.unwrap_or(first),Some(tr("선택한 범위가 작아서 첫 화면만 캡처했어요.",
            "The area was too small to scroll. Only the first screen was captured.").into()));
    }
    let mut sequence=match Sequence::new(first,stamped) {
        Ok(s)=>s,
        Err(image)=>return scroll_photo(image,Some(tr("이미지가 너무 커서 첫 화면만 캡처했어요.",
            "The image was too large to scroll. Only the first screen was captured.").into())),
    };
    wait_for_desktop();
    let target=match Target::bind(area,windows) {
        Ok(t)=>t, Err(reason)=>return complete(sequence,Some(reason))
    };
    let mut bar=match Toolbar::open(&target) {
        Ok(bar)=>bar,
        Err(_)=>return complete(sequence,Some(tr("스크롤 도구를 열지 못해 첫 화면만 캡처했어요.",
            "Scroll controls couldn’t open. Only the first screen was captured.").into()))
    };
    bar.auto=automatic;
    bar.update_preview(&sequence,area.w);
    bar.show(progress(sequence.height(),bar.auto));
    let mut auto_start=Instant::now();
    let mut due=auto_start+Duration::from_millis(100);
    let mut steps=0;
    let mut notches=1;
    let mut sent=None::<Instant>;
    let mut sample=None;
    let mut still=0;
    let mut pending_since=None;
    let mut last_change=Instant::now();
    let mut manual_hint=None;
    let mut covered=false;
    loop{
        let finish=match read_action(&mut bar){
            Action::Finish=>true,
            Action::Cancel=>return Ok(None),
            Action::Toggle if !covered=>{
                bar.auto=!bar.auto;
                auto_start=Instant::now();
                due=auto_start+Duration::from_millis(80);
                sent=None; sample=None; still=0; notches=1; manual_hint=None;
                bar.show(progress(sequence.height(),bar.auto));
                continue;
            }
            _=>false,
        };
        let mut mouse:POINT=zeroed();
        let hovering=bar.overlaps && GetCursorPos(&mut mouse)!=0 && bar.rect.contains((mouse.x,mouse.y));
        if !finish && (bar.pressed.is_some() || hovering || Instant::now()<due){
            MsgWaitForMultipleObjectsEx(0,null(),16,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
            continue;
        }
        if bar.overlaps{hide_for_capture(bar.window.hwnd);}
        if !target.in_place(){
            let why=if IsWindow(target.root)==0{
                tr("창이 닫히기 전까지 캡처한 사진이에요.", "This is the image captured before the window closed.")
            }else if IsIconic(target.root)!=0 || IsWindowVisible(target.root)==0{
                tr("창이 숨겨지기 전까지 캡처한 사진이에요.", "This is the image captured before the window was hidden.")
            }else{
                tr("창의 위치나 크기가 바뀌기 전까지 캡처한 사진이에요.", "This is the image captured before the window moved or resized.")
            };
            return complete(sequence,Some(why.into()));
        }
        if steps>=MAX_STEPS || last_change.elapsed()>=Duration::from_secs(300) {
            let why=if steps>=MAX_STEPS{
                tr("이미지 길이 제한에 도달해 캡처를 마쳤어요.", "Capture ended at the image length limit.")
            }else{tr("5분 동안 새로 캡처한 내용이 없어 캡처를 마쳤어요.", "Capture ended after five minutes without new content.")};
            return complete(sequence,Some(why.into()));
        }
        // Never add another window that briefly covers the selected content.
        let sample_due=finish || !bar.auto || sent.is_some();
        let frame=if target.current() && sample_due {
            match Surface::grab(area) {
                Ok(view)=>Some(view.image(area.local(area))),
                Err(_)=>return complete(sequence,Some(tr("화면을 더 읽을 수 없어 마지막으로 캡처한 부분까지만 보여 드려요.",
                    "The screen became unavailable. Showing what was captured.").into()))
            }
        }else{None};
        covered=!target.current() || (sample_due && frame.is_none());
        if covered {
            if finish {return complete(sequence,None);}
            bar.auto=false;
            sent=None; sample=None; still=0;
            due=Instant::now()+Duration::from_millis(180);
        }else if let Some(next)=frame{
            let unchanged=sequence.unchanged(&next);
            if unchanged{
                sequence.discard_pending();
                pending_since=None;
                sample=None;
                if bar.auto && sent.is_some_and(|when|when.elapsed()>=Duration::from_millis(430)){
                    still+=1;
                    if still>=2{
                        if sequence.height()>area.h as usize{return complete(sequence,None);}
                        bar.auto=false;
                        manual_hint=Some(tr("페이지가 움직이지 않아요.\n마우스 휠을 위나 아래로 돌려 보세요.",
                            "The page hasn’t moved.\nTry scrolling up or down with the mouse wheel."));
                    }
                    sent=None;
                    notches=1;
                }
            }else if bar.auto && !finish && sample.as_ref()!=Some(&next)
                && sent.is_some_and(|when|when.elapsed()<Duration::from_millis(450)){
                sample=Some(next);
            }else{
                let allow_jump=pending_since.is_some_and(|since:Instant|since.elapsed()>=Duration::from_millis(360));
                let previous=sequence.position();
                let added=match sequence.track(next,allow_jump){
                    Ok(n)=>n,
                    Err(reason)=>return complete(sequence,Some(reason)),
                };
                let moved=added>0 || previous!=sequence.position();
                if moved{
                    notches=next_notches(area.h,previous.abs_diff(sequence.position()).max(added),notches);
                    still=0;
                    if added>0{steps+=1;}
                    last_change=Instant::now();
                    pending_since=None;
                    sent=None; sample=None; manual_hint=None;
                }
                if sequence.has_pending(){
                    pending_since.get_or_insert_with(Instant::now);
                }else{pending_since=None;}
                if bar.auto && !moved {
                    // Do not drive a page past an uncertain match.
                    bar.auto=false; sent=None; sample=None;
                    manual_hint=Some(tr("자동 스크롤이 멈췄어요.\n마우스 휠로 스크롤하거나 ‘완료’를 누르세요.",
                        "Auto scroll stopped.\nScroll up or down or click Done."));
                }
            }
            due=Instant::now()+Duration::from_millis(if bar.overlaps{145}else if bar.auto{65}else{54});
        }else if auto_start.elapsed()>=MAX_TIME{
            bar.auto=false;
            manual_hint=Some(tr("90초가 지나 자동 스크롤이 멈췄어요.\n마우스 휠로 스크롤하거나 ‘완료’를 누르세요.",
                "Auto scroll stopped after 90 seconds.\nScroll manually or click Done."));
        }else if [VK_CONTROL,VK_SHIFT,VK_MENU].into_iter().any(|key|GetAsyncKeyState(key as i32)<0){
            due=Instant::now()+Duration::from_millis(50);
        }else if !target.down(notches){
            bar.auto=false;
            manual_hint=Some(tr("이 창에서는 자동 스크롤을 할 수 없어요.\n마우스 휠을 위나 아래로 돌려 주세요.",
                "Auto scroll isn’t available in this window.\nUse the mouse wheel to scroll up or down."));
        }else{
            sent=Some(Instant::now());
            due=Instant::now()+Duration::from_millis(125);
        }
        if finish {return complete(sequence,None);}
        bar.update_preview(&sequence,area.w);
        let message=if covered {
            tr("다른 창이 캡처 범위를 가리고 있어요.\n가린 창을 치우면 캡처가 계속됩니다.",
               "Another window is covering the capture area.\nMove it away to continue.").to_owned()
        }else if let Some(hint)=manual_hint{
            hint.to_owned()
        }else if pending_since.is_some_and(|t|t.elapsed()>=Duration::from_millis(280)){
            tr("두 화면이 맞지 않아 일부가 겹치거나 빠질 수 있어요.\n계속 스크롤하거나 ‘완료’를 누르세요.",
               "Some content may repeat or be missing.\nKeep scrolling or click Done.").to_owned()
        }else{progress(sequence.height(),bar.auto)};
        if cfg!(test) && automatic && !bar.auto {return Err(message);}
        if bar.overlaps || message!=bar.status {bar.show(message);}
    }
}

#[cfg(test)]
#[path = "scroll_test.rs"]
mod tests;
