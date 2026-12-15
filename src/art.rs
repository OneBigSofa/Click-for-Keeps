use eframe::egui::*;
use std::sync::Arc;

// Graphite work surfaces, cool silver type, a single sea-glass accent.
// Keep white as a separate neutral multiplier for image data.
pub const INK: Color32 = rgb(240, 245, 245);
pub const TEXT: Color32 = rgb(211, 220, 222);
pub const SUB: Color32 = rgb(162, 178, 183);
pub const EDGE: Color32 = rgb(54, 67, 73);
pub const PAPER: Color32 = rgb(29, 38, 43);
pub const BG: Color32 = rgb(16, 22, 26);
pub const BAR: Color32 = rgb(13, 18, 22);
pub const RAISED: Color32 = rgb(37, 47, 53);
pub const TINT: Color32 = rgb(17, 49, 47);
pub const BRAND: Color32 = rgb(126, 225, 204);
pub const DEEP: Color32 = rgb(168, 241, 221);
pub const PALE: Color32 = rgb(31, 65, 65);
pub const SUCCESS: Color32 = rgb(134, 224, 175);
pub const RED: Color32 = rgb(255, 142, 144);
pub const CORAL: Color32 = rgb(255, 108, 111);
pub const ALERT: Color32 = rgb(164, 45, 58);
pub const DANGER: Color32 = rgb(74, 36, 44);
pub const SILVER: Color32 = rgb(185, 202, 206);
pub const fn rgb(r:u8,g:u8,b:u8)->Color32 {Color32::from_rgb(r,g,b)}
pub fn alpha(c: Color32,a:u8)->Color32 {Color32::from_rgba_unmultiplied(c.r(),c.g(),c.b(),a)}
pub fn box_at(x:f32,y:f32,w:f32,h:f32)->Rect {Rect::from_min_size(pos2(x,y),vec2(w,h))}
pub fn center(c:Pos2,w:f32,h:f32)->Rect {Rect::from_center_size(c,vec2(w,h))}
pub fn panel(p:&Painter,r:Rect,rad:u8,fill:Color32,edge:Color32) {
    p.rect(r,rad,fill,Stroke::new(1_f32,edge),StrokeKind::Inside);
}
pub fn card(p:&Painter,r:Rect,rad:u8,fill:Color32,edge:Color32){
    for (offset,a) in [(3.,24),(1.,38)] {
        p.rect_filled(r.translate(vec2(0.,offset)),rad,alpha(Color32::BLACK,a));
    }
    panel(p,r,rad,fill,edge)
}

// Static, unmodified OFL fonts: no user installation and no dependency on
// the Windows Korean language pack. Only the decorative Latin faces are optional.
const REGULAR: &[u8] = include_bytes!("fonts/NanumGothic-Regular.ttf");
pub static BOLD: &[u8] = include_bytes!("fonts/NanumGothic-Bold.ttf");

fn typefaces(sys: &std::path::Path) -> FontDefinitions {
    let mut fonts=FontDefinitions::empty();
    for (name,data) in [("body",REGULAR),("bold",BOLD)] {
        fonts.font_data.insert(name.into(),Arc::new(FontData::from_static(data)));
    }
    for family in [FontFamily::Proportional,FontFamily::Monospace] {
        fonts.families.insert(family,vec!["body".into()]);
    }
    let mut plain=vec!["bold".into(),"body".into()];
    fonts.families.insert(FontFamily::Name("strong".into()),plain.clone());
    let read_font=|candidates:&[&str]| candidates.iter().find_map(|s| std::fs::read(sys.join(s)).ok());
    if let Some(data)=read_font(&["segoeuib.ttf","segoeuisb.ttf"]){
        fonts.font_data.insert("wordmark".into(),Arc::new(FontData::from_owned(data)));
        plain.insert(0,"wordmark".into());
    }
    fonts.families.insert(FontFamily::Name("logo".into()),plain.clone());
    if let Some(data)=read_font(&["georgiai.ttf","cambriai.ttf","segoeuii.ttf"]){
        fonts.font_data.insert("keeps-italic".into(),Arc::new(FontData::from_owned(data)));
        plain.insert(0,"keeps-italic".into());
    }
    fonts.families.insert(FontFamily::Name("keeps".into()),plain);
    fonts
}

