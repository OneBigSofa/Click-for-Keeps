//! A generated test page, no real documents, mouse input, saved files or clipboard.
use super::*;

#[test]
fn toolbar_stays_outside_when_possible_and_steps_are_bounded(){
    let desktop=Bounds{x:-1500,y:-50,w:1500,h:900};
    for area in [
        Bounds{x:-1300,y:80,w:800,h:500},
        Bounds{x:-1300,y:0,w:800,h:500},
        Bounds{x:-900,y:-50,w:565,h:900},
        Bounds{x:-1500,y:-50,w:630,h:900},
    ]{
        let bar=place(area,desktop,456,78);
        assert_eq!(bar.clip(desktop),bar);
        assert!(!bar.clip(area).nonempty());
    }
    assert_eq!(next_notches(600,80,1),3);
    assert_eq!(next_notches(600,240,3),3);
    assert_eq!(next_notches(200,150,1),1);
}

const WIDTH:i32=480;
const HEIGHT:i32=240;
const LAST:i32=337;
#[test]
fn first_selection_and_cursor_survive_a_too_small_scroll_area(){
    let area=Bounds{x:0,y:0,w:70,h:16};
    let first=RgbaImage::new(70,16);
    let mut stamped=first.clone();
    stamped.put_pixel(5,3,image::Rgba([1,2,3,255]));
    let shot=unsafe{run(area,first,Some(stamped.clone()),&[])}.unwrap().unwrap();
    assert!(shot.notice.is_some());
    assert_eq!(shot.image,stamped);
}

#[test]
fn finish_includes_unmatched_page_without_a_second_click(){
    let first=RgbaImage::from_pixel(92,85,image::Rgba([10,10,10,255]));
    let last=RgbaImage::from_pixel(92,85,image::Rgba([240,240,240,255]));
    let mut pages=Sequence::new(first.clone(),None).unwrap();
    pages.track(last.clone(),false).unwrap();
    let shot=complete(pages,None).unwrap().unwrap();
    assert!(shot.notice.is_some());
    assert_eq!(shot.image.dimensions(),(92,170));
    assert!(shot.image.as_raw().starts_with(first.as_raw()));
    assert!(shot.image.as_raw().ends_with(last.as_raw()));
}
fn pixel(y:i32)->u32{
    let row=y as u32;
    0x00350000 | ((row*37 & 255)<<8) | (row*53 & 255)
}

unsafe extern "system" fn page(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    match msg {
        WM_MOUSEWHEEL=>{
            let count=-((w>>16) as i16 as i32)/120;
            let top=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as i32;
            SetWindowLongPtrW(hwnd,GWLP_USERDATA,(top+count*59).min(LAST) as isize);
            InvalidateRect(hwnd,null(),0);
            UpdateWindow(hwnd);
            0
        }
        WM_PAINT=>{
            let mut ps:PAINTSTRUCT=zeroed();
            let dc=BeginPaint(hwnd,&mut ps);
            let top=GetWindowLongPtrW(hwnd,GWLP_USERDATA) as i32;
            for y in 0..HEIGHT{fill(dc,0,y,WIDTH,1,pixel(y+top));}
            EndPaint(hwnd,&ps);
            0
        }
        _=>DefWindowProcW(hwnd,msg,w,l)
    }
}

struct Card(HWND);
impl Drop for Card{fn drop(&mut self){unsafe{DestroyWindow(self.0);}}}

#[test]
#[ignore="interactive Windows: a native multiline EDIT control with synthetic text"]
fn scroll_real_window_text_control(){
    dpi();
    unsafe{
        let lines=(1..=40).map(|i|format!("{i:02}   Click for Keeps     {}    {:x}",i*37,i*11))
            .collect::<Vec<_>>().join("\r\n");
        let root=CreateWindowExW(WS_EX_TOPMOST|WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,
            wide("STATIC").as_ptr(),null(),WS_POPUP,
            64,160,540,288,null_mut(),null_mut(),GetModuleHandleW(null()),null());
        assert!(!root.is_null());
        let _card=Card(root);
        let edit=CreateWindowExW(0,wide("EDIT").as_ptr(),null(),
            WS_CHILD|WS_VISIBLE|WS_VSCROLL|(ES_READONLY|ES_MULTILINE|ES_AUTOVSCROLL) as u32,
            0,0,540,288,root,null_mut(),GetModuleHandleW(null()),null());
        assert!(!edit.is_null());
        assert_ne!(SetWindowTextW(edit,wide(&lines).as_ptr()),0);
        assert_eq!(SendMessageW(edit,0xba,0,0),40); // EM_GETLINECOUNT
        disable_transitions(root);
        ShowWindow(root,SW_SHOWNOACTIVATE);
        UpdateWindow(root);
        thread::sleep(Duration::from_millis(260));
        wait_for_desktop();
        let area=Bounds{x:68,y:164,w:455,h:245};
        let mut windows=Vec::<(HWND,Bounds)>::new();
        EnumWindows(Some(gather),&mut windows as *mut _ as isize);
        let t=Target::bind(area,&windows).unwrap();
        assert_eq!(t.root,root);
        assert!(t.current());
        let mut scroll:SCROLLINFO=zeroed();
        scroll.cbSize=size_of::<SCROLLINFO>() as _;
        scroll.fMask=SIF_POS|SIF_RANGE|SIF_PAGE;
        assert_eq!(t.receiver,edit);
        assert_ne!(GetScrollInfo(edit,SB_VERT,&mut scroll),0);
        assert!(scroll.nPage>0 && scroll.nMax>scroll.nPage as i32,
            "expected a scrollable document: page={} max={}",scroll.nPage,scroll.nMax);
        let first=Surface::grab(area).unwrap().image(area.local(area));
        let result=follow(area,first,None,&windows,true).unwrap().unwrap().image;
        assert_ne!(GetScrollInfo(edit,SB_VERT,&mut scroll),0);
        assert!(scroll.nPos>0 && scroll.nPos+scroll.nPage as i32>scroll.nMax);
        assert!(result.height()>area.h as u32);
        assert!(t.current());
        let last=Surface::grab(area).unwrap().image(area.local(area));
        assert!(result.as_raw().ends_with(last.as_raw()));
    }
}

