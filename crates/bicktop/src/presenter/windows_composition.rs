use std::cell::{Cell, RefCell};

use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::System::DispatcherQueueController;
use windows::UI::Composition::{
    Compositor, ContainerVisual, Desktop::DesktopWindowTarget, DropShadow, SpriteVisual,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain1;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{Interface, Result, s, w};

use super::backdrop_effects::backdrop_material_brush;
use super::compositor_motion::{
    CompositorMotionParams, ShadowConfig, ShadowMaskSurface, configure_drop_shadow,
    start_root_animation, stop_root_animations,
};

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
        let controller = unsafe { CreateDispatcherQueueController(options) }?;
        *slot.borrow_mut() = Some(controller.clone());
        Ok(controller)
    })
}

pub(super) struct WindowsCompositionSurface {
    _dispatcher: DispatcherQueueController,
    compositor: Compositor,
    d3d_device: ID3D11Device,
    d3d_context: ID3D11DeviceContext,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    shadow_visual: SpriteVisual,
    drop_shadow: DropShadow,
    shadow_mask: RefCell<Option<ShadowMaskSurface>>,
    shadow_config: Cell<Option<ShadowConfig>>,
    backdrop: SpriteVisual,
    content: SpriteVisual,
    lens: RefCell<Option<super::liquid_lens::LensDisplacementSurface>>,
    pub(super) swap_chain: IDXGISwapChain1,
    hwnd: HWND,
    downlevel_acrylic: bool,
    width: u32,
    height: u32,
    base_offset: Cell<(f32, f32)>,
    live_backdrop: Cell<bool>,
    compositor_animating: Cell<bool>,
    blur_sigma: Cell<f32>,
    refraction_strength: Cell<f32>,
    corner_radius_px: Cell<f32>,
    last_motion: Cell<(f32, f32, f32)>,
}

impl WindowsCompositionSurface {
    pub(super) fn new(
        hwnd: HWND,
        d3d_device: &ID3D11Device,
        d3d_context: &ID3D11DeviceContext,
        swap_chain: IDXGISwapChain1,
        width: u32,
        height: u32,
        material: Option<(f32, f32, f32)>,
    ) -> Result<Self> {
        let dispatcher = current_thread_dispatcher()?;
        let wants_backdrop = material.is_some();
        let (sigma, refraction, corner_radius_px) = material.unwrap_or((0.0, 0.0, 0.0));
        let force_downlevel = std::env::var_os("BICKTOP_FORCE_DOWNLEVEL_BACKDROP").is_some();
        let host_backdrop_enabled = if !wants_backdrop || force_downlevel {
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
        if wants_backdrop && !host_backdrop_enabled {
            enable_downlevel_acrylic_backdrop(hwnd);
        }
        let compositor = Compositor::new()?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, false) }?;
        let interop: ICompositorInterop = compositor.cast()?;
        let surface = unsafe { interop.CreateCompositionSurfaceForSwapChain(&swap_chain) }?;
        let content_brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;

        let panel_size = Vector2 {
            x: width.max(1) as f32,
            y: height.max(1) as f32,
        };
        let lens = if wants_backdrop && refraction > 0.001 {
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
        root.SetSize(panel_size)?;
        let shadow_visual = compositor.CreateSpriteVisual()?;
        shadow_visual.SetSize(panel_size)?;
        shadow_visual.SetIsVisible(false)?;
        shadow_visual.SetOpacity(0.0)?;
        let drop_shadow = compositor.CreateDropShadow()?;
        shadow_visual.SetShadow(&drop_shadow)?;

        let backdrop = compositor.CreateSpriteVisual()?;
        backdrop.SetSize(panel_size)?;
        backdrop.SetIsVisible(wants_backdrop)?;
        if wants_backdrop {
            let disp_brush = lens.as_ref().map(|l| &l.brush);
            backdrop.SetBrush(&backdrop_material_brush(
                &compositor,
                sigma,
                refraction,
                disp_brush,
            )?)?;
        }
        let content = compositor.CreateSpriteVisual()?;
        content.SetSize(panel_size)?;
        content.SetBrush(&content_brush)?;

        let children = root.Children()?;
        children.InsertAtBottom(&shadow_visual)?;
        children.InsertAtTop(&backdrop)?;
        children.InsertAtTop(&content)?;
        target.SetRoot(&root)?;

        let surface = Self {
            _dispatcher: dispatcher,
            compositor,
            d3d_device: d3d_device.clone(),
            d3d_context: d3d_context.clone(),
            _target: target,
            root,
            shadow_visual,
            drop_shadow,
            shadow_mask: RefCell::new(None),
            shadow_config: Cell::new(None),
            backdrop,
            content,
            lens: RefCell::new(lens),
            swap_chain,
            hwnd,
            downlevel_acrylic: wants_backdrop && !host_backdrop_enabled,
            width,
            height,
            base_offset: Cell::new((0.0, 0.0)),
            live_backdrop: Cell::new(wants_backdrop),
            compositor_animating: Cell::new(false),
            blur_sigma: Cell::new(sigma),
            refraction_strength: Cell::new(refraction),
            corner_radius_px: Cell::new(-1.0),
            last_motion: Cell::new((0.0, 1.0, 1.0)),
        };
        if wants_backdrop {
            surface.set_corner_radius(corner_radius_px);
        }
        Ok(surface)
    }

    pub(super) fn has_live_backdrop(&self) -> bool {
        self.live_backdrop.get()
    }

    pub(super) fn is_compositor_animating(&self) -> bool {
        self.compositor_animating.get()
    }

