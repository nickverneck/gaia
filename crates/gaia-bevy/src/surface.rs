//! Optional render resources. Geographic samples and collision are never resampled here.
use super::*;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

fn texture(n: u32, format: TextureFormat, bytes: Vec<u8>, repeat: bool) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(bytes);
    image.texture_descriptor.mip_level_count = n.ilog2() + 1;
    let mut sampler = ImageSamplerDescriptor::linear();
    if repeat {
        sampler.address_mode_u = ImageAddressMode::Repeat;
        sampler.address_mode_v = ImageAddressMode::Repeat;
    }
    image.sampler = ImageSampler::Descriptor(sampler);
    image
}

fn rgba(n: usize, mut bytes: Vec<u8>, repeat: bool) -> Image {
    let mut size = n;
    let mut start = 0;
    // Area box downsampling in encoded space. Include odd last rows/columns.
    while size > 1 {
        let next = size / 2;
        for y in 0..next {
            for x in 0..next {
                let mut sum = [0u32; 4];
                let mut count = 0;
                for j in y * size / next..(y + 1) * size / next {
                    for i in x * size / next..(x + 1) * size / next {
                        let p = start + 4 * (j * size + i);
                        for k in 0..4 {
                            sum[k] += bytes[p + k] as u32;
                        }
                        count += 1;
                    }
                }
                bytes.extend(sum.map(|v| (v / count) as u8));
            }
        }
        start += size * size * 4;
        size = next;
    }
    texture(n as u32, TextureFormat::Rgba8UnormSrgb, bytes, repeat)
}

fn jpeg(bytes: &[u8]) -> Option<Image> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(260)
        .set_max_height(260);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().ok()?;
    let info = decoder.info()?;
    if (info.width, info.height) != (260, 260) {
        return None;
    }
    let pixels = decoder.decode().ok()?;
    (pixels.len() == 260 * 260 * 4).then(|| rgba(260, pixels, false))
}

// Only accept the single-surface, nine-mip DXT1 layout produced by scripts/bc1.py.
fn dds(bytes: &[u8]) -> Option<Image> {
    if bytes.len() != 128 + 43704
        || &bytes[..4] != b"DDS "
        || &bytes[84..88] != b"DXT1"
        || bytes[12..16] != 256u32.to_le_bytes()
        || bytes[16..20] != 256u32.to_le_bytes()
        || bytes[28..32] != 9u32.to_le_bytes()
    {
        return None;
    }
    Some(texture(
        256,
        TextureFormat::Bc1RgbaUnormSrgb,
        bytes[128..].to_vec(),
        false,
    ))
}
pub(super) async fn photo(server: &AssetServer, path: &str, bc1: bool) -> (Option<Image>, usize) {
    let mut len = 0;
    if bc1 && let Ok(bytes) = read(server, &format!("{path}.dds")).await {
        len += bytes.len();
        if let Some(image) = dds(&bytes) {
            return (Some(image), len);
        }
    }
    if let Ok(bytes) = read(server, &format!("{path}.jpg")).await {
        len += bytes.len();
        if let Some(image) = jpeg(&bytes) {
            return (Some(image), len);
        }
    }
    warn!("Imagery missing or invalid at {path}");
    (None, len)
}

/// Two alternating bays per floor. A neutral corner doubles as the roof swatch.
/// Window and spandrel features disappear through filtering at small screen sizes.
pub(super) fn facade() -> Image {
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let bay = x % 32;
            let color = match (bay, y) {
                (_, 54..=57) => [167, 166, 163],
                (_, 58..=59) => [235, 234, 230],
                (5..=26, 13..=42) if bay != 15 && bay != 16 => {
                    if x < 32 {
                        [88, 120, 145]
                    } else {
                        [106, 132, 148]
                    }
                }
                (4..=27, 11..=45) => [155, 155, 151],
                _ => [255, 255, 255],
            };
            pixels.extend(color);
            pixels.push(255);
        }
    }
    rgba(64, pixels, true)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_filtered_chain() {
        let img = facade();
        assert_eq!(img.texture_descriptor.mip_level_count, 7);
        assert_eq!(
            img.data.unwrap().len(),
            (4096 + 1024 + 256 + 64 + 16 + 4 + 1) * 4
        );
        assert!(dds(b"bad").is_none() && jpeg(b"bad").is_none());
    }
}
