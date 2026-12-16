//! The editor uses one image transform for scrolling, zooming and drawing.
//! The scrollbars live in the existing 14-point gutter, outside the picture.
use super::*;

// A tall page may be larger than a single GPU texture. At reading zoom
// cache a band around the visible rows; Fit still uses the whole document.
pub(super) struct Preview {
    pub(super) texture: TextureHandle,
    pub(super) rows: std::ops::Range<u32>,
}
impl Preview {
    pub(super) fn paint(cache:&mut Option<Self>, p:&Painter, doc:&Document, target:Rect, scale:f32) {
        let ctx=p.ctx();
        let limit=ctx.input(|i|i.max_texture_side as u32).clamp(1,8192);
        let (w,h)=doc.base.dimensions();
        let clip=p.clip_rect();
        if !clip.is_positive(){return;}
        let first=(((clip.top()-target.top())/scale).floor() as u32).min(h-1);
        let end=(((clip.bottom()-target.top())/scale).ceil() as u32).clamp(first+1,h);
        let visible=end-first;
        let budget=limit.min(4_194_304/w);
        let detailed=h>limit && w<=limit && visible<=budget
            && target.height()*ctx.pixels_per_point()>limit as f32;
        let valid=cache.as_ref().is_some_and(|v| {
            let all=v.rows==(0..h);
            if detailed { !all && v.rows.start<=first && end<=v.rows.end } else { all }
        });
        if !valid {
            let (rows,tex)=if detailed {
                let len=(visible*2).max(512).min(budget);
                let start=first.saturating_sub((len-visible)/2).min(h-len);
                let rows=start..start+len;
                let tex=texture(ctx,&doc.preview_rows(rows.clone()),limit);
                (rows,tex)
            } else {
                let tex=if doc.marks.is_empty(){texture(ctx,&doc.base,limit)}
                    else {texture(ctx,&doc.rendered(),limit)};
                (0..h,tex)
            };
            *cache=Some(Self{texture:tex,rows});
        }
        if let Some(view)=cache {
            let mut rect=target;
            rect.min.y=target.top()+view.rows.start as f32*scale;
            rect.max.y=target.top()+view.rows.end as f32*scale;
            p.rect_filled(clip,0,Color32::WHITE);
            p.image(view.texture.id(),rect,UV,Color32::WHITE);
        }
    }
}

#[derive(Clone,Copy)]
enum Drag {
    Hand { button: PointerButton, anchor: Pos2, start: Vec2 },
    Thumb { axis: usize, grab: f32 },
}

#[derive(Default)]
pub(super) struct Navigation {
    drag: Option<Drag>,
    last_size: Option<Vec2>,
}

struct Bar {
    axis: usize,
    track: Rect,
    length: f32,
    range: f32,
}

impl Bar {
    fn new(body: Rect, image: Vec2, axis: usize) -> Option<Self> {
        let span = body.size()[axis];
        let range = image[axis] - span;
        if range <= 0.01 || span <= 1. { return None; }
        let track = if axis == 0 {
            box_at(body.left(),body.bottom(),body.width(),14.)
        } else {
            box_at(body.right(),body.top(),14.,body.height())
        };
        let length = (span * span / image[axis]).max(30.).min(span-1.);
        Some(Self {axis,track,length,range})
    }
    fn travel(&self) -> f32 { self.track.size()[self.axis] - self.length }
    fn thumb(&self,pan: Vec2) -> Rect {
        let mut rect = self.track;
        let i = self.axis;
        rect.min[i] += self.travel() * (0.5 - pan[i] / self.range).clamp(0.,1.);
        rect.max[i] = rect.min[i] + self.length;
        rect
    }
    fn position(&self, at: Pos2, grab: f32) -> f32 {
        let offset = at[self.axis] - self.track.min[self.axis] - grab;
        self.range * (0.5 - (offset / self.travel()).clamp(0.,1.))
    }
    fn paint(&self, ui: &Ui, pan: Vec2, hover: bool, held: bool) {
        let inset = if self.axis == 0 {vec2(0.,2.)} else {vec2(2.,0.)};
        let p=ui.painter();
        p.rect_filled(self.track.shrink2(inset),5,RAISED);
        p.rect_filled(self.thumb(pan).shrink2(inset),5,
            if held {DEEP} else if hover {BRAND} else {SUB});
    }
}

