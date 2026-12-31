use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::Mutex;
use std::thread::JoinHandle;

pub const FRAME_BYTES: usize = 640; // 20 ms of 16 kHz, mono, 16-bit PCM
const SAMPLE_RATE: u32 = 16_000;
const CHANNEL_CAPACITY: usize = 8;
static PLAYBACK_LOCK: Mutex<()> = Mutex::new(());

pub struct AudioSession {
    dry_run: bool,
    preferred_device: Option<String>,
    started: bool,
    sender: Option<SyncSender<Vec<u8>>>,
    worker: Option<JoinHandle<()>>,
}

impl AudioSession {
    pub fn new(dry_run: bool, preferred_device: Option<String>) -> Self {
        Self {
            dry_run,
            preferred_device,
            started: false,
            sender: None,
            worker: None,
        }
    }

    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        if self.dry_run {
            println!("[mic] start (dry-run, no audio output)");
            return;
        }
        println!("[mic] start -> Windows audio output");
        let (sender, receiver) = sync_channel::<Vec<u8>>(CHANNEL_CAPACITY);
        self.sender = Some(sender);
        let preferred = self.preferred_device.clone();
        self.worker = Some(std::thread::spawn(move || run_player(receiver, preferred)));
    }

    pub fn feed(&mut self, pcm: Vec<u8>) {
        if pcm.len() != FRAME_BYTES {
            return;
        }
        if let Some(sender) = &self.sender {
            let _ = sender.try_send(pcm);
        }
    }

    pub fn stop(&mut self) {
        let was_started = self.started;
        self.started = false;
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            // The worker first finishes the queued audio and writes a short
            // silence tail before closing waveOut. Do not wait for that here:
            // MIC 0 must never block the command loop for mouse/keyboard input.
            let _ = std::thread::Builder::new()
                .name("palmforge-mic-drain".to_string())
                .spawn(move || {
                    let _ = worker.join();
                });
        }
        if was_started {
            if self.dry_run {
                println!("[mic] stop (dry-run)");
            } else {
                println!("[mic] stop");
            }
        }
    }
}

