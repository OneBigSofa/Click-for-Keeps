//! Match successive viewports in either direction. The output spans the
//! highest and lowest rows visited, independent of the user's final position.

use crate::i18n::tr;
use image::RgbaImage;

const MAX_PIXELS: u64 = 60_000_000;
const MIN_ROWS: usize = 3;
fn too_large() -> &'static str { tr("이미지가 6천만 화소를 초과합니다.", "Image exceeds 60 megapixels.") }
fn no_memory() -> &'static str { tr("이미지를 이어 붙일 메모리가 부족합니다.", "Not enough memory to join the captures.") }

fn byte_len(width: u32, height: u32) -> Result<usize, &'static str> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 {
        return Err(tr("빈 화면은 이어 붙일 수 없습니다.", "Cannot join empty captures."));
    }
    if pixels > MAX_PIXELS {
        return Err(too_large());
    }
    Ok(pixels as usize * 4)
}

// 한 행 전체를 한 글자처럼 비교하는 KMP 검색이다. 같은 행이 반복돼도
// 가능한 높이마다 겹친 영역 전체를 다시 읽지 않는다.
fn overlap_rows(base: &[u8], next: &[u8], stride: usize) -> Result<usize, &'static str> {
    let rows = base.len().min(next.len()) / stride;
    let row = |i: usize| &next[i * stride..(i + 1) * stride];
    let advance = |mut matched: usize, line: &[u8], prefix: &[u32]| loop {
        if row(matched) == line {
            break matched + 1;
        }
        if matched == 0 {
            break 0;
        }
        matched = prefix[matched - 1] as usize;
    };

    // prefix[i]는 next의 0..=i행에서 앞뒤가 같은, 전체보다 짧은 최장 길이.
    let mut prefix = Vec::new();
    prefix.try_reserve_exact(rows).map_err(|_| no_memory())?;
    prefix.push(0u32);
    for i in 1..rows {
        let len = advance(prefix[i - 1] as usize, row(i), &prefix);
        prefix.push(len as u32);
    }

    let tail = &base[base.len() - rows * stride..];
    let mut matched = 0;
    for line in tail.chunks_exact(stride) {
        matched = advance(matched, line, &prefix);
    }
    if matched == 0 {
        return Err(tr("두 화면이 겹치는 부분을 찾지 못했습니다.", "No overlap found between captures."));
    }

    // 차선 후보도 세 행 이상 맞거나, 짧은 표본 안에서 같은 무늬가
    // 두 번 이상 반복되면 스크롤 거리를 하나로 결정할 수 없다.
    let other = prefix[matched - 1] as usize;
    if matched < MIN_ROWS || other >= MIN_ROWS || other * 2 >= matched {
        return Err(tr("겹치는 부분이 너무 짧거나 반복되어 위치가 모호합니다.", "Overlap is too short or repetitive to match."));
    }
    Ok(matched)
}

// A single seam in the part of the page that actually moved. Coordinates
// are relative to the new viewport. The top stays in the existing image and
// the bottom (including a sticky footer) is taken from the new viewport.
#[derive(Clone,Copy,Debug)]
struct Join { dy:usize, seam:usize }

fn similar(a:&[u8],i:usize,b:&[u8],j:usize,tol:u8)->bool {
    (0..3).all(|c|a[i+c].abs_diff(b[j+c])<=tol)
}