#[test]
#[ignore="interactive Windows: only the generated color chart is sampled"]
fn scroll_real_window_and_hide_transitions(){
    dpi();
    unsafe {
        let class=wide("ClickForKeeps.Test.GeneratedPage");
        let module=GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW{lpfnWndProc:Some(page),hInstance:module,
            hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..zeroed()});
        let area=Bounds{x:60,y:150,w:WIDTH,h:HEIGHT};
        let create=|start:isize|{
            let hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,
                class.as_ptr(),class.as_ptr(),WS_POPUP,area.x,area.y,WIDTH,HEIGHT,
                null_mut(),null_mut(),module,null());
            assert!(!hwnd.is_null());
            SetWindowLongPtrW(hwnd,GWLP_USERDATA,start);
            ShowWindow(hwnd,SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
            Card(hwnd)
        };
        let original=create(0);
        let cover=create(91);
        thread::sleep(Duration::from_millis(360));
        wait_for_desktop();
        let point=POINT{x:area.x+40,y:area.y+40};
        assert_eq!(WindowFromPoint(point),cover.0);
        hide_for_capture(cover.0);
        thread::sleep(Duration::from_millis(115));
        wait_for_desktop();
        let mut windows=Vec::<(HWND,Bounds)>::new();
        EnumWindows(Some(gather),&mut windows as *mut _ as isize);
        let t=Target::bind(area,&windows).unwrap();
        assert_eq!(t.root,original.0);
        assert!(t.current());
        let first=Surface::grab(area).unwrap().image(area.local(area));
        let check=|img:&RgbaImage|{
            let errors=img.enumerate_pixels().filter(|(_,y,p)|{
                let v=pixel(*y as i32);
                p.0!=[v as u8,(v>>8) as u8,(v>>16) as u8,255]
            }).count();
            assert_eq!(errors,0,"unexpected pixels");
        };
        check(&first);
        // We have the user's first crop even if the frozen window list no
        // longer agrees. Opening another window cannot replace that crop.
        let single=run(area,first.clone(),None,&[]).unwrap().unwrap();
        assert!(single.notice.is_some());
        assert_eq!(single.image,first);
        let mut hidden=false;
        let start=Instant::now();
        let paused=capture_loop(area,first.clone(),None,&windows,false,|bar|{
            assert!(start.elapsed()<Duration::from_secs(4),"did not pause: {}",bar.status);
            let _=bar.events();
            if !hidden {
                ShowWindow(cover.0,SW_SHOWNOACTIVATE);
                UpdateWindow(cover.0);
                wait_for_desktop();
                hidden=true;
            }
            if bar.status.contains(tr("다른 창","Another window")){Action::Finish}else{Action::Continue}
        }).unwrap().unwrap();
        assert_eq!(paused.image,first);
        hide_for_capture(cover.0);
        assert!(t.current());
        assert!(capture_loop(area,first.clone(),None,&windows,false,|_|Action::Cancel).unwrap().is_none());
        let hidden=capture_loop(area,first.clone(),None,&windows,false,|_|{
            hide_for_capture(original.0);
            Action::Continue
        }).unwrap().unwrap();
        assert_eq!(hidden.image,first);
        assert!(hidden.notice.is_some());
        ShowWindow(original.0,SW_SHOWNOACTIVATE);
        UpdateWindow(original.0);
        thread::sleep(Duration::from_millis(300));
        wait_for_desktop();
        assert!(t.current());
        let result=follow(area,first,None,&windows,true).unwrap().unwrap().image;
        assert_eq!(result.dimensions(),(WIDTH as u32,(HEIGHT+LAST) as u32));
        check(&result);
    }
}

