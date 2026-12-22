use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::s;

use super::convert::Size;
use super::d3d11::render_texture;
use super::shader::FullscreenPass;
use crate::error::Result;

const ROLL_OFF_START: f32 = 0.9;

const SHADER: &str = r"
float3 encode_srgb(float3 linear_rgb) {
    return linear_rgb <= 0.0031308
        ? linear_rgb * 12.92
        : 1.055 * pow(linear_rgb, 1.0 / 2.4) - 0.055;
}

float3 roll_off(float3 rgb) {
    float peak = max(max(rgb.r, rgb.g), rgb.b);
    if (peak <= ROLL_OFF_START) {
        return rgb;
    }
    float headroom = 1.0 - ROLL_OFF_START;
    float excess = peak - ROLL_OFF_START;
    return rgb * ((ROLL_OFF_START + headroom * excess / (excess + headroom)) / peak);
}

float4 scrgb_to_sdr(float4 position : SV_Position) : SV_Target {
    float3 linear_rgb = saturate(roll_off(source.Load(int3(position.xy, 0)).rgb / SDR_WHITE));
    return float4(encode_srgb(linear_rgb), 1);
}
";

#[derive(Debug)]
pub struct HdrToSdr {
    device: ID3D11Device,
    pass: FullscreenPass,
    sdr: Option<ID3D11Texture2D>,
}

impl HdrToSdr {
    pub fn new(device: &ID3D11Device, sdr_white_scrgb: f32) -> Result<Self> {
        let source = shader_source(sdr_white_scrgb);
        Ok(Self {
            device: device.clone(),
            pass: FullscreenPass::new(device, &source, s!("scrgb_to_sdr"))?,
            sdr: None,
        })
    }

    pub fn convert(&mut self, scrgb: &ID3D11Texture2D) -> Result<ID3D11Texture2D> {
        let size = Size::of(scrgb);
        let sdr = match self.sdr.take() {
            Some(sdr) if Size::of(&sdr) == size => sdr,
            _ => render_texture(&self.device, size, DXGI_FORMAT_B8G8R8A8_UNORM)?,
        };
        self.pass.draw(scrgb, &sdr)?;
        self.sdr = Some(sdr.clone());
        Ok(sdr)
    }
}

fn shader_source(sdr_white_scrgb: f32) -> String {
    SHADER
        .replace("SDR_WHITE", &format!("{sdr_white_scrgb:.4}"))
        .replace("ROLL_OFF_START", &format!("{ROLL_OFF_START:.4}"))
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;

    use super::super::readback::tests::{read_bgra, warp_device, write_rows};
    use super::*;

    const HALF_ONE: u16 = 0x3c00;

    #[test]
    fn white_at_the_sdr_level_stays_close_to_white_and_black_stays_black() -> Result<()> {
        let device = warp_device();
        let size = Size::new(4, 2);
        let scrgb = render_texture(&device, size, DXGI_FORMAT_R16G16B16A16_FLOAT)?;
        let white = [HALF_ONE, HALF_ONE, HALF_ONE, HALF_ONE];
        let black = [0, 0, 0, HALF_ONE];
        let row = [white, white, black, black].concat();
        let bytes: Vec<u8> = [row.clone(), row]
            .concat()
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        write_rows(&device, &scrgb, &bytes, size.width * 8);
        let sdr = HdrToSdr::new(&device, 1.0)?.convert(&scrgb)?;
        let pixels = read_bgra(&device, &sdr);
        assert!(pixels[0].iter().all(|channel| *channel > 240), "{pixels:?}");
        assert_eq!(pixels[3], [0, 0, 0, 255]);
        Ok(())
    }
}
