//! Synthetic checks. These never read the user's desktop, clipboard or saved files.
use super::*;
use crate::native::Bounds;
use image::{ Rgba, RgbaImage };
use std::path::PathBuf;

fn sample(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let sky = Rgba([160+(y*62/h) as u8, 204+(y*38/h) as u8, 253, 255]);
        let u = x as f32/w as f32;
        let v = y as f32/h as f32;
        if v>0.75+0.05*(u*13.).cos() { Rgba([18, 137, 142, 255]) }
        else if v>0.56+0.17*(u*8.).cos() { Rgba([88, 116, 218, 255]) }
        else if v>0.54+0.10*(u*13.).sin() { Rgba([126, 154, 235, 255]) }
        else if ((u-0.7)*1.6).powi(2)+(v-0.28).powi(2)<0.008 { Rgba([255, 188, 46, 255]) }
        else { sky }
    })
}
#[cfg_attr(test, test)]
pub(super) fn coordinates() {
    let desk = Bounds { x: -1920, y: -240, w: 4480, h: 1680 };
    let drag = Bounds::between((360, 890), (-1550, -85));
    assert_eq!(drag.local(desk), Bounds { x: 370, y: 155, w: 1910, h: 975 });
    assert_eq!(Bounds::between((-2400, -960), (-1870, -230)).clip(desk).local(desk),
        Bounds { x: 0, y: 0, w: 50, h: 10 });
    assert_eq!(Bounds::between((0, 10), (0, 22)).w, 0);
}
#[cfg_attr(test, test)]
pub(super) fn annotations() {
    let colors = RgbaImage::from_raw(1, 2, vec![11, 22, 33, 255, 0, 0, 0, 0]).unwrap();
    let mut dib = [0;8];
    native::clipboard_pixels(&colors, &mut dib);
    assert_eq!(dib, [255, 255, 255, 255, 33, 22, 11, 255]);
    let base = RgbaImage::from_pixel(120, 80, Rgba([255, 255, 255, 255]));
    let mut pen = Mark { tool: Tool::Pen, width: 4., color: COLORS[0], points: vec![pos2(12., 8.)] };
    pen.extend(pos2(56., 8.));
    pen.extend(pos2(94., 13.));
    let mut rect = Mark { tool: Tool::Rectangle, width: 4., color: COLORS[3], points: vec![pos2(70., 50.)] };
    rect.extend(pos2(20., 20.));
    rect.extend(pos2(10., 20.));
    assert_eq!(rect.points.len(), 2);
    let arrow = Mark { tool: Tool::Arrow, width: 4., color: COLORS[4], points: vec![pos2(80., 26.), pos2(112., 58.)] };
    let img = render(&base, &[pen, rect, arrow]);
    for (x, y, i) in [(24, 8, 0), (40, 20, 3), (10, 40, 3), (96, 42, 4), (112, 58, 4)] {
        assert_eq!(img.get_pixel(x, y).0, COLORS[i].to_array());
    }
    assert_eq!(base.get_pixel(40, 20).0, [255;4]);
    assert_eq!(img.get_pixel(35, 35).0, [255;4]);
    let dot = Mark { tool: Tool::Pen, width: 4., color: COLORS[0], points: vec![pos2(13., 23.)] };
    assert_eq!(render(&base, &[dot]).get_pixel(13, 23).0, COLORS[0].to_array());
}
#[cfg_attr(test, test)]
pub(super) fn png_no_overwrite() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("png-tests");
    std::fs::create_dir_all(&dir).unwrap();
    let name = format!("검사-{}-{}.png", std::process::id(), native::stamp().1);
    let file = dir.join(name);
    let sample = sample(234, 116);
    save_new(&file, &sample).unwrap();
    let other = RgbaImage::new(200, 300);
    assert_eq!(save_new(&file, &other).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(open_png(&file).unwrap(), sample);
    std::fs::remove_file(file).unwrap();
}

fn tick(app: &mut Studio, ctx: &Context, events: Vec<Event>) {
    let input = RawInput { screen_rect: Some(box_at(0., 0., 900., 592.)), events, ..Default::default() };
    let _ = ctx.run(input, |ctx| app.draw(ctx, false));
}

fn down(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() }
}

fn click(app: &mut Studio, ctx: &Context, pos: Pos2) {
    tick(app, ctx, vec![Event::PointerMoved(pos), down(pos, true)]);
    tick(app, ctx, vec![down(pos, false)]);
    tick(app, ctx, vec![]);
}

#[test]
fn minimize_and_resume_to_newest_capture(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    let res=Resident::test_window(ctx.clone());
    app.apply_controls(res.prefs.get());
    app.res=Some(res.clone());
    tick(&mut app,&ctx,vec![]);
    for (index,(copy,save)) in [(true,false),(false,true),(true,true),(false,false)].into_iter().enumerate(){
        res.prefs.set(Prefs{background:index%2==0,auto_copy:copy,auto_save:save,..res.prefs.get()});
        assert!(res.visible());
        click(&mut app,&ctx,pos2(784.,28.));
        assert!(!app.exiting && !res.visible() && !res.blocked.get());
        res.test_completion(None,false,false);
        assert!(!res.visible() && !res.busy() && app.docs.len()==index);
        let image=sample(80+index as u32,60);
        res.test_completion(Some(image.clone()),copy,save);
        assert!(res.visible());
        tick(&mut app,&ctx,vec![]);
        assert!(!app.exiting && app.popup.is_none() && app.view.is_some());
        assert_eq!(app.active,Some(0));
        assert_eq!(app.docs.len(),index+1);
        assert_eq!(app.docs[0].base,image);
        assert_eq!(app.docs[0].saved,save);
    }
    res.close_test_window();
}

