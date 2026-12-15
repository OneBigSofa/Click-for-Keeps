//! Local MP4 writer. COM, audio endpoints and all samples stay on the recording thread.
use crate::i18n::tr;
use std::{path::Path,ptr,collections::VecDeque,os::windows::ffi::OsStrExt};
use windows::{core::{PCWSTR,Result as WinResult},Win32::{Media::{MediaFoundation::*,Audio::*},System::Com::*}};
use crate::record_mix::mix_pcm;

pub const RATE:u64=48_000;
pub const SECOND:i64=10_000_000;
pub struct Platform;
impl Platform{
    pub fn start()->WinResult<Self>{
        unsafe{
            CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;
            if let Err(e)=MFStartup(MF_VERSION,MFSTARTUP_NOSOCKET){CoUninitialize();return Err(e);}
            Ok(Self)
        }
    }
}
impl Drop for Platform{fn drop(&mut self){unsafe{let _=MFShutdown();CoUninitialize();}}}
fn wide(path:&Path)->Vec<u16>{path.as_os_str().encode_wide().chain([0]).collect()}

pub struct Movie{
    sink:IMFSinkWriter,
    video:u32,
    sound:Option<u32>,
    pixels:Vec<u8>,
    width:usize,
    audio_frames:u64,
}
unsafe fn video_type(w:u32,h:u32,fps:u32,encoded:bool)->WinResult<IMFMediaType>{
    let t=MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Video)?;
    t.SetGUID(&MF_MT_SUBTYPE,if encoded{&MFVideoFormat_H264}else{&MFVideoFormat_NV12})?;
    t.SetUINT64(&MF_MT_FRAME_SIZE,(w as u64)<<32|h as u64)?;
    t.SetUINT64(&MF_MT_FRAME_RATE,(fps as u64)<<32|1)?;
    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO,1u64<<32|1)?;
    t.SetUINT32(&MF_MT_INTERLACE_MODE,MFVideoInterlace_Progressive.0 as _)?;
    if encoded{
        t.SetUINT32(&MF_MT_AVG_BITRATE,(w*h*fps/6).clamp(800_000,34_000_000))?;
    }else{
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE,w)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT,1)?;
        t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES,1)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE,w*h*3/2)?;
    }
    Ok(t)
}
unsafe fn audio_type(encoded:bool)->WinResult<IMFMediaType>{
    let t=MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Audio)?;
    t.SetGUID(&MF_MT_SUBTYPE,if encoded{&MFAudioFormat_AAC}else{&MFAudioFormat_PCM})?;
    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS,2)?;
    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND,RATE as _)?;
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE,16)?;
    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND,if encoded{16_000}else{RATE as u32*4})?;
    if !encoded{
        t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT,4)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT,1)?;
    }
    Ok(t)
}
unsafe fn write(sink:&IMFSinkWriter,stream:u32,bytes:&[u8],time:i64,duration:i64)->WinResult<()>{
    let buffer=MFCreateMemoryBuffer(bytes.len() as u32)?;
    let mut p=ptr::null_mut();
    buffer.Lock(&mut p,None,None)?;
    ptr::copy_nonoverlapping(bytes.as_ptr(),p,bytes.len());
    buffer.Unlock()?;
    buffer.SetCurrentLength(bytes.len() as u32)?;
    let s=MFCreateSample()?;
    s.AddBuffer(&buffer)?;
    s.SetSampleTime(time)?;
    s.SetSampleDuration(duration)?;
    sink.WriteSample(stream,&s)
}
impl Movie{
    pub fn create(path:&Path,w:u32,h:u32,fps:u32,sound:bool)->WinResult<Self>{
        unsafe{
            let name=wide(path);
            let url=PCWSTR(name.as_ptr());
            let file=MFCreateFile(MF_ACCESSMODE_WRITE,MF_OPENMODE_FAIL_IF_EXIST,MF_FILEFLAGS_NONE,url)?;
            let sink=MFCreateSinkWriterFromURL(url,&file,None)?;
            let video=sink.AddStream(&video_type(w,h,fps,true)?)?;
            let sound=if sound{Some(sink.AddStream(&audio_type(true)?)?)}else{None};
            sink.SetInputMediaType(video,&video_type(w,h,fps,false)?,None)?;
            if let Some(a)=sound{sink.SetInputMediaType(a,&audio_type(false)?,None)?;}
            sink.BeginWriting()?;
            Ok(Self{sink,video,sound,pixels:vec![0;(w*h*3/2) as usize],width:w as usize,audio_frames:0})
        }
    }
    pub fn video(&mut self,bgra:&[u8],time:i64,duration:i64)->WinResult<()>{
        nv12(bgra,self.width,&mut self.pixels);
        unsafe{write(&self.sink,self.video,&self.pixels,time,duration)}
    }
    pub fn sound(&mut self,pcm:&[i16])->WinResult<()>{
        if let Some(a)=self.sound{
            let ticks=|n:u64|(n*SECOND as u64/RATE) as i64;
            let t=ticks(self.audio_frames);
            self.audio_frames+=pcm.len() as u64/2;
            let bytes=unsafe{std::slice::from_raw_parts(pcm.as_ptr().cast(),std::mem::size_of_val(pcm))};
            unsafe{write(&self.sink,a,bytes,t,ticks(self.audio_frames)-t)?;}
        }
        Ok(())
    }
    pub fn finish(self)->WinResult<()>{unsafe{self.sink.Finalize()}}
}