impl Navigation {
    pub(super) fn busy(&self) -> bool { self.drag.is_some() }
    pub(super) fn stop(&mut self) { self.drag=None; }

    // Preserve the first visible row/column when the window size changes.
    pub(super) fn prepare(&mut self, body: Rect, size: Vec2, long: bool,
                          zoom: &mut Option<f32>, pan: &mut Vec2) {
        if let Some(old) = self.last_size.replace(body.size()) {
            if old != body.size() {
                self.stop();
                if let Some(scale) = *zoom {
                    let image = size * scale;
                    for i in 0..2 {
                        if image[i] > old[i] {
                            pan[i] = if image[i] > body.size()[i] {
                                pan[i] + (old[i] - body.size()[i]) * 0.5
                            } else { 0. };
                        }
                    }
                }
            }
        } else if long {
            let width_scale = (body.width() / size.x).min(1.);
            let overflow = size.y * width_scale - body.height();
            if overflow > 0. {
                *zoom = Some(width_scale);
                pan.y = overflow * 0.5;
            }
        }
    }

    pub(super) fn interact(&mut self, ui:&mut Ui, body:Rect, image:Vec2, pan:&mut Vec2,
                           hand:bool, drawing:bool) -> Response {
        let canvas=ui.interact(body,Id::new("canvas"),Sense::click_and_drag());
        let bars=[Bar::new(body,image,0),Bar::new(body,image,1)];
        let limit=(image-body.size()).abs()*0.5;
        *pan=pan.clamp(-limit,limit);
        let (pos,origin,primary,middle,focused)=ui.input(|i|(
            i.pointer.interact_pos(), i.pointer.press_origin(),
            i.pointer.primary_pressed(), i.pointer.button_pressed(PointerButton::Middle),i.focused));
        let enabled=ui.is_enabled() && focused && !drawing;
        if !enabled { self.stop(); }
        if enabled && !self.busy() && (middle || (primary && hand)) {
            if let Some(anchor)=origin.or(pos).filter(|p|body.contains(*p)) {
                let button=if middle {PointerButton::Middle} else {PointerButton::Primary};
                self.drag=Some(Drag::Hand{button,anchor,start:*pan});
            }
        }
        let mut hovered=[false;2];
        for bar in bars.iter().flatten() {
            let axis=bar.axis;
            let response=ui.interact(bar.track,Id::new(("image-scroll",axis)),Sense::click_and_drag());
            hovered[axis]=response.hovered();
            if enabled && !self.busy() && primary {
                if let Some(at)=origin.or(pos).filter(|p|bar.track.contains(*p)){
                    let thumb=bar.thumb(*pan);
                    let grab=if thumb.contains(at){at[axis]-thumb.min[axis]}else{bar.length*0.5};
                    self.drag=Some(Drag::Thumb{axis,grab});
                }
            }
        }

        if let Some(drag)=self.drag {
            let button=match drag {
                Drag::Hand{button,..}=>button,
                Drag::Thumb{..}=>PointerButton::Primary,
            };
            let (down,released)=ui.input(|i|(i.pointer.button_down(button),i.pointer.button_released(button)));
            if let Some(at)=pos.filter(|_|down || released) {
                match drag {
                    Drag::Hand{anchor,start,..} => *pan=(start+(at-anchor)).clamp(-limit,limit),
                    Drag::Thumb{axis,grab} => if let Some(bar)=&bars[axis] {
                        pan[axis]=bar.position(at,grab);
                    },
                }
            }
            if !down { self.stop(); }
        }
        for bar in bars.iter().flatten(){
            let held=matches!(self.drag,Some(Drag::Thumb{axis,..}) if axis==bar.axis);
            bar.paint(ui,*pan,hovered[bar.axis],held);
            if held || (hovered[bar.axis] && !self.busy() && !drawing) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }
        if matches!(self.drag,Some(Drag::Hand{..})) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }else if !self.busy() && canvas.hovered() {
            ui.ctx().set_cursor_icon(if hand{CursorIcon::Grab}else{CursorIcon::Crosshair});
        }
        canvas
    }
}