fn long_editor() -> (Studio, Context) {
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    let input=RawInput {screen_rect: Some(box_at(0.,0.,900.,592.)),..Default::default()};
    let _=ctx.run(input, |ctx|app.add(ctx,sample(600,2000),Some(Mode::Scroll)));
    tick(&mut app,&ctx,vec![Event::PointerMoved(pos2(450.,300.))]);
    (app,ctx)
}

fn drag_button(app:&mut Studio,ctx:&Context,button:PointerButton,from:Pos2,to:Pos2){
    let event=|pos,pressed| Event::PointerButton {pos,button,pressed,modifiers:Modifiers::default()};
    tick(app,ctx,vec![Event::PointerMoved(from),event(from,true)]);
    tick(app,ctx,vec![Event::PointerMoved(to)]);
    tick(app,ctx,vec![event(to,false)]);
}

#[test]
fn long_capture_starts_at_top_and_scrollbar_reaches_last_pixel() {
    let (mut app,ctx)=long_editor();
    // The 900 x 592 window has an 832 x 311 image viewport at (34,205).
    let top=(2000.-311.)/2.;
    assert_eq!(app.zoom,Some(1.));
    assert_eq!(app.pan,vec2(0.,top));
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(873.,220.),pos2(873.,546.));
    assert_eq!(app.pan,vec2(0.,-top));
    assert!(app.docs[0].marks.is_empty());
    click(&mut app,&ctx,pos2(330.,515.));
    assert_eq!(app.docs[0].marks[0].points[0],pos2(180.,1999.));
    let saved=app.docs[0].rendered();
    assert_eq!(saved.dimensions(),(600,2000));
    assert_eq!(saved.get_pixel(180,1999).0,COLORS[0].to_array());
    assert_eq!(saved.get_pixel(0,0),app.docs[0].base.get_pixel(0,0));
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(873.,500.),pos2(873.,180.));
    assert_eq!(app.pan,vec2(0.,top));
    click(&mut app,&ctx,pos2(758.,560.)); // Fit
    assert!(app.zoom.is_none());
    assert_eq!(app.pan,Vec2::ZERO);
}

#[test]
fn middle_drag_keeps_the_drawing_tool_and_does_not_zoom_or_draw() {
    let (mut app,ctx)=long_editor();
    app.tool=Tool::Arrow;
    let before=app.pan;
    drag_button(&mut app,&ctx,PointerButton::Middle,pos2(450.,410.),pos2(490.,290.));
    assert_eq!(app.pan,before+vec2(40.,-120.));
    assert_eq!(app.tool,Tool::Arrow);
    assert!(app.docs[0].marks.is_empty());
    assert!(app.dragging.is_none());
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(490.,290.),pos2(540.,320.));
    assert_eq!(app.docs[0].marks[0].points,vec![pos2(300.,205.),pos2(350.,235.)]);
    wheel(&mut app,&ctx,MouseWheelUnit::Line,1.);
    assert_eq!(app.zoom,Some(1.2));
}

#[test]
fn editor_two_scrollbars_are_independent_and_clamp_after_resize(){
    let (mut app,ctx)=long_editor();
    let origin=pos2(450.,360.5);
    tick(&mut app,&ctx,vec![Event::PointerMoved(origin)]);
    wheel(&mut app,&ctx,MouseWheelUnit::Line,3.);
    let scaled=app.docs[0].size()*app.zoom.unwrap();
    let extra=(scaled.x-832.)/2.;
    assert!(extra>0.);
    let y=app.pan.y;
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(450.,523.),pos2(890.,522.));
    assert!((app.pan.x+extra).abs()<0.001);
    assert_eq!(app.pan.y,y);
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(740.,523.),pos2(10.,524.));
    assert!((app.pan.x-extra).abs()<0.001);
    assert!(app.docs[0].marks.is_empty());
    let input=RawInput{screen_rect:Some(box_at(0.,0.,1420.,740.)),..Default::default()};
    let _=ctx.run(input,|ctx|app.draw(ctx,false));
    assert_eq!(app.pan.x,0.);
    assert!((y-app.pan.y-74.).abs()<0.001);
}

#[test]
fn panning_survives_leaving_the_canvas_but_stops_on_release() {
    let (mut app,ctx)=long_editor();
    let start=app.pan;
    drag_button(&mut app,&ctx,PointerButton::Middle,pos2(420.,460.),pos2(420.,128.));
    tick(&mut app,&ctx,vec![Event::PointerMoved(pos2(465.,340.))]);
    assert_eq!(app.pan,start-vec2(0.,332.));
    assert!(!app.navigation.busy());
    assert!(app.docs[0].marks.is_empty());
    app.tool=Tool::Pan;
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(465.,340.),pos2(465.,396.));
    assert_eq!(app.pan,start-vec2(0.,276.));
    app.open(&ctx,0);
    tick(&mut app,&ctx,vec![]);
    assert_eq!(app.pan,start);
}

#[test]
fn oversize_capture_scrolls_in_full_resolution_with_annotations() {
    let (mut app,ctx)=long_editor();
    app.add(&ctx,sample(120,24000),Some(Mode::Scroll));
    tick(&mut app,&ctx,vec![]);
    let first=app.view.as_ref().unwrap();
    assert_eq!(first.rows.start,0);
    assert_eq!(first.texture.size()[0],120);
    assert!(first.rows.end<24000);
    drag_button(&mut app,&ctx,PointerButton::Primary,pos2(873.,210.),pos2(873.,545.));
    click(&mut app,&ctx,pos2(450.,510.));
    let last=app.view.as_ref().unwrap();
    assert_eq!(last.rows.end,24000);
    assert_eq!(last.texture.size()[0],120);
    let doc=&app.docs[0];
    let band=doc.preview_rows(last.rows.clone());
    let saved=doc.rendered();
    assert_eq!(saved.get_pixel(60,23994).0,COLORS[0].to_array());
    assert_eq!(band.as_raw(),&saved.as_raw()[(last.rows.start*120*4) as usize..]);
    click(&mut app,&ctx,pos2(758.,560.));
    assert_eq!(app.view.as_ref().unwrap().rows,0..24000);
}

