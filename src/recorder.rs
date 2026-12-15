//! A visible, local-only screen recorder. Selection never implies consent to start.
use crate::i18n::tr;
use crate::resident::Chord;
use crate::{document::Mode,native::{self,Bounds,Screen},movie::{Audio,Movie,Platform,SECOND}};
use std::{os::windows::ffi::OsStrExt,path::{PathBuf,Path},ptr::null_mut,
    sync::mpsc::{self,Sender,Receiver,TryRecvError},time::{Duration,Instant},thread};
use windows_sys::Win32::UI::{Shell::*,WindowsAndMessaging::*};
use windows_sys::Win32::Foundation::HWND;

#[path="record_panel.rs"] mod panel;
pub use panel::Stage;
use std::sync::{Arc,atomic::{AtomicU8,AtomicU64,Ordering}};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Options{
    pub mode:Mode,pub system:bool,pub mic:bool,pub cursor:bool,pub fps:u32,
}
impl Default for Options{
    fn default()->Self{Self{mode:Mode::Area,system:false,mic:false,cursor:true,fps:30}}
}
#[derive(Clone,Copy,PartialEq,Eq)]
pub enum Command{Toggle,Pause,Stop,Shortcut(Option<Chord>)}
pub type Outcome=Result<Option<PathBuf>,String>;
pub struct Job{
    // The launcher can start a different mode from the saved preference.
    pub mode: Mode,
    pub commands: Sender<Command>,
    pub result: Receiver<Outcome>,
    phase: Arc<AtomicU8>,
    size: Arc<AtomicU64>,
}
impl Job{
    pub fn dimensions(&self)->Option<(u32,u32)>{
        let n=self.size.load(Ordering::Acquire);
        (n!=0).then_some(((n>>32) as u32,n as u32))
    }
    pub fn stage(&self)->Stage{
        let n=self.phase.load(Ordering::Acquire);
        [Stage::Selecting,Stage::Ready,Stage::Starting,Stage::Recording,Stage::Paused,Stage::Saving]
            .into_iter().find(|s|*s as u8==n).unwrap_or(Stage::Selecting)
    }
}
pub fn begin(owner:isize,notify:isize,settings:Options,dir:PathBuf,key:Option<Chord>)->Result<Job,String>{
    let (commands,rx)=mpsc::channel();
    let (tx,result)=mpsc::channel();
    let phase=Arc::new(AtomicU8::new(Stage::Selecting as u8));
    let active=phase.clone();
    let size=Arc::new(AtomicU64::new(0));
    let live_size=size.clone();
    thread::Builder::new().name(format!("{} recorder",crate::brand::NAME)).spawn(move||{
        let outcome=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||run(owner,notify,settings,dir,rx,active,live_size,key)))
            .unwrap_or_else(|_|Err(tr("녹화 중 오류가 발생했어요. 저장 폴더를 확인해 주세요.", "Recording failed. Check the output folder.").into()));
        let _=tx.send(outcome);
        unsafe{PostMessageW(notify as HWND,crate::resident::REC_DONE,0,0);}
    }).map_err(|_|tr("녹화 작업을 시작할 수 없어요.", "Could not start recording."))?;
    Ok(Job{mode:settings.mode,commands,result,phase,size})
}

fn space(dir:&Path)->Result<(),String>{
    let name:Vec<u16>=dir.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes=0;
    if unsafe{SHGetDiskFreeSpaceExW(name.as_ptr(),&mut bytes,null_mut(),null_mut())}==0{
        return Err(tr("저장 폴더의 빈 공간을 확인할 수 없어요.", "Could not check free disk space.").into());
    }
    if bytes<256*1024*1024{return Err(tr("저장 공간이 256MB보다 적게 남아 녹화를 중지했어요.", "Recording stopped. Less than 256 MB free.").into());}
    Ok(())
}
pub fn show_folder(path:&Path)->Result<(),String>{
    std::fs::create_dir_all(path).map_err(|e|e.to_string())?;
    let name:Vec<u16>=path.as_os_str().encode_wide().chain([0]).collect();
    if unsafe{ShellExecuteW(null_mut(),std::ptr::null(),name.as_ptr(),std::ptr::null(),std::ptr::null(),SW_SHOWNORMAL)} as isize<=32{
        return Err(tr("폴더를 열 수 없어요.", "Could not open folder.").into());
    }
    Ok(())
}