// Top-down BGRX -> limited range BT.601; average the four pixels in each 2x2 block.
fn nv12(src:&[u8],w:usize,dst:&mut [u8]){
    let (luma,uv)=dst.split_at_mut(src.len()/4);
    for ((pair,yy),cc) in src.chunks_exact(8*w).zip(luma.chunks_exact_mut(2*w)).zip(uv.chunks_exact_mut(w)){
        for x in (0..w).step_by(2){
            let (mut sr,mut sg,mut sb)=(0,0,0);
            for j in [x,x+1,x+w,x+w+1]{
                let b=pair[4*j] as i32;
                let g=pair[4*j+1] as i32;
                let r=pair[4*j+2] as i32;
                yy[j]=(((66*r+129*g+25*b+128)>>8)+16) as u8;
                sr+=r; sg+=g; sb+=b;
            }
            cc[x]=(((-38*sr-74*sg+112*sb+512)>>10)+128) as u8;
            cc[x+1]=(((112*sr-94*sg-18*sb+512)>>10)+128) as u8;
        }
    }
}

fn mic_error(code:u32)->String{
    match code{
        0x80070490|0x88890004=>tr("마이크를 찾지 못했어요. 입력 장치 연결을 확인하세요.", "Mic not found. Check the connection.").into(),
        0x80070005=>tr("마이크 접근이 거부됐어요. Windows의 데스크톱 앱 권한을 확인하세요.", "Mic access denied. Check Windows desktop app permissions.").into(),
        0x8889000a=>tr("다른 앱이 마이크를 단독 사용 중이에요.", "Another app has exclusive use of the mic.").into(),
        0x88890008=>tr("마이크가 현재 입력 형식을 지원하지 않아요.", "Mic input format not supported.").into(),
        _=>tr_format!("마이크를 열지 못했어요. 장치 오류 0x{code:08X}", "Could not open the mic. Device error 0x{code:08X}"),
    }
}
// A separate COM apartment: initialize and immediately release, never Start or pull samples.
pub fn probe_mic()->Result<(),String>{
    unsafe{
        CoInitializeEx(None,COINIT_MULTITHREADED).ok().map_err(|e|mic_error(e.code().0 as _))?;
        let check=Input::open(false).map(drop).map_err(|e|mic_error(e.code().0 as _));
        CoUninitialize();
        check
    }
}
#[test]
#[ignore="diagnostic: initialize the input only, no audio recording"]
fn microphone_probe(){
    println!("microphone: {:?}",probe_mic());
}
#[test]
fn missing_mic_is_not_denied(){
    assert!(mic_error(0x80070490).contains("연결"));
    assert!(mic_error(0x80070005).contains("권한"));
    assert_ne!(mic_error(0x8889000a),mic_error(0x88890008));
}