// A self-rendered document: each step changes the content without asking
// the capture code to issue a wheel message. One jump is deliberately too
// far, followed by a scroll back. The outer rows are stationary.
#[test]
#[ignore="interactive Windows: a generated page with fixed header and footer"]
fn scroll_real_window_follows_manual_motion(){
    dpi();
    unsafe {
        let area=Bounds{x:108,y:200,w:WIDTH,h:HEIGHT};
        let class=wide("ClickForKeeps.Test.ManualPage");
        let module=GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW{lpfnWndProc:Some(DefWindowProcW),hInstance:module,
            hCursor:LoadCursorW(null_mut(),IDC_ARROW),lpszClassName:class.as_ptr(),..zeroed()});
        let root=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,
            class.as_ptr(),null(),WS_POPUP,area.x,area.y,area.w,area.h,
            null_mut(),null_mut(),module,null());
        assert!(!root.is_null());
        let _card=Card(root);
        disable_transitions(root);
        ShowWindow(root,SW_SHOWNOACTIVATE);
        UpdateWindow(root);
        let paint=|top:i32|{
            let dc=GetDC(root);
            for y in 0..HEIGHT{
                let color=if y<28 {0x321456} else if y>=HEIGHT-20 {0x187239} else {pixel(y+top)};
                fill(dc,0,y,WIDTH,1,color);
            }
            ReleaseDC(root,dc);
            wait_for_desktop();
        };
        paint(0);
        thread::sleep(Duration::from_millis(150));
        let mut windows=vec![];
        EnumWindows(Some(gather),&mut windows as *mut _ as isize);
        let t=Target::bind(area,&windows).unwrap();
        assert_eq!(t.root,root);
        let first=Surface::grab(area).unwrap().image(area.local(area));
        // Finishing on an unmatchable screen includes it on the same click.
        let mut clicked=0;
        let unaligned=capture_loop(area,first.clone(),None,&windows,false,|_|{
            clicked+=1;
            assert_eq!(clicked,1);
            let dc=GetDC(root);
            fill(dc,0,0,WIDTH,HEIGHT,0x7355ee);
            ReleaseDC(root,dc);
            wait_for_desktop();
            Action::Finish
        }).unwrap().unwrap();
        assert_eq!(unaligned.image.height(),(2*HEIGHT) as u32);
        assert!(unaligned.image.as_raw().starts_with(first.as_raw()));
        assert_eq!(unaligned.image.get_pixel(25,300).0,[238,85,115,255]);
        assert!(unaligned.notice.is_some());
        paint(0);
        let start=Instant::now();
        let mut stage=0;
        let mut since=start;
        let img=capture_loop(area,first,None,&windows,false,|bar|{
            assert!(start.elapsed()<Duration::from_secs(6),"stuck at {stage}: {}",bar.status);
            assert!(!bar.auto);
            let _=bar.events();
            if since.elapsed()<Duration::from_millis(190){return Action::Continue;}
            match stage{
                0=>paint(40),
                1 if bar.preview_height==280=>paint(113),
                2 if bar.preview_height==353=>paint(339),
                3 if since.elapsed()>Duration::from_millis(460)=>{
                    assert_eq!(bar.preview_height,353);
                    paint(168);
                }
                4 if bar.preview_height==408=>{paint(207);return Action::Finish;}
                _=>return Action::Continue,
            }
            stage+=1;
            since=Instant::now();
            Action::Continue
        }).unwrap().unwrap().image;
        assert_eq!(img.height(),447);
        for (x,y,p) in img.enumerate_pixels(){
            let v=if y<28 {0x321456} else if y>=427{0x187239} else {pixel(y as i32)};
            assert_eq!(p.0,[v as u8,(v>>8) as u8,(v>>16) as u8,255],"at {x},{y}");
        }

        // Start partway through the page, grow both ends, and finish in the middle.
        paint(130);
        let middle=Surface::grab(area).unwrap().image(area.local(area));
        let started=Instant::now();
        let mut when=started;
        let mut step=0;
        let turns=[(70,300),(30,340),(97,340),(155,365),(200,410),(138,410),(82,410),(20,420),(76,420)];
        let shot=capture_loop(area,middle,None,&windows,false,|bar|{
            assert!(started.elapsed()<Duration::from_secs(7),"stuck at {step}: {}",bar.status);
            let _=bar.events();
            if when.elapsed()<Duration::from_millis(225){return Action::Continue;}
            if step>0 && bar.preview_height!=turns[step-1].1{return Action::Continue;}
            if step==turns.len(){return Action::Finish;}
            paint(turns[step].0);
            step+=1;
            when=Instant::now();
            Action::Continue
        }).unwrap().unwrap();
        assert!(shot.notice.is_none(),"{:?}",shot.notice);
        assert_eq!(shot.image.height(),420);
        for (x,y,p) in shot.image.enumerate_pixels(){
            let v=if y<28 {0x321456} else if y>=400{0x187239} else {pixel(y as i32+20)};
            assert_eq!(p.0,[v as u8,(v>>8) as u8,(v>>16) as u8,255],"at {x},{y}");
        }
    }
}
