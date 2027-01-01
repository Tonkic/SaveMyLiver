//! Hardware only. No shared handles, software fallback or desktop duplication.
use super::{Layout, before, convert_row, with_close};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    thread,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{
        Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, *},
        },
        System::WinRT::Direct3D11::{
            CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
        },
    },
    core::Interface,
};

pub(super) struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    runtime: IDirect3DDevice,
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.runtime.Close();
    }
}

impl Device {
    pub(super) fn open() -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // COM owns all interfaces; the agent worker retains the immediate
        // context. Protect it against concurrent use by the free-threaded pool.
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.context("missing D3D11 device")?;
            let context = context.context("missing D3D11 context")?;
            let guard: ID3D11Multithread = context.cast()?;
            let _ = guard.SetMultithreadProtected(true);
            ensure!(
                guard.GetMultithreadProtected().as_bool(),
                "unprotected D3D11 context"
            );
            let dxgi: IDXGIDevice = device.cast()?;
            let adapter: IDXGIAdapter1 = dxgi.GetAdapter()?.cast()?;
            ensure!(
                adapter.GetDesc1()?.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0,
                "software adapter refused"
            );
            let runtime = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            Ok(Self {
                device,
                context,
                runtime,
            })
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        unsafe {
            self.device.GetDeviceRemovedReason()?;
        }
        Ok(())
    }

    pub(super) fn pool(&self, size: SizeInt32) -> Result<Direct3D11CaptureFramePool> {
        Ok(Direct3D11CaptureFramePool::CreateFreeThreaded(
            &self.runtime,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?)
    }

    pub(super) fn read(
        &self,
        frame: &Direct3D11CaptureFrame,
        layout: Layout,
        size: [u32; 2],
        deadline: Instant,
    ) -> Result<RgbImage> {
        before(deadline)?;
        let [width, height] = size;
        let [x, y] = layout.origin;
        let surface = frame.Surface()?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
        // WGC retains the surface until the caller closes this frame. Never
        // export the texture or read outside the verified client rectangle.
        let stage = unsafe {
            let source: ID3D11Texture2D = access.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            ensure!(
                source.GetDevice()? == self.device
                    && [desc.Width, desc.Height] == layout.outer
                    && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
                    && desc.ArraySize == 1
                    && desc.MipLevels == 1
                    && desc.SampleDesc.Count == 1
                    && desc.SampleDesc.Quality == 0,
                "unexpected WGC texture"
            );
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: desc.SampleDesc,
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            let mut stage = None;
            self.device.CreateTexture2D(&desc, None, Some(&mut stage))?;
            let stage = stage.context("missing staging texture")?;
            let region = D3D11_BOX {
                left: x,
                top: y,
                front: 0,
                right: x + width,
                bottom: y + height,
                back: 1,
            };
            self.context
                .CopySubresourceRegion(&stage, 0, 0, 0, 0, &source, 0, Some(&region));
            self.context.Flush();
            stage
        };
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        loop {
            before(deadline)?;
            match unsafe {
                self.context.Map(
                    &stage,
                    0,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut map),
                )
            } {
                Ok(()) => break,
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    thread::sleep(Duration::from_millis(1))
                }
                Err(e) => return Err(e.into()),
            }
        }
        with_close(
            map,
            |_| {
                unsafe {
                    self.context.Unmap(&stage, 0);
                }
                self.check()
            },
            |mapped| {
                let pitch = mapped.RowPitch as usize;
                ensure!(
                    !mapped.pData.is_null()
                        && pitch >= width as usize * 4
                        && pitch
                            .checked_mul(height as usize)
                            .is_some_and(|n| n <= isize::MAX as usize),
                    "invalid staging pitch"
                );
                let mut image = RgbImage::new(width, height);
                for (i, row) in image
                    .as_mut()
                    .chunks_exact_mut(width as usize * 3)
                    .enumerate()
                {
                    before(deadline)?;
                    // Map succeeded, pitch/extent are bounded, and only initialized
                    // bytes from each row are borrowed before Unmap.
                    let bgra = unsafe {
                        std::slice::from_raw_parts(
                            mapped.pData.cast::<u8>().add(i * pitch),
                            width as usize * 4,
                        )
                    };
                    convert_row(bgra, row);
                }
                Ok(image)
            },
        )
    }
}