fn wheel_editor() -> (Studio, Context) {
    let ctx = Context::default();
    crate::art::setup(&ctx);
    let mut app = Studio::init(0);
    let _ = ctx.run(RawInput::default(), |ctx| app.add(ctx, sample(600, 300), None));
    tick(&mut app, &ctx, vec![Event::PointerMoved(pos2(530., 310.))]);
    (app, ctx)
}

fn wheel(app: &mut Studio, ctx: &Context, unit: MouseWheelUnit, y: f32) {
    tick(app, ctx, vec![Event::MouseWheel {
        unit, delta: vec2(0., y), modifiers: Modifiers::default(),
    }]);
}

#[test]
fn wheel_split_notch_matches_one_full_notch() {
    let (mut app, ctx) = wheel_editor();
    // One Windows detent (120 units), split across 18 frames: 12*7 + 6*6.
    let notch = |app: &mut Studio, direction: f32| {
        for i in 0..18 {
            let units = if i < 12 { 7. } else { 6. };
            wheel(app, &ctx, MouseWheelUnit::Line, direction * units / 120.);
        }
    };
    notch(&mut app, 1.);
    let up = app.zoom.unwrap_or(1.);
    notch(&mut app, -1.);
    let back = app.zoom.unwrap_or(1.);
    assert!((up - 1.2).abs() < 1e-5 && (back - 1.).abs() < 1e-5,
        "100% -> {:.1}% -> {:.1}%", up * 100., back * 100.);
    assert!(app.pan.length() < 0.001);
}

#[test]
fn wheel_one_step_keeps_cursor_anchor_and_stops() {
    let (mut app, ctx) = wheel_editor();
    wheel(&mut app, &ctx, MouseWheelUnit::Line, 1.);
    for _ in 0..25 { tick(&mut app, &ctx, vec![]); }
    assert!((app.zoom.unwrap() - 1.2).abs() < 1e-5);
    let offset = pos2(530., 310.) - pos2(450., 360.5);
    assert!((app.pan + offset * 0.2).length() < 0.001);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, -1.);
    assert!((app.zoom.unwrap() - 1.).abs() < 1e-5);
    assert!(app.pan.length() < 0.001);
}

#[test]
fn wheel_counts_whole_steps_only_on_the_current_canvas() {
    let (mut app, ctx) = wheel_editor();
    for _ in 0..119 { wheel(&mut app, &ctx, MouseWheelUnit::Line, 1. / 120.); }
    assert!(app.zoom.is_none());
    wheel(&mut app, &ctx, MouseWheelUnit::Line, 1. / 120.);
    assert!((app.zoom.unwrap() - 1.2).abs() < 1e-5);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, -0.5);
    tick(&mut app, &ctx, vec![Event::PointerMoved(pos2(25., 80.))]);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, -1.);
    tick(&mut app, &ctx, vec![Event::PointerMoved(pos2(530., 310.))]);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, -0.5);
    assert!((app.zoom.unwrap() - 1.2).abs() < 1e-5);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, 2.);
    assert!((app.zoom.unwrap() - 1.2_f32.powi(3)).abs() < 1e-5);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, 0.5);
    app.open(&ctx, 0);
    wheel(&mut app, &ctx, MouseWheelUnit::Line, 0.5);
    assert!(app.zoom.is_none());
}

#[cfg_attr(test, test)]
pub(super) fn edit_and_reopen() {
    let ctx = Context::default();
    crate::art::setup(&ctx);
    let mut app = Studio::init(0);
    let _ = ctx.run(RawInput::default(), |ctx| app.add(ctx, sample(600, 300), Some(Mode::Area)));
    tick(&mut app, &ctx, vec![]);
    for (idx, tool) in [(1, Tool::Pen), (2, Tool::Rectangle), (3, Tool::Arrow)] {
        let tool_x = (900.-621.)/2.+18.+42.*idx as f32;
        click(&mut app, &ctx, pos2(tool_x, 148.));
        assert!(app.tool == tool);
        let a = pos2(280., 280.+idx as f32*30.);
        let b = pos2(485., 310.+idx as f32*30.);
        tick(&mut app, &ctx, vec![Event::PointerMoved(a), down(a, true)]);
        tick(&mut app, &ctx, vec![Event::PointerMoved(b)]);
        tick(&mut app, &ctx, vec![down(b, false)]);
        assert_eq!(app.docs[0].marks.len(), idx, "도구 {idx}");
    }
    click(&mut app, &ctx, pos2(688., 148.));
    assert_eq!(app.docs[0].marks.len(), 2, "실행 취소");
    click(&mut app, &ctx, pos2(730., 148.));
    assert_eq!(app.docs[0].marks.len(), 3, "다시 실행");
    let edited = app.docs[0].rendered();
    assert_ne!(edited, app.docs[0].base);
    click(&mut app, &ctx, pos2(36., 88.));
    assert!(app.active.is_none());
    tick(&mut app, &ctx, vec![]);
    click(&mut app, &ctx, pos2(99., 449.));
    assert_eq!(app.active, Some(0));
    assert_eq!(edited, app.docs[0].rendered());
}

