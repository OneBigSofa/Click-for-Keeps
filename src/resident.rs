//! Hidden Win32 control window. Only explicit hotkeys and menu actions start a capture.
//! It runs on the GUI thread, including when the editor is minimized or hidden.
use crate::{document::{Mode,Tool},native,recorder::{self,Command,Stage}};
use eframe::egui::Context;
use crate::i18n::{self,Language,tr};
use crate::folders::Folders;
use std::{cell::{Cell,RefCell},mem::{size_of,zeroed},ptr::{null,null_mut},rc::{Rc,Weak},path::PathBuf,sync::mpsc::TryRecvError};
use windows_sys::Win32::{Foundation::*,System::LibraryLoader::GetModuleHandleW,UI::{WindowsAndMessaging::*,Input::KeyboardAndMouse::*,Shell::*}};

// Share the single-instance guard with older releases to avoid conflicting hotkeys.
const CLASS:&str="HanCut.Resident.Control.202612";
const TRAY:u32=WM_APP+7;
pub const FINISHED:u32=WM_APP+8;
const RAISE:u32=WM_APP+9;
const START_MINIMIZED:u32=WM_APP+12;
pub const REC_DONE:u32=WM_APP+10;
pub const REC_READY:u32=WM_APP+11;
pub const REC_KEYS:[((&str,&str),u8,Command);2]=[
    (("영역 지정·시작·종료","Select / Start / Stop"),b'R',Command::Toggle),
    (("일시 정지·계속","Pause / Resume"),b'P',Command::Pause),
];
const FIRST:i32=410;
const DEFAULT_MODS:u32=MOD_CONTROL|MOD_SHIFT;
pub const SHORTCUTS:[(Mode,u8);6]=[
    (Mode::Area,b'C'),(Mode::Window,b'W'),(Mode::Unit,b'D'),
    (Mode::Full,b'A'),(Mode::Scroll,b'S'),(Mode::Fixed(0,0),b'F'),
];
pub const COUNT:usize=SHORTCUTS.len()+REC_KEYS.len();
type Registrations=[bool;COUNT];
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
pub fn action_name(i:usize)->&'static str{
    // Keep the old slot and all later user-defined bindings in keys-v2.
    if let Some((Mode::Unit,_))=SHORTCUTS.get(i){return tr("영역 지정 (보조)", "Area (alternate)");}
    if let Some((mode,_))=SHORTCUTS.get(i){return mode.title();}
    let (ko,en)=REC_KEYS[i-SHORTCUTS.len()].0;
    tr(ko,en)
}

