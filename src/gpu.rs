//! Windows-only, read-only import of a Yomori keyed BGRA texture.
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use windows::{
    Win32::{
        Foundation::{HMODULE, S_OK},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, *},
        },
    },
    core::{Interface, PCWSTR},
};

pub struct Reader {
    device: ID3D11Device1,
    ctx: ID3D11DeviceContext,
    source: Option<(ID3D11Texture2D, IDXGIKeyedMutex)>,
    stage: ID3D11Texture2D,
    stage_size: [u32; 2],
    size: [u32; 2],
    area: [u32; 4],
}
impl Reader {
    pub fn new(luid: i64, size: [u32; 2], area: [u32; 4]) -> Result<Self> {
        let [x, y, w, h] = area;
        ensure!(
            w > 0
                && h > 0
                && size.iter().all(|v| *v <= 8192)
                && x.saturating_add(w) <= size[0]
                && y.saturating_add(h) <= size[1],
            "invalid readback rectangle"
        );
        // SAFETY: DXGI supplies owned COM interfaces. No raw device pointer escapes this thread.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut index = 0;
            let adapter = loop {
                let a = factory
                    .EnumAdapters1(index)
                    .context("configured GPU not found")?;
                let d = a.GetDesc1()?;
                let id = ((d.AdapterLuid.HighPart as i64) << 32) | i64::from(d.AdapterLuid.LowPart);
                if id == luid {
                    ensure!(
                        d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0,
                        "software adapter refused"
                    );
                    break a.cast::<IDXGIAdapter>()?;
                }
                index += 1;
            };
            let (mut device, mut ctx) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )?;
            let device: ID3D11Device1 = device.context("no device")?.cast()?;
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Usage: D3D11_USAGE_STAGING,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..Default::default()
            };
            desc.SampleDesc.Count = 1;
            let mut stage = None;
            device.CreateTexture2D(&desc, None, Some(&mut stage))?;
            Ok(Self {
                device,
                ctx: ctx.context("no context")?,
                source: None,
                stage: stage.context("no stage")?,
                stage_size: [w, h],
                size,
                area,
            })
        }
    }
    pub fn reset_source(&mut self) {
        self.source = None;
    }
    pub fn set_area(&mut self, area: [u32; 4]) -> Result<()> {
        let [x, y, w, h] = area;
        ensure!(
            w > 0
                && h > 0
                && x.saturating_add(w) <= self.size[0]
                && y.saturating_add(h) <= self.size[1],
            "invalid readback rectangle"
        );
        if w > self.stage_size[0] || h > self.stage_size[1] {
            let nw = w.max(self.stage_size[0]);
            let nh = h.max(self.stage_size[1]);
            // SAFETY: validated dimensions within self.size (<= 8192) on owned COM device.
            unsafe {
                let mut desc = D3D11_TEXTURE2D_DESC {
                    Width: nw,
                    Height: nh,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                desc.SampleDesc.Count = 1;
                let mut stage = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut stage))?;
                self.stage = stage.context("no stage")?;
            }
            self.stage_size = [nw, nh];
        }
        self.area = area;
        Ok(())
    }
    pub fn read(&mut self, name: &str) -> Result<RgbImage> {
        let [x, y, w, h] = self.area;
        let mut rgb = RgbImage::new(w, h);
        // SAFETY: validated dimensions bound both the copy box and each mapped row.
        // Map blocks until the copy completes. Never retain a borrowed texture pointer.
        unsafe {
            if self.source.is_none() {
                let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
                let texture: ID3D11Texture2D = self
                    .device
                    .OpenSharedResourceByName(PCWSTR(wide.as_ptr()), DXGI_SHARED_RESOURCE_READ.0)?;
                let mut d = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut d);
                ensure!(
                    [d.Width, d.Height] == self.size
                        && d.Format == DXGI_FORMAT_B8G8R8A8_UNORM
                        && d.ArraySize == 1
                        && d.MipLevels == 1
                        && d.SampleDesc.Count == 1
                        && d.SampleDesc.Quality == 0,
                    "unexpected shared texture"
                );
                let mutex = texture.cast()?;
                self.source = Some((texture, mutex));
            }
            let (src, key) = self.source.as_ref().context("no shared texture")?;
            // WAIT_TIMEOUT and WAIT_ABANDONED are nonnegative, but not S_OK.
            ensure!(
                (key.vtable().AcquireSync)(key.as_raw(), 1, 500) == S_OK,
                "GPU ownership unconfirmed"
            );
            let rect = D3D11_BOX {
                left: x,
                top: y,
                front: 0,
                right: x + w,
                bottom: y + h,
                back: 1,
            };
            self.ctx
                .CopySubresourceRegion(&self.stage, 0, 0, 0, 0, src, 0, Some(&rect));
            self.ctx.Flush();
            ensure!(
                (key.vtable().ReleaseSync)(key.as_raw(), 0) == S_OK,
                "GPU release unconfirmed"
            );
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&self.stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let valid = !map.pData.is_null()
                && map.RowPitch >= w * 4
                && (map.RowPitch as usize)
                    .checked_mul(h as usize)
                    .is_some_and(|n| n <= isize::MAX as usize);
            if valid {
                for (i, row) in rgb.as_mut().chunks_exact_mut(w as usize * 3).enumerate() {
                    let ptr = map.pData.cast::<u8>().add(i * map.RowPitch as usize);
                    let bgra = std::slice::from_raw_parts(ptr, w as usize * 4);
                    for (out, p) in row
                        .as_chunks_mut::<3>()
                        .0
                        .iter_mut()
                        .zip(bgra.as_chunks::<4>().0)
                    {
                        *out = [p[2], p[1], p[0]];
                    }
                }
            }
            self.ctx.Unmap(&self.stage, 0);
            ensure!(valid, "invalid GPU row pitch");
        }
        Ok(rgb)
    }
}