#[test]
fn plain_numbers_never_capture(){
    let ctx=Context::default();
    let mut app=Studio::init(0);
    for key in [Key::Num1,Key::Num2,Key::Num3]{
        let ev=Event::Key{key,physical_key:Some(key),pressed:true,repeat:false,modifiers:Modifiers::default()};
        let _=ctx.run(RawInput{events:vec![ev],..Default::default()},|ctx|app.shortcuts(ctx));
        assert!(app.action==Action::None);
    }
}

#[test]
fn capture_letters_do_not_copy_or_save(){
    let ctx=Context::default();
    let mut app=Studio::init(0);
    for (key,action) in [(Key::C,Action::Copy),(Key::S,Action::Save)]{
        for shift in [true,false]{
            let modifiers=Modifiers{ctrl:true,command:true,shift,..Default::default()};
            let ev=Event::Key{key,physical_key:Some(key),pressed:true,repeat:false,modifiers};
            app.action=Action::None;
            let _=ctx.run(RawInput{modifiers,events:vec![ev],..Default::default()},|ctx|app.shortcuts(ctx));
            assert!(app.action==if shift{Action::None}else{action},"{key:?}, Shift={shift}");
            let up=Event::Key{key,physical_key:Some(key),pressed:false,repeat:false,modifiers};
            let _=ctx.run(RawInput{events:vec![up],..Default::default()},|ctx|app.shortcuts(ctx));
        }
    }
}

#[test]
fn recording_combinations_leave_editor_tools_alone(){
    for (key,tool) in [(Key::R,Tool::Rectangle),(Key::P,Tool::Pen)]{
        for modified in [false,true]{
            let ctx=Context::default();
            let mut app=Studio::init(0);
            app.tool=Tool::Pan;
            let modifiers=Modifiers{ctrl:modified,command:modified,shift:modified,..Default::default()};
            let ev=Event::Key{key,physical_key:Some(key),pressed:true,repeat:false,modifiers};
            let _=ctx.run(RawInput{modifiers,events:vec![ev],..Default::default()},|ctx|app.shortcuts(ctx));
            assert!(app.action==Action::None);
            assert!(app.tool==if modified{Tool::Pan}else{tool});
        }
    }
}

#[test]
fn full_screen_guide_is_visible_before_recording_and_on_pause(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    let area=box_at(0.,0.,740.,496.);
    let key=app.record_toggle_key().unwrap();
    for mode in [Mode::Area,Mode::Window,Mode::Full]{
        // Deliberately disagree with the saved preference, like the launcher can.
        app.options.mode=if mode==Mode::Full{Mode::Area}else{Mode::Full};
        for stage in [Stage::Selecting,Stage::Ready,Stage::Starting,Stage::Recording,Stage::Paused,Stage::Saving]{
            let out=ctx.run(RawInput{screen_rect:Some(area),..Default::default()},|ctx|{
                app.control_card(&ctx.debug_painter(),area,Some(stage),Some(mode),None,Some(&key),Some("Ctrl + Shift + P"));
            });
            let shown=out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==key));
            assert_eq!(shown,mode==Mode::Full && matches!(stage,Stage::Ready|Stage::Paused));
        }
    }
}

#[test]
fn full_screen_guide_fits_both_languages_and_unavailable_keys(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let app=Studio::init(0);
    let area=box_at(0.,0.,740.,496.);
    for language in [Language::Korean,Language::English]{
        i18n::TEST_LANGUAGE.set(Some(language));
        for (stage,key,pause) in [Stage::Ready,Stage::Paused].into_iter().flat_map(|stage|[
            (stage,Some("Ctrl + Shift + R"),Some("Ctrl + Shift + P")),
            (stage,Some("Ctrl + Shift + Alt + F11"),Some("Ctrl + Shift + Alt + F10")),
            (stage,Some("Ctrl + F7"),None),(stage,None,Some("F9")),(stage,None,None)]){
            let mut card=Rect::NOTHING;
            let out=ctx.run(RawInput{screen_rect:Some(area),..Default::default()},|ctx|{
                card=app.control_card(&ctx.debug_painter(),area,Some(stage),Some(Mode::Full),
                    Some((11520,2160)),key,pause);
            });
            assert!(area.contains_rect(card));
            let mut content=card.shrink2(vec2(24.,0.));
            content.max.y=card.bottom()-68.; // Leave the action row free.
            let mut labels=vec![];
            for s in &out.shapes{
                if let Shape::Text(t)=&s.shape{
                    let name=t.galley.text();
                    let r=Rect::from_min_size(t.pos,t.galley.size());
                    assert!(content.contains_rect(r),"{name} out of bounds: {r:?}");
                    assert!(!labels.iter().any(|(_,other)|r.intersects(*other)), "overlap at {name}");
                    labels.push((name,r));
                }
            }
            assert!(labels.iter().any(|(s,_)|s.contains(tr("원격 화면", "Remote desktop"))));
            if let Some(pause)=pause{assert!(labels.iter().any(|(s,_)|s.ends_with(pause)));}
            if let Some(key)=key{
                assert!(labels.iter().any(|(s,r)|*s==key && r.height()>=28.));
                assert!(labels.iter().any(|(s,_)|s.contains(tr("녹화가 끝나고 저장","stop and save"))));
                assert!(!labels.iter().any(|(s,_)|s.contains(tr("한 번 누르면","Press once"))));
            }else{
                assert!(labels.iter().any(|(s,_)|s.contains(tr("저장 종료","Stop & save"))));
                assert!(!labels.iter().any(|(s,_)|s.contains("Ctrl")));
            }
        }
    }
    i18n::TEST_LANGUAGE.set(None);
}

