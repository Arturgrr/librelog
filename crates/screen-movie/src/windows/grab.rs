use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{IInspectable, Interface, factory};

use super::Monitor;
use crate::Error;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

/// Whether this Windows can capture the screen (10, version 1903, and later).
pub fn supported() -> bool {
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

/// A monitor's pictures as they change, with the pointer in them. Lives on one thread, inside a
/// [`super::Media`].
pub struct Grabber {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    surface: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    // Keeps `Closed` coming.
    _item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    pool_size: SizeInt32,
    staging: Option<(ID3D11Texture2D, (u32, u32))>,
    picture: Vec<u8>,
    size: (u32, u32),
}

fn device(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext), Error> {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    device
        .zip(context)
        .ok_or_else(|| Error("Windows gave no graphics device".into()))
}

impl Grabber {
    pub fn monitor(monitor: &Monitor) -> Result<Self, Error> {
        let (device, context) =
            device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))?;
        let surface: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }
                .cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let handle = HMONITOR(monitor.handle as *mut core::ffi::c_void);
        let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(handle)? };
        let closed = Arc::new(AtomicBool::new(false));
        let ended = closed.clone();
        item.Closed(
            &TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                ended.store(true, Ordering::SeqCst);
                Ok(())
            }),
        )?;
        let pool_size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&surface, FORMAT, 2, pool_size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Older versions of Windows 10 always draw the pointer, and always the yellow border.
        let _ = session.SetIsCursorCaptureEnabled(true);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;
        Ok(Self {
            device,
            context,
            surface,
            pool,
            session,
            _item: item,
            closed,
            pool_size,
            staging: None,
            picture: Vec::new(),
            size: (0, 0),
        })
    }

    /// Takes the newest picture; false when the screen didn't change since the last one. An
    /// error ends the capture, as when the monitor is unplugged.
    pub fn refresh(&mut self) -> Result<bool, Error> {
        let mut changed = false;
        // No frame waiting is an error here too, which a lost device or monitor tells apart.
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            let content = frame.ContentSize()?;
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            self.read(&texture)?;
            changed = true;
            let _ = frame.Close();
            if content != self.pool_size && content.Width > 0 && content.Height > 0 {
                self.pool_size = content;
                self.pool.Recreate(&self.surface, FORMAT, 2, content)?;
            }
        }
        unsafe { self.device.GetDeviceRemovedReason()? };
        if self.closed.load(Ordering::SeqCst) {
            return Err(Error("the screen being recorded went away".into()));
        }
        Ok(changed)
    }

    fn read(&mut self, texture: &ID3D11Texture2D) -> Result<(), Error> {
        let mut description = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut description) };
        let size = (description.Width, description.Height);
        if self.staging.as_ref().is_none_or(|(_, held)| *held != size) {
            description.Usage = D3D11_USAGE_STAGING;
            description.BindFlags = 0;
            description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            description.MiscFlags = 0;
            let mut staging = None;
            unsafe {
                self.device
                    .CreateTexture2D(&description, None, Some(&mut staging))?;
            }
            self.staging = staging.map(|staging| (staging, size));
        }
        let Some((staging, _)) = &self.staging else {
            return Err(Error("Windows gave no memory for the picture".into()));
        };
        let row = size.0 as usize * 4;
        self.picture.resize(row * size.1 as usize, 0);
        self.size = size;
        unsafe {
            self.context.CopyResource(staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for (y, line) in self.picture.chunks_exact_mut(row).enumerate() {
                let from = (mapped.pData as *const u8).add(y * mapped.RowPitch as usize);
                line.copy_from_slice(std::slice::from_raw_parts(from, row));
            }
            self.context.Unmap(staging, 0);
        }
        Ok(())
    }

    /// The last picture, as BGRA rows from the top, with its size; empty before the first.
    pub fn picture(&self) -> (&[u8], (u32, u32)) {
        (&self.picture, self.size)
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