struct Input{
    device:IAudioClient,
    capture:IAudioCaptureClient,
    queue:VecDeque<i16>,
}
impl Input{
    unsafe fn open(system:bool)->WinResult<Self>{
        let devices:IMMDeviceEnumerator=CoCreateInstance(&MMDeviceEnumerator,None,CLSCTX_ALL)?;
        let endpoint=if system{devices.GetDefaultAudioEndpoint(eRender,eConsole)?}
            else{devices.GetDefaultAudioEndpoint(eCapture,eConsole).or_else(|e|{
                if e.code().0 as u32==0x80070490{devices.GetDefaultAudioEndpoint(eCapture,eCommunications)}
                else{Err(e)}
            })?};
        let device:IAudioClient=endpoint.Activate(CLSCTX_ALL,None)?;
        let format=WAVEFORMATEX{wFormatTag:WAVE_FORMAT_PCM as _,nChannels:2,nSamplesPerSec:RATE as _,
            nAvgBytesPerSec:RATE as u32*4,nBlockAlign:4,wBitsPerSample:16,cbSize:0};
        let flags=AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM|AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY|
            if system{AUDCLNT_STREAMFLAGS_LOOPBACK}else{0};
        device.Initialize(AUDCLNT_SHAREMODE_SHARED,flags,SECOND/2,0,&format,None)?;
        let capture=device.GetService()?;
        Ok(Self{device,capture,queue:VecDeque::new()})
    }
    unsafe fn pull(&mut self)->WinResult<()>{
        // Limit work in the face of an endpoint that continuously has data.
        for _ in 0..120{
            if self.capture.GetNextPacketSize()?==0{break;}
            let (mut ptr,mut count,mut flags)=(ptr::null_mut(),0,0);
            self.capture.GetBuffer(&mut ptr,&mut count,&mut flags,None,None)?;
            let n=2*count as usize;
            if ptr.is_null() || flags&AUDCLNT_BUFFERFLAGS_SILENT.0 as u32!=0{
                self.queue.resize(self.queue.len()+n,0);
            }else{
                self.queue.extend(std::slice::from_raw_parts(ptr.cast::<i16>(),n));
            }
            self.capture.ReleaseBuffer(count)?;
        }
        let excess=self.queue.len().saturating_sub(RATE as usize*2);
        self.queue.drain(..excess);
        Ok(())
    }
    fn take(&mut self,count:usize)->Vec<i16>{self.queue.drain(..count.min(self.queue.len())).collect()}
}
impl Drop for Input{fn drop(&mut self){unsafe{let _=self.device.Stop();}}}

