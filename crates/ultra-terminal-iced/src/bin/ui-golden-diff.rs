use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use png::{BitDepth, ColorType};

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn main() -> Result<()> {
    let mut arguments = std::env::args_os().skip(1);
    let expected = PathBuf::from(
        arguments
            .next()
            .context("usage: ui-golden-diff EXPECTED ACTUAL [MAX_CHANGED_PIXELS]")?,
    );
    let actual = PathBuf::from(
        arguments
            .next()
            .context("usage: ui-golden-diff EXPECTED ACTUAL [MAX_CHANGED_PIXELS]")?,
    );
    let max_changed_pixels = arguments
        .next()
        .map(|value| value.to_string_lossy().parse::<usize>())
        .transpose()
        .context("MAX_CHANGED_PIXELS must be an unsigned integer")?
        .unwrap_or(128);
    if arguments.next().is_some() {
        bail!("usage: ui-golden-diff EXPECTED ACTUAL [MAX_CHANGED_PIXELS]");
    }

    let expected_image = read_rgba(&expected)?;
    let actual_image = read_rgba(&actual)?;
    if (expected_image.width, expected_image.height) != (actual_image.width, actual_image.height) {
        bail!(
            "image dimensions changed: expected {}x{}, actual {}x{}",
            expected_image.width,
            expected_image.height,
            actual_image.width,
            actual_image.height
        );
    }

    let mut changed_pixels = 0usize;
    let mut max_channel_delta = 0u8;
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for (index, (expected_pixel, actual_pixel)) in expected_image
        .rgba
        .chunks_exact(4)
        .zip(actual_image.rgba.chunks_exact(4))
        .enumerate()
    {
        let pixel_delta = expected_pixel
            .iter()
            .zip(actual_pixel)
            .map(|(expected, actual)| expected.abs_diff(*actual))
            .max()
            .unwrap_or_default();
        if pixel_delta == 0 {
            continue;
        }
        changed_pixels += 1;
        max_channel_delta = max_channel_delta.max(pixel_delta);
        let x = index as u32 % expected_image.width;
        let y = index as u32 / expected_image.width;
        bounds = Some(match bounds {
            Some((left, top, right, bottom)) => {
                (left.min(x), top.min(y), right.max(x), bottom.max(y))
            }
            None => (x, y, x, y),
        });
    }

    let location = bounds.map_or_else(
        || "none".to_owned(),
        |(left, top, right, bottom)| format!("{left},{top}..{right},{bottom}"),
    );
    println!(
        "{} changed pixels, max channel delta {}, bounds {}",
        changed_pixels, max_channel_delta, location
    );
    if changed_pixels > max_changed_pixels {
        bail!(
            "visual difference exceeded the {} pixel allowance",
            max_changed_pixels
        );
    }
    Ok(())
}

fn read_rgba(path: &Path) -> Result<Image> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .with_context(|| format!("failed to read {}", path.display()))?;
    let mut buffer = vec![
        0;
        reader
            .output_buffer_size()
            .context("decoded image is too large")?
    ];
    let info = reader
        .next_frame(&mut buffer)
        .with_context(|| format!("failed to decode {}", path.display()))?;
    if info.color_type != ColorType::Rgba || info.bit_depth != BitDepth::Eight {
        bail!(
            "{} is {:?} {:?}, expected 8-bit RGBA",
            path.display(),
            info.color_type,
            info.bit_depth
        );
    }
    buffer.truncate(info.buffer_size());
    Ok(Image {
        width: info.width,
        height: info.height,
        rgba: buffer,
    })
}
