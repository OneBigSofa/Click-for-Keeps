//! Capture candidates for the frozen desktop. Never hit-test our own overlay.
//! Only screen geometry & control type are requested; no names, values or URLs.
use super::*;
use windows::Win32::{System::Com::*, UI::Accessibility::*};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone,Copy)]
struct Item { rect:Bounds, rank:u8 }

// Bound the number of outstanding COM requests even across cancelled captures.
// Unresponsive app providers must never hold up dragging, Escape or the hotkey.
static BUSY:AtomicBool = AtomicBool::new(false);
struct Guard;
impl Drop for Guard { fn drop(&mut self) { BUSY.store(false,Ordering::Release); } }
struct Com;
impl Drop for Com { fn drop(&mut self) {unsafe { CoUninitialize() }} }

#[allow(non_upper_case_globals)]
unsafe fn inspect(id:isize)->windows::core::Result<Vec<Item>> {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;
    let _com=Com;
    let client:IUIAutomation2=CoCreateInstance(&CUIAutomation8,None,CLSCTX_INPROC_SERVER)?;
    client.SetConnectionTimeout(400)?;
    client.SetTransactionTimeout(650)?;
    let root=client.ElementFromHandle(windows::Win32::Foundation::HWND(id as _))?;
    let cache=client.CreateCacheRequest()?;
    cache.SetAutomationElementMode(AutomationElementMode_None)?;
    for key in [UIA_ControlTypePropertyId,UIA_BoundingRectanglePropertyId,UIA_IsOffscreenPropertyId]{
        cache.AddProperty(key)?;
    }
    let condition=client.CreateTrueCondition()?;
    let elements=root.FindAllBuildCache(TreeScope_Descendants,&condition,&cache)?;
    let mut items=Vec::new();
    for i in 0..elements.Length()?.min(12000) {
        let Ok(el)=elements.GetElement(i) else {continue};
        if el.CachedIsOffscreen().is_ok_and(|v|v.as_bool()) {continue;}
        let (Ok(r),Ok(kind))=(el.CachedBoundingRectangle(),el.CachedControlType()) else {continue};
        let rect=Bounds{x:r.left,y:r.top,w:r.right.saturating_sub(r.left),h:r.bottom.saturating_sub(r.top)};
        if rect.w<7 || rect.h<7 || rect.w>64000 || rect.h>64000 {continue;}
        let rank=match kind {
            UIA_ButtonControlTypeId|UIA_HyperlinkControlTypeId|UIA_ImageControlTypeId|
            UIA_CheckBoxControlTypeId|UIA_RadioButtonControlTypeId|UIA_TabItemControlTypeId|
            UIA_MenuItemControlTypeId|UIA_EditControlTypeId|UIA_ComboBoxControlTypeId=>0,
            UIA_DataItemControlTypeId|UIA_ListItemControlTypeId=>1,
            UIA_TextControlTypeId=>3,
            UIA_PaneControlTypeId|UIA_WindowControlTypeId|UIA_DocumentControlTypeId=>continue,
            _=>4,
        };
        items.push(Item{rect,rank});
    }
    Ok(items)
}

type Pt=(i32,i32);
#[derive(Default)]
pub(super) struct Snap {
    root:isize, items:Vec<Item>, pending:Option<mpsc::Receiver<Vec<Item>>>,
    loaded:bool, choices:Vec<Bounds>, slot:usize
}

impl Snap {
    pub(super) fn highlighted(&self)->Bounds {self.choices.get(self.slot).copied().unwrap_or_default()}
    pub(super) fn has_choices(&self)->bool {self.choices.len()>1}
    pub(super) fn cycle(&mut self,reverse:bool) {
        let n=self.choices.len();
        if n>1 {self.slot=(self.slot+if reverse{n-1}else{1})%n;}
    }
    fn request(&mut self) {
        if self.root==0 || self.loaded || self.pending.is_some() || BUSY.swap(true,Ordering::AcqRel){return;}
        let guard=Guard;
        let id=self.root;
        let (tx,rx)=mpsc::channel();
        self.pending=Some(rx);
        let _=thread::Builder::new().name("element-bounds".into()).spawn(move||{
            let _guard=guard;
            let _=tx.send(unsafe{inspect(id)}.unwrap_or_default());
        });
    }
    pub(super) fn refresh(&mut self)->bool {
        self.request();
        if let Some(job)=&self.pending {
            match job.try_recv(){
                Err(mpsc::TryRecvError::Empty)=>return false,
                result=>{ self.items=result.unwrap_or_default(); self.loaded=true; self.pending=None; return true; }
            }
        }
        false
    }

