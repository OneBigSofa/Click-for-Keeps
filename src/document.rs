use crate::i18n::tr;
use eframe::egui::{self, *};
use image::{RgbaImage, ImageEncoder, codecs::png::PngEncoder};
use std::{fs::OpenOptions, path::{Path,PathBuf}, io::{self, BufWriter, Write}};
use tiny_skia::{LineCap,LineJoin,Paint,PathBuilder,PixmapMut,Transform};
use crate::art::Icon;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode { Area, Window, Full, Unit, Fixed(i32,i32), Scroll }
impl Mode {
    pub const MODES:[Self;3]=[Self::Area,Self::Window,Self::Full];
    pub const CAPTURE_ROW:[Self;5]=[Self::Area,Self::Window,Self::Fixed(0,0),Self::Scroll,Self::Full];
    pub fn title(self)->&'static str {match self{
        Self::Area|Self::Unit=>tr("영역 지정", "Select area"), Self::Window=>tr("창 선택", "Window"), Self::Full=>tr("전체 화면", "Full screen"),
        Self::Fixed(..)=>tr("크기 지정", "Fixed size"),Self::Scroll=>tr("스크롤 캡처", "Scroll capture")
    }}
    pub fn icon(self)->Icon {match self{ Self::Area|Self::Unit=>Icon::Area,Self::Window=>Icon::Window,
        Self::Fixed(..)=>Icon::Fixed,Self::Scroll=>Icon::Scroll,Self::Full=>Icon::Full }}
    pub fn hint(self)->&'static str {match self{
        Self::Area|Self::Unit=>tr("원하는 범위를 사각형으로 드래그하거나, 테두리가 나타난 곳을 클릭하세요.", "Drag a rectangle or click a highlighted item."),
        Self::Window=>tr("캡처할 창을 클릭하세요.", "Click a window to capture it."),
        Self::Fixed(..)=>tr("가로와 세로 크기를 정한 뒤 캡처할 위치를 클릭하세요.", "Set the width and height, then click where you want to capture."),
        Self::Scroll=>tr("캡처할 범위를 드래그한 뒤 위아래로 스크롤하세요. 다 찍었으면 ‘완료’를 누르세요.", "Drag to select an area, scroll up or down, then click Done."),
        Self::Full=>tr("연결된 모든 모니터를 한 장에 담습니다.", "Capture all displays in one image."),
    }}
}
#[derive(Clone,Copy,PartialEq,Eq,Debug)]
pub enum Tool {Pen,Rectangle,Arrow,Pan}
impl Tool {
    pub fn icon(self)->Icon {match self {Self::Pen=>Icon::Pen,Self::Rectangle=>Icon::Square,Self::Arrow=>Icon::Arrow,Self::Pan=>Icon::Hand}}
}
#[derive(Clone)]
pub struct Mark {
    pub tool:Tool, pub width:f32, pub color:Color32,
    pub points:Vec<Pos2>,
}
impl Mark {
    pub fn extend(&mut self,q:Pos2){
        if self.tool!=Tool::Pen {self.points.truncate(1);}
        if self.points.last().is_some_and(|p|p.distance(q)>=0.2) {self.points.push(q);}
    }
    pub fn valid(&self)->bool {
        self.tool!=Tool::Pan && !self.points.is_empty() && (self.tool==Tool::Pen || self.points.len()>=2)
    }
    fn path(&self)->Vec<Pos2>{
        let a=self.points[0];
        let b=*self.points.last().unwrap();
        match self.tool {
            Tool::Arrow=>{
                let v=b-a;
                let unit=v.normalized();
                let len=(self.width*3.8+6.).min(v.length()*0.6);
                let f=b-unit*len;
                let perp=vec2(-unit.y,unit.x)*(len*0.54);
                vec![a,b,f+perp,b,f-perp]
            }
            Tool::Rectangle=>vec![a,pos2(b.x,a.y),b,pos2(a.x,b.y),a],
            _=>self.points.clone()
        }
    }
    pub fn preview(&self,p:&Painter,origin:Pos2,scale:f32) {
        let w=(self.width*scale).max(0.65);
        let pts:Vec<_>=self.path().into_iter().map(|q|origin+q.to_vec2()*scale).collect();
        if pts.len()==1 {p.circle_filled(pts[0],w*0.5,self.color);}
        else{p.add(Shape::line(pts,(w,self.color)));}
    }
    fn paint(&self,canvas:&mut PixmapMut<'_>,transform:Transform){
        if !self.valid(){return;}
        let mut brush=Paint::default();
        brush.anti_alias=true;
        brush.set_color_rgba8(self.color.r(),self.color.g(),self.color.b(),255);
        let points=self.path();
        let mut pb=PathBuilder::new();
        pb.move_to(points[0].x,points[0].y);
        if points.len()==1 {pb.line_to(points[0].x+0.01,points[0].y);}
        for pt in points.iter().skip(1){pb.line_to(pt.x,pt.y);}
        if self.tool==Tool::Rectangle {pb.close();}
        let pen=tiny_skia::Stroke{width:self.width,line_cap:LineCap::Round,line_join:LineJoin::Round,..Default::default()};
        if let Some(path)=pb.finish(){canvas.stroke_path(&path,&brush,&pen,transform,None);}
    }
}
pub struct Document {
    pub base:RgbaImage,
    // Keep the original kind, not the translated label. None = imported PNG.
    mode:Option<Mode>,
    pub time:String,
    pub thumb:TextureHandle,
    pub marks:Vec<Mark>,
    pub redo:Vec<Mark>,
    pub saved:bool,
}
impl Document {
    pub fn new(ctx:&Context,base:RgbaImage,mode:Option<Mode>,time:String)->Self {
        let thumb=texture(ctx,&base,440);
        Self{base,mode,time,thumb,marks:vec![],redo:vec![],saved:false}
    }
    pub fn title(&self)->&'static str {
        self.mode.map_or_else(||tr("PNG 이미지","PNG image"),Mode::title)
    }
    pub fn size(&self)->Vec2 {vec2(self.base.width() as f32,self.base.height() as f32)}
    pub fn starts_at_top(&self)->bool {
        self.mode==Some(Mode::Scroll) || (self.mode.is_none() && self.size().y>=2.*self.size().x)
    }
    pub fn undo(&mut self,forward:bool)->bool{
        let (src,dst)=if forward {(&mut self.redo,&mut self.marks)}else{(&mut self.marks,&mut self.redo)};
        if let Some(m)=src.pop(){dst.push(m);self.saved=false;true}else{false}
    }
    pub fn add(&mut self,m:Mark) {
        self.marks.push(m);self.redo.clear();self.saved=false;
    }
    pub fn rendered(&self)->RgbaImage { render(&self.base,&self.marks) }
    pub fn preview_rows(&self, rows:std::ops::Range<u32>)->RgbaImage {
        let image=image::imageops::crop_imm(&self.base,0,rows.start,self.base.width(),rows.end-rows.start).to_image();
        draw_marks(image,&self.marks,Transform::from_translate(0.,-(rows.start as f32)))
    }
}

