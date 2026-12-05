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
///
/// # Safety
/// COM must be initialized on the calling thread (`CoInitializeEx`).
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
    // SAFETY: COM is initialized by caller; `pv` has the exact 24-byte layout of a `VT_BLOB`
    // `PROPVARIANT` pointing to `params`, both of which live on the stack for the full call.
    let op = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&pv as *const BlobVariant as *const windows_core::PROPVARIANT),
            &handler,
        )
    }
    .map_err(|e| format!("process audio activation failed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| "process audio activation timed out".to_string())?;
    let mut hr = HRESULT(0);
    let mut unk: Option<IUnknown> = None;
    // SAFETY: `op` is a live COM operation whose completion handler has already fired; `&mut hr`
    // and `&mut unk` are valid writable out-parameters.
    unsafe { op.GetActivateResult(&mut hr, &mut unk) }.map_err(|e| e.to_string())?;
    if hr.is_err() {
        return Err(format!("process audio activation failed (0x{:08X})", hr.0 as u32));
    }
    unk.ok_or("no audio client")?
        .cast::<IAudioClient>()
        .map_err(|e| e.to_string())
}

fn run(pid: Option<u32>, listener: TcpListener, stop: Arc<AtomicBool>, probed: mpsc::Sender<Result<Format, String>>) {
    // SAFETY: Initializes COM in the multithreaded apartment on this dedicated loopback thread;
    // `CoUninitialize` is called below only if initialization succeeded.
    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    // SAFETY: COM is initialized on this thread (or already initialized in a compatible apartment).
    let result = unsafe { capture(pid, &listener, &stop, &probed) };
    if let Err(e) = result {
        let _ = probed.send(Err(format!("Game audio unavailable: {e}")));
    }
    if com_ok {
        // SAFETY: Balances the successful `CoInitializeEx` call above on this same thread, after
        // all COM interfaces created by `capture` have been dropped.
        unsafe {
            CoUninitialize();
        }
    }
}

/// # Safety
/// COM must be initialized on the calling thread. The returned `*mut WAVEFORMATEX` must be
/// freed exactly once by passing it with the returned `co_task_mem` flag to `cleanup_capture`.
unsafe fn open_client(pid: Option<u32>) -> Result<(IAudioClient, *mut WAVEFORMATEX, bool, Format, usize, u32), String> {
    let e = |x: windows::core::Error| x.to_string();
    if let Some(pid) = pid {
        // SAFETY: Caller guarantees COM is initialized on this thread.
        let client = unsafe { process_client(pid) }?;
        // ask for 48 kHz stereo float; Windows converts whatever the game plays
        let fmt = Box::into_raw(Box::new(WAVEFORMATEX {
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
            fmt,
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
        // SAFETY: Caller guarantees COM is initialized; all COM calls use valid interfaces and
        // `GetMixFormat` returns a `CoTaskMem`-allocated `WAVEFORMATEX` freed via `cleanup_capture`.
        let (client, fmt) = unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(e)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).map_err(e)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None).map_err(e)?;
            let fmt = client.GetMixFormat().map_err(e)?;
            (client, fmt)
        };
        if fmt.is_null() {
            return Err("no mix format".into());
        }
        // SAFETY: `fmt` is non-null and points to a valid `WAVEFORMATEX` returned by `GetMixFormat`.
        let f = unsafe { &*fmt };
        let mut tag = f.wFormatTag as u32;
        if tag == 0xFFFE
            && (f.cbSize as usize) >= std::mem::size_of::<WAVEFORMATEXTENSIBLE>() - std::mem::size_of::<WAVEFORMATEX>()
        {
            // SAFETY: `wFormatTag == WAVE_FORMAT_EXTENSIBLE (0xFFFE)` and `cbSize` covers the full
            // `WAVEFORMATEXTENSIBLE` trailer allocated by `GetMixFormat`.
            tag = unsafe { (*(fmt as *const WAVEFORMATEXTENSIBLE)).SubFormat.data1 };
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

/// # Safety
/// `fmt_ptr` must be a valid pointer returned by `open_client` matching `co_task_mem` (`true`
/// for `CoTaskMemFree`, `false` for `Box::into_raw`), and must not be used after this call.
/// If `ev` is `Some(h)`, `h` must be an owned Win32 event handle not closed elsewhere.
unsafe fn cleanup_capture(fmt_ptr: *mut WAVEFORMATEX, co_task_mem: bool, ev: Option<HANDLE>) {
    if co_task_mem {
        // SAFETY: Caller guarantees `fmt_ptr` was allocated by COM (`GetMixFormat`) and is freed once.
        unsafe {
            CoTaskMemFree(Some(fmt_ptr as *const _));
        }
    } else if !fmt_ptr.is_null() {
        // SAFETY: Caller guarantees `fmt_ptr` came from `Box::into_raw` in `open_client` and is freed once.
        unsafe {
            drop(Box::from_raw(fmt_ptr));
        }
    }
    if let Some(h) = ev {
        // SAFETY: Caller guarantees `h` is an owned valid event handle closed once here.
        unsafe {
            let _ = CloseHandle(h);
        }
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

/// # Safety
/// COM must be initialized on this thread, `cap` must be an initialized and started
/// `IAudioCaptureClient` whose frame size equals `block` bytes, and if `event` is `Some(h)`,
/// `h` must be a valid Win32 event handle that remains open for the duration of this call.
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
                // SAFETY: Caller guarantees `h` is a valid live event handle.
                let _ = unsafe { WaitForSingleObject(h, 20) } == WAIT_OBJECT_0;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
        buf.clear();
        let mut got = false;
        // SAFETY: `cap` is a valid started `IAudioCaptureClient` on this COM thread.
        while unsafe { cap.GetNextPacketSize() }.unwrap_or(0) > 0 {
            let (mut data, mut frames, mut fl) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            // SAFETY: `cap` is valid and all out-pointers point to stack locals.
            if unsafe { cap.GetBuffer(&mut data, &mut frames, &mut fl, None, None) }.is_err() {
                break;
            }
            let n = frames as usize * block;
            if fl & SILENT != 0 || data.is_null() {
                buf.resize(buf.len() + n, 0);
            } else {
                // SAFETY: `GetBuffer` succeeded with a non-null `data` pointer valid for `frames`
                // audio frames of `block` bytes each until `ReleaseBuffer` is called below.
                let pcm = unsafe { std::slice::from_raw_parts(data, n) };
                buf.extend_from_slice(pcm);
            }
            // SAFETY: Releases the exact buffer acquired by `GetBuffer` above.
            unsafe {
                let _ = cap.ReleaseBuffer(frames);
            }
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

/// # Safety
/// COM must be initialized on the calling thread (`CoInitializeEx`).
unsafe fn capture(
    pid: Option<u32>,
    listener: &TcpListener,
    stop: &AtomicBool,
    probed: &mpsc::Sender<Result<Format, String>>,
) -> Result<(), String> {
    let e = |x: windows::core::Error| x.to_string();
    // SAFETY: Caller guarantees COM is initialized; `fmt_ptr` is freed via `cleanup_capture` on all paths.
    let (client, fmt_ptr, co_task_mem, format, block, flags) = unsafe { open_client(pid) }?;
    // SAFETY: `client` is a valid `IAudioClient` and `fmt_ptr` points to a valid `WAVEFORMATEX`.
    if let Err(x) = unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, fmt_ptr, None) } {
        // SAFETY: `fmt_ptr` is owned and not used again after cleanup.
        unsafe { cleanup_capture(fmt_ptr, co_task_mem, None) };
        return Err(e(x));
    }
    let event = if flags & EVENTCALLBACK != 0 {
        // SAFETY: Creates an owned unnamed auto-reset event handle; closed via `cleanup_capture`.
        let h = match unsafe { CreateEventW(None, false, false, None) } {
            Ok(h) => h,
            Err(x) => {
                // SAFETY: `fmt_ptr` is owned and not used again after cleanup.
                unsafe { cleanup_capture(fmt_ptr, co_task_mem, None) };
                return Err(e(x));
            }
        };
        // SAFETY: `client` is initialized with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` and `h` is a valid event handle.
        if let Err(x) = unsafe { client.SetEventHandle(h) } {
            // SAFETY: Both `fmt_ptr` and `h` are owned and not used again after cleanup.
            unsafe { cleanup_capture(fmt_ptr, co_task_mem, Some(h)) };
            return Err(e(x));
        }
        Some(h)
    } else {
        None
    };
    // SAFETY: `client` is initialized on this COM thread.
    let cap: IAudioCaptureClient = match unsafe { client.GetService() } {
        Ok(c) => c,
        Err(x) => {
            // SAFETY: `fmt_ptr` and `event` are owned and not used again after cleanup.
            unsafe { cleanup_capture(fmt_ptr, co_task_mem, event) };
            return Err(e(x));
        }
    };
    let rate = format.rate as f64;
    let _ = probed.send(Ok(format));

    // wait for ffmpeg to connect
    let Some(mut conn) = accept_connection(listener, stop) else {
        // SAFETY: `fmt_ptr` and `event` are owned and not used again after cleanup.
        unsafe { cleanup_capture(fmt_ptr, co_task_mem, event) };
        return Ok(());
    };
    let _ = conn.set_nonblocking(false);
    // SAFETY: `client` is initialized on this COM thread.
    unsafe {
        let _ = client.Start();
    }
    // SAFETY: COM is initialized, `cap` is started with frame size `block`, and `event` remains open until cleanup below.
    unsafe {
        stream_audio(&cap, event, block, rate, stop, &mut conn);
    }
    // SAFETY: `client` is valid on this COM thread; stop before closing `event`.
    unsafe {
        let _ = client.Stop();
    }
    // SAFETY: `fmt_ptr` and `event` are owned and freed exactly once here after streaming stops.
    unsafe {
        cleanup_capture(fmt_ptr, co_task_mem, event);
    }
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