pub fn setup(ctx:&Context) {
    let sys=std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    ctx.set_fonts(typefaces(&sys));
    // Keep egui widgets (including numeric fields and tooltips) in sync with
    // our painted surfaces even when Windows reports a light theme on frame 1.
    ctx.set_theme(Theme::Dark);
    ctx.set_visuals(Visuals::dark());
    let pixels=ColorImage::from_rgba_unmultiplied([64,64],&crate::brand::mark(64));
    let mark=ctx.load_texture(crate::brand::NAME,pixels,TextureOptions::LINEAR);
    ctx.data_mut(|d|d.insert_temp(Id::new("keeps.logo"),mark));
    ctx.options_mut(|o| o.zoom_with_keyboard=false);
    ctx.style_mut(|s|{
        s.visuals.panel_fill=BG;
        s.visuals.window_fill=PAPER;
        s.visuals.extreme_bg_color=BG;
        s.visuals.faint_bg_color=RAISED;
        s.visuals.widgets.noninteractive.fg_stroke.color=TEXT;
        s.visuals.widgets.inactive.fg_stroke.color=TEXT;
        s.visuals.widgets.inactive.bg_fill=RAISED;
        s.visuals.widgets.inactive.weak_bg_fill=RAISED;
        s.visuals.widgets.hovered.bg_fill=PALE;
        s.visuals.widgets.hovered.weak_bg_fill=PALE;
        s.visuals.widgets.hovered.fg_stroke.color=DEEP;
        s.visuals.widgets.active.weak_bg_fill=PALE;
        s.visuals.window_stroke=Stroke::new(1_f32,EDGE);
        s.visuals.window_corner_radius=12.into();
        s.visuals.selection.bg_fill=PALE;
        s.visuals.selection.stroke.color=BRAND;
        s.visuals.widgets.hovered.bg_stroke.color=BRAND;
        s.visuals.widgets.active.bg_fill=PALE;
        s.visuals.widgets.active.fg_stroke.color=BRAND;
        s.spacing.tooltip_width=330.;
        s.interaction.tooltip_delay=0.48;
    });
}

pub fn font(size:f32,bold:bool)->FontId{
    if bold{FontId::new(size,FontFamily::Name("strong".into()))}else{FontId::proportional(size)}
}
pub fn app_icon()->IconData{
    IconData{width:64,height:64,rgba:crate::brand::mark(64)}
}

