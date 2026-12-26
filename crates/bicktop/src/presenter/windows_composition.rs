use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::PropertyValue;
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectSourceParameter, Compositor,
    ContainerVisual, Desktop::DesktopWindowTarget, SpriteVisual,
};
use windows::Win32::Foundation::{E_INVALIDARG, HWND};
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1DisplacementMap, CLSID_D2D1GaussianBlur, D2D1_CHANNEL_SELECTOR_G,
    D2D1_CHANNEL_SELECTOR_R, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT, IGraphicsEffectD2D1Interop,
    IGraphicsEffectD2D1Interop_Impl,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, Result, implement, s, w};

struct EffectSourcePointer(*mut std::ffi::c_void);

// The COM object owns a counted IGraphicsEffectSource reference. Composition
// calls the effect's methods under its own synchronization and the source is
// agile, so moving the pointer between apartment-safe interface calls is
// valid. Rust's generated Windows interface types do not implement Send/Sync
// in this crate version.
unsafe impl Send for EffectSourcePointer {}
unsafe impl Sync for EffectSourcePointer {}

impl EffectSourcePointer {
    fn new(source: IGraphicsEffectSource) -> Self {
        Self(source.into_raw())
    }

    fn clone_interface(&self) -> Result<IGraphicsEffectSource> {
        // SAFETY: The stored pointer is a live counted reference for the
        // lifetime of this object. ManuallyDrop keeps this borrowing view from
        // releasing that reference; Clone performs the required AddRef.
        let borrowed = std::mem::ManuallyDrop::new(unsafe { IUnknown::from_raw(self.0) });
        borrowed.clone().cast()
    }
}

impl Drop for EffectSourcePointer {
    fn drop(&mut self) {
        // SAFETY: The pointer was produced by IGraphicsEffectSource::into_raw
        // and is released exactly once with this wrapper.
        unsafe {
            drop(IGraphicsEffectSource::from_raw(self.0));
        }
    }
}

/// A Windows Composition effect that blurs the live host backdrop. The effect
/// is consumed by the system compositor; it never reads an app-owned bitmap.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct BackdropBlurEffect {
    name: Mutex<HSTRING>,
    source: Mutex<Option<EffectSourcePointer>>,
    sigma: f32,
}

thread_local! {
    static DISPATCHER: RefCell<Option<DispatcherQueueController>> = const { RefCell::new(None) };
}

fn current_thread_dispatcher() -> Result<DispatcherQueueController> {
    DISPATCHER.with(|slot| {
        if let Some(controller) = slot.borrow().as_ref() {
            return Ok(controller.clone());
        }
        let options = DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        };
        // SAFETY: The UI thread initialized a single-threaded COM apartment
        // before the presenter is created, and options is fully initialized.
        let controller = unsafe { CreateDispatcherQueueController(options) }?;
        *slot.borrow_mut() = Some(controller.clone());
        Ok(controller)
    })
}

impl windows::Graphics::Effects::IGraphicsEffectSource_Impl for BackdropBlurEffect_Impl {}

impl windows::Graphics::Effects::IGraphicsEffect_Impl for BackdropBlurEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        self.name
            .lock()
            .map(|name| name.clone())
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        let mut slot = self
            .name
            .lock()
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        *slot = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for BackdropBlurEffect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &windows::core::PCWSTR,
        index: *mut u32,
        mapping: *mut windows::Win32::System::WinRT::Graphics::Direct2D::GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // The graph has one property. Win2D's public name is BlurAmount while
        // Direct2D calls it StandardDeviation; accept both and reject unrelated
        // metadata queries so the effect factory can distinguish properties.
        let name = unsafe { name.to_string() }.unwrap_or_default();
        if !matches!(
            name.as_str(),
            "BlurAmount" | "StandardDeviation" | "Optimization" | "BorderMode"
        ) {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }
        if index.is_null() || mapping.is_null() {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }
        // SAFETY: Both pointers were checked above and are supplied by the
        // compositor for the duration of this callback.
        unsafe {
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<windows::Foundation::IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(self.sigma)?.cast(),
            1 => PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?
                .cast(),
            2 => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?.cast(),
            _ => Err(windows::core::Error::from(E_INVALIDARG)),
        }
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }
        self.source
            .lock()
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))?
            .as_ref()
            .map(EffectSourcePointer::clone_interface)
            .transpose()?
            .ok_or_else(|| windows::core::Error::from(E_INVALIDARG))
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct LiquidDisplacementEffect {
    name: Mutex<HSTRING>,
    sources: Mutex<[Option<EffectSourcePointer>; 2]>,
    scale: f32,
}