fn alignment(prev:&RgbaImage,next:&RgbaImage)->Option<Join>{
    let (width,h)=(next.width() as usize,next.height() as usize);
    let (a,b)=(prev.as_raw().as_slice(),next.as_raw().as_slice());
    let stride=width*4;
    let minimum=(h/6).max(12);
    if h<=minimum{return None;}
    if let Ok(n)=overlap_rows(a,b,stride){
        if n>=minimum && n<h {return Some(Join{dy:h-n,seam:n});}
    }

    // Vote only with vertical edges that changed at their *original*
    // coordinates. A fixed menu or sidebar cannot vote for zero motion.
    let mut anchors=Vec::new();
    for y in (1..h-1).step_by((h/1200).max(1)){
        for x in (0..width).step_by((width/120).max(1)){
            let i=y*stride+x*4;
            if !similar(b,i,b,i-stride,18) &&
                (!similar(a,i,b,i,5)||!similar(a,i-stride,b,i-stride,5)) {
                anchors.push(i);
            }
        }
    }
    if anchors.len()<10 {return None;}
    let probes=anchors.iter().copied().step_by(anchors.len().div_ceil(512)).collect::<Vec<_>>();
    let matches=|i:usize,j:usize|{
        similar(a,j,b,i,10) && similar(a,j-stride,b,i-stride,10) &&
        similar(a,j+stride,b,i+stride,10)
    };

    // A shorter, false shift can put more repeated table rules on top of
    // each other than a long, correct shift. Weight each vote count by
    // the fraction of visible probes that agree, in both directions.
    let score=|hits:usize,visible:usize| {
        if hits<8 || hits*6<probes.len(){0}
        else { hits*hits*1000/visible.max(1) }
    };
    let (mut best,mut runner,mut shift)=(0,0,0);
    let mut strongest_up=0;
    for dy in 1..=h-minimum {
        let offset=dy*stride;
        let (mut down,mut up,mut below,mut above)=(0,0,0,0);
        for &i in &probes {
            if i+offset+stride<a.len() {below+=1; down+=matches(i,i+offset) as usize;}
            if i>=offset+stride {above+=1; up+=matches(i,i-offset) as usize;}
        }
        let down=score(down,below);
        strongest_up=strongest_up.max(score(up,above));
        if down>best {runner=best; best=down; shift=dy;}
        else {runner=runner.max(down);}
    }
    // Do not silently connect repeated patterns, reverse motion or a tiny
    // animation unrelated to the main content.
    if best==0 || runner.max(strongest_up)*100>=best*93{return None;}
    let offset=shift*stride;
    let mut rows=Vec::new();
    let mut possible=0;
    for i in anchors{
        if i+offset+stride>=a.len(){break;}
        if similar(a,i+offset,b,i+offset,5) && similar(a,i+offset-stride,b,i+offset-stride,5){continue;}
        possible+=1;
        if matches(i,i+offset){rows.push(i/stride);}
    }
    if rows.len()<8 || rows.len()*10<possible*6 || rows.last()? - rows.first()? < (h/18).max(6){return None;}
    // Join *inside* the overlap, never at a boundary obscured by sticky bars.
    Some(Join{dy:shift,seam:rows[rows.len()/2]})
}

// Consecutive fixed columns at the sides keep their original content.
// Extend a quiet background row instead of repeating the sidebar and icons.
fn fixed_sides(prev:&RgbaImage,next:&RgbaImage)->(usize,usize){
    let (w,h)=(prev.width() as usize,prev.height() as usize);
    let (a,b)=(prev.as_raw(),next.as_raw());
    let still=|x:usize| (0..h).step_by((h/256).max(1)).all(|y|{
        let i=(y*w+x)*4;
        similar(a,i,b,i,1)
    });
    let left=(0..w).take_while(|&x|still(x)).count();
    let right=(left..w).rev().take_while(|&x|still(x)).count();
    (left,w-right)
}

#[cfg(test)]
fn auto_overlap(prev:&RgbaImage,next:&RgbaImage)->Result<usize,()>{
    alignment(prev,next).map(|j|next.height() as usize-j.dy).ok_or(())
}

// Ignore a blinking caret, hover colour or clock when considering an
// unmatched frame. A genuine matched scroll may still move by one pixel.
fn page_changed(a:&RgbaImage,b:&RgbaImage)->bool {
    let (w,h)=a.dimensions();
    let mut changed=0;
    let rows=h.min(48);
    let cols=w.min(80);
    for row in 0..rows {
        let y=row*h/rows;
        let mut hits=0;
        for col in 0..cols {
            let x=col*w/cols;
            let i=(y*w+x) as usize*4;
            if !similar(a.as_raw(),i,b.as_raw(),i,12) {hits+=1;}
            if hits>=2 {changed+=1;break;}
        }
    }
    changed*6>=rows
}