// Store exactly the WM_HOTKEY payload. Never reserve a bare letter or number.
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub struct Chord(u32);
impl Chord{
    fn mods(self)->u32{self.0&0xffff}
    fn vk(self)->u32{self.0>>16}
    fn new(vk:u32,mods:u32)->Option<Self>{
        if mods & !(MOD_SHIFT|MOD_ALT|MOD_CONTROL)!=0{return None;}
        let valid=match vk{
            48..=57|65..=90=>mods.count_ones()>=2,
            112..=122=>!(vk==112 && mods==0 || vk==115 && mods==MOD_ALT),
            _=>false,
        };
        valid.then_some(Self(vk<<16|mods))
    }
    pub fn input(key:eframe::egui::Key,m:eframe::egui::Modifiers)->Option<Self>{
        if m.mac_cmd{return None;}
        let name=key.name();
        let vk=if name.len()==1{name.as_bytes()[0] as u32}else{
            let f=name.strip_prefix('F')?.parse::<u32>().ok()?;
            if !(1..=11).contains(&f){return None;}
            VK_F1 as u32+f-1
        };
        let mods=(m.ctrl as u32*MOD_CONTROL)|(m.alt as u32*MOD_ALT)|(m.shift as u32*MOD_SHIFT);
        Self::new(vk,mods)
    }
    pub fn label(self)->String{
        let mut label=String::new();
        for (flag,name) in [(MOD_CONTROL,"Ctrl"),(MOD_SHIFT,"Shift"),(MOD_ALT,"Alt")]{
            if self.mods()&flag!=0{label.push_str(name);label.push_str(" + ");}
        }
        if self.vk()>=VK_F1 as u32{label.push_str(&format!("F{}",self.vk()-VK_F1 as u32+1))}
        else{label.push(self.vk() as u8 as char)}
        label
    }
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub struct Prefs{
    pub language:Language,
    pub keys:[Option<Chord>;COUNT],pub auto_copy:bool,pub auto_save:bool,pub background:bool,
    pub delay:u32,pub photo_cursor:bool,pub fixed:[i32;2],pub video:recorder::Options,
    pub tool:Tool,pub pen_color:usize,pub pen_width:u8,
}
impl Default for Prefs{
    fn default()->Self{
        let keys=std::array::from_fn(|i|{
            let letter=if i<SHORTCUTS.len(){SHORTCUTS[i].1}else{REC_KEYS[i-SHORTCUTS.len()].1};
            Chord::new(letter as u32,DEFAULT_MODS)
        });
        Self{language:Language::default(),keys,auto_copy:true,auto_save:false,background:true,delay:0,photo_cursor:false,fixed:[640,360],video:Default::default(),
            tool:Tool::Pen,pen_color:0,pen_width:4}
    }
}
impl Prefs{
    pub fn label(self,i:usize)->Option<String>{self.keys.get(i)?.map(Chord::label)}
    pub fn recording_key(self,registered:Registrations)->Option<Chord>{
        let slot=SHORTCUTS.len();
        self.keys[slot].filter(|_|registered[slot])
    }
    pub fn pause_key(self,registered:Registrations)->Option<Chord>{
        let slot=SHORTCUTS.len()+1;
        self.keys[slot].filter(|_|registered[slot])
    }
    fn resolve(self,registered:Registrations,id:WPARAM,keys:LPARAM)->Option<usize>{
        let i=id.checked_sub(FIRST as usize)?;
        let chord=(*self.keys.get(i)?)?;
        (registered[i]&&chord.0==keys as u32).then_some(i)
    }
    pub fn assign(mut self,i:usize,chord:Option<Chord>)->Result<Self,String>{
        if let Some(other)=chord.and_then(|key|self.keys.iter().position(|v|*v==Some(key))).filter(|&j|j!=i){
            return Err(tr_format!("‘{}’에서 쓰는 키예요. 다른 키를 눌러 주세요.", "Already used by ‘{}’. Choose another shortcut.",action_name(other)));
        }
        self.keys[i]=chord;
        Ok(self)
    }
    fn root()->Option<PathBuf>{std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p|p.is_absolute())}
    fn legacy(s:&str)->Self{
        let mut p=Self::default();
        let mut lines=s.lines();
        let group=lines.next().and_then(|s|s.parse::<usize>().ok()).unwrap_or(4);
        p.auto_copy=lines.next()==Some("copy");
        for (i,&(mode,_)) in SHORTCUTS.iter().enumerate(){
            p.keys[i]=match group{
                0..=2=>Mode::MODES.iter().position(|&m|m==mode).and_then(|n|Chord::new(VK_F1 as u32+(3*group+n) as u32,DEFAULT_MODS)),
                3=>None,_=>p.keys[i],
            };
        }
        let record=lines.next();
        for (i,&(_,letter,_)) in REC_KEYS.iter().enumerate(){
            p.keys[SHORTCUTS.len()+i]=match record{
                Some("alt")=>Chord::new(letter as u32,MOD_CONTROL|MOD_ALT),
                Some("off")=>None,None if group==3=>None,
                _=>Chord::new(letter as u32,DEFAULT_MODS),
            };
        }
        p
    }
    fn parse(s:&str)->Option<Self>{
        let mut lines=s.lines();
        let mut prefs=Self{keys:[None;COUNT],auto_copy:match lines.next()?{"copy"=>true,"edit"=>false,_=>return None},..Self::default()};
        for i in 0..COUNT{
            let raw=lines.next()?.parse::<u32>().ok()?;
            if raw!=0{
                let key=Chord::new(raw>>16,raw&0xffff)?;
                prefs=prefs.assign(i,Some(key)).ok()?;
            }
        }
        let rest:Vec<_>=lines.collect();
        if let ["options",background,delay,w,h,mode,fps,cursor,extra @ ..]=&rest[..]{
            prefs.background=*background!="0";
            prefs.delay=match *delay{"3"=>3,"5"=>5,"10"=>10,_=>0};
            let dim=|s:&str,fallback|s.parse::<i32>().ok().filter(|n|(1..=32768).contains(n)).unwrap_or(fallback);
            prefs.fixed=[dim(w,640),dim(h,360)];
            prefs.video.mode=match *mode{"window"=>Mode::Window,"full"=>Mode::Full,_=>Mode::Area};
            prefs.video.fps=if *fps=="15"{15}else{30};
            prefs.video.cursor=*cursor!="0";
            // Optional, tagged rows preserve both key-only and pre-audio settings.
            for row in extra{
                let fields:Vec<_>=row.split_ascii_whitespace().collect();
                match fields.as_slice(){
                    ["language",code]=>prefs.language=Language::parse(code),
                    ["auto-save",flag]=>prefs.auto_save=*flag=="1",
                    ["photo-cursor",flag]=>prefs.photo_cursor=*flag=="1",
                    ["audio",pc,mic] if matches!(*pc,"0"|"1") && matches!(*mic,"0"|"1")=>{
                        prefs.video.system=*pc=="1";
                        prefs.video.mic=*mic=="1";
                    }
                    ["editor",tool,color,width]=>{
                        prefs.tool=match *tool{"box"=>Tool::Rectangle,"arrow"=>Tool::Arrow,"pan"=>Tool::Pan,_=>Tool::Pen};
                        prefs.pen_color=color.parse().ok().filter(|n|*n<6).unwrap_or(0);
                        prefs.pen_width=match *width{"2"=>2,"8"=>8,"14"=>14,_=>4};
                    }
                    _=>{}
                }
            }
        }
        Some(prefs)
    }
    fn encode(self)->String{
        let mut s=String::from(if self.auto_copy{"copy\n"}else{"edit\n"});
        for k in self.keys{s.push_str(&format!("{}\n",k.map_or(0,|c|c.0)));}
        let mode=match self.video.mode{Mode::Window=>"window",Mode::Full=>"full",_=>"area"};
        s.push_str(&format!("options\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n",
            self.background as u8,self.delay,self.fixed[0],self.fixed[1],mode,self.video.fps,self.video.cursor as u8));
        let tool=match self.tool{Tool::Pen=>"pen",Tool::Rectangle=>"box",Tool::Arrow=>"arrow",Tool::Pan=>"pan"};
        s.push_str(&format!("audio {} {}\neditor {tool} {} {}\n",
            self.video.system as u8,self.video.mic as u8,self.pen_color,self.pen_width));
        s.push_str(&format!("language {}\n",self.language.code()));
        s.push_str(&format!("auto-save {}\n",self.auto_save as u8));
        s.push_str(&format!("photo-cursor {}\n",self.photo_cursor as u8));
        s
    }
    pub fn load()->(Self,Folders){
        Self::root().as_deref().map(Self::load_from).unwrap_or_default()
    }
    fn load_from(root:&std::path::Path)->(Self,Folders){
        // Only consult the old directory on upgrade. Never create it on a clean PC.
        for name in [crate::brand::NAME,"HanCut"]{
            let path=root.join(name).join("keys-v2.txt");
            if let Ok(s)=std::fs::read_to_string(path){
                return Self::parse(&s).map(|p|(p,Folders::read(&s))).unwrap_or_default();
            }
        }
        let old=std::fs::read_to_string(root.join("HanCut").join("keys-v1.txt")).map(|s|Self::legacy(&s)).unwrap_or_default();
        (old,Folders::default())
    }
    fn save(self,folders:&Folders)->std::io::Result<()>{
        self.save_to(&Self::root().ok_or_else(||std::io::Error::other("LocalAppData"))?,folders)
    }
    fn save_to(self,root:&std::path::Path,folders:&Folders)->std::io::Result<()>{
        let p=root.join(crate::brand::NAME).join("keys-v2.txt");
        std::fs::create_dir_all(p.parent().unwrap())?;
        let tmp=p.with_extension("tmp");
        let mut text=self.encode();
        folders.append(&mut text);
        std::fs::write(&tmp,text)?;
        std::fs::rename(tmp,p)
    }
}
pub fn raise_existing(activate:bool)->bool{
    unsafe{
        let wnd=FindWindowW(wide(CLASS).as_ptr(),null());
        !wnd.is_null() && (!activate || PostMessageW(wnd,RAISE,0,0)!=0)
    }
}
struct Pending{rx:native::Job<ResultImage>,hidden_by_us:bool,previous:HWND,background:bool}
pub struct ResultImage{
    pub mode:Mode,pub image:image::RgbaImage,pub copied:bool,pub saved:bool,error:Option<String>,pub notice:Option<String>
}
impl ResultImage{
    fn complete(mode:Mode,image:image::RgbaImage,prefs:Prefs,folders:&Folders,
        copy:impl FnOnce(&image::RgbaImage)->Result<(),String>)->Self{
        // The two destinations are independent: a locked clipboard must not
        // prevent saving, and an unavailable drive must not prevent pasting.
        let mut error=None;
        let copied=prefs.auto_copy && copy(&image).map_err(|e|error=Some(e)).is_ok();
        let mut saved=false;
        if prefs.auto_save{
            let name=native::stamp().1;
            match folders.auto_path().and_then(|dir|
                crate::document::save_capture(&dir,&name,&image).map_err(|e|e.to_string())){
                Ok(_)=>saved=true,
                Err(_)=>error=Some(match (copied,error.is_some()){
                    (true,_)=>tr("복사했지만 자동 저장에 실패했어요. 저장 폴더와 여유 공간을 확인하세요.",
                        "Copied, but auto-save failed. Check the folder and free space."),
                    (_,true)=>tr("복사와 자동 저장에 실패했어요. 편집기에서 직접 저장하세요.",
                        "Copy and auto-save failed. Save the image from the editor."),
                    _=>tr("자동 저장에 실패했어요. 저장 폴더와 여유 공간을 확인하세요.",
                        "Auto-save failed. Check the folder and free space."),
                }.into()),
            }
            if saved && error.is_some(){
                error=Some(tr("PNG는 저장했지만 클립보드에 복사하지 못했어요.",
                    "PNG saved, but clipboard copy failed.").into());
            }
        }
        Self{mode,image,copied,saved,error,notice:None}
    }
}
pub struct Resident{
    pub folders:RefCell<Folders>,
    owner:HWND,control:HWND,ctx:Context,taskbar:u32,
    pub tray:Cell<bool>,pub registered:Cell<Registrations>,pub prefs:Cell<Prefs>,
    pub delay:Cell<u32>,pub blocked:Cell<bool>,pub quit:Cell<bool>,pub settings:Cell<bool>,
    fixed_origin:RefCell<Option<(HWND,bool,native::PhotoPointer)>>,
    pub record_setup:Cell<bool>,pub learning:Cell<bool>,pub key_hit:Cell<Option<Chord>>,
    // The tray window gets WM_HOTKEY even when the editor isn't being drawn.
    pub area_shortcut:Cell<Option<recorder::Options>>,
    record_origin:Cell<Option<(HWND,bool)>>,
    record_job:RefCell<Option<recorder::Job>>,
    pub recorded:RefCell<Option<PathBuf>>,
    job:RefCell<Option<Pending>>,pub results:RefCell<Vec<ResultImage>>,pub error:RefCell<Option<String>>,
}
thread_local!{static INSTANCE: RefCell<Weak<Resident>>=RefCell::new(Weak::new());}
impl Resident{
    pub fn new(owner:isize,ctx:Context,prefs:Prefs,folders:Folders)->Option<Rc<Self>>{
        let me=Self::create(owner,ctx,prefs,folders)?;
        me.bind();
        unsafe{me.install_icon();}
        Some(me)
    }
    fn create(owner:isize,ctx:Context,prefs:Prefs,folders:Folders)->Option<Rc<Self>>{
        if owner==0{return None;}
        unsafe{
            let module=GetModuleHandleW(null());
            let name=wide(if cfg!(test){"ClickForKeeps.Test.Controller"}else{CLASS});
            let wc=WNDCLASSW{lpfnWndProc:Some(proc),hInstance:module,lpszClassName:name.as_ptr(),..zeroed()};
            RegisterClassW(&wc);
            let control=CreateWindowExW(WS_EX_TOOLWINDOW,name.as_ptr(),name.as_ptr(),WS_POPUP,0,0,0,0,null_mut(),null_mut(),module,null());
            if control.is_null(){return None;}
            let me=Rc::new(Self{owner:owner as _,control,ctx,taskbar:RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                tray:Cell::new(false),registered:Cell::new(Registrations::default()),prefs:Cell::new(prefs),
                folders:RefCell::new(folders),
                area_shortcut:Cell::new(Some(recorder::Options{mode:Mode::Area,..prefs.video})),
                record_origin:Cell::new(None),
                delay:Cell::new(0),blocked:Cell::new(false),quit:Cell::new(false),settings:Cell::new(false),
                fixed_origin:RefCell::new(None),
                record_setup:Cell::new(false),learning:Cell::default(),key_hit:Cell::default(),record_job:RefCell::default(),recorded:RefCell::default(),
                job:RefCell::new(None),results:RefCell::new(vec![]),error:RefCell::new(None)});
            INSTANCE.with(|i|i.replace(Rc::downgrade(&me)));
            Some(me)
        }
    }
    pub fn set_folders(&self,next:Folders)->Result<(),String>{
        self.prefs.get().save(&next).map_err(|_|tr("저장 위치를 기억할 수 없어요.", "Could not save folder settings."))?;
        self.folders.replace(next);
        self.ctx.request_repaint();
        Ok(())
    }
    pub fn configure(&self,next:Prefs)->Result<(),String>{
        let old=self.prefs.get();
        if old!=next && next.keys==old.keys{
            next.save(&self.folders.borrow()).map_err(|_|tr("설정을 저장할 수 없어요.", "Could not save settings."))?;
            self.prefs.set(next);
            self.delay.set(next.delay);
            self.refresh_language(old,next);
            self.ctx.request_repaint();
            return Ok(());
        }
        let was=self.registered.get();
        self.prefs.set(next);
        self.bind();
        let failed=(0..COUNT).find(|&i|next.keys[i].is_some()&&!self.registered.get()[i] &&
            (next.keys[i]!=old.keys[i]||was[i]||old==next));
        let error=if let Some(i)=failed{
            Some(tr_format!("{} 키를 등록할 수 없어요. 다른 조합을 눌러 주세요.", "Could not register {}. Choose another shortcut.",next.label(i).unwrap()))
        }else if old!=next && next.save(&self.folders.borrow()).is_err(){
            Some(tr("저장할 수 없어 이전 단축키를 유지했어요.", "Could not save. Previous shortcuts kept.").to_owned())
        }else{None};
        if let Some(msg)=error{
            self.prefs.set(old);
            self.bind();
            self.refresh_recording_key();
            return Err(msg);
        }
        self.refresh_recording_key();
        self.refresh_language(old,next);
        self.ctx.request_repaint();
        Ok(())
    }
    fn refresh_language(&self,old:Prefs,next:Prefs){
        if old.language==next.language{return;}
        i18n::select(next.language);
        self.ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Title(i18n::window_title()));
        unsafe{self.install_icon();}
    }
    fn unbind(&self){
        for (i,active) in self.registered.take().into_iter().enumerate(){
            if active{unsafe{UnregisterHotKey(self.control,FIRST+i as i32);}}
        }
    }
    fn bind(&self){
        self.unbind();
        let prefs=self.prefs.get();
        self.registered.set(std::array::from_fn(|i|prefs.keys[i].is_some_and(|key|unsafe{
            RegisterHotKey(self.control,FIRST+i as i32,key.mods()|MOD_NOREPEAT,key.vk())!=0
        })));
    }
    pub fn busy(&self)->bool{self.job.borrow().is_some()}
    pub fn recording(&self)->bool{self.record_job.borrow().is_some()}
    pub fn stage(&self)->Option<Stage>{self.record_job.borrow().as_ref().map(|v|v.stage())}
    pub fn record_mode(&self)->Option<Mode>{self.record_job.borrow().as_ref().map(|v|v.mode)}
    pub fn record_size(&self)->Option<(u32,u32)>{self.record_job.borrow().as_ref()?.dimensions()}
    fn refresh_recording_key(&self){
        // Rebinding can also change whether Windows accepted the previous combination.
        if let Some(job)=self.record_job.borrow().as_ref(){
            let key=self.prefs.get().recording_key(self.registered.get());
            let _=job.commands.send(Command::Shortcut(key));
        }
    }
    pub fn record(&self,options:recorder::Options)->Result<(),String>{
        if self.busy()||self.recording(){return Err(tr("진행 중인 작업을 먼저 마쳐 주세요.", "Finish the current task first.").into());}
        let folder=self.folders.borrow().video_path()?;
        unsafe{ShowWindow(self.owner,SW_HIDE);}
        let key=self.prefs.get().recording_key(self.registered.get());
        match recorder::begin(self.owner as _,self.control as _,options,folder,key){
            Ok(job)=>{self.record_job.replace(Some(job));Ok(())}
            Err(e)=>{self.show();Err(e)}
        }
    }
    pub fn command(&self,cmd:Command){
        if let Some(job)=self.record_job.borrow().as_ref(){
            if matches!(job.stage(),Stage::Selecting|Stage::Saving) ||
                (cmd==Command::Pause && !matches!(job.stage(),Stage::Recording|Stage::Paused)){return;}
            let _=job.commands.send(cmd);
            return;
        }
        if cmd!=Command::Toggle || self.busy() || self.learning.get(){return;}
        let Some(options)=self.area_shortcut.get() else{return;};
        let origin=unsafe{
            if IsWindowEnabled(self.owner)==0{return;}
            (GetForegroundWindow(),IsWindowVisible(self.owner)!=0 && IsIconic(self.owner)==0)
        };
        // No intermediate show() here: keep the foreground app under the picker.
        match self.record(options){
            Ok(())=>self.record_origin.set(Some(origin)),
            Err(e)=>self.fail(e)
        }
    }
    fn record_done(&self){
        let Some(job)=self.record_job.take() else{return};
        self.record_setup.set(false);
        match job.result.try_recv(){
            Ok(Ok(None))=>{
                if let Some((previous,visible))=self.record_origin.take(){
                    if previous!=self.owner && unsafe{IsWindow(previous)!=0}{
                        if visible{unsafe{ShowWindow(self.owner,SW_SHOWNOACTIVATE);}}
                        else{self.hide();}
                        unsafe{SetForegroundWindow(previous);}
                        self.ctx.request_repaint();
                        return;
                    }
                }
            }
            Ok(Ok(Some(path)))=>{self.recorded.replace(Some(path));}
            Ok(Err(e))=>{self.error.replace(Some(e));}
            Err(TryRecvError::Empty)=>{self.record_job.replace(Some(job));return;}
            Err(_)=>{self.error.replace(Some(tr("녹화가 중단됐어요.", "Recording interrupted.").into()));}
        }
        self.record_origin.set(None);
        self.show();
    }
    pub fn hide(&self){
        if self.tray.get(){unsafe{ShowWindow(self.owner,SW_HIDE);}}
        else{unsafe{ShowWindow(self.owner,SW_MINIMIZE);}}
    }
    pub fn hide_after_first_frame(&self){
        // eframe shows the window on its first paint. Hide only after that paint.
        unsafe{PostMessageW(self.control,START_MINIMIZED,0,0);}
    }
    fn show(&self){
        if matches!(self.stage(),Some(Stage::Ready|Stage::Recording|Stage::Paused)) && !self.settings.get(){
            self.record_setup.set(true);
        }
        self.show_editor();
    }
    fn show_editor(&self){
        unsafe{
            if IsIconic(self.owner)!=0 {ShowWindow(self.owner,SW_RESTORE);}
            else if IsWindowVisible(self.owner)==0{ShowWindow(self.owner,SW_SHOW);}
            if GetWindowLongW(self.owner,GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE==0 {
                SetForegroundWindow(self.owner);
            }
        }
        self.ctx.request_repaint();
    }
    fn fail(&self,msg:String){
        self.error.replace(Some(msg));
        self.show();
    }
    pub fn sizing(&self)->bool{self.fixed_origin.borrow().is_some()}
    pub fn cancel_size(&self){
        if let Some((previous,visible,_))=self.fixed_origin.take(){
            if !visible{self.hide();}
            unsafe{if IsWindow(previous)!=0{SetForegroundWindow(previous);}}
        }
    }
    pub fn start(&self,mode:Mode,background:bool){
        let mode=if mode==Mode::Unit{Mode::Area}else{mode};
        if matches!(self.stage(),Some(Stage::Selecting|Stage::Ready|Stage::Starting|Stage::Saving)){return;}
        if self.busy()||self.blocked.get(){return;}
        unsafe{
            if IsWindowEnabled(self.owner)==0{return;}
            let visible=IsWindowVisible(self.owner)!=0 && IsIconic(self.owner)==0;
            // Snapshot on WM_HOTKEY, before hiding, waiting or opening the size dialog.
            let pointer=native::PhotoPointer::start(self.prefs.get().photo_cursor,background);
            let origin=(GetForegroundWindow(),visible,pointer);
            // The size dialog temporarily raises the editor. Return to the app
            // that was active at the keystroke, not the dialog that followed.
            if mode==Mode::Fixed(0,0){
                self.fixed_origin.replace(Some(origin));
                self.blocked.set(true);
                self.show();
                return;
            }
            let sizing=matches!(mode,Mode::Fixed(..)) && self.sizing();
            let (previous,hidden_by_us,pointer)=if sizing{self.fixed_origin.take().unwrap()}else{origin};
            let background=background||sizing;
            if visible{native::hide_for_capture(self.owner);}
            // A global shortcut is always immediate. Delay belongs to the launcher.
            let delay=if background{0}else{self.delay.get()};
            let owner=self.owner as isize;
            let prefs=self.prefs.get();
            let folders=self.folders.borrow().clone();
            match native::begin(owner,self.control as _,mode,delay,pointer,move|shot|{
                let mut result=ResultImage::complete(shot.mode,shot.image,prefs,&folders,|img|native::copy(owner,img));
                result.notice=shot.notice;
                result
            }){
                Ok(rx)=>{self.job.replace(Some(Pending{rx,previous,hidden_by_us,background}));}
                Err(msg)=>self.fail(msg)
            }
        }
    }
    fn finish(&self){
        let Some(job)=self.job.take() else{return};
        let result=match job.rx.try_recv(){
            Ok(r)=>r,
            Err(TryRecvError::Empty)=>{self.job.replace(Some(job));return;}
            Err(_)=>Err(tr("캡처가 중단됐어요.", "Capture interrupted.").to_owned())
        };
        match result{
            Ok(Some(mut doc))=>{
                if let Some(msg)=doc.error.take(){self.error.replace(Some(msg));}
                // When minimized winit may defer a paint. Keep a bounded inbox.
                let mut results=self.results.borrow_mut();
                let mut bytes=doc.image.as_raw().len();
                results.retain(|item|{bytes+=item.image.as_raw().len();bytes<=384*1024*1024});
                results.truncate(9);
                results.insert(0,doc);
                drop(results);
                self.show_editor();
                return;
            }
            Ok(None)=>{}
            Err(msg)=>{self.fail(msg);return;}
        }
        if job.background && job.previous!=self.owner{
            unsafe{
                if job.hidden_by_us{ShowWindow(self.owner,SW_SHOWNOACTIVATE);}
                if IsWindow(job.previous)!=0 {SetForegroundWindow(job.previous);}
            }
            self.ctx.request_repaint();
        }else{self.show();}
    }
    unsafe fn icon_data(&self)->NOTIFYICONDATAW{
        let mut info:NOTIFYICONDATAW=zeroed();
        info.hWnd=self.control;info.cbSize=size_of::<NOTIFYICONDATAW>() as _;info.uID=1;
        info
    }
    unsafe fn install_icon(&self){
        let mut data=self.icon_data();
        data.uFlags=NIF_ICON|NIF_TIP|NIF_MESSAGE;
        data.uCallbackMessage=TRAY;
        data.hIcon=SendMessageW(self.owner,WM_GETICON,ICON_SMALL as _,0) as HICON;
        if data.hIcon.is_null(){data.hIcon=SendMessageW(self.owner,WM_GETICON,ICON_BIG as _,0) as HICON;}
        if data.hIcon.is_null(){data.hIcon=LoadIconW(null_mut(),IDI_APPLICATION);}
        let tip=wide(&tr_format!("{}  ·  클릭해서 열기  /  오른쪽 클릭으로 캡처 및 종료", "{}  ·  Click to open  /  Right-click for options",crate::brand::NAME));
        data.szTip[..tip.len()].copy_from_slice(&tip);
        self.tray.set(Shell_NotifyIconW(NIM_ADD,&data)!=0 || Shell_NotifyIconW(NIM_MODIFY,&data)!=0);
    }

    unsafe fn menu(&self){
        let menu=CreatePopupMenu();
        if menu.is_null(){self.show();return;}
        let active=self.recording();
        let stop_label=if self.stage()==Some(Stage::Ready){tr("녹화 준비 취소", "Cancel setup")}else{tr("녹화 저장 종료", "Stop & save")};
        let open=tr_format!("{} 열기", "Open {}",crate::brand::NAME);
        let exit=tr_format!("{} 종료", "Quit {}",crate::brand::NAME);
        let items=if active{vec![open.as_str(),Mode::Area.title(),Mode::Window.title(),Mode::Full.title(),tr("설정", "Settings"),stop_label,tr("일시 정지 / 계속", "Pause / Resume")]}
            else{vec![open.as_str(),Mode::Area.title(),Mode::Window.title(),Mode::Full.title(),tr("설정", "Settings"),exit.as_str(),tr("화면 녹화", "Screen recording")]};
        for (i,title) in items.iter().enumerate(){
            if i==1 || i==4 || i==5{AppendMenuW(menu,MF_SEPARATOR,0,null());}
            AppendMenuW(menu,MF_STRING,i+1,wide(title).as_ptr());
        }
        let mut pt:POINT=zeroed();GetCursorPos(&mut pt);
        SetForegroundWindow(self.control);
        let cmd=TrackPopupMenu(menu,TPM_RETURNCMD|TPM_RIGHTBUTTON,pt.x,pt.y,0,self.control,null());
        PostMessageW(self.control,WM_NULL,0,0);
        DestroyMenu(menu);
        match cmd{
            1=>self.show(),
            2..=4=>self.start(Mode::MODES[(cmd-2) as usize],false),
            5=>{self.settings.set(true);self.show();}
            6 if active=>self.command(Command::Stop),
            6=>{self.quit.set(true);self.show();}
            7 if active=>self.command(Command::Pause),
            7 if !self.blocked.get()=>{self.record_setup.set(true);self.show();}
            _=>{}
        }
    }
}
impl Drop for Resident{
    fn drop(&mut self){
        self.unbind();
        unsafe{
            if self.tray.get(){Shell_NotifyIconW(NIM_DELETE,&self.icon_data());}
            DestroyWindow(self.control);
        }
    }
}
unsafe extern "system" fn proc(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    let me=INSTANCE.try_with(|i|i.borrow().upgrade()).ok().flatten();
    let Some(me)=me.filter(|a|a.control==hwnd) else{return DefWindowProcW(hwnd,msg,w,l);};
    match msg{
        FINISHED=>me.finish(),
        REC_DONE=>me.record_done(),
        REC_READY if me.stage()==Some(Stage::Ready)=>me.show(),
        RAISE if !me.busy()=>me.show(),
        START_MINIMIZED if !me.busy() && me.results.borrow().is_empty() && !me.blocked.get()=>me.hide(),
        WM_HOTKEY=>{
            let prefs=me.prefs.get();
            if let Some(i)=prefs.resolve(me.registered.get(),w,l){
                if me.learning.get() && GetForegroundWindow()==me.owner{
                    // Windows routes an already registered chord here, not to egui.
                    me.key_hit.set(prefs.keys[i]);
                    me.ctx.request_repaint();
                }else if i<SHORTCUTS.len(){
                    me.start(SHORTCUTS[i].0,true);
                }else{
                    me.command(REC_KEYS[i-SHORTCUTS.len()].2);
                }
            }
        }
        TRAY if w==1 && !me.busy()=>match l as u32{
            WM_LBUTTONUP=>me.show(),
            WM_RBUTTONUP=>me.menu(),
            _=>{}
        },
        _ if me.taskbar!=0 && msg==me.taskbar=>{
            me.install_icon();
            if !me.tray.get() && !me.busy(){me.show();}
        }
        _=>return DefWindowProcW(hwnd,msg,w,l)
    }0
}