impl windows::Graphics::Effects::IGraphicsEffectSource_Impl for LiquidDisplacementEffect_Impl {}

impl windows::Graphics::Effects::IGraphicsEffect_Impl for LiquidDisplacementEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        self.name
            .lock()
            .map(|name| name.clone())
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        let mut slot = self
            .name
            .lock()
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        *slot = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for LiquidDisplacementEffect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1DisplacementMap)
    }

    fn GetNamedPropertyMapping(
        &self,
        _name: &windows::core::PCWSTR,
        index: *mut u32,
        mapping: *mut windows::Win32::System::WinRT::Graphics::Direct2D::GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if index.is_null() || mapping.is_null() {
            return Err(windows::core::Error::from(E_INVALIDARG));
        }
        // SAFETY: Both output pointers come from the live effect factory.
        unsafe {
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<windows::Foundation::IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(self.scale)?.cast(),
            1 => PropertyValue::CreateUInt32(D2D1_CHANNEL_SELECTOR_R.0 as u32)?.cast(),
            2 => PropertyValue::CreateUInt32(D2D1_CHANNEL_SELECTOR_G.0 as u32)?.cast(),
            _ => Err(windows::core::Error::from(E_INVALIDARG)),
        }
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        let sources = self
            .sources
            .lock()
            .map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
        sources
            .get(index as usize)
            .and_then(Option::as_ref)
            .map(EffectSourcePointer::clone_interface)
            .transpose()?
            .ok_or_else(|| windows::core::Error::from(E_INVALIDARG))
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(2)
    }
}

pub(super) struct WindowsCompositionSurface {
    _dispatcher: DispatcherQueueController,
    compositor: Compositor,
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    backdrop: SpriteVisual,
    lens: RefCell<Option<super::liquid_lens::LensDisplacementSurface>>,
    pub(super) swap_chain: IDXGISwapChain1,
    hwnd: HWND,
    downlevel_acrylic: bool,
    width: u32,
    height: u32,
    blur_sigma: Cell<f32>,
    refraction_strength: Cell<f32>,
    corner_radius_px: Cell<f32>,
    last_motion: Cell<(f32, f32, f32)>,
}