#[cfg(test)]
#[test]
fn ui_fonts_cover_korean_offline() {
    let ctx = Context::default();
    ctx.set_fonts(typefaces(std::path::Path::new("no-system-fonts")));
    let _ = ctx.run(Default::default(), |ctx| {
        ctx.fonts(|f| {
            for id in [font(14., false), font(16., true)] {
                for c in concat!(include_str!("studio.rs"), include_str!("resident.rs"),include_str!("i18n.rs"),
                    include_str!("record_panel.rs"), include_str!("native.rs"),include_str!("document.rs"),
                    include_str!("recorder.rs"), include_str!("movie.rs"),include_str!("stitch.rs"),include_str!("folders.rs"),include_str!("startup.rs"))
                    .chars().filter(|c| ('가'..='힣').contains(c)).collect::<std::collections::BTreeSet<_>>() {
                    assert!(f.has_glyph(&id,c), "missing {c}");
                }
                assert!(f.has_glyphs(&id,"Windows · Ctrl + Shift + R × © 0123456789"));
            }
        });
    });
}
pub fn logo(p:&Painter,c:Pos2,size:f32){
    if let Some(tex)=p.ctx().data(|d|d.get_temp::<TextureHandle>(Id::new("keeps.logo"))){
        p.image(tex.id(),center(c,size,size),box_at(0.,0.,1.,1.),Color32::WHITE);
    }
}
pub fn wordmark(p:&Painter,at:Pos2,size:f32,color:Color32){
    p.text(at,Align2::LEFT_CENTER,crate::brand::NAME,FontId::new(size,FontFamily::Name("logo".into())),color);
}
// The empty history shows one continuous, moonlit exposure. Keep it separate
// from the capture canvas: the source pixels and the PNG encoder never see it.
fn night_lake() -> ColorImage {
    const W:usize=1600;
    const H:usize=640;
    let hash=|mut n:u32|{
        n^=n>>16;
        n=n.wrapping_mul(0x7feb352d);
        n^=n>>15;
        n=n.wrapping_mul(0x846ca68b);
        ((n^(n>>16)) as f32)/(u32::MAX as f32)
    };
    let smooth=|t:f32|{let t=t.clamp(0.,1.);t*t*(3.-2.*t)};
    let noise=|x:f32|{
        let base=x.floor() as u32;
        let t=smooth(x.fract());
        hash(base)*(1.-t)+hash(base+1)*t
    };
    let mix=|a:[f32;3],b:[f32;3],t:f32|-> [f32;3] {
        let t=t.clamp(0.,1.);
        std::array::from_fn(|i|a[i]+(b[i]-a[i])*t)
    };
    let mut pixels=vec![Color32::TRANSPARENT;W*H];
    let shore=0.554;
    let moon=0.781;
    let base=[17.,25.,30.];
    for col in 0..W {
        let x=(col as f32+0.5)/W as f32;
        let dx=(x-moon)*2.5;
        let spread=dx.abs();
        let ripple=|seed:f32|{
            let mut n=0.;
            for i in 0..7{
                let freq=(1<<i) as f32;
                n+=(noise(seed+8.*x*freq)-0.5)/freq.powf(0.8);
            }
            n
        };
        let haze=0.492-0.093*spread+0.09*ripple(721.);
        let middle=0.52-0.195*(dx-0.05).abs()+0.075*ripple(96.);
        let low=0.568-0.29*(dx+0.018).abs()+0.062*ripple(340.);
        let near=0.658-0.42*(dx-0.025).abs()+0.079*ripple(4.);
        let falloff=smooth((x-0.34)/0.34);
        let air=(-3.8*dx*dx).exp();
        for row in 0..H {
            let y=(row as f32+0.5)/H as f32;
            let dy=y-0.393;
            let dist=(dx*dx+dy*dy).sqrt();
            let grain=hash((row*W+col) as u32);
            let t=y-shore;
            let mut color;
            if t<0. {
                color=mix([11.,26.,39.],[40.,123.,129.],smooth((y-0.16)/0.40));
                color=mix(color,[172.,220.,206.],air*smooth((y-0.315)/0.24));
                color=mix(color,[255.,240.,195.],0.31*(-dist*10.).exp());
                if grain>0.99954 && y<0.4 {
                    color=mix(color,[217.,242.,244.],0.36*(1.-smooth((y-0.26)/0.14)));
                }
                color=mix(color,[255.,246.,213.],smooth((0.047-dist)*H as f32));
                if y>haze {color=mix([68.,122.,130.],[158.,203.,193.],(y-haze)*7.2);}
                if y>middle {color=mix([34.,83.,96.],[104.,163.,164.],(y-middle)*5.2);}
                if y>low {color=mix([17.,53.,68.],[55.,103.,110.],(y-low)*5.6);}
                if y>near {color=mix([10.,30.,42.],[24.,57.,65.],(y-near)*3.6);}
            } else {
                // Broken horizontal highlights converge at the far bank.
                let band=row as f32*13.;
                let wave=noise(band+x*(170.-t*290.));
                let roll=noise(band*0.31+x*48.);
                let delta=(dx+(roll-0.5)*(0.045+t*0.56)).abs();
                color=mix([23.,67.,81.],[12.,29.,41.],smooth(t*4.3));
                color=mix(color,[132.,193.,187.],air*(-t*15.).exp()*0.96);
                let offset=(wave-0.5)*(0.004+t*0.084);
                let land=shore-t*0.55+offset;
                if land>low {color=mix(color,[19.,54.,68.],0.68);}
                if land>near {color=mix(color,[10.,29.,40.],0.84);}
                let streak=smooth((0.052+t*0.24-delta)*19.);
                color=mix(color,[255.,241.,198.],streak*(0.13+smooth((wave-0.32)*2.6))* (-t*6.5).exp());
                let light=(wave-0.5)*12.+(roll-0.5)*8.;
                color=color.map(|v|v+light);
            }
            let visible=falloff*smooth(y/0.175)*smooth((1.-y)/0.22);
            let c=mix(base,color,visible);
            let [r,g,b]=c.map(|v|(v+(grain-0.5)*5.*visible).round() as u8);
            pixels[row*W+col]=rgb(r,g,b);
        }
    }
    ColorImage{size:[W,H],pixels}
}

