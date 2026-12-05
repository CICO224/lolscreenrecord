//! Game audio via WASAPI loopback, streamed to ffmpeg over a localhost socket.
//!  * process loopback (a pid): only the League game's sound, so Discord, music and the browser
//!    stay out (Windows 10 2004+).
//!  * system loopback (no pid): everything playing on the default output.
//!
//! When nothing plays, WASAPI sends nothing, so silence is padded in to keep audio in sync.

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{implement, IUnknown, Interface, HRESULT};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

const LOOPBACK: u32 = 0x0002_0000;
const EVENTCALLBACK: u32 = 0x0004_0000;
const AUTOCONVERTPCM: u32 = 0x8000_0000;
const SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const SILENT: u32 = 0x2;

struct Format {
    name: &'static str,
    rate: u32,
    channels: u16,
}

pub struct Loopback {
    port: u16,
    format: Format,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Loopback {
    /// Start capturing (a process's sound, or everything); ffmpeg connects to the socket to read it.
    pub fn open(pid: Option<u32>) -> Result<Loopback, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<Format, String>>();
        let st = stop.clone();
        let thread = std::thread::Builder::new()
            .name("loopback".into())
            .spawn(move || run(pid, listener, st, tx))
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(6)) {
            Ok(Ok(format)) => Ok(Loopback {
                port,
                format,
                stop,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                stop.store(true, Ordering::SeqCst);
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err("Audio device didn't respond".into())
            }
        }
    }

    pub fn ffmpeg_input_args(&self) -> Vec<String> {
        vec![
            "-f".into(),
            self.format.name.into(),
            "-ar".into(),
            self.format.rate.to_string(),
            "-ac".into(),
            self.format.channels.to_string(),
            "-i".into(),
            format!("tcp://127.0.0.1:{}", self.port),
        ]
    }

    pub fn close(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler, windows::Win32::System::Com::IAgileObject)]
struct Done(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(&self, _op: Option<&IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}
impl windows::Win32::System::Com::IAgileObject_Impl for Done_Impl {}

/// An IAudioClient that hears only `pid` and its child processes.
unsafe fn process_client(pid: u32) -> Result<IAudioClient, String> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // a PROPVARIANT of type VT_BLOB pointing at `params`, laid out by hand (24 bytes: the type tag,
    // three reserved words, then the BLOB); it's never cleared, as the blob isn't heap memory
    #[repr(C)]
    struct BlobVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        size: u32,
        data: *mut u8,
    }
    let pv = BlobVariant {
        vt: 65, /* VT_BLOB */
        r1: 0,
        r2: 0,
        r3: 0,
        size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        data: &mut params as *mut _ as *mut u8,
    };
    const _: () = assert!(std::mem::size_of::<BlobVariant>() == 24);
    let (tx, rx) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
    let op = ActivateAudioInterfaceAsync(
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        &IAudioClient::IID,
        Some(&pv as *const BlobVariant as *const windows_core::PROPVARIANT),
        &handler,
    )
    .map_err(|e| format!("process audio activation failed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| "process audio activation timed out".to_string())?;
    let mut hr = HRESULT(0);
    let mut unk: Option<IUnknown> = None;
    op.GetActivateResult(&mut hr, &mut unk).map_err(|e| e.to_string())?;
    if hr.is_err() {
        return Err(format!("process audio activation failed (0x{:08X})", hr.0 as u32));
    }
    unk.ok_or("no audio client")?
        .cast::<IAudioClient>()
        .map_err(|e| e.to_string())
}

fn run(pid: Option<u32>, listener: TcpListener, stop: Arc<AtomicBool>, probed: mpsc::Sender<Result<Format, String>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = capture(pid, &listener, &stop, &probed);
        if let Err(e) = result {
            let _ = probed.send(Err(format!("Game audio unavailable: {e}")));
        }
        CoUninitialize();
    }
}

unsafe fn open_client(pid: Option<u32>) -> Result<(IAudioClient, *mut WAVEFORMATEX, bool, Format, usize, u32), String> {
    let e = |x: windows::core::Error| x.to_string();
    if let Some(pid) = pid {
        let client = process_client(pid)?;
        // ask for 48 kHz stereo float; Windows converts whatever the game plays
        let fmt = Box::leak(Box::new(WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 48000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        }));
        Ok((
            client,
            fmt as *mut WAVEFORMATEX,
            false,
            Format {
                name: "f32le",
                rate: 48000,
                channels: 2,
            },
            8usize,
            LOOPBACK | EVENTCALLBACK | AUTOCONVERTPCM | SRC_DEFAULT_QUALITY,
        ))
    } else {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).map_err(e)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
        let fmt = client.GetMixFormat().map_err(e)?;
        let f = &*fmt;
        let mut tag = f.wFormatTag as u32;
        if tag == 0xFFFE {
            tag = (*(fmt as *const WAVEFORMATEXTENSIBLE)).SubFormat.data1;
        }
        let name = if tag == 3 {
            "f32le"
        } else {
            match f.wBitsPerSample {
                16 => "s16le",
                24 => "s24le",
                _ => "s32le",
            }
        };
        Ok((
            client,
            fmt,
            true,
            Format {
                name,
                rate: f.nSamplesPerSec,
                channels: f.nChannels,
            },
            f.nBlockAlign as usize,
            LOOPBACK,
        ))
    }
}

