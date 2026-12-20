#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod folders;
mod startup;
mod art;
mod brand;
mod document;
mod native;
mod studio;
mod resident;
mod stitch;
mod record_mix;
mod movie;
mod recorder;
use studio::Studio;
use eframe::egui::*;
use std::path::PathBuf;
use std::time::Duration;

fn main() -> eframe::Result<()> {
    native::dpi();
    let _overlay_font = native::OverlayFont::load();
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let startup = first.as_deref() == Some(std::ffi::OsStr::new(startup::ARG));
    let shot = first.filter(|x| x == "--screenshot").and_then(|_| args.next()).map(PathBuf::from);
    if shot.is_none() && resident::raise_existing(!startup) { return Ok(()); }
    let (prefs,folders) = if shot.is_some() { Default::default() } else { resident::Prefs::load() };
    i18n::select(prefs.language);
    let mut viewport = ViewportBuilder::default().with_title(i18n::window_title())
        .with_icon(art::app_icon()).with_decorations(false).with_resizable(true)
        .with_inner_size([900.0, 592.0]).with_min_inner_size([740.0, 496.0]);
    let mut options = eframe::NativeOptions::default();
    if startup { viewport = viewport.with_active(false); }
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        { viewport = viewport.with_window_level(WindowLevel::AlwaysOnBottom); }
        #[cfg(target_os = "macos")]
        { options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        })); }
    }
    options.viewport = viewport;
    options.centered = true;
    eframe::run_native(brand::NAME, options, Box::new(move |cc| {
        art::setup(&cc.egui_ctx);
        Ok(Box::new(Runner { app: Studio::new(cc,shot.is_none(),prefs,folders), startup, check: shot.map(|path| Screenshot { path, frame: 0 }) }))
    }))
}

struct Screenshot { path: PathBuf, frame: u32 }
impl Screenshot {
    fn tick(&mut self, ctx: &Context) {
        self.frame += 1;
        let got = ctx.input(|i| i.events.iter().find_map(|event| match event {
            Event::Screenshot { image, .. } => Some(image.clone()), _ => None,
        }));
        if let Some(img) = got {
            let [w, h] = img.size;
            let bytes = img.pixels.iter().flat_map(|px| px.to_srgba_unmultiplied()).collect();
            if let Some(out) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                if let Some(parent) = self.path.parent() { let _ = std::fs::create_dir_all(parent); }
                if let Err(e) = document::save_new(&self.path, &out) { eprintln!("{}",tr_format!("PNG 저장 실패 {e}", "Could not save PNG: {e}")); }
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if self.frame>360 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if self.frame >= 120 && self.frame%30 == 0 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        }
        ctx.request_repaint();
        ctx.request_repaint_after(Duration::from_millis(12));
    }
}

struct Runner { app: Studio, startup: bool, check: Option<Screenshot> }
impl eframe::App for Runner {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.app.draw(ctx, self.check.is_some());
        if std::mem::take(&mut self.startup) { self.app.minimize_on_login(); }
        if let Some(check) = &mut self.check { check.tick(ctx); }
    }
}