#[test]
fn recording_key_labels_in_both_dialogs(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    for kind in [Popup::Shortcuts,Popup::Record]{
        app.popup=Some(kind);
        let screen=box_at(0.,0.,740.,496.);
        let out=ctx.run(RawInput{screen_rect:Some(screen),..Default::default()},|ctx|app.draw(ctx,false));
        let texts:Vec<_>=out.shapes.iter().filter_map(|s|match &s.shape{
            Shape::Text(t)=>Some(t.galley.text()),_=>None,
        }).collect();
        for key in ["Ctrl + Shift + R","Ctrl + Shift + P"]{
            assert!(texts.iter().any(|text|text.starts_with(key)),"Missing {key}");
        }
        if kind==Popup::Shortcuts{
            let bounds=|text:&str|out.shapes.iter().find_map(|s|match &s.shape{
                Shape::Text(t) if t.galley.text()==text=>Some(Rect::from_min_size(t.pos,t.galley.size())),
                _=>None,
            }).expect("shortcut text");
            for (i,((action,_),_,_)) in resident::REC_KEYS.into_iter().enumerate(){
                let key=bounds(&Prefs::default().label(resident::SHORTCUTS.len()+i).unwrap());
                let name=bounds(action);
                assert!(key.top()-name.bottom()>=6. && key.center().x>name.left() && key.center().x<name.left()+202.,"{action} must sit above its key");
                assert!(screen.contains_rect(key) && screen.contains_rect(name));
            }
        }
    }
}

#[test]
fn shortcut_editing_cancel_and_conflict(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    app.popup=Some(Popup::Shortcuts);
    tick(&mut app,&ctx,vec![]);
    click(&mut app,&ctx,pos2(408.,428.));
    assert_eq!(app.key_slot,Some(6));
    let key=|key,m|Event::Key{key,physical_key:Some(key),pressed:true,repeat:false,modifiers:m};
    tick(&mut app,&ctx,vec![key(Key::P,Modifiers::CTRL|Modifiers::SHIFT)]);
    assert!(app.key_error.as_deref().unwrap().contains("일시 정지"));
    assert_eq!(app.key_slot,Some(6));
    tick(&mut app,&ctx,vec![key(Key::Escape,Modifiers::default())]);
    assert!(app.key_slot.is_none() && app.popup==Some(Popup::Shortcuts));
    assert_eq!(app.prefs(),Prefs::default());
}

#[test]
fn shortcut_cards_keep_the_original_slots(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    app.popup=Some(Popup::Shortcuts);
    for lang in [Language::Korean,Language::English]{
        i18n::TEST_LANGUAGE.set(Some(lang));
        let out=ctx.run(RawInput{screen_rect:Some(box_at(0.,0.,900.,592.)),..Default::default()},|ctx|app.draw(ctx,true));
        let key_at=|letter:char|out.shapes.iter().rev().find_map(|s|match &s.shape{
            Shape::Text(t) if t.galley.text()==format!("Ctrl + Shift + {letter}")=>Some(t.pos+t.galley.size()*0.5),
            _=>None
        }).unwrap();
        for (i,(letter,slot)) in [('C',0),('W',1),('A',3),('D',2),('F',5),('S',4),('R',6),('P',7)].into_iter().enumerate(){
            let pos=key_at(letter);
            let name=resident::action_name(slot);
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t)
                if t.galley.text()==name && t.pos.y<pos.y && pos.y-t.pos.y<50. &&
                (pos.x-t.pos.x-if i<6{42.}else{83.}).abs()<2.)), "{name}: {letter}");
            let prev=key_at(['C','C','W','C','D','F','D','R'][i]);
            if i==3||i==6{assert!(pos.y>prev.y)}else if i>0{assert!(pos.x>prev.x && pos.y==prev.y)}
            click(&mut app,&ctx,pos);
            assert_eq!(app.key_slot,Some(slot));
            click(&mut app,&ctx,pos);
            assert!(app.key_slot.is_none());
        }
    }
    i18n::TEST_LANGUAGE.set(None);
}

#[test]
fn windows_notices_open_and_return_to_settings(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    app.popup=Some(Popup::General);
    tick(&mut app,&ctx,vec![]);
    click(&mut app,&ctx,pos2(348.,430.));
    assert!(app.popup==Some(Popup::Notices));
    let out=ctx.run(RawInput{screen_rect:Some(box_at(0.,0.,900.,592.)),..Default::default()},|ctx|app.draw(ctx,true));
    for name in ["저작권 및 라이선스","NanumGothic Regular","Copyright (c) 2010","설정으로"] {
        let visible=out.shapes.iter().filter_map(|s|if let Shape::Text(t)=&s.shape{Some(t.galley.text())}else{None}).collect::<Vec<_>>();
        assert!(visible.iter().any(|s|s.contains(name)),"missing {name}: {visible:?}");
    }
    click(&mut app,&ctx,pos2(803.,547.));
    assert!(app.popup==Some(Popup::General));
}

#[test]
fn switch_settings_in_place(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    tick(&mut app,&ctx,vec![]);
    click(&mut app,&ctx,pos2(652.,28.));
    assert!(app.popup==Some(Popup::General));
    for (idx,page) in [(1,Popup::CaptureSettings),(2,Popup::Record),(3,Popup::Shortcuts),(0,Popup::General)]{
        click(&mut app,&ctx,pos2(181.,154.+idx as f32*50.));
        assert!(app.popup==Some(page));
    }
    click(&mut app,&ctx,pos2(724.,504.));
    assert!(app.popup.is_none());
}

