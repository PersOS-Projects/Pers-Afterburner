// Capture timestamps use 100 ns units.
const TICKS_PER_SECOND: i64 = 10_000_000;

#[derive(Default)]
struct Cadence {
    start: Option<i64>,
    previous: Option<i64>,
    intervals: u64,
}

impl Cadence {
    fn record(&mut self, timestamp: i64) -> Option<f32> {
        let Some(previous) = self.previous else {
            self.start = Some(timestamp);
            self.previous = Some(timestamp);
            return None;
        };
        if timestamp <= previous {
            return None;
        }
        self.previous = Some(timestamp);
        if timestamp.saturating_sub(previous) >= 2 * TICKS_PER_SECOND {
            self.start = Some(timestamp);
            self.intervals = 0;
            return None;
        }
        let elapsed = timestamp.saturating_sub(self.start.unwrap_or(previous));
        self.intervals += 1;
        if elapsed < TICKS_PER_SECOND / 2 {
            return None;
        }
        let fps = self.intervals as f64 * TICKS_PER_SECOND as f64 / elapsed as f64;
        self.start = Some(timestamp);
        self.intervals = 0;
        Some(fps as f32)
    }
}

#[cfg(windows)]
pub use capture::WindowFps;

#[cfg(windows)]
mod capture {
    use super::Cadence;
    use crate::fps::Reading;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;
    use windows::Foundation::TypedEventHandler;
    use windows::Graphics::Capture::{
        Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
    };
    use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    };
    use windows::Win32::Graphics::Dxgi::IDXGIDevice;
    use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::core::{AgileReference, Interface, Result, factory};

    pub struct WindowFps {
        handle: isize,
        latest: Arc<Mutex<Option<Reading>>>,
        error: Arc<Mutex<Option<String>>>,
        _stop: mpsc::Sender<()>,
    }

    impl WindowFps {
        pub fn start(handle: isize) -> Self {
            let latest = Arc::new(Mutex::new(None));
            let samples = Arc::clone(&latest);
            let error = Arc::new(Mutex::new(None));
            let report = Arc::clone(&error);
            let (stop, shutdown) = mpsc::channel();
            std::thread::spawn(move || {
                if let Err(error) = measure(handle, samples, shutdown)
                    && let Ok(mut message) = report.lock()
                {
                    *message = Some(error.to_string());
                }
            });
            Self {
                handle,
                latest,
                error,
                _stop: stop,
            }
        }

        pub fn handle(&self) -> isize {
            self.handle
        }

        pub fn error(&self) -> Option<String> {
            self.error.lock().ok()?.clone()
        }

        pub fn latest(&self) -> Option<f32> {
            self.latest
                .lock()
                .ok()?
                .as_ref()?
                .fresh(Duration::from_secs(2))
        }
    }

    fn measure(
        handle: isize,
        samples: Arc<Mutex<Option<Reading>>>,
        shutdown: mpsc::Receiver<()>,
    ) -> Result<()> {
        // This dedicated thread owns the apartment and keeps it alive through session cleanup.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { RoUninitialize() };
            }
        }
        let _apartment = Apartment;
        if !GraphicsCaptureSession::IsSupported()? {
            return Ok(());
        }
        let capture_factory = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // The handle came from the game's foreground window. Windows validates it here.
        let item: GraphicsCaptureItem =
            unsafe { capture_factory.CreateForWindow(HWND(handle as *mut _))? };
        let size = item.Size()?;
        if size.Width < 1 || size.Height < 1 {
            return Ok(());
        }
        let device = capture_device()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan { Duration: 0 });
        let resize_device = AgileReference::new(&device).ok();
        let mut cadence = Cadence::default();
        let mut last_size = size;
        let handler = TypedEventHandler::new(
            move |sender: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
                let Some(pool) = sender.as_ref() else {
                    return Ok(());
                };
                let Ok(frame) = pool.TryGetNextFrame() else {
                    return Ok(());
                };
                if let Ok(time) = frame.SystemRelativeTime()
                    && let Some(fps) = cadence.record(time.Duration)
                    && let Ok(mut value) = samples.lock()
                {
                    *value = Some(Reading::new(fps));
                }
                let new_size = frame.ContentSize().ok();
                // Release the surface immediately. Pixel data is never read or retained.
                let _ = frame.Close();
                if let Some(size) = new_size
                    && (size.Width != last_size.Width || size.Height != last_size.Height)
                    && size.Width > 0
                    && size.Height > 0
                    && let Some(device) = resize_device
                        .as_ref()
                        .and_then(|device| device.resolve().ok())
                    && pool.Recreate(&device, format, 2, size).is_ok()
                {
                    last_size = size;
                }
                Ok(())
            },
        );
        let token = pool.FrameArrived(&handler)?;
        let started = session.StartCapture();
        if started.is_ok() {
            let _ = shutdown.recv();
        }
        let _ = pool.RemoveFrameArrived(token);
        let _ = session.Close();
        let _ = pool.Close();
        started
    }

    fn capture_device() -> Result<IDirect3DDevice> {
        let mut device = None::<ID3D11Device>;
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        // The API initializes the device output. WARP also works on software-only desktops.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .or_else(|_| {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                )
            })?;
        }
        let dxgi: IDXGIDevice = device.ok_or_else(windows::core::Error::empty)?.cast()?;
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast() }
    }

    #[cfg(test)]
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn captures_frames_from_a_windows_test_window() {
        use std::ptr::null_mut;
        use std::time::Instant;
        use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
            SetWindowTextW, TranslateMessage, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                windows_sys::w!("Pers Window FPS test"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                480,
                320,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        assert!(!hwnd.is_null(), "{}", std::io::Error::last_os_error());
        let capture = WindowFps::start(hwnd as isize);
        let start = Instant::now();
        let mut frame = 0;
        let mut sample = None;
        while start.elapsed() < Duration::from_secs(7) {
            let title: Vec<u16> = format!("Test frame {frame}")
                .encode_utf16()
                .chain([0])
                .collect();
            unsafe {
                SetWindowTextW(hwnd, title.as_ptr());
                UpdateWindow(hwnd);
                let mut message = MSG::default();
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            sample = capture.latest();
            if sample.is_some() || capture.error().is_some() {
                break;
            }
            frame += 1;
            std::thread::sleep(Duration::from_millis(16));
        }
        unsafe { DestroyWindow(hwnd) };
        assert!(
            sample.is_some_and(|fps| fps > 1.0 && fps < 150.0),
            "Window capture returned {sample:?}, error: {:?}",
            capture.error()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_unique_frames_over_elapsed_time_and_resets_after_a_pause() {
        let mut cadence = Cadence::default();
        assert_eq!(cadence.record(0), None);
        for i in 1..30 {
            assert_eq!(cadence.record(i * 166_667), None);
        }
        assert_eq!(cadence.record(29 * 166_667), None);
        assert!((cadence.record(30 * 166_667).unwrap() - 60.0).abs() < 0.01);
        assert_eq!(cadence.record(10 * TICKS_PER_SECOND), None);
        assert_eq!(cadence.record(10 * TICKS_PER_SECOND + 166_667), None);
    }
}