#[cfg(test)]
#[derive(Debug,PartialEq,Eq)]
pub(crate) enum JoinError { Gap, Limit(String) }

/// Keep a clean viewport for matching. The cursor is stamped once after the
/// last splice, even if the first seam crosses its original position.
pub(crate) struct Sequence {
    last: RgbaImage,
    // Top of the last matched viewport relative to the accumulated image.
    position: usize,
    pixels: Vec<u8>,
    cursor: Vec<(usize,[u8;4])>,
    pending: Option<RgbaImage>,
    pub approximate: bool,
}
impl Sequence {
    pub fn new(first:RgbaImage,with_cursor:Option<RgbaImage>)->Result<Self,RgbaImage>{
        // A failed scroll setup must not discard the user's original crop.
        let mut pixels=Vec::new();
        if byte_len(first.width(),first.height()).is_err() || pixels.try_reserve_exact(first.as_raw().len()).is_err(){
            return Err(with_cursor.unwrap_or(first));
        }
        pixels.extend_from_slice(first.as_raw());
        let mut cursor=Vec::new();
        if let Some(marked)=with_cursor {
            for (i,(a,b)) in first.pixels().zip(marked.pixels()).enumerate(){
                if a!=b {cursor.push((i*4,b.0));}
            }
        }
        Ok(Self{pixels,last:first,position:0,cursor,pending:None,approximate:false})
    }
    pub fn position(&self)->usize {self.position}
    pub fn unchanged(&self,next:&RgbaImage)->bool { self.last==*next }
    pub fn has_pending(&self)->bool {self.pending.is_some()}
    pub fn discard_pending(&mut self){self.pending=None;}
    // Keep one unmatched viewport while the user scrolls. If the next
    // sample fits the original seam, the tentative page is not needed.
    // Otherwise resume from the new page, even without a precise seam.
    pub fn track(&mut self,next:RgbaImage,allow_jump:bool)->Result<usize,String>{
        if next.dimensions()!=self.last.dimensions(){return Ok(0);}
        if self.unchanged(&next) {
            self.pending=None;
            return Ok(0);
        }
        if self.pending.as_ref()==Some(&next){return Ok(0);}
        if let Some(join)=alignment(&self.last,&next){
            self.pending=None;
            return self.splice(next,join);
        }
        if let Some(join)=alignment(&next,&self.last){
            self.pending=None;
            return self.up(next,join);
        }
        if !page_changed(&self.last,&next){
            self.pending=None;
            return Ok(0);
        }
        let mut added=0;
        if let Some(prev)=&self.pending{
            if let Some(join)=alignment(prev,&next){
                added=self.commit_pending()?;
                return self.splice(next,join).map(|n|n+added);
            }
            if allow_jump && page_changed(prev,&next) && alignment(&next,prev).is_none(){
                added=self.commit_pending()?;
            }
        }
        self.pending=Some(next);
        Ok(added)
    }
    pub fn commit_pending(&mut self)->Result<usize,String>{
        let Some(next)=self.pending.take() else{return Ok(0)};
        let dy=next.height() as usize;
        // A disconnected viewport belongs after the entire previous
        // segment even when the last mouse movement was back up the page.
        let added=self.splice(next,Join{dy,seam:0})?;
        self.approximate=true;
        Ok(added)
    }
    pub fn height(&self)->usize { self.pixels.len()/(4*self.last.width() as usize) }
    pub fn thumbnail(&self,w:usize,h:usize)->Vec<u32>{
        let b=self.last.width() as usize;
        let rows=self.height();
        (0..w*h).map(|idx|{
            let p=((idx/w*rows/h)*b+idx%w*b/w)*4;
            u32::from_be_bytes([0,self.pixels[p],self.pixels[p+1],self.pixels[p+2]])
        }).collect()
    }
    #[cfg(test)]
    fn add(&mut self,next:RgbaImage)->Result<usize,JoinError>{
        if self.last.dimensions()!=next.dimensions() || self.unchanged(&next) {
            return Err(JoinError::Gap);
        }
        let join=alignment(&self.last,&next).ok_or(JoinError::Gap)?;
        self.splice(next,join).map_err(JoinError::Limit)
    }
    fn splice(&mut self,next:RgbaImage,Join{dy,seam}:Join)->Result<usize,String>{
        let (w,h)=(next.width() as usize,next.height() as usize);
        let old=self.height();
        let new_top=if dy==h {old}else{self.position+dy};
        let end=new_top+h;
        if end<=old {
            self.last=next;
            self.position=new_top;
            return Ok(0);
        }
        let size=byte_len(w as u32,end as u32).map_err(str::to_owned)?;
        let stride=4*w;
        self.pixels.try_reserve(size-self.pixels.len()).map_err(|_|no_memory().to_owned())?;
        self.pixels.resize(size,0);
        let (l,r)=if seam+dy==h {(0,w)} else {fixed_sides(&self.last,&next)};
        let start=new_top+seam;
        for y in start..end {
            let dst=y*stride;
            let src=(y-start+seam)*stride;
            self.pixels[dst+l*4..dst+r*4].copy_from_slice(&next.as_raw()[src+l*4..src+r*4]);
            if y>=old {
                self.pixels.copy_within(dst-stride..dst-stride+l*4,dst);
                self.pixels.copy_within(dst-stride+r*4..dst,dst+r*4);
            }
        }
        self.last=next;
        self.position=new_top;
        Ok(end-old)
    }
    fn up(&mut self,next:RgbaImage,Join{dy,seam}:Join)->Result<usize,String>{
        if dy<=self.position{
            self.position-=dy;
            self.last=next;
            return Ok(0);
        }
        let extra=dy-self.position;
        let (w,h)=(next.width() as usize,next.height() as usize);
        let old=self.height();
        let size=byte_len(w as u32,(old+extra) as u32).map_err(str::to_owned)?;
        let stride=w*4;
        self.pixels.try_reserve(size-self.pixels.len()).map_err(|_|no_memory().to_owned())?;
        self.pixels.resize(size,0);

        // alignment(next,last) describes the same seam viewed from above.
        // For an exact overlap only the new rows need copying. Otherwise
        // take the new header and cut in the middle of the moving content.
        let exact=seam+dy==h;
        let (l,r)=if exact {(0,w)} else {fixed_sides(&self.last,&next)};
        let until=if exact {extra}else{dy+seam};
        if (l,r)==(0,w){
            self.pixels.copy_within(0..old*stride,extra*stride);
            self.pixels[..until*stride].copy_from_slice(&next.as_raw()[..until*stride]);
        }else{
            // Static sidebars stay at the top instead of moving with the text.
            for y in (0..old).rev(){
                let src=y*stride;
                self.pixels.copy_within(src+l*4..src+r*4,src+extra*stride+l*4);
            }
            for y in old..old+extra{
                let dst=y*stride;
                self.pixels.copy_within(dst-stride..dst-stride+l*4,dst);
                self.pixels.copy_within(dst-stride+r*4..dst,dst+r*4);
            }
            for y in 0..until{
                let row=y*stride+l*4..y*stride+r*4;
                self.pixels[row.clone()].copy_from_slice(&next.as_raw()[row]);
            }
        }
        for (i,_) in &mut self.cursor {
            if (l..r).contains(&((*i%stride)/4)) { *i+=extra*stride; }
        }
        self.position=0;
        self.last=next;
        Ok(extra)
    }
    pub fn finish(mut self)->RgbaImage{
        for &(i,color) in &self.cursor{self.pixels[i..i+4].copy_from_slice(&color);}
        RgbaImage::from_raw(self.last.width(),self.height() as u32,self.pixels).unwrap()
    }
}