impl WindowsCompositionSurface {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        hwnd: HWND,
        d3d_device: &ID3D11Device,
        d3d_context: &ID3D11DeviceContext,
        swap_chain: IDXGISwapChain1,
        width: u32,
        height: u32,
        sigma: f32,
        refraction: f32,
        corner_radius_px: f32,
    ) -> Result<Self> {
        let dispatcher = current_thread_dispatcher()?;
        let force_downlevel = std::env::var_os("BICKTOP_FORCE_DOWNLEVEL_BACKDROP").is_some();
        let host_backdrop_enabled = if force_downlevel {
            false
        } else {
            let enable_host_backdrop = windows::core::BOOL(1);
            unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_HOSTBACKDROPBRUSH,
                    (&enable_host_backdrop as *const windows::core::BOOL).cast(),
                    std::mem::size_of_val(&enable_host_backdrop) as u32,
                )
            }
            .is_ok()
        };
        if !host_backdrop_enabled {
            enable_downlevel_acrylic_backdrop(hwnd);
        }
        let compositor = Compositor::new()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, false) }?;
        let interop: ICompositorInterop = compositor.cast()?;
        let surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(&swap_chain) }?;
        let content_brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;

        let lens = if refraction > 0.001 {
            super::liquid_lens::LensDisplacementSurface::create(
                &compositor,
                d3d_device,
                d3d_context,
                width,
                height,
                corner_radius_px,
            )
            .ok()
        } else {
            None
        };
        let root = compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        let backdrop = compositor.CreateSpriteVisual()?;
        backdrop.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        let disp_brush = lens.as_ref().map(|l| &l.brush);
        backdrop.SetBrush(&backdrop_material_brush(
            &compositor,
            sigma,
            refraction,
            disp_brush,
        )?)?;
        let content = compositor.CreateSpriteVisual()?;
        content.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        content.SetBrush(&content_brush)?;

        let children = root.Children()?;
        children.InsertAtBottom(&backdrop)?;
        children.InsertAtTop(&content)?;
        target.SetRoot(&root)?;

        let surface = Self {
            _dispatcher: dispatcher,
            compositor,
            d3d_device: d3d_device.clone(),
            d3d_context: d3d_context.clone(),
            _target: target,
            root,
            backdrop,
            lens: RefCell::new(lens),
            swap_chain,
            hwnd,
            downlevel_acrylic: !host_backdrop_enabled,
            width,
            height,
            blur_sigma: Cell::new(sigma),
            refraction_strength: Cell::new(refraction),
            corner_radius_px: Cell::new(-1.0),
            last_motion: Cell::new((0.0, 1.0, 1.0)),
        };
        surface.set_corner_radius(corner_radius_px);
        Ok(surface)
    }

    pub(super) fn set_material(&self, sigma: f32, refraction: f32, corner_radius_px: f32) {
        let prev_radius = self.corner_radius_px.get();
        self.set_corner_radius(corner_radius_px);
        let radius_changed = (prev_radius - self.corner_radius_px.get()).abs() > 0.25;
        let wants_lens = refraction > 0.001;
        let needs_lens_rebuild = wants_lens && {
            let guard = self.lens.borrow();
            guard.as_ref().is_none_or(|l| {
                l.width != self.width
                    || l.height != self.height
                    || (l.corner_radius_px - corner_radius_px).abs() > 0.5
            })
        };
        if !radius_changed
            && !needs_lens_rebuild
            && (self.blur_sigma.get() - sigma).abs() <= f32::EPSILON
            && (self.refraction_strength.get() - refraction).abs() <= f32::EPSILON
        {
            return;
        }
        if wants_lens {
            if needs_lens_rebuild {
                let rebuilt = super::liquid_lens::LensDisplacementSurface::create(
                    &self.compositor,
                    &self.d3d_device,
                    &self.d3d_context,
                    self.width,
                    self.height,
                    corner_radius_px,
                )
                .ok();
                *self.lens.borrow_mut() = rebuilt;
            }
        } else {
            *self.lens.borrow_mut() = None;
        }
        let guard = self.lens.borrow();
        let disp_brush = guard.as_ref().map(|l| &l.brush);
        match backdrop_material_brush(&self.compositor, sigma, refraction, disp_brush) {
            Ok(brush) => {
                if self.backdrop.SetBrush(&brush).is_err() {
                    crate::logging::event("backdrop.blur.update.failed", &[]);
                } else {
                    self.blur_sigma.set(sigma);
                    self.refraction_strength.set(refraction);
                }
            }
            Err(_) => {
                crate::logging::event("backdrop.blur.effect.failed", &[]);
            }
        }
    }

    fn set_corner_radius(&self, corner_radius_px: f32) {
        let clamped = corner_radius_px
            .max(0.0)
            .min(self.width.min(self.height) as f32 * 0.5);
        if (self.corner_radius_px.get() - clamped).abs() <= 0.25 {
            return;
        }
        let applied = if clamped <= 0.5 {
            self.backdrop.SetClip(None).is_ok()
        } else {
            self.compositor
                .CreateRoundedRectangleGeometry()
                .and_then(|geometry| {
                    geometry.SetSize(Vector2 {
                        x: self.width as f32,
                        y: self.height as f32,
                    })?;
                    geometry.SetCornerRadius(Vector2 {
                        x: clamped,
                        y: clamped,
                    })?;
                    let clip = self.compositor.CreateGeometricClipWithGeometry(&geometry)?;
                    self.backdrop.SetClip(&clip)
                })
                .is_ok()
        };
        if applied {
            if self.downlevel_acrylic {
                apply_downlevel_corner_region(self.hwnd, self.width, self.height, clamped);
            }
            self.corner_radius_px.set(clamped);
        }
    }

    pub(super) fn resize(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        let radius = self.corner_radius_px.get().max(0.0);
        self.corner_radius_px.set(-1.0);
        self.set_corner_radius(radius);
        let refraction = self.refraction_strength.get();
        if refraction > 0.001 {
            let rebuilt = super::liquid_lens::LensDisplacementSurface::create(
                &self.compositor,
                &self.d3d_device,
                &self.d3d_context,
                self.width,
                self.height,
                radius,
            )
            .ok();
            *self.lens.borrow_mut() = rebuilt;
            let guard = self.lens.borrow();
            if let Ok(brush) = backdrop_material_brush(
                &self.compositor,
                self.blur_sigma.get(),
                refraction,
                guard.as_ref().map(|l| &l.brush),
            ) {
                let _ = self.backdrop.SetBrush(&brush);
            }
        }
        let (offset_y, scale, opacity) = self.last_motion.get();
        let _ = self.root.SetCenterPoint(Vector3 {
            x: self.width as f32 * 0.5,
            y: self.height as f32 * 0.5,
            z: 0.0,
        });
        let _ = self.root.SetOffset(Vector3 {
            x: 0.0,
            y: offset_y,
            z: 0.0,
        });
        let _ = self.root.SetScale(Vector3 {
            x: scale,
            y: scale,
            z: 1.0,
        });
        let _ = self.root.SetOpacity(opacity);
        self.last_motion.set((offset_y, scale, opacity));
    }

    pub(super) fn set_motion(&self, offset_y: f32, scale: f32, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        let (prev_y, prev_scale, prev_opacity) = self.last_motion.get();
        if (prev_y - offset_y).abs() <= 0.05
            && (prev_scale - scale).abs() <= 0.0005
            && (prev_opacity - opacity).abs() <= 0.002
        {
            return;
        }
        let _ = self.root.SetCenterPoint(Vector3 {
            x: self.width as f32 * 0.5,
            y: self.height as f32 * 0.5,
            z: 0.0,
        });
        let _ = self.root.SetOffset(Vector3 {
            x: 0.0,
            y: offset_y,
            z: 0.0,
        });
        let _ = self.root.SetScale(Vector3 {
            x: scale,
            y: scale,
            z: 1.0,
        });
        let _ = self.root.SetOpacity(opacity);
        self.last_motion.set((offset_y, scale, opacity));
    }
}