pub fn keepsakes(p:&Painter,r:Rect){
    static NIGHT:std::sync::OnceLock<Arc<ColorImage>>=std::sync::OnceLock::new();
    let id=Id::new("keeps.lake");
    let tex=p.ctx().data(|d|d.get_temp::<TextureHandle>(id)).unwrap_or_else(||{
        let image=NIGHT.get_or_init(||Arc::new(night_lake())).clone();
        let tex=p.ctx().load_texture("Moonlight",ImageData::Color(image),TextureOptions::LINEAR);
        p.ctx().data_mut(|d|d.insert_temp(id,tex.clone()));
        tex
    });
    let p=p.with_clip_rect(r);
    p.rect_filled(r,0,rgb(17,25,30));
    // Never stretch the moon, even in the compact or maximized window.
    let w=r.width().min(r.height()*5.4);
    let scene=Rect::from_center_size(r.right_center()-vec2(w/2.,0.),vec2(w,w*0.4));
    p.image(tex.id(),scene,box_at(0.,0.,1.,1.),Color32::WHITE);
    p.hline(r.x_range(),r.top(),(1.,EDGE));
}

#[derive(Clone,Copy)]
pub enum Icon{Area,Window,Full,Element,Fixed,Scroll,Pen,Square,Arrow,Hand,Undo,Redo}
pub fn symbol(p:&Painter,c:Pos2,size:f32,ico:Icon,col:Color32){
    let sc=size/24.;
    let pt=|x:f32,y:f32|c+vec2(x,y)*sc;
    let stroke=Stroke::new(1.9*sc,col);
    let line=|x,y,u,v|{p.line_segment([pt(x,y),pt(u,v)],stroke);};
    let frame=|w,h|{p.rect_stroke(center(c,w*sc,h*sc),2,stroke,StrokeKind::Middle);};
    match ico{
        Icon::Area|Icon::Full=>{
            for a in [-1.,1.] {for b in [-1.,1.] {
                line(a*10.,b*10.,a*10.,b*5.);line(a*10.,b*10.,a*5.,b*10.);
            }}
            if matches!(ico,Icon::Full){frame(10.,8.);}
            else{p.add(Shape::convex_polygon(vec![pt(-3.,-2.),pt(9.,2.),pt(4.,4.),pt(2.,10.)],col,Stroke::NONE));}
        }
        Icon::Window=>{frame(22.,18.);line(-11.,-3.,11.,-3.);for x in [-7.,-4.]{p.circle_filled(pt(x,-6.),sc,col);}}
        Icon::Element=>{
            frame(22.,18.);line(-4.,-9.,-4.,9.);
            p.rect_filled(center(pt(3.5,0.),8.*sc,10.*sc),1,col);
        }
        Icon::Fixed=>{
            frame(22.,14.);
            for x in [-6.,0.,6.]{line(x,-7.,x,if x==0.{0.}else{-3.});}
        }
        Icon::Scroll=>{
            line(-9.,-9.,-9.,9.);line(9.,-9.,9.,9.);line(0.,-9.,0.,9.);
            for y in [-1.,1.]{line(-4.,5.*y,0.,9.*y);line(0.,9.*y,4.,5.*y);}
        }
        // Draw the history controls even on systems without arrow glyphs.
        Icon::Undo|Icon::Redo=>{
            let d=if matches!(ico,Icon::Undo){1.}else{-1.};
            line(-9.*d,-4.,-4.*d,-9.);line(-9.*d,-4.,-4.*d,1.);
            line(-9.*d,-4.,3.*d,-4.);
            let arc=(0..=16).map(|i|{
                let a=std::f32::consts::PI*(i as f32/16.-0.5);
                pt((3.+6.*a.cos())*d,2.+6.*a.sin())
            }).collect();
            p.add(Shape::line(arc,stroke));
            line(3.*d,8.,-4.*d,8.);
        }
        Icon::Square=>frame(18.,15.),
        Icon::Pen=>{
            p.add(Shape::closed_line(vec![pt(-9.,9.),pt(-8.,4.),pt(5.,-9.),pt(9.,-5.),pt(-4.,8.)],stroke));
            line(2.,-6.,6.,-2.);
        }
        Icon::Arrow=>{line(-8.,8.,8.,-8.);line(0.,-8.,8.,-8.);line(8.,-8.,8.,0.);}
        Icon::Hand=>{
            for s in [-1.,1.]{line(0.,0.,9.*s,0.);line(0.,0.,0.,9.*s);
                for d in [-1.,1.]{line(9.*s,0.,5.*s,4.*d);line(0.,9.*s,4.*d,5.*s);}
            }
        }
    }
}
