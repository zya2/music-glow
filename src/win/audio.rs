//! WASAPI ループバックキャプチャ（既定の再生デバイスの音をそのまま取る）
//!
//! 共有モード＋イベント駆動なしのポーリング方式。依存は windows クレートのみ。
//! 対応フォーマットは既定ミックスフォーマット（通常 32bit float ステレオ）と
//! 16bit PCM。モノラルへダウンミックスして解析コアへ渡す。

use windows::core::Result;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};

pub struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: u16,
    bits: u16,
    is_float: bool,
    pub sample_rate: f32,
    scratch: Vec<f32>,
}

impl Loopback {
    pub unsafe fn new() -> Result<Self> {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;

        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?;
        let channels = (*fmt).nChannels;
        let bits = (*fmt).wBitsPerSample;
        let sample_rate = (*fmt).nSamplesPerSec as f32;
        // WAVE_FORMAT_IEEE_FLOAT(3) / EXTENSIBLE(0xFFFE) は通常 float。
        // タグで判別しきれない場合はビット数で推定する（32bit= float 前提）。
        let tag = (*fmt).wFormatTag;
        let is_float = tag == 3 || (tag == 0xFFFE && bits == 32) || bits == 32;

        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            0,
            0,
            fmt,
            None,
        )?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        Ok(Self {
            client,
            capture,
            channels,
            bits,
            is_float,
            sample_rate,
            scratch: Vec::with_capacity(8192),
        })
    }

    /// たまっているパケットをすべて読み、モノラル化して `sink` に渡す。
    /// 処理したブロック数を返す（0なら無音／データなし）。
    pub unsafe fn drain(&mut self, mut sink: impl FnMut(&[f32])) -> Result<usize> {
        let mut blocks = 0usize;
        loop {
            let packet_frames = self.capture.GetNextPacketSize()?;
            if packet_frames == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            self.capture
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
            let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
            let ch = self.channels.max(1) as usize;
            self.scratch.clear();
            if silent || data.is_null() {
                self.scratch.resize(frames as usize, 0.0);
            } else if self.is_float {
                let samples = std::slice::from_raw_parts(data as *const f32, frames as usize * ch);
                for frame in samples.chunks_exact(ch) {
                    self.scratch.push(frame.iter().sum::<f32>() / ch as f32);
                }
            } else if self.bits == 16 {
                let samples = std::slice::from_raw_parts(data as *const i16, frames as usize * ch);
                for frame in samples.chunks_exact(ch) {
                    let v = frame.iter().map(|&s| s as f32 / 32768.0).sum::<f32>();
                    self.scratch.push(v / ch as f32);
                }
            } else {
                self.scratch.resize(frames as usize, 0.0);
            }
            self.capture.ReleaseBuffer(frames)?;
            sink(&self.scratch);
            blocks += 1;
        }
        Ok(blocks)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
