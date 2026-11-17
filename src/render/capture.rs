//! Dev helper: read back a rendered frame and save it as an uncompressed BMP
//! (no image-encoding dependency). Native only.

use anyhow::{bail, Context, Result};

pub struct Capture {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_row: u32,
}

pub fn copy_to_buffer(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> Capture {
    let (width, height) = (texture.width(), texture.height());
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_row = (width * 4).div_ceil(align) * align;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("capture"),
        size: (padded_row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        texture.size(),
    );
    Capture {
        buffer,
        width,
        height,
        padded_row,
    }
}

impl Capture {
    pub fn save_bmp(
        &self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        path: &std::path::Path,
    ) -> Result<()> {
        let bgra = match format {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            f => bail!("unsupported capture format {f:?}"),
        };
        self.buffer
            .map_async(wgpu::MapMode::Read, .., |r| r.expect("map capture buffer"));
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("waiting for capture")?;
        let data = self.buffer.get_mapped_range(..)?;

        let (w, h) = (self.width as usize, self.height as usize);
        let row_bytes = w * 3;
        let bmp_row = row_bytes.div_ceil(4) * 4;
        let pixel_bytes = bmp_row * h;
        let mut out = Vec::with_capacity(54 + pixel_bytes);
        // BITMAPFILEHEADER
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + pixel_bytes) as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        // BITMAPINFOHEADER (negative height = top-down rows)
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(w as i32).to_le_bytes());
        out.extend_from_slice(&(-(h as i32)).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        for y in 0..h {
            let row = &data[y * self.padded_row as usize..][..w * 4];
            for px in row.as_chunks::<4>().0 {
                if bgra {
                    out.extend_from_slice(&px[..3]);
                } else {
                    out.extend_from_slice(&[px[2], px[1], px[0]]);
                }
            }
            out.resize(out.len() + (bmp_row - row_bytes), 0);
        }
        std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}
