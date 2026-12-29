//! Windows Composition backdrop effect graph (`HostBackdropBrush` +
//! `CLSID_D2D1GaussianBlur` only).
//!
//! Note: `Windows.UI.Composition` marks `CLSID_D2D1DisplacementMap` as
//! `[NoComposition]` and rejects it with `E_INVALIDARG (0x80070057)`. Real-time
//! Liquid Glass refraction/dispersion is rendered by `liquid_gpu.rs` via a
//! D3D11 HLSL pixel shader sampling `IDXGIOutputDuplication`.

use std::sync::Mutex;

use windows::Foundation::PropertyValue;
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectSourceParameter, Compositor,
};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface, Result, implement};

struct EffectSourcePointer(*mut std::ffi::c_void);

unsafe impl Send for EffectSourcePointer {}
unsafe impl Sync for EffectSourcePointer {}

impl EffectSourcePointer {
    fn new(source: IGraphicsEffectSource) -> Self {
        Self(source.into_raw())
    }

    fn clone_interface(&self) -> Result<IGraphicsEffectSource> {
        let borrowed = std::mem::ManuallyDrop::new(unsafe { IUnknown::from_raw(self.0) });
        borrowed.clone().cast()
    }
}

impl Drop for EffectSourcePointer {
    fn drop(&mut self) {
        unsafe {
            drop(IGraphicsEffectSource::from_raw(self.0));
        }
    }
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct BackdropBlurEffect {
    name: Mutex<HSTRING>,
    source: Mutex<Option<EffectSourcePointer>>,
    sigma: f32,
}

impl windows::Graphics::Effects::IGraphicsEffectSource_Impl for BackdropBlurEffect_Impl {}

impl windows::Graphics::Effects::IGraphicsEffect_Impl for BackdropBlurEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        self.name
            .lock()
            .map(|n| n.clone())
            .map_err(|_| E_INVALIDARG.into())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.lock().map_err(|_| E_INVALIDARG)? = name.clone();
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
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        let name = unsafe { name.to_string() }.unwrap_or_default();
        if !matches!(
            name.as_str(),
            "BlurAmount" | "StandardDeviation" | "Optimization" | "BorderMode"
        ) || index.is_null()
            || mapping.is_null()
        {
            return Err(E_INVALIDARG.into());
        }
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
            _ => Err(E_INVALIDARG.into()),
        }
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        self.source
            .lock()
            .map_err(|_| E_INVALIDARG)?
            .as_ref()
            .map(EffectSourcePointer::clone_interface)
            .transpose()?
            .ok_or_else(|| E_INVALIDARG.into())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

pub(super) fn backdrop_material_brush(
    compositor: &Compositor,
    blur_sigma: f32,
) -> Result<CompositionBrush> {
    let host_backdrop: CompositionBackdropBrush = compositor.CreateHostBackdropBrush()?;
    if blur_sigma <= 0.05 {
        return host_backdrop.cast();
    }
    let source_param = CompositionEffectSourceParameter::Create(&HSTRING::from("source"))?;
    let source: IGraphicsEffectSource = source_param.cast()?;
    let sigma = (blur_sigma.max(0.0) * 0.25).max(0.01);
    let blur_eff: IGraphicsEffect = BackdropBlurEffect {
        name: Mutex::new(HSTRING::from("GaussianBlurEffect")),
        source: Mutex::new(Some(EffectSourcePointer::new(source))),
        sigma,
    }
    .into();
    let factory = compositor.CreateEffectFactory(&blur_eff)?;
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(&HSTRING::from("source"), &host_backdrop)?;
    brush.cast()
}