#[cfg(test)]
impl Resident {
    // An off-screen window with no system shortcuts, tray icon or desktop capture.
    pub fn test_window(ctx:Context)->Rc<Self>{
        let owner=unsafe{CreateWindowExW(WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW,wide("STATIC").as_ptr(),null(),
            WS_POPUP,-32000,-32000,1,1,null_mut(),null_mut(),GetModuleHandleW(null()),null())};
        let me=Self::create(owner as _,ctx,Prefs::default(),Folders::default()).unwrap();
        me.tray.set(true);
        unsafe{ShowWindow(owner,SW_SHOWNOACTIVATE);}
        me
    }
    pub fn visible(&self)->bool{unsafe{IsWindowVisible(self.owner)!=0 && IsIconic(self.owner)==0}}
    pub fn test_completion(&self,image:Option<image::RgbaImage>,copied:bool,saved:bool){
        let (tx,rx)=std::sync::mpsc::channel();
        tx.send(Ok(image.map(|image|ResultImage{mode:Mode::Area,image,copied,saved,error:None,notice:None}))).unwrap();
        self.job.replace(Some(Pending{rx,previous:null_mut(),hidden_by_us:false,background:true}));
        unsafe{SendMessageW(self.control,FINISHED,0,0);}
    }
    pub fn close_test_window(&self){
        self.tray.set(false);
        unsafe{DestroyWindow(self.owner);}
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use eframe::egui::{Key,Modifiers};

    #[test]fn eight_independent_defaults(){
        let prefs=Prefs::default();
        for (i,&key) in b"CWDASFRP".iter().enumerate(){
            let id=FIRST as usize+i;
            let msg=((key as u32)<<16|MOD_CONTROL|MOD_SHIFT) as LPARAM;
            assert_eq!(prefs.label(i),Some(format!("Ctrl + Shift + {}",key as char)));
            assert_eq!(prefs.resolve([true;COUNT],id,msg),Some(i));
            for other in [msg|MOD_ALT as isize,msg&!0xffff,msg^1<<16]{
                assert_eq!(prefs.resolve([true;COUNT],id,other),None);
            }
            assert_eq!(prefs.resolve([false;COUNT],id,msg),None);
        }
        assert_eq!(prefs.resolve([true;COUNT],usize::MAX,0),None);
        assert!(REC_KEYS[0].2==Command::Toggle && REC_KEYS[1].2==Command::Pause);
    }
    #[test]fn pause_hint_tracks_assigned_and_registered_key(){
        let slot=SHORTCUTS.len()+1;
        let mut reg=[true;COUNT];
        let prefs=Prefs::default();
        assert_eq!(prefs.pause_key(reg).unwrap().label(),"Ctrl + Shift + P");
        let custom=prefs.assign(slot,Chord::input(Key::F8,Modifiers::default())).unwrap();
        assert_eq!(custom.pause_key(reg).unwrap().label(),"F8");
        assert_eq!(custom.assign(slot,None).unwrap().pause_key(reg),None);
        reg[slot]=false;
        assert_eq!(custom.pause_key(reg),None);
        assert_eq!(custom.recording_key(reg).unwrap().label(),"Ctrl + Shift + R");
    }
    #[test]fn custom_keys_are_local_and_unique(){
        let original=Prefs::default();
        for i in 0..COUNT{
            assert!(original.assign(i,original.keys[(i+1)%COUNT]).is_err());
            let custom=original.assign(i,Chord::input(Key::F8,Modifiers::default())).unwrap();
            assert_eq!(custom.label(i).as_deref(),Some("F8"));
            assert_eq!(Prefs::parse(&custom.encode()),Some(custom));
            assert_eq!(custom.assign(i,original.keys[i]).unwrap(),original);
            let off=custom.assign(i,None).unwrap();
            assert_eq!(off.label(i),None);
            assert_eq!(Prefs::parse(&off.encode()),Some(off));
        }
    }
    #[test]fn letters_and_digits_need_modifiers(){
        for key in [Key::R,Key::P,Key::Num1,Key::Num2,Key::Num3]{
            assert!(Chord::input(key,Modifiers::default()).is_none());
            assert!(Chord::input(key,Modifiers::CTRL|Modifiers::SHIFT).is_some());
        }
        assert!(Chord::input(Key::F1,Modifiers::default()).is_none());
        assert!(Chord::input(Key::F4,Modifiers::ALT).is_none());
        let key=Chord::input(Key::K,Modifiers::CTRL|Modifiers::ALT).unwrap();
        assert_eq!(key.label(),"Ctrl + Alt + K");
    }
    #[test]fn preserved_function_groups(){
        for group in 0..3{
            let prefs=Prefs::legacy(&format!("{group}\ncopy\n"));
            for (i,&(mode,_)) in SHORTCUTS.iter().enumerate(){
                let n=Mode::MODES.iter().position(|&m|m==mode);
                assert_eq!(prefs.label(i),n.map(|n|format!("Ctrl + Shift + F{}",3*group+n+1)));
            }
        }
    }
    #[test]fn photo_cursor_independent_from_recording(){
        for photo_cursor in [true,false]{
            for cursor in [true,false]{
                let video=recorder::Options{cursor,..Default::default()};
                let prefs=Prefs{photo_cursor,video,delay:5,..Prefs::default()};
                let encoded=prefs.encode();
                assert_eq!(Prefs::parse(&encoded),Some(prefs));
                let old=encoded.split("photo-cursor ").next().unwrap();
                assert_eq!(Prefs::parse(old),Some(Prefs{photo_cursor:false,..prefs}));
            }
        }
    }
    #[test]fn audio_and_editor_round_trip(){
        for system in [false,true]{
            for mic in [false,true]{
                let video=recorder::Options{mode:Mode::Full,system,mic,cursor:false,fps:15};
                let p=Prefs{video,pen_color:4,pen_width:14,tool:Tool::Arrow,
                    delay:3,fixed:[412,290],background:false,..Prefs::default()};
                assert_eq!(Prefs::parse(&p.encode()),Some(p));
                let text=p.encode();
                let old=text.split("audio ").next().unwrap();
                let restored=Prefs::parse(old).unwrap();
                assert_eq!(restored.video,recorder::Options{system:false,mic:false,..video});
                assert_eq!(restored.fixed,p.fixed);
                assert_eq!(restored.keys,p.keys);
                let bad=Prefs::parse(&format!("{old}audio junk 1\neditor bad 99 42\n")).unwrap();
                assert_eq!(bad,restored);
            }
        }
    }
    #[test]fn settings_guard(){
        let video=recorder::Options{mode:Mode::Window,fps:15,cursor:false,..Default::default()};
        let saved=Prefs{video,delay:5,background:false,fixed:[835,420],..Prefs::default()};
        assert_eq!(Prefs::parse(&saved.encode()),Some(saved));
        let legacy=Prefs::default().encode();
        assert_eq!(Prefs::parse(legacy.split("options").next().unwrap()),Some(Prefs::default()));
        assert_eq!(Prefs::legacy("3\ncopy\n").keys,[None;COUNT]);
        assert_eq!(Prefs::legacy("4\ncopy\n"),Prefs::default());
        assert!(!Prefs::legacy("4\nedit").auto_copy);
        assert_eq!(Prefs::legacy("4\ncopy\nalt").label(6).as_deref(),Some("Ctrl + Alt + R"));
        assert!(Prefs::parse("bad\n1\n").is_none());
        assert!(Prefs::parse(&"copy\n0\n".to_string()).is_none());
    }
    #[test]
    fn bilingual_folders_and_existing_settings(){
        let folders=Folders{photo:Some(r"D:\작업 자료\Screenshots 1".into()),video:Some(r"E:\새 폴더\영상 clips".into()),auto_photo:Some(r"F:\사진 자동 저장".into())};
        let old=Prefs{delay:5,pen_color:3,video:recorder::Options{system:true,..Default::default()},..Prefs::default()};
        let old_text=old.encode().split("language ").next().unwrap().to_owned();
        assert_eq!(Prefs::parse(&old_text),Some(old));
        assert_eq!(old.language,Language::System);
        for (code,language) in [("ko",Language::Korean),("en",Language::English),("system",Language::System)] {
            let parsed=Prefs::parse(&format!("{old_text}language {code}\n")).unwrap();
            assert_eq!(parsed,Prefs{language,..old});
            assert_eq!(Prefs::parse(&parsed.encode()),Some(parsed));
        }
        assert_eq!(Folders::read(&old_text),Folders::default());
        let saved=Prefs{language:Language::English,..old};
        let mut text=saved.encode();
        folders.append(&mut text);
        assert_eq!(Prefs::parse(&text),Some(saved));
        assert_eq!(Folders::read(&text),folders);
        assert_eq!(Folders::read(&text).video_path().unwrap(),folders.video.unwrap());
        assert_eq!(Folders::read("photo-dir some/relative/path\nvideo-dir https://example.com"),Folders::default());
        assert_eq!(Prefs::parse(&format!("{old_text}language unknown\n")),Some(old));
    }
    #[test]
    fn first_run_and_legacy_upgrade(){
        let root=std::env::temp_dir().join(format!("CFK 설정 {} {}",std::process::id(),native::stamp().1));
        std::fs::create_dir(&root).unwrap();
        let (mut prefs,dirs)=Prefs::load_from(&root);
        assert_eq!(prefs.language,Language::System);
        assert!(prefs.auto_copy && !prefs.auto_save);
        assert_eq!(dirs,Folders::default());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(),0);
        let branded=root.join("Click for Keeps");
        let legacy=root.join("HanCut");
        prefs.save_to(&root,&dirs).unwrap();
        assert!(branded.join("keys-v2.txt").is_file());
        assert!(!legacy.exists());
        std::fs::remove_file(branded.join("keys-v2.txt")).unwrap();
        std::fs::create_dir(&legacy).unwrap();
        let old_path=legacy.join("keys-v2.txt");
        prefs.auto_copy=false;
        prefs.video.system=true;
        prefs.keys[3]=None;
        let dirs=Folders{photo:Some(root.join("수동 저장")),video:Some(root.join("녹화")),..Default::default()};
        let mut old=prefs.encode().split("auto-save ").next().unwrap().to_owned();
        dirs.append(&mut old);
        std::fs::write(&old_path,&old).unwrap();
        assert_eq!(Prefs::load_from(&root),(prefs,dirs.clone()));
        let all=Folders{auto_photo:Some(root.join("새 폴더")),..dirs};
        for (copy,save) in [(false,true),(true,true),(false,false),(true,false)]{
            prefs.auto_copy=copy;
            prefs.auto_save=save;
            prefs.save_to(&root,&all).unwrap();
            assert_eq!(Prefs::load_from(&root),(prefs,all.clone()));
        }
        assert_eq!(std::fs::read_to_string(&old_path).unwrap(),old);
        std::fs::remove_file(old_path).unwrap();
        std::fs::remove_file(branded.join("keys-v2.txt")).unwrap();
        for path in [legacy,branded,root]{std::fs::remove_dir(path).unwrap();}
    }
    #[test]
    fn fresh_screenshot_destinations_and_partial_failures(){
        let root=std::env::temp_dir().join(format!("CFK 캡처 {} {}",std::process::id(),native::stamp().1));
        let dir=root.join("원본 자동");
        let mut folders=Folders{auto_photo:Some(dir.clone()),photo:Some(root.join("manual")),video:Some(root.join("movies"))};
        let mut prefs=Prefs::default();
        let image=image::RgbaImage::from_pixel(33,21,image::Rgba([4,20,45,98]));
        let mut copies=0;
        let mut copy=|img:&image::RgbaImage|{assert_eq!(img,&image);copies+=1;Ok(())};
        for (auto_copy,auto_save) in [(true,false),(false,false),(false,true),(true,true)]{
            prefs.auto_copy=auto_copy;
            prefs.auto_save=auto_save;
            let doc=ResultImage::complete(Mode::Area,image.clone(),prefs,&folders,&mut copy);
            assert_eq!((doc.copied,doc.saved),(auto_copy,auto_save));
            assert!(doc.error.is_none());
            if !auto_save{assert!(!root.exists());}
        }
        assert_eq!(copies,2);
        let locked=ResultImage::complete(Mode::Scroll,image.clone(),prefs,&folders,|_|Err("locked".into()));
        assert!(!locked.copied && locked.saved && locked.error.is_some());
        assert!(!folders.photo.as_ref().unwrap().exists() && !folders.video.as_ref().unwrap().exists());
        let files=std::fs::read_dir(&dir).unwrap().map(|f|f.unwrap().path()).collect::<Vec<_>>();
        assert_eq!(files.len(),3);
        // Force a write failure with an existing file where a directory is expected.
        folders.auto_photo=Some(files[0].clone());
        let failed=ResultImage::complete(Mode::Window,image.clone(),prefs,&folders,|_|Ok(()));
        assert!(failed.copied && !failed.saved && failed.error.is_some());
        assert_eq!(failed.image,image);
        for path in files{
            assert_eq!(crate::document::open_png(&path).unwrap(),image);
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    #[ignore="live Windows desktop; checks only registration, not capture"]
    fn live_registration(){
        let p=Prefs::default();
        for (i,key) in p.keys.into_iter().enumerate(){
            let key=key.unwrap();
            let id=FIRST+i as i32;
            unsafe{
                assert_ne!(RegisterHotKey(null_mut(),id,key.mods()|MOD_NOREPEAT,key.vk()),0,
                    "{}: {}",key.label(),std::io::Error::last_os_error());
                assert_ne!(UnregisterHotKey(null_mut(),id),0);
            }
        }
    }
}
