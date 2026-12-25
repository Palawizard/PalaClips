use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_VIEWPORT, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11Texture2D,
    ID3D11VertexShader,
};
use windows::core::{PCSTR, s};

use super::convert::Size;
use super::d3d11::gpu_error;
use crate::error::{EngineError, Result};

const FULLSCREEN: &str = r"
Texture2D<float4> source : register(t0);

float4 fullscreen(uint id : SV_VertexID) : SV_Position {
    float2 corner = float2((id << 1) & 2, id & 2);
    return float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
}
";

#[derive(Debug)]
pub(super) struct FullscreenPass {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
}

impl FullscreenPass {
    pub fn new(device: &ID3D11Device, pixel_source: &str, entry: PCSTR) -> Result<Self> {
        let vertex = compile_shader(FULLSCREEN, s!("fullscreen"), s!("vs_5_0"))?;
        let pixel = compile_shader(&format!("{FULLSCREEN}{pixel_source}"), entry, s!("ps_5_0"))?;
        let mut vertex_shader = None;
        let mut pixel_shader = None;
        // SAFETY: the bytecode slices come from successful D3DCompile blobs alive for the calls.
        unsafe {
            device
                .CreateVertexShader(blob_bytes(&vertex), None, Some(&mut vertex_shader))
                .map_err(gpu_error)?;
            device
                .CreatePixelShader(blob_bytes(&pixel), None, Some(&mut pixel_shader))
                .map_err(gpu_error)?;
        }
        Ok(Self {
            device: device.clone(),
            // SAFETY: GetImmediateContext has no preconditions on a valid device.
            context: unsafe { device.GetImmediateContext() }.map_err(gpu_error)?,
            vertex_shader: vertex_shader.ok_or_else(missing_shader)?,
            pixel_shader: pixel_shader.ok_or_else(missing_shader)?,
        })
    }

    pub fn draw(&self, source: &ID3D11Texture2D, target: &ID3D11Texture2D) -> Result<()> {
        let size = Size::of(target);
        let mut source_view = None;
        let mut target_view = None;
        // SAFETY: both textures live on `device` with SHADER_RESOURCE / RENDER_TARGET binds; views
        // and state are set on the multithread-protected immediate context and unbound after the draw.
        unsafe {
            self.device
                .CreateShaderResourceView(source, None, Some(&mut source_view))
                .map_err(gpu_error)?;
            self.device
                .CreateRenderTargetView(target, None, Some(&mut target_view))
                .map_err(gpu_error)?;
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.vertex_shader, None);
            self.context.PSSetShader(&self.pixel_shader, None);
            self.context.PSSetShaderResources(0, Some(&[source_view]));
            self.context.OMSetRenderTargets(Some(&[target_view]), None);
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: size.width as f32,
                Height: size.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetRenderTargets(Some(&[None]), None);
        }
        Ok(())
    }
}

pub fn compile_shader(source: &str, entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let mut code = None;
    let mut errors = None;
    // SAFETY: `source` outlives the call and its exact length is passed; out-pointers are valid.
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("palaclips.hlsl"),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(error) = result {
        let detail = errors
            .as_ref()
            .map(|blob| String::from_utf8_lossy(blob_bytes(blob)).into_owned())
            .unwrap_or_else(|| error.message());
        return Err(EngineError::Encoder(format!("shader: {detail}")));
    }
    code.ok_or_else(missing_shader)
}

pub fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: a D3D blob owns GetBufferSize() bytes at GetBufferPointer() for its whole lifetime.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

fn missing_shader() -> EngineError {
    EngineError::Encoder("shader not created".into())
}