fn output_size(r:Bounds)->(i32,i32){
    // Never extend a selection to encode an extra row or column of someone's desktop.
    let scale=(1920./r.w.max(r.h) as f64).min(1080./r.w.min(r.h) as f64).min(1.);
    let dim=|n:i32|((scale*f64::from(n)) as i32&!1).max(2);
    (dim(r.w),dim(r.h))
}
fn ticks(time:Duration)->i64{(time.as_nanos()/100) as i64}
pub fn clock(seconds:u64)->String{format!("{:02}:{:02}:{:02}",seconds/3600,seconds/60%60,seconds%60)}
fn error(e:windows::core::Error)->String{tr_format!("Windows 녹화 장치 오류: {e}", "Windows recording error: {e}")}

#[derive(Default)]
struct Clock{
    anchor:Option<Instant>,
    done:Duration
}
impl Clock{
    fn read(&self,at:Instant)->Duration{self.done+self.anchor.map_or(Duration::ZERO,|a|at.saturating_duration_since(a))}
    fn pause(&mut self,at:Instant){self.done=self.read(at);self.anchor=None;}
    fn resume(&mut self,at:Instant){self.anchor=Some(at);}
}
fn command(panel:&mut panel::Panel,rx:&Receiver<Command>)->Option<Command>{
    let action=panel.pump();
    if action.is_some(){return action;}
    loop{
        match rx.try_recv(){
            Ok(Command::Shortcut(key))=>panel.set_shortcut(key),
            Ok(v)=>return Some(v),
            Err(TryRecvError::Disconnected)=>return Some(Command::Stop),
            Err(TryRecvError::Empty)=>return None,
        }
    }
}
fn run(owner:isize,notify:isize,settings:Options,dir:PathBuf,rx:Receiver<Command>,phase:Arc<AtomicU8>,size:Arc<AtomicU64>,key:Option<Chord>)->Outcome{
    let _platform=Platform::start().map_err(error)?;
    let Some(area)=native::pick_recording(settings.mode)? else{return Ok(None)};
    let desk=native::desktop();
    if area.w<64 || area.h<64{return Err(tr("가로·세로가 64px 이상인 곳을 선택해 주세요.", "Select an area at least 64 × 64 pixels.").into())}
    let mut panel=panel::Panel::new(owner as HWND,desk,area,settings,phase,key)?;
    // Bring back the taskbar window. Even if this fails, the separate strip is usable.
    unsafe{PostMessageW(notify as HWND,crate::resident::REC_READY,0,0);}
    loop{
        if unsafe{IsWindow(owner as HWND)}==0{return Ok(None)}
        if native::desktop()!=desk{return Err(tr("화면 구성이 바뀌었어요. 범위를 다시 선택하세요.", "Displays changed. Select the area again.").into());}
        let action=command(&mut panel,&rx);
        size.store(((panel.area.w as u64)<<32)|panel.area.h as u64,Ordering::Release);
        match action{
            Some(Command::Stop)=>return Ok(None),
            Some(Command::Toggle)=>break,
            _=>thread::sleep(Duration::from_millis(12))
        }
    }
    let area=panel.area;
    panel.start()?;
    unsafe{ShowWindow(owner as HWND,SW_HIDE);}
    panel.sync_controls();
    native::wait_for_desktop();
    record_to(dir,area,settings,|stage,seconds|{
        panel.status(stage,seconds);
        if stage==Stage::Saving{return Ok(None);}
        if unsafe{IsWindow(owner as HWND)}==0{return Ok(Some(Command::Stop));}
        if native::desktop()!=desk{return Err(tr("화면 구성이 변경되어 녹화를 멈췄어요.", "Recording stopped because the display setup changed.").into());}
        let action=command(&mut panel,&rx);
        if stage==Stage::Paused && action==Some(Command::Pause) && !panel.prepare_resume(){
            return Ok(None);
        }
        Ok(action)
    },|screen|screen.read(area,settings.cursor))
}
fn record_to(dir:PathBuf,area:Bounds,settings:Options,
    mut control:impl FnMut(Stage,u64)->Result<Option<Command>,String>,
    mut frame:impl FnMut(&mut Screen)->Result<&[u8],String>)->Outcome{
    let (w,h)=output_size(area);
    if w<64 || h<64{return Err(tr("너무 길쭉한 영역입니다. 범위를 다시 선택하세요.", "Area too narrow. Select a different area.").into());}
    std::fs::create_dir_all(&dir).map_err(|e|tr_format!("저장 폴더를 만들 수 없어요. {e}", "Could not create the output folder. {e}"))?;
    space(&dir)?;
    let path=dir.join(native::stamp().1).with_extension("mp4");
    let mut screen=Screen::new(w,h)?;
    let mut audio=Audio::new(settings.system,settings.mic)?;
    let mut movie=Movie::create(&path,w as _,h as _,settings.fps,settings.system||settings.mic)
        .map_err(|e|tr_format!("MP4를 준비하지 못했어요. {e}", "Could not prepare MP4. {e}"))?;
    let mut timeline=Clock::default();
    let mut next=0;
    let interval=SECOND/settings.fps as i64;
    let mut check=Instant::now();
    let result=(||->Result<(),String>{
        // Only start audio after the user has clicked Start. Do not accumulate PCM while paused.
        audio.play(true).map_err(error)?;
        timeline.resume(Instant::now());
        loop{
            let status=if timeline.anchor.is_some(){Stage::Recording}else{Stage::Paused};
            let action=control(status,timeline.read(Instant::now()).as_secs())?;
            let now=Instant::now();
            let elapsed=timeline.read(now);
            let pts=ticks(elapsed);
            if now>=check{
                space(&dir)?;
                check=now+Duration::from_secs(2);
            }
            if matches!(action,Some(Command::Stop|Command::Toggle)){
                if timeline.anchor.is_some(){audio.flush_to(&mut movie,pts).map_err(error)?;}
                break;
            }
            if action==Some(Command::Pause){
                if timeline.anchor.is_some(){
                    timeline.pause(now);
                    audio.flush_to(&mut movie,pts).map_err(error)?;
                    audio.play(false).map_err(error)?;
                }else{
                    audio.play(true).map_err(error)?;
                    timeline.resume(Instant::now());
                }
                continue;
            }
            if timeline.anchor.is_none(){thread::sleep(Duration::from_millis(16));continue;}
            if pts<next{
                thread::sleep(Duration::from_micros(((next-pts)/10).clamp(200,8000) as u64));continue;
            }
            // Keep timestamps on the real clock even if the machine missed a frame.
            let t=if next==0{0}else{pts};
            let data=frame(&mut screen)?;
            movie.video(data,t,interval).map_err(error)?;
            audio.flush_to(&mut movie,t).map_err(error)?;
            next=if pts>=next+interval{pts+interval}else{next+interval};
        }
        Ok(())
    })();
    drop(audio);
    let _=control(Stage::Saving,timeline.read(Instant::now()).as_secs());
    movie.finish().map_err(|e|tr_format!("MP4 마무리 실패: {e}", "Could not finish saving MP4: {e}"))?;
    result?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn full_loop_without_desktop_or_audio(){
        let _platform=Platform::start().unwrap();
        let area=Bounds{x:0,y:0,w:321,h:181};
        let frames=std::cell::Cell::new(0);
        let mut states=vec![];
        let started=Instant::now();
        let dir=std::env::temp_dir().join(format!("CFK 녹화 {} {}",std::process::id(),native::stamp().1));
        let folders=crate::folders::Folders{video:Some(dir.clone()),..Default::default()};
        let path=record_to(folders.video_path().unwrap(),area,Options{cursor:false,..Default::default()},|s,_|{
            if states.last()!=Some(&s){states.push(s);}
            assert!(started.elapsed()<Duration::from_secs(12));
            Ok(match (s,frames.get()){
                (Stage::Recording,4) if states.len()==1=>Some(Command::Pause),
                (Stage::Paused,4)=>{thread::sleep(Duration::from_millis(85));Some(Command::Pause)},
                (Stage::Recording,9)=>Some(Command::Stop),
                _=>None,
            })
        },|screen|{
            frames.set(frames.get()+1);
            screen.synthetic(area.w,area.h)
        }).unwrap().unwrap();
        assert_eq!(path.parent(),Some(dir.as_path()));
        assert!(states==[Stage::Recording,Stage::Paused,Stage::Recording,Stage::Saving]);
        let (n,last,bright)=unsafe{crate::movie::tests::decode(&path,false).unwrap()};
        assert_eq!(n,9);
        assert!(last>0 && bright>220);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn pause_is_not_on_film(){
        let start=Instant::now();
        let mut timer=Clock::default();
        timer.resume(start);
        timer.pause(start+Duration::from_secs(2));
        assert_eq!(timer.read(start+Duration::from_secs(41)),Duration::from_secs(2));
        timer.resume(start+Duration::from_secs(48));
        assert_eq!(ticks(timer.read(start+Duration::from_secs(49))),SECOND*3);
        assert_eq!(clock(3661),"01:01:01");
    }
    #[test]
    fn odd_sized_and_multiple_displays(){
        for (w,h,actual) in [(1921,1081,(1918,1080)),(5120,1440,(1920,540)),(801,523,(800,522)),(1080,1920,(1080,1920))]{
            assert_eq!(output_size(Bounds{x:-2680,y:0,w,h}),actual);
        }
    }
}
