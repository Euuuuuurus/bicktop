//! Windows Composition backdrop effect graph definitions (`HostBackdropBrush`
//! Gaussian blur + optional Liquid Glass displacement map).

use std::sync::Mutex;

use windows::Foundation::PropertyValue;
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectSourceParameter,
    CompositionSurfaceBrush, Compositor,
};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1DisplacementMap, CLSID_D2D1GaussianBlur, D2D1_CHANNEL_SELECTOR_G,
    D2D1_CHANNEL_SELECTOR_R, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT, IGraphicsEffectD2D1Interop,
    IGraphicsEffectD2D1Interop_Impl,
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

pub(super) fn backdrop_material_brush(
    compositor: &Compositor,
    sigma: f32,
    refraction: f32,
    displacement_brush: Option<&CompositionSurfaceBrush>,
) -> Result<CompositionBrush> {
    let host_backdrop: CompositionBackdropBrush = compositor.CreateHostBackdropBrush()?;
    if sigma <= 0.05 && refraction <= 0.001 {
        return host_backdrop.cast();
    }
    let source_parameter = CompositionEffectSourceParameter::Create(&HSTRING::from("source"))?;
    let source: IGraphicsEffectSource = source_parameter.cast()?;
    let use_lens = refraction > 0.001 && displacement_brush.is_some();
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
