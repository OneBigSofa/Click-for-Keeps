use crate::i18n::{self,Language,tr};
use crate::folders::{self,Folders,Kind};
use crate::{art::*,document::*,native,resident::{self,Resident,Prefs,Chord}};
use eframe::egui::*;
use crate::recorder::{self,Command,Stage};
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
use std::{rc::Rc,time::{Instant,Duration}};

#[cfg(test)]
#[path="verification.rs"]
mod verification;

#[path="canvas.rs"]
mod canvas;

// Drawing swatches belong to the user's document, not the application theme.
const COLORS:[Color32;6]=[rgb(211,58,79),rgb(245,145,20),rgb(0,151,140),rgb(76,79,228),rgb(133,79,216),rgb(30,38,62)];
const UV:Rect=Rect{min:Pos2::ZERO,max:pos2(1.,1.)};

// winit reports one Windows wheel detent as one line, sometimes in fractions
// spread over many frames. Count the distance, not the number of redraws.
#[derive(Default)]
struct WheelZoom {
    remainder: f32,
}

impl WheelZoom {
    fn steps(&mut self, events: &[Event]) -> i32 {
        let mut steps = 0;
        for event in events {
            let Event::MouseWheel { unit, delta, modifiers } = event else { continue };
            if modifiers.shift || !delta.y.is_finite() || delta.y == 0. { continue; }
            let lines = match unit {
                MouseWheelUnit::Line => delta.y,
                MouseWheelUnit::Point => delta.y / 40., // egui's native points per line
                MouseWheelUnit::Page => delta.y.signum(),
            };
            if self.remainder * lines < 0. { self.remainder = 0.; }
            let total = self.remainder + lines;
            // Repeated fractions such as 1/120 can fall just short of a notch.
            let whole = if (total - total.round()).abs() < 1e-5 {
                self.remainder = 0.;
                total.round()
            } else {
                self.remainder = total.fract();
                total.trunc()
            };
            steps += whole as i32;
        }
        steps
    }
}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Popup{General,CaptureSettings,Shortcuts,Exit,Remove(usize),Fixed,Record,Control,Notices}
impl Popup{
    fn settings(self)->bool{matches!(self,Self::General|Self::CaptureSettings|Self::Shortcuts|Self::Record)}
}
type MicCheck=Result<(),String>;
#[derive(Clone,Copy,PartialEq,Eq)]
enum Action{None,Popup(Popup),Home,Capture(Mode),Prepare(Mode),Select(usize),Open,Save,Copy,Undo(bool),Exit,Hide,Folder(Kind,FolderAction)}
#[derive(Clone,Copy,PartialEq,Eq)]
enum FolderAction{Choose,Reset,Open}
pub struct Studio{
    startup:Option<Result<bool,String>>,
    mic_check:Option<std::sync::mpsc::Receiver<MicCheck>>,mic_status:Option<MicCheck>,
    key_slot:Option<usize>,key_error:Option<String>,
    options:recorder::Options,last_movie:Option<std::path::PathBuf>,last_photo_dir:Option<std::path::PathBuf>,
    owner:isize,res:Option<Rc<Resident>>,docs:Vec<Document>,active:Option<usize>,tool:Tool,
    view:Option<canvas::Preview>,dragging:Option<Mark>,navigation:canvas::Navigation,zoom:Option<f32>,pan:Vec2,
    wheel:WheelZoom,
    popup:Option<Popup>,notice:Option<(String,bool,Instant)>,action:Action,delay:u32,
    color:usize,width:f32,exiting:bool,fixed:[i32;2]
}
fn txt(p:&Painter,at:Pos2,align:Align2,msg:impl ToString,n:f32,b:bool,col:Color32){
    p.text(at,align,msg.to_string(),font(n,b),col);
}
fn label(p:&Painter,at:Pos2,msg:impl ToString,n:f32,b:bool,col:Color32){
    txt(p,at,Align2::LEFT_CENTER,msg,n,b,col)
}
fn mid(p:&Painter,at:Pos2,msg:impl ToString,n:f32,b:bool,col:Color32){
    txt(p,at,Align2::CENTER_CENTER,msg,n,b,col)
}
// Keep the filename and end of a long path visible, even at minimum width.
fn fit_text(p:&Painter,s:&str,max:f32,size:f32,bold:bool)->String{
    let fits=|v:&str|p.layout_no_wrap(v.into(),font(size,bold),PAPER).size().x<=max;
    if fits(s){return s.to_owned();}
    let mut start=s.len();
    for (i,_) in s.char_indices().rev(){
        if !fits(&format!("…{}",&s[i..])){break;}
        start=i;
    }
    format!("…{}",&s[start..])
}
fn hit(ui:&mut Ui,r:Rect)->Response{
    ui.interact(r,ui.make_persistent_id((r.min.x.to_bits(),r.min.y.to_bits())),Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
}
fn btn(ui:&mut Ui,r:Rect,msg:&str,on:bool)->bool{
    let h=hit(ui,r);
    let hover=h.hovered();
    let (bg,fg)=if on{(if hover{DEEP}else{BRAND},TINT)}else if hover{(PALE,BRAND)}else{(RAISED,TEXT)};
    panel(ui.painter(),r,7,bg,if on{bg}else if hover{BRAND}else{EDGE});
    mid(ui.painter(),r.center(),msg,13.5,true,fg);
    h.clicked()
}
fn zoom_btn(ui:&mut Ui,r:Rect,plus:bool)->bool{
    let hint=if plus{tr("확대","Zoom in")}else{tr("축소","Zoom out")};
    let h=hit(ui,r).on_hover_text(hint);
    let (bg,fg,border)=if h.hovered(){(PALE,BRAND,BRAND)}else{(RAISED,TEXT,EDGE)};
    let p=ui.painter();
    panel(p,r,7,bg,border);
    let c=r.center();
    p.hline(c.x-5. ..=c.x+5.,c.y,(1.8,fg));
    if plus{p.vline(c.x,c.y-5. ..=c.y+5.,(1.8,fg));}
    h.clicked()
}
fn capture_output(copy:bool,save:bool)->(&'static str,&'static str){
    match (copy,save){
        (true,false)=>(tr("클립보드만","Clipboard only"),tr("클립보드에만 복사해요. 사진 파일은 직접 저장할 때만 만들어요.","Copy to the clipboard. No file is saved unless you save it yourself.")),
        (true,true)=>(tr("복사 + PNG","Copy + PNG"),tr("클립보드에 복사하고 아래 폴더에 원본을 PNG로 자동 저장해요.","Copy to the clipboard and auto-save the original PNG below.")),
        (false,true)=>(tr("PNG만","PNG only"),tr("원본을 PNG로 자동 저장해요. 클립보드는 바뀌지 않아요.","Auto-save the original PNG without changing the clipboard.")),
        (false,false)=>(tr("편집기만","Editor only"),tr("편집기에서 직접 복사하거나 저장해요.","Open the editor without copying or saving automatically.")),
    }
}
#[path = "resize.rs"]
mod resize;
impl Studio{
    fn init(owner:isize)->Self{
        Self{mic_check:None,mic_status:None,key_slot:None,key_error:None,options:recorder::Options::default(),last_movie:None,last_photo_dir:None,
            startup:None,owner,res:None,docs:vec![],active:None,tool:Tool::Pen,view:None,dragging:None,navigation:canvas::Navigation::default(),zoom:None,pan:Vec2::ZERO,wheel:WheelZoom::default(),popup:None,notice:None,action:Action::None,delay:0,color:0,width:4.,exiting:false,fixed:[640,360]}
    }
    pub fn new(cc:&eframe::CreationContext<'_>,live:bool,pref:Prefs,folders:Folders)->Self{
        let owner=cc.window_handle().ok().and_then(|h|match h.as_raw(){
            RawWindowHandle::Win32(w)=>Some(w.hwnd.get()),_=>None
        }).unwrap_or(0);
        let mut s=Self::init(owner);
        if owner != 0 { resize::install(owner); }
        if live{s.res=Resident::new(owner,cc.egui_ctx.clone(),pref,folders);}
        s.apply_controls(pref);
        if let Some(res)=&s.res{res.delay.set(pref.delay);}
        s
    }
    fn apply_controls(&mut self,p:Prefs){
        self.delay=p.delay;
        self.fixed=p.fixed;
        self.options=p.video;
        self.tool=p.tool;
        self.color=p.pen_color.min(COLORS.len()-1);
        self.width=p.pen_width as f32;
    }
    fn controls(&self,base:Prefs)->Prefs{
        Prefs{delay:self.delay,fixed:self.fixed,video:self.options,tool:self.tool,
            pen_color:self.color,pen_width:self.width as u8,..base}
    }
    fn toast(&mut self,msg:impl Into<String>,error:bool){
        self.notice=Some((msg.into(),error,Instant::now()));
    }
    fn open(&mut self,ctx:&Context,i:usize){
        self.active=Some(i);self.dragging=None;self.navigation=canvas::Navigation::default();self.pan=Vec2::ZERO;self.zoom=None;
        self.wheel=WheelZoom::default();
        self.refresh(ctx);
    }
    fn add(&mut self,ctx:&Context,img:image::RgbaImage,mode:Option<Mode>){
        let doc=Document::new(ctx,img,mode,native::stamp().0);
        self.docs.insert(0,doc);
        let mut used=0usize;
        let mut keep=0;
        for d in &self.docs{
            used+=d.base.as_raw().len();
            if keep>=10 || (keep>0 && used>384*1024*1024){break}
            keep+=1;
        }
        if keep<self.docs.len(){self.docs.truncate(keep);self.toast(tr("최근 기록에서 가장 오래된 항목을 정리했어요.", "Oldest capture removed from Recents."),false);}
        self.open(ctx,0);
    }
    fn refresh(&mut self,ctx:&Context){
        self.view=None;
        ctx.request_repaint();
    }
    fn home(&mut self,ctx:&Context){
        if let Some(i)=self.active.take(){
            let d=&mut self.docs[i];
            d.thumb=if d.marks.is_empty(){texture(ctx,&d.base,440)}else{texture(ctx,&d.rendered(),440)};
        }
        self.dragging=None;self.view=None;self.navigation.stop();
    }
    pub fn minimize_on_login(&self){
        if let Some(res)=&self.res{res.hide_after_first_frame();}
    }
    fn handle(&mut self,ctx:&Context,action:Action)->Result<(),String>{
        match action {
            Action::None=>return Ok(()),
            Action::Hide=>{if let Some(res)=&self.res{res.hide();}else{ctx.send_viewport_cmd(ViewportCommand::Minimized(true));}},
            Action::Exit=>{
                if self.res.as_ref().is_some_and(|r|r.recording()){
                    self.popup=Some(Popup::Control);
                    return Err(tr("녹화를 먼저 종료하고 MP4 저장을 마쳐 주세요.", "Stop recording and finish saving the MP4 first.").into());
                }
                if self.docs.iter().any(|d|!d.saved){self.popup=Some(Popup::Exit);}
                else {self.exit(ctx);}
            }
            Action::Popup(p)=>self.popup=Some(p),
            Action::Prepare(mode)=>{
                let res=self.res.as_ref().ok_or(tr("녹화 기능을 시작할 수 없어요. 앱을 다시 실행해 주세요.", "Recording is unavailable. Restart the app."))?;
                if res.recording(){
                    self.popup=Some(Popup::Control);
                }else if self.mic_check.is_some(){
                    return Err(tr("마이크 확인 후 다시 눌러 주세요.", "Wait for the microphone check, then try again.").into());
                }else{
                    self.notice=None;
                    self.popup=None;
                    res.record(recorder::Options{mode,..self.options})?;
                }
            }
            Action::Home=>self.home(ctx),
            Action::Capture(mode)=>{
                self.notice=None;
                if self.active.is_some(){self.sync_thumb(ctx);}
                let resident=self.res.as_ref().ok_or(tr("캡처 서비스가 시작되지 않았어요. 다시 실행해 주세요.", "Capture is unavailable. Restart the app."))?;resident.delay.set(self.delay);resident.start(mode,false);
            }
            Action::Select(i)=>self.open(ctx,i),
            Action::Folder(kind,action)=>self.manage_folder(kind,action)?,
            Action::Open=>{
                if let Some(path)=native::dialog(self.owner,false)?{
                    let img=open_png(&path)?;
                    self.sync_thumb(ctx);
                    self.add(ctx,img,None);
                }
            }
            Action::Save=>if let Some(i)=self.active{
                let path=match self.folders().photo_target(){
                    Some(path)=>Some(path),
                    None=>native::dialog(self.owner,true)?,
                };
                if let Some(path)=path{
                    let img=self.docs[i].rendered();
                    save_new(&path,&img).map_err(|e|if e.kind()==std::io::ErrorKind::AlreadyExists{
                        tr("이미 있는 파일이에요. 다른 이름으로 저장해 주세요.", "File already exists. Choose another name.").to_owned()
                    }else{tr_format!("저장하지 못했어요. {e}", "Could not save. {e}")})?;
                    self.docs[i].saved=true;
                    self.last_photo_dir=path.parent().map(std::path::Path::to_path_buf);
                    self.toast(tr_format!("저장 완료  ·  {}", "Saved  ·  {}",path.display()),false);
                }
            }
            Action::Copy=>if let Some(i)=self.active{
                native::copy(self.owner,&self.docs[i].rendered())?;
                self.toast(tr("클립보드에 복사했어요.", "Copied to clipboard."),false);
            }
            Action::Undo(fwd)=>if let Some(i)=self.active {
                if self.docs[i].undo(fwd){self.refresh(ctx);}
            }
        }
        ctx.request_repaint();Ok(())
    }
    fn sync_thumb(&mut self,ctx:&Context){
        if let Some(i)=self.active{
            let d=&mut self.docs[i];d.thumb=texture(ctx,&d.rendered(),440);
        }
    }

    fn exit(&mut self,ctx:&Context){
        self.exiting=true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    fn poll(&mut self,ctx:&Context){
        self.sound_check_done();
        if let Some(res)=self.res.clone(){
            if res.sizing(){self.popup=Some(Popup::Fixed);}
            if res.settings.take(){self.popup=Some(Popup::General);}
            if res.record_setup.take(){self.popup=Some(if res.recording(){Popup::Control}else{Popup::Record});}
            if self.popup==Some(Popup::Control) && !res.recording(){self.popup=None;}
            if let Some(path)=res.recorded.take(){
                self.toast(tr_format!("저장 완료  ·  {}", "Saved  ·  {}",path.display()),false);
                self.last_movie=Some(path);
            }
            if res.quit.take(){self.popup=None;self.action=Action::Exit;}
            let pending=res.results.take();
            if !pending.is_empty(){self.popup=None;self.sync_thumb(ctx);}
            for doc in pending.into_iter().rev(){
                self.add(ctx,doc.image,Some(doc.mode));
                self.docs[0].saved=doc.saved;
                if let Some(message)=doc.notice {
                    self.toast(message,true);
                    continue;
                }
                match (doc.copied,doc.saved){
                    (true,true)=>self.toast(tr("클립보드에 복사하고 원본을 PNG로 저장했어요.", "Copied to clipboard and saved the original PNG."),false),
                    (false,true)=>self.toast(tr("원본을 PNG로 자동 저장했어요.", "Original PNG saved automatically."),false),
                    (true,false)=>self.toast(tr("자동으로 복사했어요. 붙여넣기는 Ctrl + V", "Copied automatically. Press Ctrl + V to paste."),false),
                    _=>{}
                }
            }
            if let Some(msg)=res.error.take(){self.toast(msg,true);}
        }
    }
    fn area_shortcut(&self)->Option<recorder::Options>{
        if self.key_slot.is_some() || self.dragging.is_some() || self.navigation.busy() ||
           self.mic_check.is_some() || self.popup.is_some_and(|p|!p.settings()){
            return None;
        }
        Some(recorder::Options{mode:Mode::Area,..self.options})
    }
    fn learn_key(&mut self,ctx:&Context,slot:usize){
        let hit=self.res.as_ref().and_then(|r|r.key_hit.take());
        if ctx.input(|i|!i.focused||i.key_pressed(Key::Escape)){
            self.key_slot=None;
            self.key_error=None;
            return;
        }
        let key=ctx.input(|i|i.events.iter().find_map(|ev|match ev{
            Event::Key{key,physical_key,pressed:true,repeat:false,modifiers}=>Some((physical_key.unwrap_or(*key),*modifiers)),
            _=>None
        }));
        let chord=if let Some(value)=hit{Some(value)}else{match key{
            None=>return,
            Some((Key::Delete|Key::Backspace,m)) if m.is_none()=>None,
            Some((key,mods))=>match Chord::input(key,mods){
                Some(c)=>Some(c),
                None=>{self.key_error=Some(tr("Ctrl + Shift + 문자처럼 누르거나 F2~F11을 눌러 주세요.", "Try Ctrl + Shift + a letter, or F2–F11.").into());return;}
            }
        }};
        let result=self.prefs().assign(slot,chord).and_then(|prefs|{
            self.res.as_ref().ok_or(tr("단축키를 등록할 수 없어요.", "Could not register the shortcut."))?.configure(prefs)
        });
        match result{
            Ok(())=>{self.key_slot=None;self.key_error=None;}
            Err(msg)=>self.key_error=Some(msg),
        }
    }
    fn shortcuts(&mut self,ctx:&Context){
        if self.popup==Some(Popup::Control) && ctx.input(|i|i.key_pressed(Key::Escape)){
            if let Some(res)=&self.res{
                if res.stage()==Some(Stage::Ready){res.command(Command::Stop);}
                else{res.hide();}
            }
            self.popup=None;
            return;
        }
        if self.popup==Some(Popup::Shortcuts){
            if let Some(i)=self.key_slot{return self.learn_key(ctx,i);}
        }
        if self.popup.is_some() || self.dragging.is_some() || self.navigation.busy() {
            if ctx.input(|i|i.key_pressed(Key::Escape)){self.popup=None;self.dragging=None;self.navigation.stop();}
            return
        }
        ctx.input(|i|{
            for event in &i.events{
                if matches!(event,Event::Copy) && !i.modifiers.shift && !i.modifiers.alt{self.action=Action::Copy;continue}
                let Event::Key{key,modifiers:m,pressed:true,repeat:false,..}=event else{continue};
                if m.alt || m.mac_cmd{continue;}
                if m.ctrl || m.command {
                    match key{
                        Key::O=>self.action=Action::Open,Key::C if !m.shift=>self.action=Action::Copy,
                        Key::Z=>self.action=Action::Undo(m.shift),Key::Y=>self.action=Action::Undo(true),
                        Key::S if !m.shift=>self.action=Action::Save,_=>{}
                    }
                }else if !m.shift{
                    match key{
                        Key::F1=>self.action=Action::Popup(Popup::General),
                        Key::Escape if self.active.is_some()=>self.action=Action::Home,
                        Key::P=>self.tool=Tool::Pen,Key::A=>self.tool=Tool::Arrow,
                        Key::R=>self.tool=Tool::Rectangle,Key::H=>self.tool=Tool::Pan,
                        _=>{}
                    }
                }
            }
        });
    }

    fn top(&mut self,ui:&mut Ui,w:f32){
        let p=ui.painter().clone();let ctx=ui.ctx().clone();
        p.rect_filled(box_at(0.,0.,w,56.),0,BAR);
        p.hline(0. ..=w,55.5,(1.,EDGE));
        // Home has its own recording controls. Keep a way back from the editor only while recording.
        let show_control=self.active.is_some() && self.res.as_ref().is_some_and(|r|r.recording());
        let settings=box_at(w-298.,12.,145.,32.);
        let drag_end=if show_control{settings.left()-143.}else{settings.left()};
        let drag=ui.interact(box_at(0.,0.,drag_end-12.,56.),Id::new("title"),Sense::click_and_drag());
        let maximize=||ctx.send_viewport_cmd(ViewportCommand::Maximized(!ctx.input(|i|i.viewport().maximized.unwrap_or(false))));
        if drag.double_clicked(){maximize()}else if drag.drag_started(){ctx.send_viewport_cmd(ViewportCommand::StartDrag);}
        logo(&p,pos2(39.,28.),36.);
        wordmark(&p,pos2(68.,27.),22.,INK);
        if drag_end>=433.{
            p.vline(237.,18. ..=38.,(1.,EDGE));
            label(&p,pos2(253.,28.),crate::brand::DESCRIPTION,13.,false,SILVER);
        }
        if drag_end>=530.{
            panel(&p,box_at(439.,16.,80.,24.),5,PALE,alpha(BRAND,50));
            mid(&p,pos2(479.,28.),crate::brand::PLATFORM,12.,true,DEEP);
        }
        let top_fill=|hover|if hover{PALE}else{PAPER};
        let rim=EDGE;
        if show_control{
            let rec=box_at(drag_end,12.,131.,32.);
            let act=hit(ui,rec).on_hover_text(tr("녹화 제어창 열기", "Open recording controls"));
            panel(&p,rec,7,ALERT,RED);
            p.circle_filled(rec.left_center()+vec2(21.,0.),5.,INK);
            mid(&p,rec.center()+vec2(9.,0.),tr("녹화 제어", "Controls"),14.,true,INK);
            if act.clicked(){self.action=Action::Popup(Popup::Control);}
        }
        let a=hit(ui,settings);
        panel(&p,settings,8,top_fill(a.hovered()),rim);
        mid(&p,settings.center()-vec2(19.,0.),tr("설정", "Settings"),14.,true,INK);
        panel(&p,center(settings.center()+vec2(34.,0.),29.,20.),4,BAR,rim);
        mid(&p,settings.center()+vec2(34.,0.),"F1",12.,true,DEEP);
        if a.clicked(){self.action=Action::Popup(Popup::General);}
        let tray=self.res.as_ref().is_some_and(|r|r.tray.get()) && self.prefs().background;
        for (i,help) in [tr("최소화 · 백그라운드에서 계속 실행", "Minimize · Keep running in background"),tr("최대화 / 복원", "Maximize / Restore"),if tray{tr("트레이에 숨기기 · 종료는 설정에서", "Hide in tray · Quit from Settings")}else{tr("종료", "Quit")}].iter().enumerate(){
            let c=pos2(w-116.+43.*i as f32,28.);
            let h=hit(ui,center(c,41.,38.)).on_hover_text(*help);
            if h.hovered(){p.rect_filled(h.rect,6,if i==2{ALERT}else{alpha(INK,25)});}
            let line=|x,y,a,b|{p.line_segment([c+vec2(x,y),c+vec2(a,b)],(1.3,TEXT));};
            match i {
                0=>line(-6.,0.,6.,0.),
                1=>{p.rect_stroke(center(c,11.,11.),2,(1.3,TEXT),StrokeKind::Middle);}
                _=>{line(-5.,5.,5.,-5.);line(-5.,-5.,5.,5.);}
            }
            if h.clicked(){match i{0=>self.action=Action::Hide,1=>maximize(),_=>self.action=if tray{Action::Hide}else{Action::Exit}}}
        }
    }

    fn prefs(&self)->Prefs{self.res.as_ref().map(|r|r.prefs.get()).unwrap_or_default()}
    fn record_toggle_key(&self)->Option<String>{
        let registered=self.res.as_ref().map(|r|r.registered.get()).unwrap_or([true;resident::COUNT]);
        self.prefs().recording_key(registered).map(resident::Chord::label)
    }
    fn record_pause_key(&self)->Option<String>{
        let registered=self.res.as_ref().map(|r|r.registered.get()).unwrap_or([true;resident::COUNT]);
        self.prefs().pause_key(registered).map(resident::Chord::label)
    }
    fn sound_label(&self)->&'static str{
        match (self.options.system,self.options.mic){
            (true,true)=>tr("PC 소리 + 마이크", "PC audio + mic"),(false,true)=>tr("마이크", "Mic"),(true,false)=>tr("PC 소리", "PC audio"),_=>tr("무음", "Muted")
        }
    }
    fn recording_row(&mut self,ui:&mut Ui,w:f32,y:f32,compact:bool){
        let p=ui.painter().clone();
        let live=self.res.as_ref().is_some_and(|r|r.recording());
        label(&p,pos2(32.,y),if live{tr("녹화 제어", "Controls")}else{tr("새 녹화", "Record")},21.,true,INK);
        let sound=if self.mic_check.is_some(){tr("마이크 확인 중", "Checking mic")}else{self.sound_label()};
        label(&p,pos2(if live{148.}else{126.},y),tr_format!("{sound}    ·    초당 {}장    ·    MP4", "{sound}   ·   {} fps   ·   MP4",self.options.fps),13.,false,SUB);
        if btn(ui,box_at(w-247.,y-16.,103.,32.),tr("녹화 폴더", "Recordings"),false){self.show_video_folder();}
        if btn(ui,box_at(w-135.,y-16.,103.,32.),tr("녹화 설정", "Video settings"),false){
            self.action=Action::Popup(Popup::Record);
        }
        let height=if compact{46.}else{58.};
        if live{
            if btn(ui,box_at(32.,y+26.,w-64.,height),tr("녹화 제어창 열기", "Open recording controls"),true){
                self.action=Action::Popup(Popup::Control);
            }
            return;
        }
        let cw=(w-96.)/3.;
        let key=self.record_toggle_key();
        for (idx,mode) in Mode::MODES.into_iter().enumerate(){
            let r=box_at(32.+(cw+16.)*idx as f32,y+26.,cw,height);
            let a=hit(ui,r);
            let hot=a.hovered();
            let primary=mode==Mode::Area;
            let fill=if hot{rgb(52,40,45)}else{PAPER};
            card(&p,r,10,fill,if hot{CORAL}else{EDGE});
            let icon=r.left_center()+vec2(29.,0.);
            symbol(&p,icon,21.,mode.icon(),TEXT);
            p.circle_filled(icon+vec2(9.,8.),5.2,fill);
            p.circle_filled(icon+vec2(9.,8.),3.8,CORAL);
            let title=[tr("영역 녹화", "Record area"),tr("창 녹화", "Record window"),tr("전체 화면 녹화", "Record full screen")][idx];
            label(&p,r.left_center()+vec2(50.,0.),title,16.,true,INK);
            if let Some(binding)=key.as_deref().filter(|_|primary){
                let key_font=font(12.,true);
                let width=p.layout_no_wrap(binding.into(),key_font,PAPER).size().x;
                let title_width=p.layout_no_wrap(title.into(),font(16.,true),PAPER).size().x;
                if width+title_width+83.<=cw{
                    let tag=box_at(r.right()-width-24.,r.center().y-12.,width+14.,24.);
                    panel(&p,tag,5,BAR,EDGE);
                    mid(&p,tag.center(),binding,12.,true,SILVER);
                }
            }
            let hint=[tr("마우스로 영역을 지정한 뒤 녹화를 시작합니다.", "Drag to select an area before you start recording."),tr("녹화할 창을 선택한 뒤 시작합니다.", "Select a window before you start recording."),tr("모든 모니터의 범위를 확인한 뒤 시작합니다.", "Check the area across all displays before you start.")][idx];
            if a.on_hover_text(hint).clicked(){self.action=Action::Prepare(mode);}
        }
    }
    fn launcher(&mut self,ui:&mut Ui,w:f32,h:f32,checking:bool){
        let p=ui.painter().clone();
        let prefs=self.prefs();
        let compact=h<560.;
        let cap_y=if compact{82.}else{90.};
        let rec_y=if compact{218.}else{244.};
        let recent_y=if compact{317.}else{362.};
        label(&p,pos2(32.,cap_y),tr("새 캡처", "Capture"),21.,true,INK);
        let delay=match self.delay{0=>tr("즉시", "Instant"),3=>tr("3초 후", "3 s timer"),5=>tr("5초 후", "5 s timer"),_=>tr("10초 후", "10 s timer")};
        let output=capture_output(prefs.auto_copy,prefs.auto_save).0;
        let summary=format!("{output}  ·  {delay}");
        label(&p,pos2(138.,cap_y),summary,13.,false,SUB);
        if btn(ui,box_at(w-247.,cap_y-16.,103.,32.),tr("사진 저장 폴더", "Screenshots"),false){
            let kind=if prefs.auto_save{Kind::AutoPhoto}else{Kind::Photo};
            self.action=Action::Folder(kind,FolderAction::Open);
        }
        if btn(ui,box_at(w-135.,cap_y-16.,103.,32.),tr("캡처 설정", "Capture settings"),false){
            self.action=Action::Popup(Popup::CaptureSettings);
        }
        let gap=if w<820.{8.}else{12.};
        let count=Mode::CAPTURE_ROW.len() as f32;
        let cw=(w-64.-gap*(count-1.))/count;
        for (idx,mode) in Mode::CAPTURE_ROW.into_iter().enumerate(){
            let x=32.+(cw+gap)*idx as f32;
            let r=box_at(x,cap_y+24.,cw,if compact{84.}else{96.});
            let a=hit(ui,r);
            let primary=idx==0;
            let focus=a.hovered();
            let fill=if primary{if focus{DEEP}else{BRAND}}else if focus{RAISED}else{PAPER};
            let fg=if primary{BAR}else{INK};
            card(&p,r,11,fill,if primary{fill}else if focus{BRAND}else{EDGE});
            let c=r.center();
            let offset=if compact{23.}else{27.};
            symbol(&p,c-vec2(0.,offset),if compact{20.}else{23.},mode.icon(),if primary{TINT}else{BRAND});
            mid(&p,c+vec2(0.,2.),mode.title(),if cw<145.{15.}else{16.},true,fg);
            let slot=resident::SHORTCUTS.iter().position(|&(m,_)|m==mode).unwrap();
            let ok=self.res.as_ref().map_or(checking,|r|r.registered.get()[slot]);
            let binding=prefs.label(slot);
            let conflict=binding.is_some()&&!ok;
            let mut name=if conflict{tr("단축키 충돌", "Key unavailable").to_owned()}else{binding.unwrap_or_else(||tr("단축키 꺼짐", "Shortcut off").into())};
            let key_size=if cw<145.{12.}else{13.};
            if p.layout_no_wrap(name.clone(),font(key_size,true),fg).size().x>cw-12.{
                name=name.replace(" + ","+");
            }
            let key_pos=c+vec2(0.,offset);
            if conflict{p.rect_filled(center(key_pos,cw-16.,19.),5,DANGER);}
            mid(&p,key_pos,name,key_size,true,if conflict{RED}else if primary{TINT}else{SILVER});
            if a.on_hover_text(mode.hint()).clicked(){
                self.action=if let Mode::Fixed(..)=mode {Action::Popup(Popup::Fixed)} else {Action::Capture(mode)};
            }
        }
        self.recording_row(ui,w,rec_y,compact);
        label(&p,pos2(32.,recent_y),tr("최근 캡처", "Recent captures"),19.,true,INK);
        let count_x=if i18n::english(){195.}else{122.};
        p.rect_filled(box_at(count_x,recent_y-12.,30.,24.),8,PALE);
        mid(&p,pos2(count_x+15.,recent_y),self.docs.len(),13.,true,BRAND);
        if btn(ui,box_at(w-135.,recent_y-16.,103.,32.),tr("이미지 열기", "Open image"),false){self.action=Action::Open;}
        let area=box_at(32.,recent_y+26.,w-64.,h-recent_y-46.);
        if self.docs.is_empty(){
            let scene=box_at(0.,area.top(),w,h-area.top());
            keepsakes(&p,scene);
            let cy=scene.center().y;
            let x=if w>820.{42.}else{32.};
            let size=(w*0.027).min(30.);
            let title=FontId::new(size,FontFamily::Name("keeps".into()));
            p.text(pos2(x,cy-33.),Align2::LEFT_CENTER,crate::brand::TAGLINE,title,INK);
            label(&p,pos2(x,cy+4.),tr("캡처한 화면은 앱을 종료하기 전까지 여기서 다시 열 수 있어요.", "Reopen your captures here until you quit the app."),if w<820.{12.5}else{14.},false,TEXT);
            label(&p,pos2(x,cy+32.),crate::brand::BYLINE,13.,true,DEEP);
            label(&p,pos2(x,cy+52.),crate::brand::PROJECT,13.,false,TEXT);
            if w<828. {
                label(&p,pos2(x+194.,cy+32.),tr("Windows용", "Windows"),13.,true,TEXT);
            }
        }else{
            panel(&p,area,14,PAPER,EDGE);
            let cols=((area.width()-12.)/154.).floor() as usize;
            let tw=(area.width()-16.)/cols as f32;
            ui.scope_builder(UiBuilder::new().max_rect(area.shrink(8.)),|ui|{
                ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
                    let origin=ui.min_rect().min;
                    ui.set_min_height(self.docs.len().div_ceil(cols) as f32*143.);
                    let p=ui.painter().clone();
                    for (i,d) in self.docs.iter().enumerate(){
                        let r=box_at(origin.x+tw*(i%cols) as f32+3.,origin.y+143.*(i/cols) as f32+3.,tw-10.,134.);
                        let a=hit(ui,r);
                        panel(&p,r,10,if a.hovered(){PALE}else{BG},if a.hovered(){BRAND}else{EDGE});
                        let s=d.size();
                        let size=s*((r.width()-16.)/s.x).min(88./s.y);
                        p.image(d.thumb.id(),Rect::from_center_size(r.center()-vec2(0.,15.),size),UV,Color32::WHITE);
                        let bottom=pos2(r.left()+8.,r.bottom()-17.);
                        label(&p,bottom,&d.time,12.,true,TEXT);
                        label(&p,bottom+vec2(61.,0.),if d.saved{tr("저장됨", "Saved")}else{d.title()},11.,false,SUB);
                        if a.clicked(){self.action=Action::Select(i);}
                        if btn(ui,box_at(r.right()-27.,r.top()+3.,24.,24.),"×",false){self.action=Action::Popup(Popup::Remove(i));}
                    }
                });
            });
        }
    }

    fn editor(&mut self,ui:&mut Ui,i:usize,w:f32,h:f32){
        let p=ui.painter().clone();
        if btn(ui,box_at(18.,72.,78.,36.),tr("‹  목록", "‹  Back"),false){self.action=Action::Home;}
        let doc=&self.docs[i];let size=doc.size();
        label(&p,pos2(110.,89.),format!("{}   {} × {}",doc.title(),size.x,size.y),15.,true,INK);
        if btn(ui,box_at(w-326.,72.,92.,36.),tr("새 캡처", "Capture"),false){self.action=Action::Capture(Mode::Area);}
        if btn(ui,box_at(w-224.,72.,85.,36.),tr("복사", "Copy"),false){self.action=Action::Copy;}
        if btn(ui,box_at(w-129.,72.,108.,36.),tr("PNG 저장", "Save PNG"),true){self.action=Action::Save;}
        let l=(w-621.)/2.;
        card(&p,box_at(l-10.,122.,641.,52.),13,PAPER,EDGE);
        for split in [170.,368.,504.]{p.vline(l+split,135. ..=161.,(1.,EDGE));}
        for (idx,(tool,name)) in [(Tool::Pan,tr("화면 이동 (H)", "Pan (H)")),(Tool::Pen,tr("펜 (P)", "Pen (P)")),(Tool::Rectangle,tr("사각형 (R)", "Rectangle (R)")),(Tool::Arrow,tr("화살표 (A)", "Arrow (A)"))].into_iter().enumerate(){
            let c=pos2(l+18.+idx as f32*42.,148.);
            let a=hit(ui,center(c,36.,36.)).on_hover_text(name);
            let chosen=self.tool==tool;
            if chosen||a.hovered(){p.rect_filled(a.rect,8,if chosen{BRAND}else{PALE});}
            symbol(&p,c,21.,tool.icon(),if chosen{TINT}else{TEXT});
            if a.clicked(){self.tool=tool;}
        }

        for (ix,col) in COLORS.into_iter().enumerate(){
            let c=pos2(l+198.+30.*ix as f32,148.);
            if hit(ui,center(c,28.,34.)).clicked(){self.color=ix;}
            p.circle_filled(c,9.,col);
            p.circle_stroke(c,9.,(1.,alpha(INK,92)));
            if self.color==ix{p.circle_stroke(c,12.,(1.5,INK));}
        }
        if btn(ui,box_at(l+383.,131.,74.,34.),&format!("{} px",self.width),false){self.width=match self.width as u32{2=>4.,4=>8.,8=>14.,_=>2.};}
        for (idx,(icon,on)) in [(Icon::Undo,!doc.marks.is_empty()),(Icon::Redo,!doc.redo.is_empty())].into_iter().enumerate(){
            let c=pos2(l+549.+42.*idx as f32,148.);
            let a=hit(ui,center(c,36.,36.)).on_hover_text(if idx==0{tr("실행 취소", "Undo")}else{tr("다시 실행", "Redo")});
            if a.hovered()&&on{p.rect_filled(a.rect,7,PALE);}
            symbol(&p,c,21.,icon,if on{INK}else{EDGE});
            if a.clicked()&&on{self.action=Action::Undo(idx==1);}
        }
        let r=box_at(20.,191.,w-40.,h-253.);
        panel(&p,r,10,BAR,EDGE);
        let body=r.shrink(14.);
        let fit=(body.width()/size.x).min(body.height()/size.y).min(1.);
        self.navigation.prepare(body,size,doc.starts_at_top(),&mut self.zoom,&mut self.pan);
        let scale=self.zoom.unwrap_or(fit);
        let hand=self.tool==Tool::Pan;
        let a=self.navigation.interact(ui,body,size*scale,&mut self.pan,hand,self.dragging.is_some());
        let target=Rect::from_center_size(body.center()+self.pan,size*scale);
        let clip=body.intersect(target);
        let brush=p.with_clip_rect(clip);
        canvas::Preview::paint(&mut self.view,&brush,doc,target,scale);
        let cursor=ui.input(|i|i.pointer.interact_pos());
        let position=|v:Pos2|((v-target.min)/scale).clamp(Vec2::ZERO,size-vec2(0.01,0.01)).to_pos2();
        if let Some(q)=cursor{
            if !hand && !self.navigation.busy() && a.hovered() && clip.contains(q)
                && ui.input(|i|i.pointer.primary_pressed()) {
                self.dragging=Some(Mark{tool:self.tool,color:COLORS[self.color],width:self.width,points:vec![position(q)]});
            }
            if let Some(m)=self.dragging.as_mut(){
                m.extend(position(q));m.preview(&brush,target.min,scale);
            }
        }
        if let Some(q) = cursor.filter(|_| a.hovered() && self.dragging.is_none() && !self.navigation.busy()) {
            let steps = ui.input(|i| self.wheel.steps(&i.events));
            if steps != 0 {
                let next = (scale * 1.2_f32.powi(steps)).clamp(fit.min(0.1), 8.);
                self.pan = q - r.center() - (q - target.center()) * (next / scale);
                self.zoom = Some(next);
                ui.ctx().request_repaint();
            }
        } else {
            self.wheel = WheelZoom::default();
        }

        if ui.input(|i|i.pointer.primary_released()){
            if let Some(m)=self.dragging.take().filter(|m|m.valid()){
                self.docs[i].add(m);
                self.refresh(ui.ctx());
                ui.ctx().request_repaint();
            }
        }
        if !ui.input(|i|i.pointer.primary_down()){self.dragging=None;}
        label(&p,pos2(26.,h-32.),tr("휠 돌려 확대·축소   /   휠 누른 채 끌어 이동   /   Esc 목록", "Wheel to zoom   /   Middle-drag to pan   /   Esc to go back"),13.,false,SUB);
        let fit_label=tr_format!("{:.0}%   맞춤", "{:.0}%   Fit",scale*100.);
        let smaller=zoom_btn(ui,box_at(w-256.,h-48.,40.,32.),false);
        let reset=btn(ui,box_at(w-210.,h-48.,140.,32.),&fit_label,false);
        let larger=zoom_btn(ui,box_at(w-64.,h-48.,40.,32.),true);
        if reset {self.zoom=None;self.pan=Vec2::ZERO;}
        else if smaller || larger {
            // Keep the same part of a long page in view, not the image midpoint.
            let next=if smaller{(scale/1.25).max(fit.min(0.1))}else{(scale*1.25).min(8.)};
            self.pan*=next/scale;
            self.zoom=Some(next);
        }
    }
    fn check_microphone(&mut self,ctx:&Context){
        if self.mic_check.is_some(){return;}
        let (tx,rx)=std::sync::mpsc::channel();
        self.mic_check=Some(rx);
        self.mic_status=None;
        let ctx=ctx.clone();
        let _=std::thread::Builder::new().name(format!("{} mic check",crate::brand::NAME)).spawn(move||{
            let _=tx.send(crate::movie::probe_mic());
            ctx.request_repaint();
        });
    }
    fn sound_check_done(&mut self){
        use std::sync::mpsc::TryRecvError;
        if let Some(rx)=&self.mic_check{
            let result=match rx.try_recv(){
                Err(TryRecvError::Empty)=>return,
                Err(TryRecvError::Disconnected)=>Err(tr("마이크 상태를 확인하지 못했어요.", "Could not check the microphone.").into()),
                Ok(r)=>r
            };
            self.options.mic=result.is_ok();
            self.mic_status=Some(result);
            self.mic_check=None;
        }
    }
    fn save_options(&mut self,prefs:Prefs){
        if let Some(res)=&self.res{
            if prefs==res.prefs.get(){return;}
            if let Err(e)=res.configure(prefs){
                self.apply_controls(res.prefs.get());
                self.toast(e,true);
            }
        }
    }
    fn folders(&self)->Folders {
        self.res.as_ref().map(|r|r.folders.borrow().clone()).unwrap_or_default()
    }
    fn manage_folder(&mut self,kind:Kind,action:FolderAction)->Result<(),String>{
        let Some(res)=self.res.as_ref() else{return Ok(())};
        let mut next=self.folders();
        let current=match kind{
            Kind::Photo=>next.photo.clone(),
            Kind::AutoPhoto=>next.auto_path().ok(),
            Kind::Video=>next.video_path().ok(),
        };
        if action==FolderAction::Open{
            if kind==Kind::Photo && current.is_none(){
                if let Some(dir)=self.last_photo_dir.as_ref().filter(|p|p.is_dir()){return recorder::show_folder(dir);}
                let pictures=folders::known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Pictures,
                    tr("Windows 사진 폴더를 찾을 수 없어요.", "Windows Pictures folder not found."))?;
                return recorder::show_folder(&pictures);
            }
            if let Some(dir)=current{return recorder::show_folder(&dir);}
            return Err(tr("저장 폴더가 없어요.", "No folder selected.").into());
        }
        if kind==Kind::Video && res.recording(){
            return Err(tr("녹화를 마친 뒤 저장 폴더를 바꾸세요.", "Finish recording before changing folders.").into());
        }
        let target=if action==FolderAction::Reset{None}else{
            let Some(path)=folders::choose(self.owner,kind,current.as_deref())? else{return Ok(())};
            Some(path)
        };
        match kind{
            Kind::Photo=>next.photo=target,
            Kind::AutoPhoto=>next.auto_photo=target,
            Kind::Video=>next.video=target,
        }
        res.set_folders(next)?;
        self.notice=None;
        Ok(())
    }
    fn folder_row(&mut self,ui:&mut Ui,x:f32,y:f32,kind:Kind){
        let dirs=self.folders();
        let (title,custom,default)=match kind{
            Kind::Photo=>(tr("사진 저장 폴더 (Ctrl + S)","Screenshot folder (Ctrl + S)"),dirs.photo,tr("저장할 때마다 묻기","Ask each time")),
            Kind::AutoPhoto=>(tr("사진 자동 저장 폴더","Auto-save folder"),dirs.auto_photo,tr("사진 / Click for Keeps","Pictures / Click for Keeps")),
            Kind::Video=>(tr("동영상 저장 폴더","Recording folder"),dirs.video,tr("동영상 / Click for Keeps","Videos / Click for Keeps")),
        };
        label(ui.painter(),pos2(x,y),title,15.,true,TEXT);
        let path=custom.as_deref().map(|p|p.to_string_lossy()).unwrap_or_else(||default.into());
        let line=box_at(x,y+17.,486.,25.);
        label(ui.painter(),line.left_center(),fit_text(ui.painter(),&path,480.,13.5,false),13.5,false,SUB);
        ui.interact(line,ui.id().with(("folder",kind as u8)),Sense::hover()).on_hover_text(path.as_ref());
        if (kind!=Kind::Photo || custom.is_some()) && btn(ui,box_at(x+226.,y-15.,70.,30.),tr("열기","Open"),false){
            self.action=Action::Folder(kind,FolderAction::Open);
        }
        if kind==Kind::Video && self.res.as_ref().is_some_and(|res|res.recording()){return;}
        if custom.is_some() && btn(ui,box_at(x+304.,y-15.,75.,30.),tr("기본값","Reset"),false){
            self.action=Action::Folder(kind,FolderAction::Reset);
        }
        if btn(ui,box_at(x+387.,y-15.,99.,30.),tr("폴더 선택","Browse…"),false){
            self.action=Action::Folder(kind,FolderAction::Choose);
        }
    }
    fn show_video_folder(&mut self){
        if let Err(e)=self.folders().video_path().and_then(|p|recorder::show_folder(&p)){self.toast(e,true);}
    }
    // Remote viewers can see this guide before recording and while paused.
    fn control_card(&self,p:&Painter,area:Rect,stage:Option<Stage>,mode:Option<Mode>,
                    size:Option<(u32,u32)>,shortcut:Option<&str>,pause_key:Option<&str>)->Rect{
        let ready=stage==Some(Stage::Ready);
        let paused=stage==Some(Stage::Paused);
        let full=(ready || paused) && mode==Some(Mode::Full);
        let running=matches!(stage,Some(Stage::Recording|Stage::Paused));
        let r=center(area.center(),538.,if full{405.}else{266.});
        card(p,r,16,PAPER,EDGE);
        let (x,y)=(r.left()+26.,r.top());
        let title=match stage{
            Some(Stage::Ready) if full=>tr("전체 화면 녹화 준비", "Full-screen recording"),
            Some(Stage::Ready)=>tr("범위 선택 완료", "Area selected"),
            Some(Stage::Recording)=>tr("화면 녹화 중", "Recording"),
            Some(Stage::Paused)=>tr("일시 정지 중", "Paused"),
            Some(Stage::Saving)=>tr("동영상 저장 중", "Saving video"),
            _=>tr("녹화 준비 중", "Preparing to record"),
        };
        p.circle_filled(pos2(x+7.,y+36.),6.,if ready{SUCCESS}else if paused{rgb(245,181,66)}else{RED});
        label(p,pos2(x+24.,y+36.),title,20.,true,INK);
        if let Some((w,h))=size{
            txt(p,pos2(x+486.,y+36.),Align2::RIGHT_CENTER,format!("{w} × {h} px"),16.,true,TEXT);
        }
        p.hline(r.x_range().shrink(26.),y+65.,(1.,EDGE));
        if full{
            let banner=box_at(x,y+83.,486.,114.);
            panel(p,banner,12,TINT,PALE);
            let (key,help)=match shortcut{
                Some(key)=>(key,tr("녹화 중 이 키를 누르면 녹화가 끝나고 저장돼요.", "During recording, press this to stop and save.")),
                None=>(tr("종료 단축키 없음", "No stop shortcut"),
                    tr("작업 표시줄에서 녹화 제어를 열고 ‘저장 종료’를 누르세요.", "Open controls on the taskbar and click Stop & save.")),
            };
            let c=banner.center();
            mid(p,c-vec2(0.,18.),key,32.,true,BRAND);
            mid(p,c+vec2(0.,25.),help,17.,true,INK);
            let pause=match pause_key{
                Some(k)=>tr_format!("일시 정지 · 계속 녹화     {k}", "Pause / resume     {k}"),
                None=>tr("일시 정지 · 계속 녹화는 작업 표시줄의 녹화 제어에서", "Pause or resume via recording controls on the taskbar").into()
            };
            label(p,pos2(x,y+221.),&pause,16.,true,INK);
            label(p,pos2(x,y+249.),tr("원격 화면에서는 녹화 전과 일시 정지 중에만 안내가 보여요.",
                "Remote desktop shows the guide only before recording or on pause."),14.,false,SUB);
        }
        let y=y+if full{181.}else{0.};
        let sound=self.sound_label();
        let hint=if full && paused{tr("‘계속 녹화’를 누르면 안내를 영상에서 제외하고 다시 녹화해요.", "Resume keeps the controls out of the video.")}
            else if full{tr("‘녹화 시작’을 누르면 모든 모니터가 바로 녹화돼요.", "Start recording captures all displays immediately.")}
            else if ready{tr("아직 녹화 전이에요. 시작하면 이 창은 숨겨져요.", "Recording has not started. This window hides when you start.")}
            else if running{tr("저장 종료를 누르면 동영상 폴더에 MP4로 저장해요.", "Click Stop & save to save an MP4 in Videos.")}
            else{tr("잠시만 기다려 주세요.", "Please wait…")};
        label(p,pos2(x,y+93.),hint,15.,true,TEXT);
        label(p,pos2(x,y+124.),tr_format!("{sound}    ·    초당 {}장    ·    포인터 {}", "{sound}    ·    {} fps    ·    Pointer {}",self.options.fps,if self.options.cursor{tr("포함", "on")}else{tr("제외", "off")}),14.,false,SUB);
        if ready && !full{
            label(p,pos2(x,y+157.),tr("‘작게 보기’에서 크기 표시를 끌면 이동하고, 테두리를 끌면 크기가 바뀌어요.", "In Mini view, drag the size tag to move or the edges to resize."),13.,false,SUB);
        }
        r
    }
    fn control_modal(&mut self,ui:&mut Ui,area:Rect){
        let Some(res)=self.res.clone() else{return;};
        let stage=res.stage();
        let ready=stage==Some(Stage::Ready);
        let running=matches!(stage,Some(Stage::Recording|Stage::Paused));
        ui.ctx().request_repaint_after(Duration::from_millis(150));
        let p=ui.painter().clone();
        let key=self.record_toggle_key();
        let pause=self.record_pause_key();
        let r=self.control_card(&p,area,stage,res.record_mode(),res.record_size(),key.as_deref(),pause.as_deref());
        let (x,y)=(r.left()+26.,r.bottom()-68.);
        if ready||running{
            if btn(ui,box_at(x,y,114.,42.),tr("작게 보기", "Mini view"),false){
                self.popup=None;res.hide();
            }
            if btn(ui,box_at(x+154.,y,135.,42.),if ready{tr("준비 취소", "Cancel")}else if stage==Some(Stage::Paused){tr("계속 녹화", "Resume")}else{tr("일시 정지", "Pause")},false){
                res.command(if ready{Command::Stop}else{Command::Pause});
            }
            let button=box_at(x+300.,y,186.,42.);
            let hit=hit(ui,button);
            p.rect_filled(button,9,if ready{if hit.hovered(){DEEP}else{BRAND}}else if hit.hovered(){rgb(192,54,67)}else{ALERT});
            mid(&p,button.center(),if ready{tr("녹화 시작", "Start recording")}else{tr("저장 종료", "Stop & save")},16.,true,if ready{TINT}else{INK});
            if hit.clicked(){
                if ready{self.popup=None;res.hide();}
                res.command(if ready{Command::Toggle}else{Command::Stop});
            }
        }
    }
    fn record_options(&mut self,ui:&mut Ui,x:f32,y:f32)->bool{
        let p=ui.painter().clone();
        txt(&p,pos2(x+486.,y+35.),Align2::RIGHT_CENTER,tr("MP4  ·  최대 1080p", "MP4  ·  Up to 1080p"),13.,true,SUB);
        label(&p,pos2(x,y+92.),tr("녹화 범위", "Record"),14.,true,TEXT);
        for (i,(m,title)) in [(Mode::Area,tr("영역 지정", "Area")),(Mode::Window,tr("창 선택", "Window")),(Mode::Full,tr("전체 화면", "Full screen"))].into_iter().enumerate(){
            if btn(ui,box_at(x+99.+132.*i as f32,y+74.,123.,36.),title,self.options.mode==m){self.options.mode=m;}
        }
        let hint=match self.options.mode{
            Mode::Full=>tr("모든 모니터를 한꺼번에 녹화합니다. 범위 확인 후 시작하세요.", "Record all displays together. Check the area before you start."),
            Mode::Window=>tr("선택한 창의 위치를 고정해요. 앞에 겹치는 다른 창도 찍혀요.", "The area stays fixed. Anything covering the window is recorded too."),
            _=>tr("영역 선택 후 크기 표시를 끌어 옮기거나 테두리로 크기를 조절하세요.", "Select an area. Drag its size tag to move or the edges to resize."),
        };
        label(&p,pos2(x,y+132.),hint,13.,false,SUB);
        label(&p,pos2(x,y+179.),tr("녹화 대상", "Include"),14.,true,TEXT);
        for (i,(name,on)) in [(tr("PC 소리", "PC audio"),self.options.system),(tr("마이크", "Mic"),self.options.mic),(tr("포인터", "Pointer"),self.options.cursor)].into_iter().enumerate(){
            let title=format!("{name}   {}",if i==1 && self.mic_check.is_some(){tr("확인 중", "Checking")}else if on{tr("켬", "On")}else{tr("끔", "Off")});
            if btn(ui,box_at(x+99.+132.*i as f32,y+161.,123.,36.),&title,on){
                match i{
                    0=>self.options.system=!on,
                    1 if !on && self.res.is_some()=>self.check_microphone(ui.ctx()),
                    1=>{self.options.mic=!on;self.mic_status=None;}
                    _=>self.options.cursor=!on,
                }
            }
        }
        let (msg,c)=match &self.mic_status{
            Some(Err(e))=>(e.as_str(),RED),
            Some(Ok(()))=>(tr("입력 장치 확인 완료 · 녹화 시작 전까지 소리는 담지 않아요.", "Mic ready. No audio is captured until you start recording."),SUCCESS),
            None=>(tr("소리 설정은 다시 열어도 유지돼요. 녹화 시작 전에는 소리를 담지 않아요.", "Audio settings are saved. Audio capture starts with recording."),SUB),
        };
        label(&p,pos2(x,y+221.),msg,13.,false,c);
        label(&p,pos2(x,y+264.),tr("프레임 속도", "Frame rate"),14.,true,TEXT);
        for (i,fps) in [15,30].into_iter().enumerate(){
            if btn(ui,box_at(x+99.+132.*i as f32,y+246.,123.,36.),&tr_format!("초당 {fps}장", "{fps} fps"),self.options.fps==fps){self.options.fps=fps;}
        }
        let status=self.res.as_ref().map(|r|r.registered.get()).unwrap_or([true;resident::COUNT]);
        for i in 0..2{
            let k=resident::SHORTCUTS.len()+i;
            let key=self.prefs().label(k).unwrap_or_else(||tr("미지정", "Not set").into());
            let title=if status[k]{[tr("영역·시작·종료", "Select / Start / Stop"),tr("정지·계속", "Pause / Resume")][i]}else{tr("사용 안 함", "Off")};
            label(&p,pos2(x+i as f32*249.,y+316.),format!("{key}   {title}"),13.,true,if status[k]{TEXT}else{RED});
        }
        self.folder_row(ui,x,y+350.,Kind::Video);
        if let Some(name)=self.last_movie.as_ref().and_then(|p|p.file_name()){
            let recent=tr_format!("최근 녹화   {}", "Last video   {}",name.to_string_lossy());
            label(&p,pos2(x,y+403.),fit_text(&p,&recent,486.,13.,false),13.,false,SUB);
        }
        let next=match self.options.mode{Mode::Full=>tr("전체 화면 준비", "Review full screen"),Mode::Window=>tr("창 선택하기", "Select window"),_=>tr("영역 선택하기", "Select area")};
        if self.mic_check.is_some(){
            label(&p,pos2(x+320.,y+448.),tr("마이크 확인 중…", "Checking mic…"),14.,true,SUB);
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            false
        }else{
            btn(ui,box_at(x+311.,y+431.,175.,34.),next,true)
        }
    }
    fn settings_modal(&mut self,ui:&mut Ui,area:Rect,kind:Popup){
        let p=ui.painter().clone();
        let body=center(area.center(),698.,480.);
        card(&p,body,16,PAPER,EDGE);
        let r=box_at(body.left()+160.,body.top(),538.,480.);
        let (x,y)=(r.left()+26.,r.top());
        let left=body.left()+15.;
        p.rect_filled(box_at(body.left()+1.,y+1.,158.,478.),15,BG);
        p.vline(r.left(),body.y_range().shrink(14.),(1.,EDGE));
        label(&p,pos2(left+9.,y+35.),tr("설정", "Settings"),21.,true,INK);
        p.hline(left+5. ..=left+125.,y+294.,(1.,EDGE));
        logo(&p,pos2(left+18.,y+318.),24.);
        wordmark(&p,pos2(left+6.,y+346.),16.,INK);
        label(&p,pos2(left+6.,y+366.),format!("{} {}",tr("개발:","By"),crate::brand::AUTHOR),13.,true,TEXT);
        label(&p,pos2(left+6.,y+388.),crate::brand::TEAM,13.,true,DEEP);
        label(&p,pos2(left+39.,y+318.),tr("Windows용", "Windows"),13.,true,DEEP);
        label(&p,pos2(left+6.,y+410.),format!("{} {}",tr("버전","Version"),env!("CARGO_PKG_VERSION")),12.5,false,SUB);
        for (i,(page,title)) in [(Popup::General,tr("일반", "General")),(Popup::CaptureSettings,tr("캡처", "Capture")),(Popup::Record,tr("화면 녹화", "Recording")),(Popup::Shortcuts,tr("단축키", "Shortcuts"))].into_iter().enumerate(){
            let tab=box_at(left,y+77.+i as f32*50.,130.,42.);
            let hover=hit(ui,tab);
            if kind==page||hover.hovered(){p.rect_filled(tab,9,if page==kind{PALE}else{RAISED});}
            label(&p,tab.left_center()+vec2(16.,0.),title,15.,true,if kind==page{BRAND}else{TEXT});
            if page==kind{label(&p,pos2(x,y+35.),title,20.,true,INK);}
            if hover.clicked(){self.popup=Some(page);self.notice=None;}
        }
        let live=self.res.as_ref().is_some_and(|r|r.recording());
        if !live && btn(ui,box_at(left,y+431.,130.,34.),tr("앱 종료", "Quit app"),false){self.popup=None;self.action=Action::Exit;}
        let pref=self.prefs();
        let mut next=pref;
        let mut go=false;
        let mut close_x=385.;
        match kind{
            Popup::General=>{
                label(&p,pos2(x,y+75.),tr("표시 언어","Language"),15.,true,TEXT);
                for (lang,name,offset,width) in [
                    (Language::System,tr("시스템 설정 따르기","Use system language"),108.,166.),
                    (Language::Korean,"한국어",282.,98.),
                    (Language::English,"English",388.,98.),
                ]{
                    if btn(ui,box_at(x+offset,y+58.,width,34.),name,pref.language==lang){
                        next.language=lang;
                    }
                }
                p.hline(r.x_range().shrink(26.),y+105.,(1.,EDGE));
                label(&p,pos2(x,y+125.),tr("닫기 버튼 동작", "On close"),15.,true,TEXT);
                if btn(ui,box_at(x,y+150.,230.,39.),tr("알림 영역에서 계속 실행", "Keep running in tray"),pref.background){next.background=true;}
                if btn(ui,box_at(x+242.,y+150.,244.,39.),tr("앱 완전히 종료", "Quit the app"),!pref.background){next.background=false;}
                label(&p,pos2(x,y+216.),if pref.background{tr("다시 열려면 시계 옆의 C 모양 아이콘을 누르세요.", "Click the C icon by the clock to reopen the app.")}else{tr("앱을 종료하면 전역 단축키도 꺼져요.", "Global shortcuts stop working when you quit.")},13.5,false,SUB);
                p.hline(r.x_range().shrink(26.),y+239.,(1.,EDGE));
                let live=self.res.is_some();
                let startup=self.startup.get_or_insert_with(||if live{crate::startup::registration(None)}else{Ok(false)}).clone();
                label(&p,pos2(x,y+273.),tr("Windows 로그인 시 자동 시작","Start with Windows"),15.,true,TEXT);
                for (i,(enabled,name)) in [(true,tr("켜기","On")),(false,tr("끄기","Off"))].into_iter().enumerate(){
                    let selected=startup==Ok(enabled);
                    if btn(ui,box_at(x+215.+140.*i as f32,y+256.,132.,34.),name,selected) && live && !selected{
                        match crate::startup::registration(Some(enabled)){
                            Ok(value)=>self.startup=Some(Ok(value)),
                            Err(msg)=>{self.toast(msg,true);self.startup=None;}
                        }
                        ui.ctx().request_repaint();
                    }
                }
                let hint=startup.as_ref().err().map(String::as_str).unwrap_or(tr("켜면 로그인할 때 알림 영역에서 대기해요.", "When enabled, the app starts in the tray at sign-in."));
                label(&p,pos2(x,y+315.),hint,13.5,false,SUB);
                p.hline(r.x_range().shrink(26.),y+339.,(1.,EDGE));
                if btn(ui,box_at(x,y+357.,180.,34.),tr("저작권 및 라이선스", "Credits & licenses"),false){
                    self.popup=Some(Popup::Notices);
                }
            }
            Popup::CaptureSettings=>{
                label(&p,pos2(x,y+58.),tr("캡처 직후","After capture"),15.,true,TEXT);
                for (i,(copy,save)) in [(true,false),(true,true),(false,true),(false,false)].into_iter().enumerate(){
                    let selected=(pref.auto_copy,pref.auto_save)==(copy,save);
                    if btn(ui,box_at(x+123.5*i as f32,y+73.,115.5,34.),capture_output(copy,save).0,selected){
                        next.auto_copy=copy;
                        next.auto_save=save;
                    }
                }
                label(&p,pos2(x,y+121.),capture_output(pref.auto_copy,pref.auto_save).1,13.5,false,SUB);
                self.folder_row(ui,x,y+154.,Kind::AutoPhoto);
                self.folder_row(ui,x,y+211.,Kind::Photo);
                p.hline(r.x_range().shrink(26.),y+258.,(1.,EDGE));
                label(&p,pos2(x,y+281.),tr("마우스 커서","Mouse cursor"),15.,true,TEXT);
                for (i,(enabled,title)) in [(false,tr("제외","Exclude")),(true,tr("포함","Include"))].into_iter().enumerate(){
                    if btn(ui,box_at(x+117.+94.*i as f32,y+265.,87.,32.),title,pref.photo_cursor==enabled){next.photo_cursor=enabled;}
                }
                label(&p,pos2(x+310.,y+281.),tr("선택 십자선은 제외돼요","No selection crosshair"),13.,false,SUB);
                label(&p,pos2(x,y+321.),tr("캡처 타이머", "Capture timer"),15.,true,TEXT);
                for (i,(seconds,title)) in [(0,tr("없음", "None")),(3,tr("3초", "3 s")),(5,tr("5초", "5 s")),(10,tr("10초", "10 s"))].into_iter().enumerate(){
                    if btn(ui,box_at(x+117.+94.*i as f32,y+305.,87.,32.),title,self.delay==seconds){self.delay=seconds;}
                }
                label(&p,pos2(x,y+353.),tr("버튼을 누른 뒤 메뉴를 열 시간을 줘요. 단축키는 바로 시작해요.", "Time to open a menu after clicking Capture. Shortcuts skip the timer."),13.,false,SUB);
                label(&p,pos2(x,y+389.),tr("크기 지정 기본값", "Default size"),15.,true,TEXT);
                for j in 0..2{
                    let l=x+117.+190.*j as f32;
                    label(&p,pos2(l,y+389.),[tr("가로", "Width"),tr("세로", "Height")][j],14.,false,SUB);
                    ui.put(box_at(l+51.,y+371.,128.,36.),DragValue::new(&mut self.fixed[j]).range(1..=32768).speed(1.).suffix(" px"));
                }
            }
            Popup::Record if live=>{
                label(&p,pos2(x,y+103.),tr("준비나 녹화가 끝난 뒤 설정을 바꿀 수 있어요.", "Finish recording or cancel setup to change these settings."),15.,false,TEXT);
                if btn(ui,box_at(x,y+150.,176.,38.),tr("녹화 제어로 돌아가기", "Back to controls"),true){self.popup=Some(Popup::Control);}
                self.folder_row(ui,x,y+236.,Kind::Video);
            }
            Popup::Record=>{
                go=self.record_options(ui,x,y);
                close_x=199.;
            }
            Popup::Shortcuts=>{
            let prefs=self.prefs();
            let status=self.res.as_ref().map(|v|v.registered.get()).unwrap_or([true;resident::COUNT]);
            let conflict=(0..resident::COUNT).any(|i|prefs.keys[i].is_some()&&!status[i]);
            let (hint,color)=if let Some(err)=self.key_error.as_deref(){(err,RED)}
                else if self.key_slot.is_some(){(tr("새 키를 누르세요.     Esc  취소      Delete  단축키 해제", "Press a new key combination.    Esc  Cancel     Delete  Clear"),BRAND)}
                else if conflict{(tr("빨간 키는 등록되지 않았어요. 클릭해 다른 키를 지정하세요.", "Red shortcuts are unavailable. Click one to assign a different key."),RED)}
                else{(tr("기능을 클릭하고 원하는 키 조합을 누르세요.", "Click an action, then press the keys you want to use."),SUB)};
            label(&p,pos2(x,y+67.),hint,13.5,false,color);
            let changed=prefs.keys!=Prefs::default().keys;
            if changed||conflict{
                let title=if changed{tr("기본값 복원", "Reset defaults")}else{tr("다시 등록", "Retry")};
                if btn(ui,box_at(x+377.,y+18.,109.,32.),title,false){
                    self.key_slot=None;
                    if let Some(res)=&self.res{
                        self.key_error=res.configure(Prefs{keys:Prefs::default().keys,..prefs}).err();
                    }
                }
            }
            self.shortcut_cards(ui, pos2(x,y), prefs, status);
            }
            _=>unreachable!(),
        }
        if next!=pref{self.save_options(next);}
        p.hline(r.x_range().shrink(26.),y+419.,(1.,EDGE));
        if kind!=Popup::Record{
            label(&p,pos2(x,y+448.),tr("변경 사항은 자동 저장됩니다.", "Changes are saved automatically."),13.,false,SUB);
        }
        if btn(ui,box_at(x+close_x,y+431.,101.,34.),tr("닫기", "Close"),kind!=Popup::Record){self.popup=None;}
        if go{self.action=Action::Prepare(self.options.mode);}
    }
    fn shortcut_cards(&mut self,ui:&mut Ui,origin:Pos2,prefs:Prefs,status:[bool;resident::COUNT]){
        let p=ui.painter().clone();
        for (offset,title,color) in [(102.,tr("캡처","Capture"),BRAND),(305.,tr("녹화","Record"),RED)]{
            let at=origin+vec2(0.,offset);
            let heading=p.text(at,Align2::LEFT_CENTER,title,font(13.,true),color);
            p.hline(heading.right()+12. ..=origin.x+486.,at.y,(1.,EDGE));
        }
        // Home order is visual only. Keep the disk and WM_HOTKEY slots stable.
        let mut card=|slot:usize,r:Rect,icon:Option<Icon>|{
            let active=self.key_slot==Some(slot);
            let failed=prefs.keys[slot].is_some()&&!status[slot];
            let h=hit(ui,r);
            let (fill,border,ink)=if active{(TINT,BRAND,BRAND)}
                else if failed{(DANGER,alpha(RED,140),RED)}
                else if h.hovered(){(PALE,BRAND,BRAND)}
                else{(BG,EDGE,if prefs.keys[slot].is_some(){INK}else{SUB})};
            panel(&p,r,10,fill,border);
            let mark=r.min+vec2(20.,21.);
            if let Some(icon)=icon{
                symbol(&p,mark,17.,icon,BRAND);
            }else if slot==resident::SHORTCUTS.len(){
                p.circle_filled(mark,5.,CORAL);
            }else{
                for dx in [-3.,3.]{p.rect_filled(center(mark+vec2(dx,0.),3.,11.),1,CORAL);}
            }
            label(&p,mark+vec2(16.,0.),resident::action_name(slot),14.,true,TEXT);
            let cap=r.shrink(7.).with_min_y(r.top()+38.);
            p.rect_filled(cap,6,if active{BRAND}else if failed{alpha(RED,24)}else{RAISED});
            let text=if active{tr("키 입력 대기 중…","Press keys…").into()}
                else{prefs.label(slot).unwrap_or_else(||tr("지정 안 함","Not set").into())};
            let width=p.layout_no_wrap(text.clone(),font(13.5,true),ink).size().x;
            let size=13.5*((cap.width()-6.)/width).min(1.);
            mid(&p,cap.center(),text,size,true,if active{TINT}else{ink});
            if h.clicked(){
                self.key_slot=if active{None}else{Some(slot)};
                self.key_error=None;
                ui.ctx().request_repaint();
            }
        };
        let modes=[(Mode::Area,Icon::Area),(Mode::Window,Icon::Window),(Mode::Full,Icon::Full),
            (Mode::Unit,Icon::Element),(Mode::Fixed(0,0),Icon::Fixed),(Mode::Scroll,Icon::Scroll)];
        for (i,(mode,icon)) in modes.into_iter().enumerate(){
            let slot=resident::SHORTCUTS.iter().position(|&(m,_)|m==mode).unwrap();
            let pos=origin+vec2((i%3) as f32*165.,120.+(i/3) as f32*87.);
            card(slot,Rect::from_min_size(pos,vec2(156.,78.)),Some(icon));
        }
        for i in 0..resident::REC_KEYS.len(){
            let pos=origin+vec2(i as f32*248.,323.);
            card(resident::SHORTCUTS.len()+i,Rect::from_min_size(pos,vec2(238.,78.)),None);
        }
    }
    fn notices(&mut self,ui:&mut Ui,area:Rect){
        // Index only on first use. Painting all license pages on every
        // frame would make scrolling needlessly expensive.
        static LINES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
        let lines=LINES.get_or_init(||concat!(
            "Click for Keeps · GNU GPL version 3 only (GPL-3.0-only)\n",
            "Free software, provided without warranty. Full terms follow the third-party notices.\n",
            "이 프로그램은 GNU GPL 버전 3으로 배포되며 보증이 없습니다. 외부 고지 뒤에 라이선스 전문이 있습니다.\n\n",
            include_str!("THIRD-PARTY-NOTICES.txt"), "\n\n", include_str!("../LICENSE")
        ).lines().collect());
        let p=ui.painter().clone();
        let r=center(area.center(),(area.width()-40.).min(824.),(area.height()-24.).min(670.));
        card(&p,r,16,PAPER,EDGE);
        let x=r.left()+22.;
        label(&p,pos2(x,r.top()+30.),tr("저작권 및 라이선스", "Credits & licenses"),19.,true,INK);
        txt(&p,pos2(r.right()-22.,r.top()+30.),Align2::RIGHT_CENTER,
            crate::brand::PROJECT,13.,true,DEEP);
        let view=r.shrink2(vec2(18.,60.));
        panel(&p,view,9,BG,EDGE);
        ui.scope_builder(UiBuilder::new().max_rect(view.shrink(10.)),|ui|{
            ui.spacing_mut().item_spacing.y=2.;
            ScrollArea::both().id_salt("external-notices").auto_shrink([false,false])
                .show_rows(ui,18.,lines.len(),|ui,visible|{
                    for line in &lines[visible] {
                        let galley=ui.painter().layout_no_wrap((*line).to_owned(),font(14.,false),INK);
                        let (row,_)=ui.allocate_exact_size(vec2(galley.size().x.max(1.),18.),Sense::hover());
                        ui.painter().galley(row.left_top(),galley,INK);
                    }
                });
        });
        label(&p,pos2(x,r.bottom()-30.),tr("외부 구성요소별 고지입니다. 앱 전체에 적용되는 조건은 아닙니다.", "These notices apply to third-party components, not to the entire app."),13.,false,SUB);
        if btn(ui,box_at(r.right()-127.,r.bottom()-48.,108.,35.),tr("설정으로", "Settings"),true){self.popup=Some(Popup::General);}
    }
    fn modal(&mut self,ui:&mut Ui,kind:Popup,area:Rect){
        let p=ui.painter().clone();
        p.rect_filled(area,0,alpha(Color32::BLACK,154));
        if kind==Popup::Control{return self.control_modal(ui,area);}
        if kind==Popup::Notices{return self.notices(ui,area);}
        if kind.settings(){return self.settings_modal(ui,area,kind);}
        let r=center(area.center(),540.,224.);
        card(&p,r,16,PAPER,EDGE);
        let (x,y)=(r.min.x+26.,r.min.y);
        label(&p,pos2(x,y+35.),match kind{Popup::Exit=>tr("Click for Keeps를 완전히 종료할까요?", "Quit Click for Keeps?"),Popup::Remove(_)=>tr("최근 캡처에서 지울까요?", "Remove from recent captures?"),_=>tr("크기 지정  ·  픽셀", "Fixed size  ·  Pixels")},20.,true,INK);
        if kind==Popup::Fixed{
            for j in 0..2{
                let left=x+245.*j as f32;
                label(&p,pos2(left,y+85.),[tr("가로", "Width"),tr("세로", "Height")][j],15.,true,TEXT);
                ui.put(box_at(left+48.,y+67.,136.,36.),DragValue::new(&mut self.fixed[j]).range(1..=32768).speed(1.).suffix(" px"));
            }
            label(&p,pos2(x,y+128.),tr("숫자를 클릭해 입력하거나 좌우로 끌어 변경하세요.", "Click a value to type or drag left and right to change it."),13.,false,SUB);
            if btn(ui,box_at(x+253.,y+164.,102.,38.),tr("취소", "Cancel"),false){self.popup=None}
            if btn(ui,box_at(x+368.,y+164.,120.,38.),tr("위치 선택", "Set position"),true){
                self.action=Action::Capture(Mode::Fixed(self.fixed[0],self.fixed[1]));
                self.popup=None;
            }
            return;
        }else{
            label(&p,pos2(x,y+91.),if kind==Popup::Exit{tr("저장하지 않은 이미지와 최근 캡처가 모두 사라져요.", "All unsaved images and recent captures will be lost.")}else{tr("목록에서 이 이미지와 편집 기록을 지워요. 저장한 파일은 유지돼요.", "Remove this capture and its edits. Saved files will not change.")},15.,false,TEXT);
            if btn(ui,box_at(x+259.,y+156.,100.,40.),tr("취소", "Cancel"),false){self.popup=None;}
            if btn(ui,box_at(x+368.,y+156.,120.,40.),if kind==Popup::Exit{tr("종료", "Quit")}else{tr("목록에서 지우기", "Remove")},true){
                self.popup=None;
                if let Popup::Remove(i)=kind{self.docs.remove(i);}else{self.exit(ui.ctx());}
            }
        }
    }
    pub fn draw(&mut self,ctx:&Context,checking:bool){
        let editing_size=self.popup==Some(Popup::Fixed);
        if !checking{
            self.poll(ctx);
            if !self.exiting && ctx.input(|i|i.viewport().close_requested()){
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.popup=None;self.action=if self.prefs().background{Action::Hide}else{Action::Exit};
            }
            self.shortcuts(ctx);
        }
        CentralPanel::default().frame(Frame::NONE.fill(BG)).show(ctx,|ui|{
            let r=ui.max_rect();
            ui.add_enabled_ui(self.popup.is_none(),|ui|{
                self.top(ui,r.width());
                if let Some(i)=self.active{self.editor(ui,i,r.width(),r.height());}
                else{self.launcher(ui,r.width(),r.height(),checking);}
            });
            if let Some(kind)=self.popup{
                ui.scope_builder(UiBuilder::new().id_salt("modal").max_rect(r),|ui|self.modal(ui,kind,r));
            }
            if let Some((s,error,at))=&self.notice{
                let timeout=Duration::from_secs(if *error{6}else{3});
                if at.elapsed()<timeout{
                    let p=ui.painter();
                    let c=pos2(r.center().x,r.bottom()-37.);
                    let s=fit_text(p,s,r.width()-48.,14.,true);
                    let len=p.layout_no_wrap(s.clone(),font(14.,true),PAPER).size().x;
                    p.rect_filled(center(c,(len+40.).min(r.width()),38.),12,if *error{ALERT}else{DEEP});
                    mid(p,c,s,14.,true,if *error{INK}else{TINT});
                    ctx.request_repaint_after(timeout.saturating_sub(at.elapsed()));
                }else{self.notice=None;}
            }
        });
        if !checking{
            let action=std::mem::replace(&mut self.action,Action::None);
            // Persist on change even if a microphone check completed after closing Settings.
            if self.res.is_some(){
                let pref=self.prefs();
                if editing_size && self.popup.is_none() && !matches!(action,Action::Capture(Mode::Fixed(..))){
                    self.fixed=pref.fixed;
                }
                let mut next=self.controls(pref);
                if self.popup==Some(Popup::Fixed){next.fixed=pref.fixed;}
                if next!=pref{self.save_options(next);}
            }
            if let Some(res)=&self.res{res.blocked.set(self.popup.is_some()||self.dragging.is_some()||self.navigation.busy());}
            if let Err(msg)=self.handle(ctx,action){self.toast(msg,true);ctx.request_repaint();}
            if self.popup!=Some(Popup::Fixed){
                if let Some(res)=&self.res{res.cancel_size();}
            }
            if self.popup!=Some(Popup::Shortcuts){self.key_slot=None;self.key_error=None;}
            if self.popup!=Some(Popup::General){self.startup=None;}
            if let Some(res)=&self.res{
                res.learning.set(self.key_slot.is_some());
                res.area_shortcut.set(self.area_shortcut());
                if self.key_slot.is_none(){res.key_hit.set(None);}
            }
            if let Some(res)=&self.res{res.blocked.set(self.popup.is_some()||self.dragging.is_some()||self.navigation.busy());}
        }
    }
}
