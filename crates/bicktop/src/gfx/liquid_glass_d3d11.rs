//! Native D3D11 full-screen triangle pass for the physical glass shader.

use std::slice;

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_READ,
    D3D11_MAP_READ, D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING, D3D11_VIEWPORT, ID3D11Buffer,
    ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

const VERTEX_SHADER: &[u8] = include_bytes!("../../assets/liquid_glass_vertex.cso");
const PIXEL_SHADER: &[u8] = include_bytes!("../../assets/liquid_glass_effect.cso");

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    blurred: &mut [u8],
    sharp: &[u8],
    width: u32,
    height: u32,
    radius: f32,
    refraction_strength: f32,
    pixel_scale: f32,
    tint_rgb: [f32; 3],
    tint_opacity: f32,
) -> Result<(), String> {
    let expected = width as usize * height as usize * 4;
    if width == 0 || height == 0 || blurred.len() != expected || sharp.len() != expected {
        return Err("液态玻璃纹理尺寸无效".to_owned());
    }
    let sharp_texture = create_input_texture(device, width, height, sharp)?;
    let blur_texture = create_input_texture(device, width, height, blurred)?;
    let output_texture = create_output_texture(device, width, height)?;
    let staging = create_staging_texture(device, width, height)?;
    let sharp_view = shader_view(device, &sharp_texture)?;
    let blur_view = shader_view(device, &blur_texture)?;
    let output_view = render_target_view(device, &output_texture)?;
    let (vertex_shader, pixel_shader) = create_shaders(device)?;
    let sampler = create_sampler(device)?;
    let constants = create_constants(
        device,
        [
            width as f32,
            height as f32,
            radius,
            refraction_strength,
            pixel_scale,
            tint_opacity.clamp(0.0, 0.6),
        ],
        tint_rgb.map(|channel| channel.clamp(0.0, 1.0)),
    )?;
    let viewport = D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width as f32,
        Height: height as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };

    // SAFETY: Every resource above is live and belongs to this immediate
    // context. The draw is synchronous on the caller-owned UI thread.
    unsafe {
        context.RSSetViewports(Some(&[viewport]));
        context.IASetInputLayout(None::<&windows::Win32::Graphics::Direct3D11::ID3D11InputLayout>);
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.VSSetShader(&vertex_shader, None);
        context.PSSetShader(&pixel_shader, None);
        context.PSSetConstantBuffers(0, Some(&[Some(constants)]));
        context.PSSetShaderResources(0, Some(&[Some(sharp_view), Some(blur_view)]));
        context.PSSetSamplers(0, Some(&[Some(sampler)]));
        context.OMSetRenderTargets(
            Some(&[Some(output_view)]),
            None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>,
        );
        context.Draw(3, 0);
        context.CopyResource(&staging, &output_texture);
    }
    let mut mapped = windows::Win32::Graphics::Direct3D11::D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: staging is a CPU-readable texture and mapped is a valid output.
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
        .map_err(|error| format!("映射液态玻璃结果失败：{error}"))?;
    let result = if mapped.pData.is_null() {
        Err("液态玻璃映射指针为空".to_owned())
    } else {
        let row_bytes = width as usize * 4;
        for row in 0..height as usize {
            // SAFETY: D3D11 reports a row pitch no smaller than row_bytes and
            // the mapped row remains valid until Unmap below.
            let source = unsafe {
                slice::from_raw_parts(
                    mapped
                        .pData
                        .cast::<u8>()
                        .add(row * mapped.RowPitch as usize),
                    row_bytes,
                )
            };
            blurred[row * row_bytes..(row + 1) * row_bytes].copy_from_slice(source);
        }
        Ok(())
    };
    // SAFETY: Matches the successful Map above.
    unsafe { context.Unmap(&staging, 0) };
    result
}

fn create_input_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<ID3D11Texture2D, String> {
    let row_bytes = width * 4;
    let description = texture_description(
        width,
        height,
        D3D11_USAGE_IMMUTABLE,
        D3D11_BIND_SHADER_RESOURCE,
    );
    let initial = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast(),
        SysMemPitch: row_bytes,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: description and initial reference live buffers for this call.
    unsafe { device.CreateTexture2D(&description, Some(&initial), Some(&mut texture)) }
        .map_err(|error| format!("创建液态玻璃输入纹理失败：{error}"))?;
    texture.ok_or_else(|| "液态玻璃输入纹理为空".to_owned())
}