impl Drop for AudioSession {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn detect_cable_input() -> Option<String> {
    #[cfg(windows)]
    {
        winmm::find_cable_input()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn run_player(receiver: std::sync::mpsc::Receiver<Vec<u8>>, preferred: Option<String>) {
    winmm::run(receiver, preferred.as_deref());
}

#[cfg(not(windows))]
fn run_player(receiver: std::sync::mpsc::Receiver<Vec<u8>>, _preferred: Option<String>) {
    while receiver.recv().is_ok() {}
    eprintln!("[mic] live playback is implemented only for Windows in this MVP");
}

#[cfg(windows)]
mod winmm {
    use super::{FRAME_BYTES, PLAYBACK_LOCK, SAMPLE_RATE};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;
    use std::sync::mpsc::Receiver;
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    type WaveOutHandle = *mut c_void;

    const WAVE_MAPPER: u32 = u32::MAX;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WHDR_INQUEUE: u32 = 0x10;
    const OUTPUT_BUFFERS: usize = 6;
    const MAX_PNAME_LEN: usize = 32;
    // 8 x 20 ms of digital silence. Virtual-cable clients keep reading after
    // the phone stops; without this tail they can latch onto the last loud
    // sample and appear to be "stuck" on sound.
    const SILENCE_TAIL_FRAMES: usize = 8;

    #[repr(C)]
    struct WaveOutCapsW {
        w_mid: u16,
        w_pid: u16,
        v_driver_version: u32,
        sz_pname: [u16; MAX_PNAME_LEN],
        dw_formats: u32,
        w_channels: u16,
        w_reserved1: u16,
        dw_support: u32,
    }

    // mmreg.h includes pshpack1.h before WAVEFORMATEX: sizeof(WAVEFORMATEX) == 18.
    #[repr(C, packed(1))]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(
            phwo: *mut WaveOutHandle,
            device_id: u32,
            format: *const WaveFormatEx,
            callback: usize,
            instance: usize,
            flags: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: WaveOutHandle, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutWrite(hwo: WaveOutHandle, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: WaveOutHandle, header: *mut WaveHdr, size: u32) -> u32;
        fn waveOutReset(hwo: WaveOutHandle) -> u32;
        fn waveOutClose(hwo: WaveOutHandle) -> u32;
        fn waveOutGetNumDevs() -> u32;
        fn waveOutGetDevCapsW(device_id: usize, caps: *mut WaveOutCapsW, size: u32) -> u32;
    }

    struct PlayerBuffer {
        data: Box<[u8; FRAME_BYTES]>,
        header: WaveHdr,
        prepared: bool,
    }

    impl PlayerBuffer {
        fn new() -> Self {
            let mut data = Box::new([0u8; FRAME_BYTES]);
            let header = WaveHdr {
                lp_data: data.as_mut_ptr(),
                dw_buffer_length: FRAME_BYTES as u32,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: null_mut(),
                reserved: 0,
            };
            Self {
                data,
                header,
                prepared: false,
            }
        }
    }

    fn output_device_name(device_id: u32) -> Option<String> {
        unsafe {
            let mut caps: WaveOutCapsW = zeroed();
            if waveOutGetDevCapsW(
                device_id as usize,
                &mut caps,
                size_of::<WaveOutCapsW>() as u32,
            ) != 0
            {
                return None;
            }
            let end = caps
                .sz_pname
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(MAX_PNAME_LEN);
            Some(String::from_utf16_lossy(&caps.sz_pname[..end]))
        }
    }

    fn resolve_device(preferred: Option<&str>) -> (u32, String) {
        unsafe {
            let count = waveOutGetNumDevs();
            let devices: Vec<(u32, String)> = (0..count)
                .filter_map(|id| output_device_name(id).map(|name| (id, name)))
                .collect();

            if let Some(needle) = preferred {
                let needle = needle.to_lowercase();
                if let Some((id, name)) = devices
                    .iter()
                    .find(|(_, name)| name.to_lowercase().contains(&needle))
                {
                    return (*id, name.clone());
                }
                eprintln!("[mic] output device matching '{needle}' not found; trying fallback");
            }

            // Default policy: use VB-CABLE when installed, otherwise monitor on the default output.
            if let Some((id, name)) = devices.iter().find(|(_, name)| {
                let lower = name.to_lowercase();
                lower.contains("cable input")
            }) {
                return (*id, name.clone());
            }

            (
                WAVE_MAPPER,
                "Windows default output (install VB-CABLE to expose a system microphone)"
                    .to_string(),
            )
        }
    }

    pub fn find_cable_input() -> Option<String> {
        unsafe {
            let count = waveOutGetNumDevs();
            for device_id in 0..count {
                if let Some(name) = output_device_name(device_id) {
                    if name.to_lowercase().contains("cable input") {
                        return Some(name);
                    }
                }
            }
            None
        }
    }

    pub fn run(receiver: Receiver<Vec<u8>>, preferred: Option<&str>) {
        // Only one waveOut stream may own the endpoint at a time. If MIC 1 is
        // pressed again while a previous stop tail is still draining, wait.
        let _playback_guard = PLAYBACK_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        unsafe {
            let mut handle: WaveOutHandle = null_mut();
            let format = WaveFormatEx {
                format_tag: WAVE_FORMAT_PCM,
                channels: 1,
                samples_per_sec: SAMPLE_RATE,
                avg_bytes_per_sec: SAMPLE_RATE * 2,
                block_align: 2,
                bits_per_sample: 16,
                cb_size: 0,
            };
            let (device_id, device_name) = resolve_device(preferred);
            println!("[mic] playback device: {device_name}");
            if device_name.to_lowercase().contains("cable input") {
                println!(
                    "[mic] VB-CABLE detected: choose 'CABLE Output' as the microphone in PC apps"
                );
            }
            let result = waveOutOpen(&mut handle, device_id, &format, 0, 0, 0);
            if result != 0 {
                eprintln!(
                    "[mic] waveOutOpen failed with error {result}; draining audio until stop"
                );
                while receiver.recv().is_ok() {}
                return;
            }

            // Build the whole ring once; headers are passed to WinMM by address.
            let mut buffers: Vec<PlayerBuffer> =
                (0..OUTPUT_BUFFERS).map(|_| PlayerBuffer::new()).collect();
            let header_size = size_of::<WaveHdr>() as u32;

            while let Ok(frame) = receiver.recv() {
                let _ = submit_frame(handle, &mut buffers, &frame, header_size);
            }

            // The sender was dropped because the phone stopped sending.
            // Flush every queued real frame, then play a clean silence tail so
            // client applications receive an unambiguous end of speech.
            let silence = [0u8; FRAME_BYTES];
            for _ in 0..SILENCE_TAIL_FRAMES {
                let _ = submit_frame(handle, &mut buffers, &silence, header_size);
            }
            let drain_deadline = Instant::now() + Duration::from_millis(700);
            while Instant::now() < drain_deadline {
                let playing = buffers
                    .iter()
                    .any(|buffer| (buffer.header.dw_flags & WHDR_INQUEUE) != 0);
                if !playing {
                    break;
                }
                sleep(Duration::from_millis(5));
            }

            waveOutReset(handle);
            for buffer in &mut buffers {
                if buffer.prepared {
                    waveOutUnprepareHeader(handle, &mut buffer.header, header_size);
                }
            }
            waveOutClose(handle);
        }
    }

    fn submit_frame(
        handle: WaveOutHandle,
        buffers: &mut [PlayerBuffer],
        frame: &[u8],
        header_size: u32,
    ) -> bool {
        if frame.len() != FRAME_BYTES {
            return false;
        }
        // Wait briefly for a completed buffer; drop the frame if the output is stalled.
        let mut chosen: Option<usize> = None;
        for _ in 0..40 {
            if let Some(index) = buffers
                .iter()
                .position(|buffer| (buffer.header.dw_flags & WHDR_INQUEUE) == 0)
            {
                chosen = Some(index);
                break;
            }
            sleep(Duration::from_millis(2));
        }
        let Some(index) = chosen else {
            return false;
        };

        let buffer = &mut buffers[index];
        unsafe {
            if buffer.prepared {
                waveOutUnprepareHeader(handle, &mut buffer.header, header_size);
                buffer.prepared = false;
            }
            buffer.data.copy_from_slice(frame);
            buffer.header.lp_data = buffer.data.as_mut_ptr();
            buffer.header.dw_buffer_length = FRAME_BYTES as u32;
            buffer.header.dw_bytes_recorded = 0;
            buffer.header.dw_user = 0;
            buffer.header.dw_flags = 0;
            buffer.header.dw_loops = 0;
            buffer.header.lp_next = null_mut();
            buffer.header.reserved = 0;

            if waveOutPrepareHeader(handle, &mut buffer.header, header_size) != 0 {
                return false;
            }
            buffer.prepared = true;
            if waveOutWrite(handle, &mut buffer.header, header_size) != 0 {
                waveOutUnprepareHeader(handle, &mut buffer.header, header_size);
                buffer.prepared = false;
                return false;
            }
        }
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn winmm_struct_sizes_match_windows_headers() {
            assert_eq!(size_of::<WaveFormatEx>(), 18);
            assert_eq!(size_of::<WaveHdr>(), 48);
        }
    }
}
