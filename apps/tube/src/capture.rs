//! The window's picture, taken with Windows' graphics capture and written
//! into the shared mapping (`larp_tube::proto`) frame by frame.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use larp_tube::proto;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, INVALID_HANDLE_VALUE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Memory::{CreateFileMappingW, FILE_MAP_ALL_ACCESS, MapViewOfFile, PAGE_READWRITE};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{HSTRING, Interface, Result};

/// The shared mapping, written by the capture's thread only.
pub struct Shared {
    view: *mut u8,
    event: HANDLE,
    _mapping: HANDLE,
}

// SAFETY: the view is plain shared memory this process made, the handles
// kernel objects; the one writer is behind `Target`'s mutex.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    pub fn create(name: &str) -> Result<Shared> {
        // SAFETY: plain calls; results checked.
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                (proto::MAP_BYTES as u64 >> 32) as u32,
                proto::MAP_BYTES as u32,
                &HSTRING::from(proto::map_name(name)),
            )?;
            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, proto::MAP_BYTES).Value as *mut u8;
            if view.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let event = CreateEventW(None, false, false, &HSTRING::from(proto::event_name(name)))?;
            view.add(proto::AT_MAGIC).cast::<u32>().write(proto::MAGIC);
            view.add(proto::AT_VERSION).cast::<u32>().write(proto::VERSION);
            Ok(Shared { view, event, _mapping: mapping })
        }
    }

    fn seq(&self) -> &AtomicU64 {
        // SAFETY: inside the header, aligned to 8.
        unsafe { &*self.view.add(proto::AT_SEQ).cast::<AtomicU64>() }
    }

    /// Writes a picture: `rows` of `pitch` bytes each holding `width` BGRA
    /// texels.
    ///
    /// # Safety
    /// `from` is readable for `pitch * height` bytes, `pitch >= width * 4`.
    unsafe fn write(&self, from: *const u8, pitch: usize, width: u32, height: u32) {
        let (width, height) = (width.min(proto::MAX_SIDE), height.min(proto::MAX_SIDE));
        self.seq().fetch_add(1, Ordering::AcqRel);
        // SAFETY: the header and `width * height * 4` bytes lie in the view.
        unsafe {
            self.view.add(proto::AT_WIDTH).cast::<u32>().write(width);
            self.view.add(proto::AT_HEIGHT).cast::<u32>().write(height);
            let row = width as usize * 4;
            let to = self.view.add(proto::HEADER);
            for y in 0..height as usize {
                std::ptr::copy_nonoverlapping(from.add(y * pitch), to.add(y * row), row);
            }
        }
        self.seq().fetch_add(1, Ordering::AcqRel);
        // SAFETY: this process's event.
        unsafe {
            let _ = SetEvent(self.event);
        }
    }

    /// The picture as it stands: width, height and its BGRA rows.
    pub fn snapshot(&self) -> Option<(u32, u32, Vec<u8>)> {
        // SAFETY: reads inside the view; this process is the only writer,
        // and a picture torn by its capture thread only spoils a test shot.
        unsafe {
            let width = self.view.add(proto::AT_WIDTH).cast::<u32>().read();
            let height = self.view.add(proto::AT_HEIGHT).cast::<u32>().read();
            if width == 0 || height == 0 {
                return None;
            }
            let bytes = width as usize * height as usize * 4;
            Some((width, height, std::slice::from_raw_parts(self.view.add(proto::HEADER), bytes).to_vec()))
        }
    }

    pub fn pictures(&self) -> u64 {
        self.seq().load(Ordering::Acquire) / 2
    }
}

/// What the frame handler works with.
struct Target {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    /// A staging texture and its size.
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// The size the frame pool makes its frames at.
    pool_size: SizeInt32,
}

// SAFETY: used only under the mutex, by one frame-pool thread at a time.
unsafe impl Send for Target {}

/// A running capture of a window.
pub struct Capture {
    _session: GraphicsCaptureSession,
    _pool: Direct3D11CaptureFramePool,
}

impl Capture {
    pub fn start(hwnd: HWND, shared: &'static Shared) -> Result<Capture> {
        let (mut device, mut context) = (None, None);
        // SAFETY: plain calls with out parameters of the right kinds.
        let (item, winrt, device, context) = unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device = device.expect("device");
            let context: ID3D11DeviceContext = context.expect("context");
            let dxgi: IDXGIDevice = device.cast()?;
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd)?;
            (item, winrt, device, context)
        };
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        // Neither exists on older Windows; the capture works without.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        let target = Mutex::new(Target { device, context, winrt, staging: None, pool_size: size });
        pool.FrameArrived(&TypedEventHandler::new(move |pool: windows::core::Ref<Direct3D11CaptureFramePool>, _| {
            let Some(pool) = pool.as_ref() else { return Ok(()) };
            let mut target = target.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(e) = frame(pool, &mut target, shared) {
                eprintln!("error capture: {e}");
            }
            Ok(())
        }))?;
        session.StartCapture()?;
        Ok(Capture { _session: session, _pool: pool })
    }
}

fn frame(pool: &Direct3D11CaptureFramePool, target: &mut Target, shared: &Shared) -> Result<()> {
    let frame = pool.TryGetNextFrame()?;
    let content = frame.ContentSize()?;
    let (width, height) = (content.Width.max(1) as u32, content.Height.max(1) as u32);
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY: the frame's surface is a D3D11 texture of this device; the
    // staging texture is of the same format and at least the copied size.
    unsafe {
        let texture: ID3D11Texture2D = access.GetInterface()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        // The window changed size: frames from now on at its new size. This
        // frame is still of the old size, and only what both hold is copied.
        if content.Width != target.pool_size.Width || content.Height != target.pool_size.Height {
            target.pool_size = content;
            pool.Recreate(&target.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content)?;
        }
        let (width, height) = (width.min(desc.Width), height.min(desc.Height));
        if target.staging.as_ref().is_none_or(|s| (s.1, s.2) != (desc.Width, desc.Height)) {
            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            target.device.CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
            target.staging = Some((staging.expect("texture"), desc.Width, desc.Height));
        }
        let staging = &target.staging.as_ref().expect("made above").0;
        target.context.CopyResource(staging, &texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        target.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        shared.write(mapped.pData.cast(), mapped.RowPitch as usize, width, height);
        target.context.Unmap(staging, 0);
    }
    Ok(())
}
