//! Beeld en geluid naar een MP4 (H.264 en AAC), met de codering die in Windows zelf zit.

use anyhow::{Context, anyhow};
use std::path::Path;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{GUID, HSTRING};

/// Beeldjes per seconde.
pub const FPS: u32 = 60;
/// Het geluid in de video; de codering van Windows kent alleen 44,1 en 48 kHz.
pub const RATE: u32 = 48_000;

/// Media Foundation aan zolang dit bestaat (per thread).
struct Session {
    com: bool,
}

impl Session {
    fn start() -> anyhow::Result<Self> {
        // SAFETY: gewone start van COM en Media Foundation op deze thread; `drop` sluit ze weer af.
        unsafe {
            let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let s = Self { com };
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                if com {
                    CoUninitialize();
                }
                std::mem::forget(s);
                return Err(anyhow!(tf!(
                    "Windows kan hier geen video maken. Installeer het 'Media Feature Pack' via Optionele onderdelen ({e})",
                    "Windows can't make a video here. Install the 'Media Feature Pack' in Optional features ({e})"
                )));
            }
            Ok(s)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: hoort bij de geslaagde `MFStartup` en `CoInitializeEx` in `start`.
        unsafe {
            let _ = MFShutdown();
            if self.com {
                CoUninitialize();
            }
        }
    }
}

pub struct Encoder {
    // Volgorde telt: de schrijver moet weg zijn voor Media Foundation stopt.
    writer: IMFSinkWriter,
    video: u32,
    audio: u32,
    frames: u64,
    samples: u64,
    _session: Session,
}

fn set(t: &IMFMediaType, list: &[(GUID, u32)]) -> windows::core::Result<()> {
    for (k, v) in list {
        // SAFETY: `t` is een geldig mediatype en `k` leeft tijdens de aanroep.
        unsafe { t.SetUINT32(k, *v)? };
    }
    Ok(())
}

impl Encoder {
    pub fn new(path: &Path, w: usize, h: usize) -> anyhow::Result<Self> {
        let session = Session::start()?;
        // SAFETY: alle objecten komen net van Media Foundation zelf en leven zolang ze gebruikt worden.
        let (writer, video, audio) = unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 4)?;
            let attrs = attrs.context(t!("geen instellingen", "no settings"))?;
            attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            // De inhoudsopgave blijft achteraan: met `MF_MPEG4SINK_MOOV_BEFORE_MDAT` schuift Windows het
            // bestand over zichzelf heen en is het beeld stuk.
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attrs).context(t!("het bestand kon niet gemaakt worden", "the file couldn't be created"))?;

            let pair = |a: u32, b: u32| (u64::from(a) << 32) | u64::from(b);
            let picture = |sub: &GUID| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w as u32, h as u32))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, pair(FPS, 1))?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                set(
                    &t,
                    &[
                        (MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32),
                        (MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32),
                        (MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32),
                        (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32),
                        (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32),
                    ],
                )?;
                Ok(t)
            };
            let out = picture(&MFVideoFormat_H264)?;
            set(&out, &[(MF_MT_AVG_BITRATE, 14_000_000), (MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)])?;
            let video = writer.AddStream(&out)?;
            let input = picture(&MFVideoFormat_NV12)?;
            set(&input, &[(MF_MT_DEFAULT_STRIDE, w as u32)])?;
            writer.SetInputMediaType(video, &input, None).context(t!("Windows kan dit beeld niet coderen", "Windows can't encode this picture"))?;

            let sound = |sub: &GUID, bytes: u32| -> windows::core::Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                set(&t, &[(MF_MT_AUDIO_BITS_PER_SAMPLE, 16), (MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE), (MF_MT_AUDIO_NUM_CHANNELS, 2), (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)])?;
                Ok(t)
            };
            let audio = writer.AddStream(&sound(&MFAudioFormat_AAC, 24_000)?)?;
            let pcm = sound(&MFAudioFormat_PCM, RATE * 4)?;
            set(&pcm, &[(MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)])?;
            writer.SetInputMediaType(audio, &pcm, None).context(t!("Windows kan dit geluid niet coderen", "Windows can't encode this sound"))?;
            writer.BeginWriting()?;
            (writer, video, audio)
        };
        Ok(Self { writer, video, audio, frames: 0, samples: 0, _session: session })
    }

    fn write(&self, stream: u32, data: &[u8], time: i64, len: i64) -> windows::core::Result<()> {
        // SAFETY: de buffer is net gemaakt met precies `data.len()` bytes en blijft vergrendeld tijdens
        // het kopiëren.
        unsafe {
            let buf = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut at = std::ptr::null_mut();
            buf.Lock(&mut at, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), at, data.len());
            buf.Unlock()?;
            buf.SetCurrentLength(data.len() as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buf)?;
            s.SetSampleTime(time)?;
            s.SetSampleDuration(len)?;
            self.writer.WriteSample(stream, &s)
        }
    }

    /// Eén beeldje (NV12).
    pub fn frame(&mut self, nv12: &[u8]) -> anyhow::Result<()> {
        let at = |n: u64| (n * 10_000_000 / u64::from(FPS)) as i64;
        let (a, b) = (at(self.frames), at(self.frames + 1));
        self.write(self.video, nv12, a, b - a)?;
        self.frames += 1;
        Ok(())
    }

    /// Geluid: stereo, 16 bit, [`RATE`].
    pub fn sound(&mut self, pcm: &[i16]) -> anyhow::Result<()> {
        let n = (pcm.len() / 2) as u64;
        if n == 0 {
            return Ok(());
        }
        let at = |n: u64| (n * 10_000_000 / u64::from(RATE)) as i64;
        let bytes: Vec<u8> = pcm[..n as usize * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        let (a, b) = (at(self.samples), at(self.samples + n));
        self.write(self.audio, &bytes, a, b - a)?;
        self.samples += n;
        Ok(())
    }

    pub fn finish(self) -> anyhow::Result<()> {
        // SAFETY: de schrijver is begonnen (`BeginWriting`) en wordt hierna niet meer gebruikt.
        unsafe { self.writer.Finalize() }.context(t!("de video kon niet afgemaakt worden", "the video couldn't be finished"))
    }
}