#[repr(C)]
struct AccentPolicy {
    state: i32,
    flags: i32,
    gradient_color: u32,
    animation_id: i32,
}

#[repr(C)]
struct WindowCompositionAttributeData {
    attribute: i32,
    data: *mut std::ffi::c_void,
    size: usize,
}

fn apply_downlevel_corner_region(hwnd: HWND, width: u32, height: u32, radius_px: f32) {
    // SAFETY: hwnd is live on the UI thread. On success SetWindowRgn takes
    // ownership of the HRGN; when radius is zero, passing None clears any
    // previous clipping region.
    unsafe {
        if radius_px <= 0.5 {
            let _ = SetWindowRgn(hwnd, None, true);
        } else {
            let diameter = (radius_px * 2.0).round() as i32;
            let region = CreateRoundRectRgn(
                0,
                0,
                width as i32 + 1,
                height as i32 + 1,
                diameter,
                diameter,
            );
            if !region.is_invalid() {
                let _ = SetWindowRgn(hwnd, Some(region), true);
            }
        }
    }
}

fn enable_downlevel_acrylic_backdrop(hwnd: HWND) {
    const WCA_ACCENT_POLICY: i32 = 19;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;
    type SetWindowCompositionAttribute =
        unsafe extern "system" fn(HWND, *mut WindowCompositionAttributeData) -> i32;

    // SAFETY: user32 is already loaded into this process. The exported symbol
    // exists on Windows 10 1803 and later; absence simply leaves the window
    // transparent instead of substituting an app-generated screenshot.
    let Ok(module) = (unsafe { GetModuleHandleW(w!("user32.dll")) }) else {
        return;
    };
    // SAFETY: The module is live and the symbol name is NUL-terminated.
    let Some(procedure) = (unsafe { GetProcAddress(module, s!("SetWindowCompositionAttribute")) })
    else {
        return;
    };
    // SAFETY: The documented export has this calling convention and ABI.
    let set_attribute: SetWindowCompositionAttribute = unsafe { std::mem::transmute(procedure) };
    let mut policy = AccentPolicy {
        state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
        flags: 2,
        // A single alpha step activates the system blur. The visible tint is
        // rendered by Bicktop at the user-selected opacity, avoiding a second
        // dark wash on top of the material.
        gradient_color: 0x0100_0000,
        animation_id: 0,
    };
    let mut data = WindowCompositionAttributeData {
        attribute: WCA_ACCENT_POLICY,
        data: (&mut policy as *mut AccentPolicy).cast(),
        size: std::mem::size_of_val(&policy),
    };
    // SAFETY: Both pointers reference stack values that live through the call
    // and hwnd belongs to this UI thread.
    let _ = unsafe { set_attribute(hwnd, &mut data) };
}