pub struct Audio{sys:Option<Input>,mic:Option<Input>}
impl Audio{
    pub fn new(sys:bool,mic:bool)->Result<Self,String>{
        unsafe{Ok(Self{
            sys:if sys{Some(Input::open(true).map_err(|e|tr_format!("컴퓨터 소리를 열 수 없어요. 출력 장치를 확인하세요. {e}", "Could not capture PC audio. Check the output device. {e}"))?)}else{None},
            mic:if mic{Some(Input::open(false).map_err(|e|mic_error(e.code().0 as _))?)}else{None}
        })}
    }
    pub fn play(&mut self,on:bool)->WinResult<()>{
        for input in self.sys.iter_mut().chain(self.mic.iter_mut()){
            unsafe{if on{input.device.Start()?}else{input.device.Stop()?;input.device.Reset()?;input.queue.clear();}}
        }
        Ok(())
    }
    pub fn flush_to(&mut self,movie:&mut Movie,t:i64)->WinResult<()>{
        if movie.sound.is_none(){return Ok(())}
        for input in self.sys.iter_mut().chain(self.mic.iter_mut()){unsafe{input.pull()?;}}
        let frames=t as u64*RATE/SECOND as u64;
        while movie.audio_frames<frames{
            let n=(frames-movie.audio_frames).min(4800) as usize*2;
            let a=self.sys.as_mut().map_or_else(Vec::new,|s|s.take(n));
            let b=self.mic.as_mut().map_or_else(Vec::new,|s|s.take(n));
            let mut data=vec![0;n];
            mix_pcm(&a,&b,&mut data);
            movie.sound(&data)?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests{
    use super::*;
    #[test]
    fn color_planes(){
        let mut out=[0;6];
        nv12(&[0,0,255,255].repeat(4),2,&mut out);
        assert_eq!(out,[82,82,82,82,90,240]);
    }
    pub(crate) unsafe fn decode(path:&Path,audio:bool)->WinResult<(usize,i64,u8)>{
        let reader=MFCreateSourceReaderFromURL(PCWSTR(wide(path).as_ptr()),None)?;
        let idx=if audio{MF_SOURCE_READER_FIRST_AUDIO_STREAM}else{MF_SOURCE_READER_FIRST_VIDEO_STREAM}.0 as u32;
        let ty=MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE,if audio{&MFMediaType_Audio}else{&MFMediaType_Video})?;
        ty.SetGUID(&MF_MT_SUBTYPE,if audio{&MFAudioFormat_PCM}else{&MFVideoFormat_NV12})?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as _,false)?;
        reader.SetStreamSelection(idx,true)?;
        reader.SetCurrentMediaType(idx,None,&ty)?;
        let (mut samples,mut last,mut high)=(0,0,0u8);
        for _ in 0..300{
            let (mut sample,mut flags,mut t)=(None,0,0);
            reader.ReadSample(idx,0,None,Some(&mut flags),Some(&mut t),Some(&mut sample))?;
            if let Some(s)=sample{
                if samples>0{assert!(t>=last);}
                let buf=s.ConvertToContiguousBuffer()?;
                let (mut p,mut n)=(ptr::null_mut(),0);
                buf.Lock(&mut p,None,Some(&mut n))?;
                if n>0{
                    let bytes=std::slice::from_raw_parts(p,n as _);
                    if audio{high=high.max(*bytes.iter().max().unwrap());}
                    else{
                        assert!(bytes[0].abs_diff(82)<9,"top-left luma {}",bytes[0]);
                        high=high.max(bytes[320*178+150]);
                    }
                }
                buf.Unlock()?;
                samples+=1;last=t;
            }
            if flags&MF_SOURCE_READERF_ENDOFSTREAM.0 as u32!=0{break}
        }
        Ok((samples,last,high))
    }
    #[test]
    #[ignore="local speaker format negotiation only, no capture"]
    fn speaker_format_no_capture()->WinResult<()>{
        let _p=Platform::start()?;
        let _speaker=unsafe{Input::open(true)?};
        Ok(())
    }
    #[test]
    fn gdi_silent_mp4_odd_region()->WinResult<()>{
        let _p=Platform::start()?;
        let path=std::env::temp_dir().join(format!("한컷_silent_{}_{}.mp4",std::process::id(),crate::native::stamp().1));
        let mut movie=Movie::create(&path,320,180,15,false)?;
        let mut capture=crate::native::Screen::new(320,180).unwrap();
        for i in 0..15{
            let (w,h)=if i<5{(320,180)}else{(799,437)};
            let frame=capture.synthetic(w,h).unwrap();
            movie.video(frame,i*SECOND/15,SECOND/15)?;
        }
        movie.finish()?;
        let (n,last,bright)=unsafe{decode(&path,false)?};
        assert_eq!(n,15);
        assert!(last>9*SECOND/10 && bright>225);
        assert!(Movie::create(&path,320,180,15,false).is_err());
        std::fs::remove_file(path).unwrap();
        Ok(())
    }
    #[test]
    fn encoded_mp4_decodes_video_and_audio()->WinResult<()>{
        let _platform=Platform::start()?;
        let path=std::env::temp_dir().join(format!("한컷_test_{}_{}.mp4",std::process::id(),crate::native::stamp().1));
        let mut movie=Movie::create(&path,320,180,30,true)?;
        let mut img=[0u8,0,255,255].repeat(320*180);
        img[320*90*4..].fill(255);
        for i in 0..60{
            let mut frame=img.clone();
            let start=(320*30+10+i as usize*4)*4;
            frame[start..start+32*4].fill(0);
            movie.video(&frame,i*SECOND/30,SECOND/30)?;
            let tone:Vec<i16>=(0..1600).flat_map(|j|[(10000.*((i*1600+j) as f64*std::f64::consts::TAU*440./48000.).sin()) as i16;2]).collect();
            movie.sound(&tone)?;
        }
        movie.finish()?;
        let (n,end,luma)=unsafe{decode(&path,false)?};
        let (m,sound_end,peak)=unsafe{decode(&path,true)?};
        eprintln!("video frames={n}, audio packets={m}, end={end}/{sound_end}, luma={luma}, audio={peak}");
        assert_eq!(n,60);
        assert!(m>80 && (end-sound_end).abs()<SECOND/8 && end>SECOND*19/10 && luma>223 && peak>10);
        std::fs::remove_file(path).unwrap();
        Ok(())
    }
}