    pub(super) fn set_base_offset(&self, left: f32, top: f32) {
        let prev = self.base_offset.get();
        if (prev.0 - left).abs() <= 0.1 && (prev.1 - top).abs() <= 0.1 {
            return;
        }
        self.base_offset.set((left, top));
        if !self.compositor_animating.get() {
            let (offset_y, _, _) = self.last_motion.get();
            let _ = self.root.SetOffset(Vector3 {
                x: left,
                y: top + offset_y,
                z: 0.0,
            });
        }
    }

    pub(super) fn set_backdrop_mode(&self, material: Option<(f32, f32, f32)>) {
        match material {
            None => {
                if self.live_backdrop.replace(false) {
                    let _ = self.backdrop.SetIsVisible(false);
                    let _ = self.backdrop.SetBrush(None);
                    *self.lens.borrow_mut() = None;
                }
            }
            Some((sigma, refraction, corner_radius_px)) => {
                let was_live = self.live_backdrop.replace(true);
                let _ = self.backdrop.SetIsVisible(true);
                if !was_live {
                    self.blur_sigma.set(-1.0);
                    self.corner_radius_px.set(-1.0);
                }
                self.set_material(sigma, refraction, corner_radius_px);
            }
        }
    }

    pub(super) fn set_shadow(&self, spec: Option<ShadowConfig>) {
        let prev = self.shadow_config.get();
        let has_needed_mask = spec.is_none_or(|s| {
            s.corner_radius_px <= 0.5
                || self.shadow_mask.borrow().as_ref().is_some_and(|m| {
                    m.width == self.width
                        && m.height == self.height
                        && (m.corner_radius_px - s.corner_radius_px).abs() <= 0.5
                })
        });
        if prev == spec && has_needed_mask {
            return;
        }
        if let Some(s) = spec
            && s.corner_radius_px > 0.5
        {
            if !has_needed_mask {
                let rebuilt = ShadowMaskSurface::create(
                    &self.compositor,
                    &self.d3d_device,
                    &self.d3d_context,
                    self.width,
                    self.height,
                    s.corner_radius_px,
                )
                .ok();
                *self.shadow_mask.borrow_mut() = rebuilt;
            }
        } else {
            *self.shadow_mask.borrow_mut() = None;
        }
        let guard = self.shadow_mask.borrow();
        configure_drop_shadow(
            &self.shadow_visual,
            &self.drop_shadow,
            spec,
            guard.as_ref().map(|m| &m.brush),
        );
        self.shadow_config.set(spec);
    }

    pub(super) fn start_compositor_motion(
        &self,
        params: CompositorMotionParams,
        notify_hwnd: HWND,
        generation: usize,
    ) -> bool {
        match start_root_animation(
            &self.compositor,
            &self.root,
            self.base_offset.get(),
            (self.width, self.height),
            params,
            notify_hwnd,
            generation,
        ) {
            Ok(started) => {
                self.compositor_animating.set(started);
                if !started {
                    self.last_motion
                        .set((params.to_offset_y, params.to_scale, params.to_opacity));
                } else {
                    self.last_motion.set((
                        params.from_offset_y,
                        params.from_scale,
                        params.from_opacity,
                    ));
                }
                started
            }
            Err(_) => {
                self.compositor_animating.set(false);
                false
            }
        }
    }

    pub(super) fn stop_compositor_motion(&self, offset_y: f32, scale: f32, opacity: f32) {
        self.compositor_animating.set(false);
        stop_root_animations(&self.root, self.base_offset.get(), offset_y, scale, opacity);
        self.last_motion.set((offset_y, scale, opacity));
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
        let panel_size = Vector2 {
            x: self.width as f32,
            y: self.height as f32,
        };
        let _ = self.root.SetSize(panel_size);
        let _ = self.shadow_visual.SetSize(panel_size);
        let _ = self.backdrop.SetSize(panel_size);
        let _ = self.content.SetSize(panel_size);
        if self.live_backdrop.get() {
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
        }
        let prev_shadow = self.shadow_config.get();
        if prev_shadow.is_some() {
            *self.shadow_mask.borrow_mut() = None;
            self.shadow_config.set(None);
            self.set_shadow(prev_shadow);
        }
        let (offset_y, scale, opacity) = self.last_motion.get();
        let base = self.base_offset.get();
        let _ = self.root.SetCenterPoint(Vector3 {
            x: self.width as f32 * 0.5,
            y: self.height as f32 * 0.5,
            z: 0.0,
        });
        if !self.compositor_animating.get() {
            let _ = self.root.SetOffset(Vector3 {
                x: base.0,
                y: base.1 + offset_y,
                z: 0.0,
            });
            let _ = self.root.SetScale(Vector3 {
                x: scale,
                y: scale,
                z: 1.0,
            });
            let _ = self.root.SetOpacity(opacity);
        }
        self.last_motion.set((offset_y, scale, opacity));
    }

    pub(super) fn set_motion(&self, offset_y: f32, scale: f32, opacity: f32) {
        if self.compositor_animating.get() {
            return;
        }
        let opacity = opacity.clamp(0.0, 1.0);
        let (prev_y, prev_scale, prev_opacity) = self.last_motion.get();
        if (prev_y - offset_y).abs() <= 0.05
            && (prev_scale - scale).abs() <= 0.0005
            && (prev_opacity - opacity).abs() <= 0.002
        {
            return;
        }
        let base = self.base_offset.get();
        let _ = self.root.SetCenterPoint(Vector3 {
            x: self.width as f32 * 0.5,
            y: self.height as f32 * 0.5,
            z: 0.0,
        });
        let _ = self.root.SetOffset(Vector3 {
            x: base.0,
            y: base.1 + offset_y,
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
