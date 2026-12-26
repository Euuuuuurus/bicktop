use std::ptr;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1CreateFactory,
    ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

pub const BGRA_BYTES_PER_PIXEL: usize = 4;

/// A WIC bitmap wrapped by a Direct2D render target.
pub struct RenderSurface {
    _factory: ID2D1Factory,
    bitmap: IWICBitmap,
    target: ID2D1RenderTarget,
    width: u32,
    height: u32,
}

impl RenderSurface {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);

        // SAFETY: COM is initialized by the caller before constructing a
        // surface; both class and interface identifiers are static GUIDs.
        let imaging: IWICImagingFactory = unsafe {
            CoCreateInstance(
                &CLSID_WICImagingFactory,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .map_err(|error| format!("创建 WIC 工厂失败：{error}"))?;

        // SAFETY: The WIC factory is live and the format GUID is static.
        let bitmap = unsafe {
            imaging.CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )
        }
        .map_err(|error| format!("创建 WIC 位图失败：{error}"))?;

        // SAFETY: No factory options are required for a single-threaded factory.
        let factory: ID2D1Factory = unsafe {
            D2D1CreateFactory(
                D2D1_FACTORY_TYPE_SINGLE_THREADED,
                None::<*const windows::Win32::Graphics::Direct2D::D2D1_FACTORY_OPTIONS>,
            )
        }
        .map_err(|error| format!("创建 Direct2D 工厂失败：{error}"))?;

        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };

        // SAFETY: `bitmap` is a live IWICBitmap and `properties` is valid.
        let target = unsafe { factory.CreateWicBitmapRenderTarget(&bitmap, &properties) }
            .map_err(|error| format!("创建 Direct2D 离屏目标失败：{error}"))?;

        Ok(Self {
            _factory: factory,
            bitmap,
            target,
            width,
            height,
        })
    }

    #[must_use]
    pub const fn target(&self) -> &ID2D1RenderTarget {
        &self.target
    }

    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn begin_draw(&self) {
        // SAFETY: Direct2D requires BeginDraw before drawing and one matching
        // EndDraw on the same UI/main thread.
        unsafe {
            self.target.BeginDraw();
            // The WIC bitmap is retained between frames. A partial-alpha
            // scene (acrylic, fade, or a transformed surface) would otherwise
            // blend over the previous frame and leave motion trails.
            self.target.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
    }

    /// Ends the Direct2D batch and copies the premultiplied BGRA pixels out.
    /// The target remains reusable for a later `begin_draw` at the same size.
    pub fn finish(&self) -> Result<Vec<u8>, String> {
        let mut pixels = Vec::new();
        self.finish_into(&mut pixels)?;
        Ok(pixels)
    }

    /// Ends the Direct2D batch and copies premultiplied BGRA pixels into `pixels`,
    /// reusing its heap allocation when the capacity already fits.
    pub fn finish_into(&self, pixels: &mut Vec<u8>) -> Result<(), String> {
        // SAFETY: The caller pairs every `begin_draw` with one `finish` on the
        // same single-threaded target before starting another batch.
        unsafe { self.target.EndDraw(None, None) }
            .map_err(|error| format!("Direct2D EndDraw 失败：{error}"))?;

        let row_bytes = self.width as usize * BGRA_BYTES_PER_PIXEL;
        let byte_len = row_bytes
            .checked_mul(self.height as usize)
            .ok_or_else(|| format!("渲染帧尺寸溢出：{}x{}", self.width, self.height))?;
        pixels.resize(byte_len, 0);
        let stride = u32::try_from(row_bytes)
            .map_err(|_| format!("渲染帧行跨度超出 WIC 限制：{row_bytes}"))?;

        // SAFETY: `pixels` has exactly stride * height bytes and `bitmap`
        // remains live until after CopyPixels returns.
        unsafe { self.bitmap.CopyPixels(ptr::null(), stride, pixels) }
            .map_err(|error| format!("读取 WIC 位图像素失败：{error}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_frame_starts_from_transparent_instead_of_the_retained_bitmap() {
        let _com = crate::gfx::ComGuard::new();
        let surface = RenderSurface::new(4, 4).expect("surface");
        surface.begin_draw();
        let opaque = D2D1_COLOR_F {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        // SAFETY: The target is between BeginDraw and EndDraw.
        unsafe { surface.target.Clear(Some(&opaque)) };
        let first = surface.finish().expect("first frame");
        assert_eq!(first[2], 255);
        assert_eq!(first[3], 255);

        surface.begin_draw();
        let second = surface.finish().expect("second frame");
        assert!(second.iter().all(|byte| *byte == 0));
    }
}