unsafe fn cleanup_capture(fmt_ptr: *mut WAVEFORMATEX, owned: bool, ev: Option<HANDLE>) {
    if owned {
        CoTaskMemFree(Some(fmt_ptr as *const _));
    }
    if let Some(h) = ev {
        let _ = CloseHandle(h);
    }
}

fn accept_connection(listener: &TcpListener, stop: &AtomicBool) -> Option<TcpStream> {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((c, _)) => return Some(c),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    None
}

unsafe fn stream_audio(
    cap: &IAudioCaptureClient,
    event: Option<HANDLE>,
    block: usize,
    rate: f64,
    stop: &AtomicBool,
    conn: &mut TcpStream,
) {
    let start = Instant::now();
    let (mut written, mut last_data) = (0u64, Instant::now());
    let idle = Duration::from_millis(250); // pad with silence only once nothing has come for this long
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 16);
    while !stop.load(Ordering::SeqCst) {
        match event {
            Some(h) => {
                let _ = WaitForSingleObject(h, 20) == WAIT_OBJECT_0;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
        buf.clear();
        let mut got = false;
        while cap.GetNextPacketSize().unwrap_or(0) > 0 {
            let (mut data, mut frames, mut fl) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            if cap.GetBuffer(&mut data, &mut frames, &mut fl, None, None).is_err() {
                break;
            }
            let n = frames as usize * block;
            if fl & SILENT != 0 || data.is_null() {
                buf.resize(buf.len() + n, 0);
            } else {
                buf.extend_from_slice(std::slice::from_raw_parts(data, n));
            }
            let _ = cap.ReleaseBuffer(frames);
            written += frames as u64;
            got = true;
        }
        if got {
            last_data = Instant::now();
        }
        // nothing playing -> no packets: pad silence to keep sync, but only once it has really gone quiet
        let expected = (start.elapsed().as_secs_f64() * rate) as u64;
        if last_data.elapsed() > idle && expected > written + (rate as u64) / 20 {
            let gap = expected - written;
            buf.resize(buf.len() + gap as usize * block, 0);
            written += gap;
        }
        if !buf.is_empty() && conn.write_all(&buf).is_err() {
            break;
        } // ffmpeg went away
    }
}

unsafe fn capture(
    pid: Option<u32>,
    listener: &TcpListener,
    stop: &AtomicBool,
    probed: &mpsc::Sender<Result<Format, String>>,
) -> Result<(), String> {
    let e = |x: windows::core::Error| x.to_string();
    let (client, fmt_ptr, owned, format, block, flags) = open_client(pid)?;
    if let Err(x) = client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, fmt_ptr, None) {
        cleanup_capture(fmt_ptr, owned, None);
        return Err(e(x));
    }
    let event = if flags & EVENTCALLBACK != 0 {
        let h = CreateEventW(None, false, false, None).map_err(e)?;
        client.SetEventHandle(h).map_err(e)?;
        Some(h)
    } else {
        None
    };
    let cap: IAudioCaptureClient = match client.GetService() {
        Ok(c) => c,
        Err(x) => {
            cleanup_capture(fmt_ptr, owned, event);
            return Err(e(x));
        }
    };
    let rate = format.rate as f64;
    let _ = probed.send(Ok(format));

    // wait for ffmpeg to connect
    let Some(mut conn) = accept_connection(listener, stop) else {
        cleanup_capture(fmt_ptr, owned, event);
        return Ok(());
    };
    let _ = conn.set_nonblocking(false);
    let _ = client.Start();
    stream_audio(&cap, event, block, rate, stop, &mut conn);
    let _ = client.Stop();
    cleanup_capture(fmt_ptr, owned, event);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    /// Process loopback end to end: activate it for a running process (Explorer), connect like ffmpeg
    /// does, and read a second of (padded) audio. Run with: cargo test -- --ignored
    #[test]
    #[ignore]
    fn process_loopback_streams() {
        let pid = crate::capture::process_id("explorer.exe").expect("explorer");
        let lb = super::Loopback::open(Some(pid)).expect("process loopback");
        let port = lb
            .ffmpeg_input_args()
            .last()
            .unwrap()
            .rsplit(':')
            .next()
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        let (mut got, mut buf) = (0usize, [0u8; 65536]);
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < 1500 {
            if let Ok(n) = s.read(&mut buf) {
                got += n;
            }
        }
        lb.close();
        assert!(got > 48000 * 8 / 2, "only {got} bytes in 1.5 s");
        println!("process loopback: {got} bytes in 1.5 s");
    }
}