#[test]
fn recording_options_are_explicit(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    tick(&mut app,&ctx,vec![]);
    click(&mut app,&ctx,pos2(520.,28.));
    assert!(app.popup.is_none());
    click(&mut app,&ctx,pos2(814.,244.));
    assert!(app.popup==Some(Popup::Record));
    assert!(!app.options.mic && !app.options.system && app.options.cursor);
    let origin=pos2(287.,56.);
    click(&mut app,&ctx,origin+vec2(300.,100.));
    assert_eq!(app.options.mode,Mode::Window);
    click(&mut app,&ctx,origin+vec2(168.,187.));
    assert!(app.options.system && !app.options.mic);
    click(&mut app,&ctx,origin+vec2(293.,179.));
    assert!(app.options.system && app.options.mic);
    click(&mut app,&ctx,origin+vec2(185.,264.));
    assert_eq!(app.options.fps,15);
    click(&mut app,&ctx,origin+vec2(258.,449.));
    assert!(app.popup.is_none() && app.res.is_none());
}

#[test]
fn recording_and_brush_controls_restored_together(){
    let mut first=Studio::init(0);
    first.options.system=true;
    first.options.cursor=false;
    first.options.fps=15;
    first.options.mode=Mode::Window;
    first.tool=Tool::Rectangle;
    first.color=4;
    first.width=8.;
    let (tx,rx)=std::sync::mpsc::channel();
    first.mic_check=Some(rx);
    tx.send(Err("disconnected".to_owned())).unwrap();
    first.sound_check_done();
    let p=first.controls(Prefs::default());
    assert!(p.video.system && !p.video.mic);
    let mut next=Studio::init(0);
    next.apply_controls(p);
    assert_eq!(next.controls(Prefs::default()),p);
    assert_eq!(next.area_shortcut().unwrap(),recorder::Options{mode:Mode::Area,..p.video});
}

#[test]
fn recording_shortcut_forces_only_the_area(){
    let mut app=Studio::init(0);
    app.options=recorder::Options{mode:Mode::Full,mic:true,system:true,cursor:false,fps:15};
    for popup in [None,Some(Popup::General),Some(Popup::Record)]{
        app.popup=popup;
        let o=app.area_shortcut().unwrap();
        assert_eq!(o.mode,Mode::Area);
        assert!(o.system && o.mic && !o.cursor && o.fps==15);
        assert_eq!(app.options.mode,Mode::Full);
    }
    app.popup=Some(Popup::Shortcuts);
    app.key_slot=Some(resident::SHORTCUTS.len());
    assert!(app.area_shortcut().is_none());
    app.key_slot=None;
    app.popup=Some(Popup::Exit);
    assert!(app.area_shortcut().is_none());
    app.popup=None;
    app.mic_check=Some(std::sync::mpsc::channel().1);
    assert!(app.area_shortcut().is_none());
}

#[test]
fn native_widgets_follow_the_app_palette_on_light_and_dark_windows(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    for system_theme in [Some(Theme::Light),Some(Theme::Dark),None] {
        let _=ctx.run(RawInput{system_theme,..Default::default()}, |ctx| {
            let style=ctx.style();
            assert!(style.visuals.dark_mode);
            assert_eq!(style.visuals.widgets.inactive.weak_bg_fill,RAISED);
            assert_eq!(style.visuals.widgets.inactive.fg_stroke.color,TEXT);
        });
    }
}

#[test]
fn dark_surfaces_keep_text_legible(){
    fn luminance(c: Color32) -> f32 {
        let channel = |byte:u8| {
            let x = byte as f32 / 255.;
            if x <= 0.04045 { x/12.92 } else { ((x+0.055)/1.055).powf(2.4) }
        };
        0.2126*channel(c.r()) + 0.7152*channel(c.g()) + 0.0722*channel(c.b())
    }
    for (fg,bg) in [(INK,BG),(TEXT,PAPER),(SUB,PAPER),(TINT,BRAND),(BRAND,PALE),
                    (RED,DANGER),(INK,ALERT),(SUCCESS,PAPER),(SILVER,RAISED)] {
        let (a,b)=(luminance(fg),luminance(bg));
        assert!((a.max(b)+0.05)/(a.min(b)+0.05)>=4.5, "{fg:?} on {bg:?}");
    }
}

#[test]
fn frame_and_flash_survive_small_icon_sizes(){
    for n in [16usize,24,32,48,64,128,256] {
        let bytes=crate::brand::mark(n as u32);
        assert_eq!(bytes.len(),4*n*n);
        assert_eq!(bytes[3],0);
        let at=|x:usize| &bytes[4*(n*n/2+x)..][..4];
        let edge=at(n*19/100);
        assert!(edge[1]>185 && edge[0]<185 && edge[3]==255,"frame at {n}");
        let flash=at(n*65/100);
        assert!(flash[0]>215 && flash[1]>200 && flash[3]==255,"flash at {n}");
    }
}

#[test]
fn editor_and_recent_capture_keep_the_source_colors(){
    let (mut app,ctx)=wheel_editor();
    for home in [false,true] {
        if home { app.home(&ctx); }
        let id=if home { app.docs[0].thumb.id() } else { app.view.as_ref().unwrap().texture.id() };
        let input=RawInput{screen_rect:Some(box_at(0.,0.,900.,592.)),..Default::default()};
        let out=ctx.run(input,|ctx|app.draw(ctx,false));
        let mut found=false;
        for s in &out.shapes {
            if let Shape::Mesh(m)=&s.shape {
                if m.texture_id==id {
                    found=true;
                    assert!(m.vertices.iter().all(|v|v.color==Color32::WHITE));
                }
            }
        }
        assert!(found, "missing capture texture, home={home}");
    }
}