fn create_output_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, String> {
    let description =
        texture_description(width, height, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET);
    let mut texture = None;
    // SAFETY: description is valid and texture receives a new owned interface.
    unsafe { device.CreateTexture2D(&description, None, Some(&mut texture)) }
        .map_err(|error| format!("创建液态玻璃目标纹理失败：{error}"))?;
    texture.ok_or_else(|| "液态玻璃目标纹理为空".to_owned())
}

fn create_staging_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, String> {
    let mut description =
        texture_description(width, height, D3D11_USAGE_STAGING, Default::default());
    description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    let mut texture = None;
    // SAFETY: description is valid and texture receives a new owned interface.
    unsafe { device.CreateTexture2D(&description, None, Some(&mut texture)) }
        .map_err(|error| format!("创建液态玻璃回读纹理失败：{error}"))?;
    texture.ok_or_else(|| "液态玻璃回读纹理为空".to_owned())
}

fn texture_description(
    width: u32,
    height: u32,
    usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE,
    bind: windows::Win32::Graphics::Direct3D11::D3D11_BIND_FLAG,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    }
}

fn shader_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, String> {
    let mut view = None;
    // SAFETY: texture is live and the default typed SRV matches its format.
    unsafe { device.CreateShaderResourceView(texture, None, Some(&mut view)) }
        .map_err(|error| format!("创建液态玻璃输入视图失败：{error}"))?;
    view.ok_or_else(|| "液态玻璃输入视图为空".to_owned())
}

fn render_target_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11RenderTargetView, String> {
    let mut view = None;
    // SAFETY: texture was created as a render target and remains live.
    unsafe { device.CreateRenderTargetView(texture, None, Some(&mut view)) }
        .map_err(|error| format!("创建液态玻璃目标视图失败：{error}"))?;
    view.ok_or_else(|| "液态玻璃目标视图为空".to_owned())
}

fn create_shaders(
    device: &ID3D11Device,
) -> Result<(ID3D11VertexShader, ID3D11PixelShader), String> {
    let mut vertex = None;
    let mut pixel = None;
    // SAFETY: Both bytecode slices are static build artifacts.
    unsafe {
        device
            .CreateVertexShader(
                VERTEX_SHADER,
                None::<&windows::Win32::Graphics::Direct3D11::ID3D11ClassLinkage>,
                Some(&mut vertex),
            )
            .and_then(|()| {
                device.CreatePixelShader(
                    PIXEL_SHADER,
                    None::<&windows::Win32::Graphics::Direct3D11::ID3D11ClassLinkage>,
                    Some(&mut pixel),
                )
            })
    }
    .map_err(|error| format!("创建液态玻璃着色器失败：{error}"))?;
    Ok((
        vertex.ok_or_else(|| "液态玻璃顶点着色器为空".to_owned())?,
        pixel.ok_or_else(|| "液态玻璃像素着色器为空".to_owned())?,
    ))
}

fn create_sampler(device: &ID3D11Device) -> Result<ID3D11SamplerState, String> {
    let description = D3D11_SAMPLER_DESC {
        Filter: windows::Win32::Graphics::Direct3D11::D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_CLAMP,
        ComparisonFunc: windows::Win32::Graphics::Direct3D11::D3D11_COMPARISON_NEVER,
        ..Default::default()
    };
    let mut sampler = None;
    // SAFETY: description is valid and sampler receives an owned interface.
    unsafe { device.CreateSamplerState(&description, Some(&mut sampler)) }
        .map_err(|error| format!("创建液态玻璃采样器失败：{error}"))?;
    sampler.ok_or_else(|| "液态玻璃采样器为空".to_owned())
}

fn create_constants(
    device: &ID3D11Device,
    values: [f32; 6],
    tint_rgb: [f32; 3],
) -> Result<ID3D11Buffer, String> {
    let mut bytes = [0_u8; 48];
    for (index, value) in values.into_iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (index, value) in tint_rgb.into_iter().enumerate() {
        let start = (8 + index) * 4;
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }
    let description = D3D11_BUFFER_DESC {
        ByteWidth: bytes.len() as u32,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: windows::Win32::Graphics::Direct3D11::D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let initial = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: 0,
        SysMemSlicePitch: 0,
    };
    let mut buffer = None;
    // SAFETY: bytes lives through the copy performed by CreateBuffer.
    unsafe { device.CreateBuffer(&description, Some(&initial), Some(&mut buffer)) }
        .map_err(|error| format!("创建液态玻璃常量缓冲区失败：{error}"))?;
    buffer.ok_or_else(|| "液态玻璃常量缓冲区为空".to_owned())
}