/// 이전 결과의 끝과 새 화면의 시작에서 RGBA 값이 정확히 일치하는
/// 구간을 찾아, 그 아래에 새로 보이는 행만 덧붙인다.
#[cfg(test)]
fn append(base: &RgbaImage, next: &RgbaImage) -> Result<RgbaImage, String> {
    let width = base.width();
    if width != next.width() {
        return Err(tr("두 화면의 폭이 다릅니다.", "Capture widths do not match.").into());
    }
    let base_len = byte_len(width, base.height())?;
    let next_len = byte_len(width, next.height())?;
    let previous = &base.as_raw()[..base_len];
    let incoming = &next.as_raw()[..next_len];
    if previous.ends_with(incoming) {
        return Err(tr("이전과 동일한 화면입니다. 더 아래로 스크롤해 주세요.", "Same image. Scroll down farther.").into());
    }

    let stride = width as usize * 4;
    let overlap = overlap_rows(previous, incoming, stride)?;
    let height = base.height() + (next.height() - overlap as u32);
    let size = byte_len(width, height)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(size).map_err(|_| no_memory())?;
    pixels.extend_from_slice(previous);
    pixels.extend_from_slice(&incoming[overlap * stride..]);
    RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| tr("이어 붙인 이미지의 크기가 올바르지 않습니다.", "Invalid combined image size.").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    // 같은 문서에서 서로 다른 높이로 잘라 낸 화면을 메모리 안에서 만든다.
    fn screen(top: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(67, height, |x, y| {
            let y = top + y;
            Rgba([x as u8, y as u8, (x ^ y) as u8, (255 - x) as u8])
        })
    }

    fn bands(rows: &[u8]) -> RgbaImage {
        RgbaImage::from_fn(8, rows.len() as u32, |_, y| {
            Rgba([rows[y as usize], 0, 0, 255])
        })
    }

    #[test]
    fn auto_scroll_keeps_pointer_only_on_first_frame_and_one_copy_of_every_row() {
        let first=screen(0,240);
        let mut marked=first.clone();
        let cursor=Rgba([11,12,13,255]);
        marked.put_pixel(11,177,cursor);
        let mut pages=Sequence::new(first,Some(marked)).unwrap();
        for (top,delta) in [(51,51),(170,119),(272,102),(275,3)]{
            assert_eq!(pages.add(screen(top,240)).unwrap(),delta);
        }
        assert!(pages.unchanged(&screen(275,240)));
        let mut expected=screen(0,515);
        expected.put_pixel(11,177,cursor);
        assert_eq!(pages.finish(),expected);
    }

    #[test]
    fn auto_scroll_handles_white_margins_but_rejects_repeating_content(){
        let page=|top:u32|RgbaImage::from_fn(320,280,|x,y|{
            let row=y+top;
            if row%20<6 || x<30 || x>300 {Rgba([255;4])}
            else {Rgba([((row/20*73+x*3)%233) as u8,55,21,255])}
        });
        let mut joined=Sequence::new(page(0),None).unwrap();
        let mut second=page(63);
        second.put_pixel(80,80,Rgba([57,92,8,255]));
        assert_eq!(joined.add(second).unwrap(),63);
        assert_eq!(joined.add(page(120)).unwrap(),57);
        let mut expected=page(0);
        assert!(joined.add(RgbaImage::new(320,280)).is_err());
        let actual=joined.finish();
        assert_eq!(actual.dimensions(),(320,400));
        assert_eq!(image::imageops::crop_imm(&actual,0,0,320,280).to_image(),expected);
        expected=page(120);
        assert_eq!(image::imageops::crop_imm(&actual,0,120,320,280).to_image(),expected);
        let striped=|offset|RgbaImage::from_fn(99,240,|_,y|Rgba([(((y+offset)%12)*20) as u8;4]));
        assert!(auto_overlap(&striped(0u32),&striped(2)).is_err());
    }

    #[test]
    fn long_scroll_prefers_unique_content_over_repeated_table_rules(){
        let table=|top:u32|RgbaImage::from_fn(752,540,|x,y|{
            let row=y+top;
            let shade=if row%100==38 { 190 }
                else if (55..68).contains(&(row%100)) && x>=45 && x<165 {
                    ((row*71+x*43+row/100*97)%165) as u8
                }else { 250 };
            Rgba([shade,shade,shade,255])
        });
        let mut second=table(330);
        // A tiny rendering change means the match cannot use byte equality.
        second.put_pixel(44,85,Rgba([248,250,250,255]));
        let mut pages=Sequence::new(table(0),None).unwrap();
        assert_eq!(pages.track(second,false),Ok(330));
        assert_eq!(pages.track(table(0),false),Ok(0));
        assert_eq!(pages.position(),0);
        assert!(!pages.has_pending());
        assert_eq!(pages.height(),870);
    }

    fn sticky(top:u32,height:u32)->RgbaImage{
        RgbaImage::from_fn(348,height,|x,y|{
            if x<64 {return Rgba([25,x as u8,if y<60 {y as u8}else{0},255]);}
            let row=if y<42 {9000+y} else if y+28>=height {11000+height-y} else {top+y};
            Rgba([(row*7%227) as u8,(row/103) as u8,((row^x)*17%235) as u8,255])
        })
    }

    #[test]
    fn sticky_header_footer_and_sidebar_once_even_with_uneven_wheel_steps(){
        let mut joined=Sequence::new(sticky(0,320),None).unwrap();
        let mut top=0;
        for dy in [51,108,8,92,120,1,43] {
            top+=dy;
            assert_eq!(joined.add(sticky(top,320)),Ok(dy as usize));
        }
        assert_eq!(joined.finish(),sticky(0,320+top));
    }

    #[test]
    fn wheel_can_start_in_the_middle_and_retrace_both_ends(){
        let mut pages=Sequence::new(sticky(200,300),None).unwrap();
        for (top,added) in [(143,57),(67,76),(128,0),(184,0),(237,37),(293,56),
                            (201,0),(105,0),(58,9),(88,0),(164,0),(257,0),(318,25),(277,0)] {
            assert_eq!(pages.track(sticky(top,300),false),Ok(added),"top {top}");
            assert!(!pages.has_pending());
        }
        assert!(!pages.approximate);
        assert_eq!(pages.height(),560);
        assert_eq!(pages.finish(),sticky(58,560));
    }

    #[test]
    fn prepend_keeps_one_cursor_on_the_original_content(){
        let mut marked=screen(101,124);
        let cursor=Rgba([3,15,21,255]);
        marked.put_pixel(15,47,cursor);
        let mut pages=Sequence::new(screen(101,124),Some(marked)).unwrap();
        for top in [85,70,60,50,81,111,119,94,57,40,33]{
            pages.track(screen(top,124),false).unwrap();
        }
        let mut expected=screen(33,210);
        expected.put_pixel(15,115,cursor);
        assert_eq!(pages.finish(),expected);
    }

    #[test]
    fn disjoint_scroll_keeps_both_pages_and_continues_from_the_second(){
        let mut pages=Sequence::new(sticky(0,240),None).unwrap();
        assert_eq!(pages.track(sticky(58,240),false),Ok(58));
        assert_eq!(pages.track(sticky(950,240),false),Ok(0));
        assert!(pages.has_pending());
        assert_eq!(pages.track(sticky(950,240),true),Ok(0));
        assert_eq!(pages.track(sticky(1001,240),true),Ok(291));
        assert!(pages.approximate);
        assert_eq!(pages.commit_pending(),Ok(0));
        let result=pages.finish();
        assert_eq!(result.height(),589);
        assert!(result.as_raw().starts_with(sticky(0,298).as_raw()));
        assert!(result.as_raw().ends_with(sticky(950,291).as_raw()));
    }

    #[test]
    fn no_duplicates_for_small_changes_reverse_and_recovered_jumps(){
        let mut pages=Sequence::new(sticky(0,240),None).unwrap();
        let mut hover=sticky(0,240);
        for x in 76..140{for y in 15..30{hover.put_pixel(x,y,Rgba([0;4]));}}
        assert_eq!(pages.track(hover,false),Ok(0));
        assert!(!pages.has_pending());
        assert_eq!(pages.track(sticky(65,240),false),Ok(65));
        assert_eq!(pages.track(sticky(46,240),false),Ok(0));
        assert!(!pages.has_pending());
        pages.track(sticky(920,240),false).unwrap();
        assert!(pages.has_pending());
        assert_eq!(pages.track(sticky(115,240),true),Ok(50));
        assert!(!pages.approximate);
        assert_eq!(pages.commit_pending(),Ok(0));
        assert_eq!(pages.finish(),sticky(0,355));
    }

    #[test]
    fn skip_a_gap_and_reverse_without_losing_last_good_join(){
        let mut joined=Sequence::new(sticky(0,320),None).unwrap();
        assert_eq!(joined.add(sticky(80,320)),Ok(80));
        for top in [55,956,80]{assert!(joined.add(sticky(top,320)).is_err());}
        assert_eq!(joined.height(),400);
        assert_eq!(joined.add(sticky(195,320)),Ok(115));
        assert_eq!(joined.finish(),sticky(0,515));
    }

    #[test]
    fn stitches_two_screens_pixel_for_pixel() {
        let base = screen(0, 90);
        let next = screen(43, 90);
        let joined = append(&base, &next).unwrap();
        assert_eq!(joined.dimensions(), (67, 133));
        assert_eq!(joined, screen(0, 133));
    }

    #[test]
    fn appends_one_new_row_to_a_long_result() {
        let base = screen(0, 170);
        assert_eq!(append(&base, &screen(111, 60)).unwrap(), screen(0, 171));
    }

    #[test]
    fn finds_unique_overlap_after_a_partial_match() {
        let base = bands(&[0, 1, 2, 1, 2, 1, 3]);
        let next = bands(&[1, 2, 1, 3, 4, 5]);
        assert_eq!(append(&base, &next).unwrap(), bands(&[0, 1, 2, 1, 2, 1, 3, 4, 5]));
    }

    #[test]
    fn rejects_unchanged_screen_even_after_stitching() {
        let base = screen(0, 90);
        assert!(append(&base, &base).unwrap_err().contains("동일"));
        assert!(append(&base, &screen(30, 60)).unwrap_err().contains("동일"));
    }

    #[test]
    fn rejects_disjoint_screens_and_a_single_changed_pixel() {
        let base = screen(0, 64);
        assert!(append(&base, &screen(64, 64)).is_err());
        let mut next = screen(30, 64);
        next.get_pixel_mut(5, 14).0[0] ^= 1;
        assert!(append(&base, &next).is_err());
    }

    #[test]
    fn rejects_short_flat_or_repeated_overlap() {
        for (base, next) in [
            (screen(0, 20), screen(18, 20)),
            (bands(&[0, 1, 1, 1]), bands(&[1, 1, 1, 2])),
            (bands(&[0, 1, 2, 3, 4, 1, 2, 3]), bands(&[1, 2, 3, 4, 1, 2, 3, 5])),
        ] {
            assert!(append(&base, &next).unwrap_err().contains("모호"));
        }
    }

    #[test]
    fn rejects_mismatched_widths_and_empty_images() {
        let base = screen(0, 64);
        assert!(append(&base, &RgbaImage::new(66, 64)).unwrap_err().contains("폭"));
        assert!(append(&base, &screen(0, 0)).is_err());
        assert!(append(&screen(0, 0), &base).is_err());
        let empty = RgbaImage::new(0, 64);
        assert!(append(&empty, &empty).is_err());
    }

    #[test]
    fn checks_pixel_limit_before_allocating() {
        assert_eq!(byte_len(6000, 10_000), Ok(240_000_000));
        assert_eq!(byte_len(1, 60_000_001), Err(too_large()));
        assert_eq!(byte_len(u32::MAX, u32::MAX), Err(too_large()));
    }
}