fn backdrop_material_brush(
    compositor: &Compositor,
    sigma: f32,
    refraction: f32,
    displacement_brush: Option<&windows::UI::Composition::CompositionSurfaceBrush>,
) -> Result<CompositionBrush> {
    let host_backdrop: CompositionBackdropBrush = compositor.CreateHostBackdropBrush()?;
    // True zero-blur clear glass: bind the live host backdrop directly.
    if sigma <= 0.05 && refraction <= 0.001 {
        return host_backdrop.cast();
    }
    let source_parameter = CompositionEffectSourceParameter::Create(&HSTRING::from("source"))?;
    let source: IGraphicsEffectSource = source_parameter.cast()?;
    let use_lens = refraction > 0.001 && displacement_brush.is_some();
    // Liquid Glass stays crystal clear in the center with a light watery blur;
    // Acrylic uses stronger Gaussian frosting.
    let blur_sigma = if use_lens {
        (sigma.max(0.0) * 0.08).clamp(1.5, 4.5)
    } else {
        (sigma.max(0.0) * 0.25).max(0.01)
    };
    let gaussian_effect = BackdropBlurEffect {
        name: Mutex::new(HSTRING::from("GaussianBlurEffect")),
        source: Mutex::new(Some(EffectSourcePointer::new(source))),
        sigma: blur_sigma,
    };
    let gaussian_graph: IGraphicsEffect = gaussian_effect.into();
    let graphics_effect = if use_lens {
        let gaussian_source: IGraphicsEffectSource = gaussian_graph.cast()?;
        let disp_param = CompositionEffectSourceParameter::Create(&HSTRING::from("displacement"))?;
        let disp_source: IGraphicsEffectSource = disp_param.cast()?;
        let displacement: IGraphicsEffect = LiquidDisplacementEffect {
            name: Mutex::new(HSTRING::from("LiquidDisplacement")),
            sources: Mutex::new([
                Some(EffectSourcePointer::new(gaussian_source)),
                Some(EffectSourcePointer::new(disp_source)),
            ]),
            scale: (refraction * 38.0).clamp(0.0, 76.0),
        }
        .into();
        displacement
    } else {
        gaussian_graph
    };
    let factory = compositor.CreateEffectFactory(&graphics_effect)?;
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(&HSTRING::from("source"), &host_backdrop)?;
    if use_lens && let Some(disp) = displacement_brush {
        brush.SetSourceParameter(&HSTRING::from("displacement"), disp)?;
    }
    brush.cast()
}
