//! Opt-in Windows compositor test. Only the test card is sampled; never
//! encode anything unless every pixel matches our known synthetic image.
use super::*;
use crate::{movie::{self,Movie,Platform,SECOND},native::{self,Screen},resident::{Prefs,COUNT}};
use std::{sync::{Arc,atomic::AtomicU8},time::Duration};

struct Card(HWND);
impl Drop for Card{
    fn drop(&mut self){unsafe{DestroyWindow(self.0);}}
}
#[test]
#[ignore="interactive Windows: draws a temporary test card and the real recorder controls"]
fn overlay_excluded_from_mp4(){
    native::dpi();
    let _platform=Platform::start().unwrap();
    let _font=native::OverlayFont::load();
    let desk=native::desktop();
    let key=Prefs::default().recording_key([true;COUNT]);
    let opts=Options{mode:Mode::Full,cursor:false,..Options::default()};
    let mut panel=Panel::new(null_mut(),desk,desk,opts,Arc::new(AtomicU8::new(0)),key).unwrap();
    let (w,h)=if panel.scale>1.28{(1280,720)}else{(640,360)};
    // Keep the test card clear of unrelated system/remote-session indicators at
    // the very edge. Check the real monitor geometry first, then align the
    // protected top border to the card for the two pixel comparisons.
    let area=Bounds{x:unsafe{(GetSystemMetrics(SM_CXSCREEN)-w)/2},y:40,w,h};
    let _card=unsafe{
        assert!(GetSystemMetrics(SM_CXSCREEN)>=w && GetSystemMetrics(SM_CYSCREEN)>=h+area.y);
        let hwnd=CreateWindowExW(WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,
            wide("ClickForKeeps.Recorder.Panel").as_ptr(),null(),WS_POPUP,area.x,area.y,w,h,
            null_mut(),null_mut(),GetModuleHandleW(null()),null());
        assert!(!hwnd.is_null());
        Card(hwnd)
    };
    panel.manual=true;
    panel.strip.x=area.x+16;
    panel.strip.y=area.y+12;
    let mut raw=Screen::new(w,h).unwrap();
    let mut scaled=Screen::new(320,180).unwrap();
    // HALFTONE can blend the green/white transition. Compare to the same
    // scaling path with no overlays instead of assuming nearest-neighbour.
    unsafe{
        ShowWindow(panel.bar,SW_HIDE);
        assert_ne!(SetWindowPos(_card.0,HWND_TOPMOST,area.x,area.y,w,h,SWP_SHOWWINDOW|SWP_NOACTIVATE),0);
        // A just-shown popup can still be animating when DwmFlush returns.
        std::thread::sleep(Duration::from_millis(140));
        UpdateWindow(_card.0);
        let dc=GetDC(_card.0);
        fill(dc,0,0,w,h/2,0x008300);
        fill(dc,0,h/2,w,h/2,0xffffff);
        assert_eq!(GetPixel(dc,0,0),0x008300,"Could not paint test card");
        ReleaseDC(_card.0,dc);
        GdiFlush();
        let mut rect:RECT=zeroed();
        GetWindowRect(_card.0,&mut rect);
        assert_eq!((rect.left,rect.top,rect.right,rect.bottom),(area.x,area.y,area.x+w,area.y+h));
        assert_eq!(WindowFromPoint(POINT{x:area.x+2,y:area.y+2}),_card.0,"Test card is obscured");
    }
    native::wait_for_desktop();
    native::wait_for_desktop();
    // The desktop compositor is asynchronous, in particular on a remote display.
    // Wait for the visible card, not a fixed number of vsyncs.
    let wait=std::time::Instant::now();
    loop{
        std::thread::sleep(Duration::from_millis(45));
        native::wait_for_desktop();
        let mut unexpected=raw.read(area,false).unwrap().chunks_exact(4).enumerate().filter(|(i,p)|{
            p[..3]!=if *i<(w*h/2) as usize{[0,131,0]}else{[255,255,255]}
        }).map(|(i,_)|i as i32/w);
        let Some(row)=unexpected.next() else{break;};
        if wait.elapsed()>Duration::from_millis(1600){
            let mut last=row;
            let mut count=1;
            for y in unexpected{last=y;count+=1;}
            panic!("test card obscured: {count} pixels in rows {row}..{last} of {h}");
        }
    }
    let reference=scaled.read(area,false).unwrap().to_vec();
    assert!(reference.chunks_exact(4).take(320*89).all(|p|p[..3]==[0,131,0]));
    assert!(reference.chunks_exact(4).skip(320*91).all(|p|p[..3]==[255;3]));
    // The same full-screen controls must be visible to screen sharing in
    // Ready and Paused, and gone even from the first resumed frame.
    unsafe{
        panel.layout();
        assert_ne!(IsWindowVisible(panel.bar),0);
        let mut affinity=0;
        assert_ne!(GetWindowDisplayAffinity(panel.bar,&mut affinity),0);
        assert_eq!(affinity,WDA_NONE);
        assert_eq!(panel.strip.h,panel.px(78));
    }
    panel.start().unwrap();
    let mut frames=vec![];
    for (n,(stage,ms)) in [(Stage::Recording,0),(Stage::Recording,1100),(Stage::Paused,0),(Stage::Recording,0)].into_iter().enumerate(){
        if panel.stage==Stage::Paused{
            assert!(panel.prepare_resume());
            let delta=scaled.read(area,false).unwrap().chunks_exact(4).zip(reference.chunks_exact(4))
                .filter(|(p,q)|p[..3]!=q[..3]).count();
            assert_eq!(delta,0,"paused controls remained in the first frame on resume");
        }
        panel.status(stage,n as u64);
        panel.blink_start=std::time::Instant::now()-Duration::from_millis(ms);
        panel.status(stage,n as u64);
        panel.pump();
        if n==1{
            let changed=crate::resident::Chord::input(eframe::egui::Key::F8,Default::default());
            let (tx,rx)=std::sync::mpsc::channel();
            tx.send(Command::Shortcut(changed)).unwrap();
            assert!(super::super::command(&mut panel,&rx).is_none());
            assert_eq!(panel.key,changed);
        }
        if n==2{panel.set_shortcut(None);}
        if n==3{panel.set_shortcut(key);}
        unsafe{
            assert_ne!(IsWindowVisible(panel.bar),0);
            assert_ne!(IsWindowVisible(panel.frame),0);
            let mut alpha=0;
            assert_ne!(GetLayeredWindowAttributes(panel.frame,null_mut(),&mut alpha,null_mut()),0);
            assert_eq!(alpha,if ms==1100{0}else{255});
            let region=CreateRectRgn(0,0,0,0);
            assert_ne!(GetWindowRgn(panel.frame,region),0);
            assert_ne!(PtInRegion(region,20-desk.x,1-desk.y),0);
            assert_eq!(PtInRegion(region,20-desk.x,20-desk.y),0);
            DeleteObject(region);
            assert_ne!(SetWindowPos(panel.frame,null_mut(),desk.x,desk.y+area.y,0,0,
                SWP_NOZORDER|SWP_NOSIZE|SWP_NOACTIVATE),0);
            panel.paint();
            // Verify the windows actually paint, not just that the card stayed clean.
            if alpha!=0{
                let dc=GetDC(panel.frame);
                let ink=GetPixel(dc,area.x+20-desk.x,1-desk.y);
                ReleaseDC(panel.frame,dc);
                assert_eq!(ink,if stage==Stage::Paused{chrome::PAUSED}else{chrome::RECORDING});
            }
            let dc=GetDC(panel.bar);
            let mid=panel.px(63);
            let letters=(panel.px(16)..panel.strip.w-panel.px(16)).any(|x|GetPixel(dc,x,mid)!=chrome::BUTTON);
            ReleaseDC(panel.bar,dc);
            assert!(letters,"missing guide text");
            let mut affinity=0;
            for window in [panel.bar,panel.frame]{
                assert_ne!(GetWindowDisplayAffinity(window,&mut affinity),0);
                assert_eq!(affinity,if stage==Stage::Paused{WDA_NONE}else{WDA_EXCLUDEFROMCAPTURE});
            }
            GdiFlush();
        }
        native::wait_for_desktop();
        native::wait_for_desktop();
        std::thread::sleep(Duration::from_millis(50));
        let pixels=raw.read(area,false).unwrap();
        if stage==Stage::Paused{
            let at=|x:i32,y:i32|&pixels[((y*w+x)*4) as usize..][..3];
            assert_eq!(at(20,1),[0x53,0xbb,0xee],"missing pause border in screen sharing");
            assert_eq!(at(16+panel.px(20),12+panel.px(52)),[0x47,0x3b,0x33],"missing paused controls");
            continue; // Never send the paused view to the movie writer.
        }
        let mismatches=pixels.chunks_exact(4).enumerate().filter(|(i,p)|{
            p[..3]!=if *i<(w*h/2) as usize{[0,131,0]}else{[255,255,255]}
        }).count();
        assert_eq!(mismatches,0,"frame {n} contains pixels outside the test palette");
        if stage==Stage::Recording{
            let resized=scaled.read(area,false).unwrap();
            let delta=resized.chunks_exact(4).zip(reference.chunks_exact(4)).filter(|(p,q)|p[..3]!=q[..3]).count();
            assert_eq!(delta,0,"frame {n}: unexpected pixels after scaling");
            frames.push(resized.to_vec());
        }
    }
    panel.status(Stage::Saving,3);
    assert_eq!(unsafe{IsWindowVisible(panel.frame)},0);
    drop(panel);
    drop(_card);
    let path=std::env::temp_dir().join(format!("cfk_overlay_{}_{}.mp4",std::process::id(),native::stamp().1));
    let mut movie=Movie::create(&path,320,180,15,false).unwrap();
    for (i,pixels) in frames.iter().enumerate(){
        movie.video(pixels,i as i64*SECOND/15,SECOND/15).unwrap();
    }
    movie.finish().unwrap();
    let (count,_,bright)=unsafe{movie::tests::decode(&path,false).unwrap()};
    std::fs::remove_file(path).unwrap();
    assert_eq!(count,3);
    assert!(bright>220);
    eprintln!("Clean {w} x {h} card, native and scaled, border on/off, pause/resume, {count} decoded frames");
}