#[test]
fn click_for_keeps_identity_in_settings_and_filename(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    assert!(native::stamp().1.starts_with("ClickForKeeps_"));
    let icon=crate::art::app_icon();
    assert_eq!(icon.rgba.len(),(icon.width*icon.height*4) as usize);
    assert_eq!(icon.rgba[3],0);
    for page in [Popup::General,Popup::CaptureSettings,Popup::Record,Popup::Shortcuts]{
        app.popup=Some(page);
        let out=ctx.run(RawInput{screen_rect:Some(box_at(0.,0.,740.,496.)),..Default::default()},|ctx|app.draw(ctx,true));
        for name in ["Click for Keeps","개발: Eun-gyeol","Team One Big Sofa","앱 종료"]{
            assert!(out.shapes.iter().any(|s|matches!(&s.shape,Shape::Text(t) if t.galley.text()==name)),"{name}");
        }
    }
}

#[test]
fn launcher_recording_buttons_and_spacing(){
    for (w,h) in [(740.,496.),(820.,560.),(900.,592.),(1440.,900.)]{
        let ctx=Context::default();
        crate::art::setup(&ctx);
        let mut app=Studio::init(0);
        app.options.mic=true;
        app.options.system=true;
        app.delay=10;
        let rect=box_at(0.,0.,w,h);
        let run=|app:&mut Studio,events|ctx.run(RawInput{screen_rect:Some(rect),events,..Default::default()},|ctx|app.draw(ctx,true));
        let out=run(&mut app,vec![]);
        let text:Vec<_>=out.shapes.iter().filter_map(|s|match &s.shape{
            Shape::Text(t)=>Some((t.galley.text(),Rect::from_min_size(t.pos,t.galley.size()))),
            _=>None,
        }).collect();
        for (i,(name,r)) in text.iter().enumerate(){
            assert!(rect.contains_rect(*r),"{name} outside {w}x{h}");
            for (other,b) in &text[..i]{
                assert!(!r.intersects(*b),"{name} overlaps {other} on {w}x{h}");
            }
        }
        for line in ["Click for Keeps","Screen Capture & Recording","Capture the smile. Record the laugh.","Developed by Eun-gyeol","Team One Big Sofa"] {
            assert!(text.iter().any(|(s,_)|*s==line),"missing {line} at {w}x{h}");
        }
        assert!(text.iter().any(|(s,_)|s.starts_with("Windows")));
        let at=|label:&str|text.iter().find(|(s,_)|*s==label).unwrap().1.center();
        assert!(at("새 캡처").y<at("새 녹화").y && at("새 녹화").y<at("최근 캡처").y);
        assert!(!text.iter().any(|(s,_)|*s=="화면 녹화" || *s=="녹화 제어"));
        assert!(at("녹화 설정").y>at("설정").y);
        for (name,want) in [("사진 저장 폴더",Action::Folder(Kind::Photo,FolderAction::Open)),("캡처 설정",Action::Popup(Popup::CaptureSettings))]{
            let pos=at(name);
            assert_eq!(pos.y,at("새 캡처").y);
            app.action=Action::None;
            run(&mut app,vec![Event::PointerMoved(pos),down(pos,true)]);
            run(&mut app,vec![down(pos,false)]);
            assert!(app.action==want,"wrong action: {name}");
        }
        let mut prev=0.;
        for (title,mode) in [("영역 지정",Mode::Area),("창 선택",Mode::Window),("크기 지정",Mode::Fixed(0,0)),
                            ("스크롤 캡처",Mode::Scroll),("전체 화면",Mode::Full)]{
            let pos=at(title);
            assert_eq!(pos.y,at("영역 지정").y);
            assert!(pos.x>prev);
            prev=pos.x;
            app.action=Action::None;
            run(&mut app,vec![Event::PointerMoved(pos),down(pos,true)]);
            run(&mut app,vec![down(pos,false)]);
            let want=if matches!(mode,Mode::Fixed(..)){Action::Popup(Popup::Fixed)}else{Action::Capture(mode)};
            assert!(app.action==want,"wrong action: {title}");
        }
        for (name,mode) in [("영역 녹화",Mode::Area),("창 녹화",Mode::Window),("전체 화면 녹화",Mode::Full)]{
            let pos=at(name);
            app.action=Action::None;
            run(&mut app,vec![Event::PointerMoved(pos),down(pos,true)]);
            run(&mut app,vec![down(pos,false)]);
            assert!(app.action==Action::Prepare(mode),"{name} should prepare {mode:?}");
        }
    }
}

#[test]
fn fixed_dialog_closes_without_capture(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    tick(&mut app,&ctx,vec![]);
    let out=ctx.run(RawInput{screen_rect:Some(box_at(0.,0.,900.,592.)),..Default::default()},|ctx|app.draw(ctx,true));
    let at=out.shapes.iter().find_map(|s|match &s.shape{
        Shape::Text(t) if t.galley.text()==Mode::Fixed(0,0).title()=>Some(t.pos+t.galley.size()*0.5),
        _=>None,
    }).expect("fixed-size launcher button");
    click(&mut app,&ctx,at);
    assert!(app.popup==Some(Popup::Fixed));
    assert_eq!(app.fixed,[640,360]);
    click(&mut app,&ctx,pos2(512.,363.));
    assert!(app.popup.is_none());
    assert!(app.docs.is_empty() && app.notice.is_none());
}

#[test]
fn folder_buttons_target_their_own_destination(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    let run=|app:&mut Studio,events|ctx.run(RawInput{
        screen_rect:Some(box_at(0.,0.,900.,592.)),events,..Default::default()
    },|ctx|app.draw(ctx,true));
    for (page,kind,title) in [
        (Popup::CaptureSettings,Kind::AutoPhoto,"사진 자동 저장 폴더"),
        (Popup::CaptureSettings,Kind::Photo,"사진 저장 폴더 (Ctrl + S)"),
        (Popup::Record,Kind::Video,"동영상 저장 폴더"),
    ]{
        app.popup=Some(page);
        let out=run(&mut app,vec![]);
        let centers=|name:&str|out.shapes.iter().filter_map(|s|match &s.shape{
            Shape::Text(t) if t.galley.text()==name=>Some(t.pos+t.galley.size()*0.5),
            _=>None,
        }).collect::<Vec<_>>();
        let row=centers(title)[0];
        let at=centers("폴더 선택").into_iter().find(|pos|(pos.y-row.y).abs()<2.).unwrap();
        app.action=Action::None;
        run(&mut app,vec![Event::PointerMoved(at),down(at,true)]);
        run(&mut app,vec![down(at,false)]);
        assert!(app.action==Action::Folder(kind,FolderAction::Choose),"{title}");
    }
}

