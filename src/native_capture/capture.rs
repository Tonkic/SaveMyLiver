use super::{
    Scope, SessionKey, Window, before, child,
    d3d::Device,
    encode,
    identity::{self, Candidate},
    sequence, with_close,
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        SizeInt32,
    },
    Win32::{
        Foundation::HWND,
        System::{
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            WinRT::{
                Graphics::Capture::IGraphicsCaptureItemInterop, RO_INIT_MULTITHREADED,
                RoInitialize, RoUninitialize,
            },
        },
    },
    core::{IInspectable, factory},
};

// Neither move the apartment guard across threads nor uninitialize before
// releasing the bound item, the factory and the device.
struct Apartment(PhantomData<Rc<()>>);
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}

fn qpc() -> Result<u64> {
    let (mut ticks, mut hz) = (0, 0);
    unsafe {
        QueryPerformanceFrequency(&mut hz)?;
        QueryPerformanceCounter(&mut ticks)?;
    }
    ensure!(hz > 0 && ticks > 0, "invalid capture clock");
    Ok(u64::try_from(
        i128::from(ticks) * 10_000_000 / i128::from(hz),
    )?)
}

struct Binding {
    original: Candidate,
    name: String,
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    token: i64,
}

impl Drop for Binding {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.token);
    }
}

impl Binding {
    fn size(&self) -> SizeInt32 {
        let [w, h] = self.original.layout.outer;
        SizeInt32 {
            Width: w as i32,
            Height: h as i32,
        }
    }

    fn live(&self) -> Result<()> {
        self.original.live()?;
        ensure!(
            !self.closed.load(Ordering::Acquire) && self.item.Size()? == self.size(),
            "WGC window lost or resized"
        );
        Ok(())
    }
}

/// This type exists only after successful Unmap, frame/session/pool Close
/// and a fresh identity check. Sequence is NOT a control token.
pub(crate) struct ReleasedFrame {
    pub sequence: u64,
    pub png_base64: String,
}

pub(crate) struct NativeCapture {
    pin: SessionKey,
    id: u32,
    console: u32,
    station: String,
    bound: Option<Binding>,
    retired: bool,
    last: u64,
    factory: IGraphicsCaptureItemInterop,
    device: Device,
    _apartment: Apartment,
}

impl NativeCapture {
    /// Call from the verified agent worker with LOCAL consent only. Probe
    /// hardware, HWND interop and a free-threaded pool without taking a frame.
    pub(crate) fn probe(pin: &SessionKey, console: u32, frames: bool) -> Result<Self> {
        let id = child(pin, console, frames)?;
        let station = identity::active(id, console)?;
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        let apartment = Apartment(PhantomData);
        ensure!(GraphicsCaptureSession::IsSupported()?, "WGC unavailable");
        let factory = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let device = Device::open()?;
        device
            .pool(SizeInt32 {
                Width: 32,
                Height: 32,
            })?
            .Close()
            .context(super::ReleaseUnconfirmed)?;
        let source = Self {
            pin: pin.clone(),
            id,
            console,
            station,
            bound: None,
            retired: false,
            last: 0,
            factory,
            device,
            _apartment: apartment,
        };
        source.available(pin)?;
        Ok(source)
    }

    /// Reuse the probed device on later Handler::probe calls. Failure is not
    /// authority to start a second capture source or select another backend.
    pub(crate) fn available(&self, pin: &SessionKey) -> Result<()> {
        ensure!(!self.retired && pin == &self.pin, "native capture retired");
        self.active()?;
        if let Some(bound) = &self.bound {
            bound.live()?;
        }
        Ok(())
    }

    fn active(&self) -> Result<()> {
        ensure!(
            identity::active(self.id, self.console)? == self.station
                && GraphicsCaptureSession::IsSupported()?,
            "native capture unavailable"
        );
        self.device.check()
    }