    pub(super) unsafe fn update(&mut self,frame:&Surface,desk:Bounds,windows:&[(HWND,Bounds)],pt:Pt) {
        let Some((idx,&(hwnd,b)))=windows.iter().enumerate().find(|(_,(_,r))|r.contains(pt))
            else {*self=Self::default();return;};
        if self.root!=hwnd as isize {
            *self=Self{root:hwnd as isize,..Self::default()};
            self.request();
        }
        let limit=b.clip(desk);
        let mut found=Vec::new();
        let mut add=|r:Bounds,rank:u8|{
            let r=r.clip(limit);
            if r.contains(pt) && r.w>=7 && r.h>=7 &&
                (r.w+6<limit.w || r.h+6<limit.h) &&
                !windows[..idx].iter().any(|(_,other)|r.clip(*other).nonempty()){
                found.push((rank,r));
            }
        };
        for item in &self.items{
            if item.rect.contains(pt) {add(item.rect,item.rank);}
        }
        if !hwnd.is_null(){add(unit_bounds(hwnd,limit,pt),4);}
        let pixels=std::slice::from_raw_parts(frame.bits.cast::<u32>(),(frame.w*frame.h) as usize);
        if let Some(r)=box_at_point(pixels,desk,limit,pt){add(r,2);}
        found.sort_unstable_by_key(|(rank,r)|(*rank,r.w as i64*r.h as i64));
        let prev=self.highlighted();
        let keep=self.slot>0 && prev.contains(pt);
        self.choices.clear();
        for (_,r) in found {
            if self.choices.last().is_none_or(|s|r.w>=s.w-3 && r.h>=s.h-3 && (r.w>s.w+5 || r.h>s.h+5)) {
                self.choices.push(r);
            }
        }
        self.slot=self.choices.iter().position(|r|keep && *r==prev).unwrap_or(0);
    }
}

// Look for four long, straight edges in the frozen bitmap. Probe parallel
// scan lines, not single pixels: letter strokes should not become rectangles.
fn box_at_point(data:&[u32],desk:Bounds,limit:Bounds,(x,y):Pt)->Option<Bounds>{
    let px=|u:i32,v:i32|data[((v-desk.y)*desk.w+u-desk.x) as usize];
    let edge=|a:u32,b:u32|[0,8,16].into_iter().any(|bit|((a>>bit)&255).abs_diff((b>>bit)&255)>=19);
    let scan=|horizontal:bool,step:i32|{
        let (a,b,min,max,low,high,reach)=if horizontal{
            (x,y,limit.x,limit.x+limit.w,limit.y,limit.y+limit.h,650)
        }else{(y,x,limit.y,limit.y+limit.h,limit.x,limit.x+limit.w,480)};
        let read=|i,j|if horizontal{px(i,j)}else{px(j,i)};
        let mut u=a;
        for _ in 0..reach{
            if u+step<min || u+step>=max {break;}
            if edge(read(u,b),read(u+step,b)){
                let hits=(-12..=12).filter(|&k|b+k>=low && b+k<high &&
                    edge(read(u,b+k),read(u+step,b+k))).count();
                if hits>=14{return Some(u+i32::from(step>0));}
            }
            u+=step;
        }
        None
    };
    let (l,r,t,b)=(scan(true,-1)?,scan(true,1)?,scan(false,-1)?,scan(false,1)?);
    let rect=Bounds{x:l,y:t,w:r-l,h:b-t};
    if rect.w<26 || rect.h<18 {return None;}
    let enough=|n:i32,hits:usize|hits as i32*10>=n*6;
    for u in [l,r] {
        if !enough(rect.h,(t..b).filter(|&v|edge(px(u-1,v),px(u,v))).count()){return None;}
    }
    for v in [t,b] {
        if !enough(rect.w,(l..r).filter(|&u|edge(px(u,v-1),px(u,v))).count()){return None;}
    }
    Some(rect)
}

#[test]
fn nested_photo_and_article(){
    let desk=Bounds{x:0,y:0,w:931,h:1005};
    let photo=Bounds{x:51,y:649,w:185,h:104};
    let card=Bounds{w:385,..photo};
    let items=vec![Item{rect:card,rank:1},Item{rect:photo,rank:0},Item{rect:photo,rank:0}];
    let mut s=Snap{items,loaded:true,..Snap::default()};
    unsafe{
        let f=Surface::new(desk.w,desk.h).unwrap();
        fill(f.dc,0,0,desk.w,desk.h,0xffffff);
        GdiFlush();
        let windows=[(null_mut(),desk)];
        s.update(&f,desk,&windows,(100,700));
        assert_eq!(s.highlighted(),photo);
        s.cycle(false);
        s.update(&f,desk,&windows,(101,700));
        assert_eq!(s.highlighted(),card);
        s.cycle(true);
        assert_eq!(s.highlighted(),photo);
    }
}
