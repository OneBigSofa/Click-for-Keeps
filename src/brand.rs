//! Shared by the title bar, Windows taskbar and executable resources.
pub const NAME: &str = "Click for Keeps";
pub const AUTHOR: &str = env!("CARGO_PKG_AUTHORS");
pub const DESCRIPTION: &str = "Screen Capture & Recording";
pub const TAGLINE: &str = "Capture the smile. Record the laugh.";
pub const BYLINE: &str = concat!("Developed by ",env!("CARGO_PKG_AUTHORS"));
pub const TEAM: &str = "Team One Big Sofa";
pub const PROJECT: &str = TEAM;
pub const PLATFORM: &str = "Windows";
pub const FILE_PREFIX: &str = "ClickForKeeps";

// A capture frame opens into a C. A single flash sits in its aperture.
// Render at the target pixel grid, including the smallest notification icon.
pub fn mark(size: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let tiny = size <= 24;
    let samples = if tiny { 8 } else { 4 };
    let grid = (samples * size) as f32;
    let mix = |a:[u8;3], b:[u8;3], t:f32| -> [u32;3] {
        std::array::from_fn(|i| (a[i] as f32 * (1.-t) + b[i] as f32 * t).round() as u32)
    };
    for y in 0..size {
        for x in 0..size {
            let mut rgb = [0u32; 3];
            let mut count = 0;
            for sample in 0..samples*samples {
                let u = ((x*samples + sample%samples) as f32 + 0.5) / grid;
                let v = ((y*samples + sample/samples) as f32 + 0.5) / grid;
                let tile = |n:f32| ((n-0.5).abs()-0.252).max(0.).powi(2);
                let edge = tile(u)+tile(v);
                if edge > 0.246_f32.powi(2) { continue; }
                let dy=(v-0.5).abs();
                let dx=(u-0.471).abs();
                let bend=(dx-0.104).max(0.).powi(2)+(dy-0.112).max(0.).powi(2);
                let inside=if tiny {0.096_f32} else {0.104};
                let frame=bend<=0.229_f32.powi(2) && bend>=inside.powi(2)
                    && u<=0.406+1.26*dy;
                // Concave diamond, optically heavier at 16/24px.
                let star_x=(u-0.653).abs()/0.203;
                let star_y=dy/if tiny {0.134} else {0.149};
                let glint=star_x+star_y+star_x*star_y*if tiny {0.55} else {2.15} <= 1.;
                let tone=0.30*u+0.70*v;
                let color=if frame {
                    mix([201,255,235],[47,198,175],tone)
                } else if glint {
                    [255,244,213]
                } else if edge>0.231_f32.powi(2) || (u-0.5).abs().max(dy)>0.483 {
                    mix([95,122,124],[46,68,70],tone)
                } else {
                    mix([33,50,54],[8,18,22],tone)
                };
                count+=1;
                for i in 0..3 { rgb[i]+=color[i]; }
            }
            pixels.extend(rgb.map(|c| ((c+count/2)/count.max(1)) as u8));
            pixels.push(((count*255+samples*samples/2)/(samples*samples)) as u8);
        }
    }
    pixels
}
