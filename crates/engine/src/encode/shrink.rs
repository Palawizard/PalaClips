use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::s;

use super::convert::Size;
use super::d3d11::{ffmpeg_error, gpu_error, render_texture, staging_texture};
use super::shader::FullscreenPass;
use crate::error::Result;

const BYTES_PER_PIXEL: usize = 4;

const SHADER: &str = r"
float4 average(float4 position : SV_Position) : SV_Target {
    uint2 full;
    source.GetDimensions(full.x, full.y);
    uint2 output = uint2(OUTPUT_WIDTH, OUTPUT_HEIGHT);
    uint2 pixel = uint2(position.xy);
    uint2 first = pixel * full / output;
    uint2 last = max(first + 1, (pixel + 1) * full / output);
    float3 sum = 0;
    [loop] for (uint y = first.y; y < last.y; y++) {
        [loop] for (uint x = first.x; x < last.x; x++) {
            sum += source.Load(int3(x, y, 0)).rgb;
        }
    }
    uint2 covered = last - first;
    return float4(sum / (covered.x * covered.y), 1);
}
";

// The Video Processor keeps full-size surfaces of its own: 45 MB per source on an integrated GPU.
pub struct Shrinker {
    context: ID3D11DeviceContext,
    pass: FullscreenPass,
    small: ID3D11Texture2D,
    readback: ID3D11Texture2D,
    input: Size,
    output: Size,
}

impl std::fmt::Debug for Shrinker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Shrinker")
            .field("input", &self.input)
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

impl Shrinker {
    pub fn new(device: &ID3D11Device, input: Size, output: Size) -> Result<Self> {
        let source = SHADER
            .replace("OUTPUT_WIDTH", &output.width.to_string())
            .replace("OUTPUT_HEIGHT", &output.height.to_string());
        Ok(Self {
            // SAFETY: GetImmediateContext has no preconditions on a valid device.
            context: unsafe { device.GetImmediateContext() }.map_err(gpu_error)?,
            pass: FullscreenPass::new(device, &source, s!("average"))?,
            small: render_texture(device, output, DXGI_FORMAT_B8G8R8A8_UNORM)?,
            readback: staging_texture(device, output, DXGI_FORMAT_B8G8R8A8_UNORM)?,
            input,
            output,
        })
    }

    pub fn input(&self) -> Size {
        self.input
    }

    pub fn shrink(&self, source: &ID3D11Texture2D) -> Result<AVFrame> {
        self.pass.draw(source, &self.small)?;
        let mut picture = AVFrame::new();
        picture.set_width(self.output.width as i32);
        picture.set_height(self.output.height as i32);
        picture.set_format(ffi::AV_PIX_FMT_BGRA);
        picture.alloc_buffer().map_err(ffmpeg_error)?;

        let row = self.output.width as usize * BYTES_PER_PIXEL;
        let stride = picture.linesize[0] as usize;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures share size and format; the CPU-readable one is mapped once, holds
        // `height` rows of at least `row` bytes like the frame, and is unmapped after the copy.
        unsafe {
            self.context.CopyResource(&self.readback, &self.small);
            self.context
                .Map(&self.readback, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(gpu_error)?;
            for index in 0..self.output.height as usize {
                std::ptr::copy_nonoverlapping(
                    mapped
                        .pData
                        .cast::<u8>()
                        .add(index * mapped.RowPitch as usize),
                    picture.data[0].add(index * stride),
                    row,
                );
            }
            self.context.Unmap(&self.readback, 0);
        }
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::super::readback::tests::{warp_device, write_rows};
    use super::*;

    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    fn shrunk(input: Size, output: Size, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<Vec<[u8; 4]>> {
        let device = warp_device();
        let texture = render_texture(&device, input, DXGI_FORMAT_B8G8R8A8_UNORM).expect("texture");
        let bytes: Vec<u8> = (0..input.height)
            .flat_map(|y| (0..input.width).map(move |x| (x, y)))
            .flat_map(|(x, y)| pixel(x, y))
            .collect();
        write_rows(
            &device,
            &texture,
            &bytes,
            input.width * BYTES_PER_PIXEL as u32,
        );
        let picture = Shrinker::new(&device, input, output)
            .and_then(|shrinker| shrinker.shrink(&texture))
            .expect("shrunk");
        assert_eq!(
            (picture.width, picture.height),
            (output.width as i32, output.height as i32)
        );
        (0..output.height as usize)
            .map(|y| {
                (0..output.width as usize)
                    .map(|x| {
                        let offset = y * picture.linesize[0] as usize + x * BYTES_PER_PIXEL;
                        // SAFETY: the coordinates lie inside the allocated BGRA frame.
                        unsafe { *picture.data[0].add(offset).cast::<[u8; 4]>() }
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn each_half_of_the_picture_keeps_its_colour_and_its_place() {
        let picture = shrunk(Size::new(100, 60), Size::new(10, 6), |x, y| {
            match (x < 50, y < 30) {
                (true, true) => RED,
                (false, true) => BLUE,
                (true, false) => WHITE,
                (false, false) => BLACK,
            }
        });
        assert_eq!(picture[0][0], RED);
        assert_eq!(picture[0][9], BLUE);
        assert_eq!(picture[5][0], WHITE);
        assert_eq!(picture[5][9], BLACK);
        assert_eq!((picture[2][4], picture[3][5]), (RED, BLACK));
    }

    #[test]
    fn fine_details_are_averaged_and_not_skipped() {
        let picture = shrunk(Size::new(64, 64), Size::new(8, 8), |x, _| {
            if x % 2 == 0 { WHITE } else { BLACK }
        });
        for pixel in picture.concat() {
            assert!(pixel[0].abs_diff(128) <= 1, "{pixel:?}");
        }
    }

    #[test]
    fn a_ratio_that_is_not_whole_reaches_the_last_pixels() {
        let picture = shrunk(Size::new(67, 35), Size::new(10, 6), |x, y| {
            if x >= 60 && y >= 29 { WHITE } else { BLACK }
        });
        assert_eq!(picture[5][9], WHITE);
        assert_eq!(picture[4][8], BLACK);
    }

    #[test]
    fn a_picture_that_already_fits_is_left_as_it_is() {
        let size = Size::new(6, 4);
        let picture = shrunk(size, size, |x, y| [x as u8 * 40, y as u8 * 60, 7, 255]);
        assert_eq!(picture[3][5], [200, 180, 7, 255]);
        assert_eq!(picture[0][0], [0, 0, 7, 255]);
    }
}