pub fn texture(ctx:&Context,img:&RgbaImage,limit:u32)->TextureHandle {
    let max=limit.min(ctx.input(|i|i.max_texture_side) as u32).max(1);
    let longest=img.width().max(img.height());
    let reduced;
    let img=if longest>max {
        let scale=max as f64 / longest as f64;
        let scaled=|n:u32| ((n as f64*scale).round() as u32).max(1);
        reduced=image::imageops::resize(img,scaled(img.width()),scaled(img.height()),image::imageops::FilterType::Triangle);
        &reduced
    }else{img};
    ctx.load_texture("capture document",egui::ColorImage::from_rgba_unmultiplied([img.width() as usize,img.height() as usize],img.as_raw()),TextureOptions::LINEAR)
}
pub fn render(base:&RgbaImage,marks:&[Mark])->RgbaImage{
    draw_marks(base.clone(),marks,Transform::identity())
}
fn draw_marks(mut out:RgbaImage,marks:&[Mark],transform:Transform)->RgbaImage{
    if marks.is_empty(){return out}
    let (w,h)=out.dimensions();
    let alpha=out.as_raw().chunks_exact(4).any(|p|p[3]!=255);
    if alpha {
        for pixel in out.pixels_mut(){
            let a=pixel[3] as u32;
            for i in 0..3{pixel[i]=((pixel[i] as u32*a+127)/255) as u8;}
        }
    }
    if let Some(mut canvas)=PixmapMut::from_bytes(out.as_mut(),w,h) {
        for m in marks {m.paint(&mut canvas,transform);}
    }
    if alpha {
        for pixel in out.pixels_mut(){
            let a=pixel[3] as u32;
            if a>0 {for i in 0..3 {pixel[i]=((pixel[i] as u32*255+a/2)/a).min(255) as u8;}}
        }
    }
    out
}
pub fn save_new(path:&Path,img:&RgbaImage)->io::Result<()>{
    // Atomic create_new also protects against another program winning a race with the dialog.
    let f=OpenOptions::new().create_new(true).write(true).open(path)?;
    let mut out=BufWriter::new(f);
    let result=PngEncoder::new(&mut out).write_image(img.as_raw(),img.width(),img.height(),image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other).and_then(|_|out.flush());
    if result.is_err(){
        // Only this call's newly created, incomplete PNG may be removed.
        drop(out);
        let _=std::fs::remove_file(path);
    }
    result
}
pub fn save_capture(dir:&Path,filename:&str,img:&RgbaImage)->io::Result<PathBuf>{
    std::fs::create_dir_all(dir)?;
    let stem=filename.trim_end_matches(".png");
    let mut path=dir.join(filename);
    for n in 1..=1000{
        match save_new(&path,img){
            Ok(())=>return Ok(path),
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{
                path=dir.join(format!("{stem}_{n}.png"));
            }
            Err(e)=>return Err(e)
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
pub fn open_png(path:&Path)->Result<RgbaImage,String>{
    let mut reader=image::ImageReader::open(path).map_err(|_|tr("파일을 열 수 없어요.", "Could not open the file."))?;
    reader.set_format(image::ImageFormat::Png);
    let mut limits=image::Limits::default();
    limits.max_image_width=Some(32768);
    limits.max_image_height=Some(32768);
    limits.max_alloc=Some(300*1024*1024);
    reader.limits(limits);
    let img=reader.decode().map_err(|_|tr("PNG를 읽지 못했어요. 형식과 크기를 확인해 주세요.", "Could not read the PNG. Check the file format and size."))?;
    if img.width() as u64*img.height() as u64>60_000_000 {return Err(tr("이미지 크기가 너무 커요.", "This image is too large.").into())}
    Ok(img.into_rgba8())
}