#[test]
fn layout_in_both_languages(){
    for language in [Language::Korean,Language::English]{
        i18n::TEST_LANGUAGE.set(Some(language));
        let ctx=Context::default();
        crate::art::setup(&ctx);
        let mut app=Studio::init(0);
        app.options.system=true;
        app.options.mic=true;
        app.last_movie=Some("ClickForKeeps_20261213_130000_000.mp4".into());
        app.delay=10;
        for (w,h) in [(740.,496.),(820.,560.),(900.,592.),(1440.,900.)]{
            let rect=box_at(0.,0.,w,h);
            for page in [None,Some(Popup::General),Some(Popup::CaptureSettings),Some(Popup::Shortcuts),Some(Popup::Record),Some(Popup::Exit),Some(Popup::Remove(0)),Some(Popup::Fixed)]{
                app.popup=page;
                let out=ctx.run(RawInput{screen_rect:Some(rect),..Default::default()},|ctx|app.draw(ctx,true));
                let mut labels=vec![];
                for s in &out.shapes{
                    if let Shape::Text(t)=&s.shape{
                        labels.push((t.galley.text(),Rect::from_min_size(t.pos,t.galley.size())));
                    }
                }
                assert!(labels.iter().any(|(s,_)|*s==crate::brand::PROJECT));
                if page.is_none(){
                    for name in [tr("사진 저장 폴더","Screenshots"),tr("캡처 설정","Capture settings")]{
                        assert!(labels.iter().any(|(s,_)|*s==name),"missing {name}");
                    }
                }
                let has=|name:&str|labels.iter().any(|(s,_)|*s==name);
                assert!(!has(tr("사진 자동 저장 설정","Screenshot auto-save")));
                assert_eq!(has(tr("사진 저장 폴더 (Ctrl + S)","Screenshot folder (Ctrl + S)")),page==Some(Popup::CaptureSettings));
                assert_eq!(has(tr("사진 자동 저장 폴더","Auto-save folder")),page==Some(Popup::CaptureSettings));
                assert_eq!(has(tr("동영상 저장 폴더","Recording folder")),page==Some(Popup::Record));
                if page==Some(Popup::Record){
                    assert!(has(tr("동영상 / Click for Keeps","Videos / Click for Keeps")));
                }
                if page==Some(Popup::General){
                    for want in [tr("시스템 설정 따르기","Use system language"),"한국어","English",tr("Windows 로그인 시 자동 시작","Start with Windows"),tr("저작권 및 라이선스","Credits & licenses")] {
                        assert!(labels.iter().any(|(s,_)|*s==want),"missing {want}");
                    }
                }
                if page==Some(Popup::CaptureSettings){
                    for want in [tr("마우스 커서","Mouse cursor"),tr("포함","Include"),tr("제외","Exclude"),tr("캡처 타이머","Capture timer")]{
                        assert!(has(want),"missing {want}");
                    }
                    for want in [tr("사진 / Click for Keeps","Pictures / Click for Keeps"),tr("저장할 때마다 묻기","Ask each time"),tr("크기 지정 기본값","Default size"),tr("클립보드만","Clipboard only"),tr("복사 + PNG","Copy + PNG"),tr("PNG만","PNG only"),tr("편집기만","Editor only")]{
                        assert!(labels.iter().any(|(s,_)|*s==want),"missing {want}");
                    }
                }
                // The modal paints over the home page; check each layer independently.
                if page.is_some(){
                    let footer=labels.iter().position(|(s,_)|*s==crate::brand::PROJECT).unwrap();
                    labels.drain(..=footer);
                    if labels.first().is_some_and(|(s,_)|s.starts_with("Windows")){labels.remove(0);}
                }
                for (i,(name,r)) in labels.iter().enumerate(){
                    assert!(rect.contains_rect(*r),"{name} outside {w}x{h} {r:?}");
                    for (other,b) in &labels[..i]{
                        assert!(!r.intersects(*b),"{name} {r:?} overlaps {other} {b:?} at {w}x{h}");
                    }
                    assert!(!name.contains("한컷"),"outdated folder name: {name}");
                    if language==Language::English && *name!="한국어"{
                        assert!(!name.chars().any(|c|('가'..='힣').contains(&c)),"untranslated: {name}");
                    }
                }
            }
        }
    }
    i18n::TEST_LANGUAGE.set(None);
}

#[test]
fn existing_captures_follow_language_without_editing_pixels(){
    let ctx=Context::default();
    crate::art::setup(&ctx);
    let mut app=Studio::init(0);
    let _=ctx.run(RawInput::default(),|ctx|{app.add(ctx,sample(300,200),Some(Mode::Window));});
    let img=app.docs[0].base.clone();
    assert_eq!(app.docs[0].title(),"창 선택");
    i18n::TEST_LANGUAGE.set(Some(Language::English));
    assert_eq!(app.docs[0].title(),"Window");
    assert_eq!(app.docs[0].base,img);
    assert!(i18n::window_title().contains("for Windows"));
    i18n::TEST_LANGUAGE.set(None);
    assert_eq!(app.docs[0].title(),"창 선택");
}
