//! Windows: process loopback. It records without a program and its children, beside the outputs: none is
//! added, none changes. Documented from build 20348 on, and there since Windows 10 2004; on an older one the
//! recording does not open.

use std::{
    io::Write,
    mem::{ManuallyDrop, size_of},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr, slice,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Media::Audio::{
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
            IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
            IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVE_FORMAT_PCM, WAVEFORMATEX,
        },
        System::{
            Com::{
                BLOB,
                StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0},
            },
            Threading::{
                AvSetMmThreadCharacteristicsW, CreateEventW, OpenProcess, PROCESS_SYNCHRONIZE,
                WaitForMultipleObjects,
            },
            Variant::VT_BLOB,
        },
    },
    core::{HRESULT, IUnknown, Interface, PCWSTR, Ref, w},
};
use windows_core::implement;

use super::com;
use crate::{Error, Result, SoundCapture};

const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const SAMPLE_BYTES: u16 = 2;
const FRAME_BYTES: u16 = CHANNELS * SAMPLE_BYTES;
/// 20 ms, in units of 100 ns. Asking for more gives no more.
const BUFFER: i64 = 200_000;
/// The shell gives up at the same moment.
const ANSWER: Duration = Duration::from_secs(5);
/// Between two looks at whether there is something to read, when Windows does not say so. It is expected to
/// send silence too while nothing plays (not verified).
const WAIT_MS: u32 = 1000;

#[derive(Default)]
pub struct WindowsSoundCapture;

impl SoundCapture for WindowsSoundCapture {
    fn record(&self, own: u32, out: &mut dyn Write) -> Result<()> {
        com::ensure();
        // SAFETY: no pointer is given.
        let program = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, own) }.map_err(refused)?;
        // SAFETY: just made, and closed by nobody else.
        let program = unsafe { OwnedHandle::from_raw_handle(program.0) };
        let client = open(own)?;
        let wave = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * u32::from(FRAME_BYTES),
            nBlockAlign: FRAME_BYTES,
            wBitsPerSample: SAMPLE_BYTES * 8,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        // SAFETY: `client` is a live interface, and `wave` outlives the call.
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &wave, None) }
            .map_err(refused)?;
        // SAFETY: no pointer is given.
        let event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.map_err(refused)?;
        // SAFETY: just made, and closed by nobody else. It outlives the recording.
        let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
        let ready = HANDLE(event.as_raw_handle());
        // SAFETY: both are live.
        unsafe { client.SetEventHandle(ready) }.map_err(refused)?;
        // SAFETY: `client` is a live interface that was initialised.
        let capture: IAudioCaptureClient = unsafe { client.GetService() }.map_err(refused)?;
        // SAFETY: as above.
        unsafe { client.Start() }.map_err(refused)?;
        hurry();

        let copied = copy(&capture, [HANDLE(program.as_raw_handle()), ready], out);
        // SAFETY: as above. Stopped before `event` is closed.
        let _ = unsafe { client.Stop() };
        copied
    }
}

/// Ends with the first of `signals`, the program that shares: a recording left behind in silence would keep
/// GameCore from seeing that Discord has crashed.
fn copy(capture: &IAudioCaptureClient, signals: [HANDLE; 2], out: &mut dyn Write) -> Result<()> {
    let mut packet = Vec::new();
    loop {
        // SAFETY: both are live handles.
        if unsafe { WaitForMultipleObjects(&signals, false, WAIT_MS) } == WAIT_OBJECT_0 {
            return Ok(());
        }
        while take(capture, &mut packet)? {
            out.write_all(&packet)?;
            out.flush()?;
        }
    }
}

/// Copies the next packet. `false`: there is none.
fn take(capture: &IAudioCaptureClient, packet: &mut Vec<u8>) -> Result<bool> {
    // SAFETY: `capture` is a live interface.
    if unsafe { capture.GetNextPacketSize() }.map_err(refused)? == 0 {
        return Ok(false);
    }
    let (mut data, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
    // SAFETY: the three are ours and outlive the call.
    unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None) }.map_err(refused)?;
    let size = frames as usize * usize::from(FRAME_BYTES);
    packet.clear();
    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
        packet.resize(size, 0);
    } else {
        // SAFETY: Windows gave `frames` whole frames at `data`, ours until `ReleaseBuffer`.
        packet.extend_from_slice(unsafe { slice::from_raw_parts(data, size) });
    }
    // SAFETY: the buffer taken above, and `data` is not used after this.
    unsafe { capture.ReleaseBuffer(frames) }.map_err(refused)?;
    Ok(true)
}

/// Windows keeps 30 ms for whoever comes late (measured), and a game takes the processor for longer: without
/// this, a third of the sound was lost. Refused, the sound is only worse.
fn hurry() {
    let mut task = 0;
    // SAFETY: the name is a constant and `task` outlives the call. It lasts as long as this thread, which
    // records until the end of the process.
    if let Err(error) = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task) } {
        log::warn!("the recording has no priority: {}", error.message());
    }
}

/// Says that Windows has answered, from a thread of Windows. The macro makes it agile, which is required.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Answered(SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Answered_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        // Nobody may wait any more.
        let _ = self.0.try_send(());
        Ok(())
    }
}

/// Everything that plays, without `own` and its children.
fn open(own: u32) -> Result<IAudioClient> {
    // Never freed: after the time is up Windows may still read it, and this process ends then.
    let params = Box::leak(Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: own,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }));
    let blob = BLOB {
        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        pBlobData: ptr::from_mut(params).cast(),
    };
    // Not dropped: that would free the blob, which COM did not allocate.
    let variant = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 { blob },
                ..Default::default()
            }),
        },
    });
    let (answered, answer): (_, Receiver<()>) = sync_channel(1);
    let handler: IActivateAudioInterfaceCompletionHandler = Answered(answered).into();
    // SAFETY: the name, the id and `variant` outlive the call, and what `variant` points to is never freed.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*variant),
            &handler,
        )
    }
    .map_err(refused)?;
    answer.recv_timeout(ANSWER).map_err(|_| Error::TimedOut)?;

    let (mut result, mut client): (HRESULT, Option<IUnknown>) = (HRESULT(0), None);
    // SAFETY: Windows has said that the operation is over, and both places are ours.
    unsafe { operation.GetActivateResult(&mut result, &mut client) }.map_err(refused)?;
    result.ok().map_err(refused)?;
    client.ok_or(Error::Unavailable)?.cast().map_err(refused)
}

fn refused(error: windows::core::Error) -> Error {
    Error::other(error.message())
}