    /// Pin once by approved basename. Repeated lookups revalidate that exact
    /// item; never recreate it from a (possibly recycled) numeric HWND.
    pub(crate) fn locate(&mut self, scope: &Scope<'_>, process_exe: &str) -> Result<Window> {
        scope.check(&self.pin)?;
        self.available(scope.session)?;
        if self.bound.is_none() {
            let original = identity::find(self.id, process_exe, scope.deadline)?;
            scope.check(&self.pin)?;
            self.active()?;
            let hwnd = HWND(original.window.hwnd as usize as *mut _);
            let item: GraphicsCaptureItem = unsafe { self.factory.CreateForWindow(hwnd)? };
            let closed = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&closed);
            let token = item.Closed(
                &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                    flag.store(true, Ordering::Release);
                    Ok(())
                }),
            )?;
            self.bound = Some(Binding {
                original,
                name: process_exe.to_owned(),
                item,
                closed,
                token,
            });
        }
        self.retired = true;
        let bound = self.bound.as_ref().context("unbound capture")?;
        ensure!(
            process_exe.eq_ignore_ascii_case(&bound.name),
            "capture process changed"
        );
        self.verify(scope, bound)?;
        self.retired = false;
        Ok(bound.original.window)
    }

    /// A cancellation signal for cleanup. Never rebind a recycled window handle.
    pub(crate) fn closed_flag(&self, window: Window) -> Option<Arc<AtomicBool>> {
        let bound = self.bound.as_ref()?;
        (!self.retired && bound.original.window == window && bound.live().is_ok())
            .then(|| bound.closed.clone())
    }

    fn verify(&self, scope: &Scope<'_>, bound: &Binding) -> Result<()> {
        scope.check(&self.pin)?;
        self.active()?;
        let found = identity::find(self.id, &bound.name, scope.deadline)?;
        ensure!(
            found.window == bound.original.window && found.layout == bound.original.layout,
            "capture binding changed"
        );
        bound.live()?;
        scope.check(&self.pin)
    }

    /// `pid`, `hwnd` and `size` are equality constraints, never selectors.
    /// Fail closed even on unwind. No live session persists between requests.
    pub(crate) fn frame(
        &mut self,
        scope: &Scope<'_>,
        pid: u32,
        hwnd: u64,
        size: [u32; 2],
    ) -> Result<ReleasedFrame> {
        scope.check(&self.pin)?;
        self.available(scope.session)?;
        self.retired = true;
        let bound = self
            .bound
            .as_ref()
            .context("locate window before capture")?;
        bound.original.window.matches(pid, hwnd, size)?;
        self.verify(scope, bound)?;
        let deadline = scope.deadline.min(Instant::now() + Duration::from_secs(2));
        let (sequence, pixels) = with_close(
            self.device.pool(bound.size())?,
            |p| Ok(p.Close()?),
            |pool| {
                with_close(
                    pool.CreateCaptureSession(&bound.item)?,
                    |s| Ok(s.Close()?),
                    |session| {
                        session.SetIsCursorCaptureEnabled(false)?;
                        self.acquire(scope, bound, pool, session, deadline)
                    },
                )
            },
        )?;
        self.verify(scope, bound)?;
        let png_base64 = encode(&pixels, scope.deadline)?;
        self.verify(scope, bound)?;
        self.last = sequence;
        self.retired = false;
        Ok(ReleasedFrame {
            sequence,
            png_base64,
        })
    }

    fn acquire(
        &self,
        scope: &Scope<'_>,
        bound: &Binding,
        pool: &Direct3D11CaptureFramePool,
        session: &GraphicsCaptureSession,
        deadline: Instant,
    ) -> Result<(u64, RgbImage)> {
        // Callback only signals readiness. Acquisition, readback and release
        // remain serialized on the authenticated worker, never on a callback.
        let (tx, rx) = mpsc::sync_channel(1);
        let token = pool.FrameArrived(&TypedEventHandler::<
            Direct3D11CaptureFramePool,
            IInspectable,
        >::new(move |_, _| {
            let _ = tx.try_send(());
            Ok(())
        }))?;
        with_close(
            token,
            |t| Ok(pool.RemoveFrameArrived(*t)?),
            |_| {
                self.verify(scope, bound)?;
                before(deadline)?;
                let begin = qpc()?;
                session.StartCapture()?;
                loop {
                    before(deadline)?;
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
                        Ok(()) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            scope.check(&self.pin)?;
                            self.active()?;
                            bound.live()?;
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                self.verify(scope, bound)?;
                before(deadline)?;
                // Borrow one native frame only now. All texture/surface references
                // die inside Device::read, before the guard returns it to the pool.
                with_close(
                    pool.TryGetNextFrame()?,
                    |f| Ok(f.Close()?),
                    |frame| {
                        ensure!(frame.ContentSize()? == bound.size(), "WGC content resized");
                        let seq = sequence(
                            frame.SystemRelativeTime()?.Duration,
                            begin,
                            self.last,
                            qpc()?,
                        )?;
                        let pixels = self.device.read(
                            frame,
                            bound.original.layout,
                            bound.original.window.size,
                            deadline,
                        )?;
                        before(deadline)?;
                        Ok((seq, pixels))
                    },
                )
            },
        )
    }
}
