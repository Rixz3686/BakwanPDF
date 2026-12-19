use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::imageops;
use image::{DynamicImage, GenericImageView, GrayImage, ImageBuffer, Luma, Rgb, RgbImage};

pub(crate) fn resize_fit_max(img: &DynamicImage, max_dim: u32) -> DynamicImage {
    let max_dim = max_dim.max(1);
    let (w, h) = img.dimensions();
    if w <= max_dim && h <= max_dim {
        return img.clone();
    }
    let scale = (max_dim as f32 / w.max(1) as f32).min(max_dim as f32 / h.max(1) as f32);
    let nw = ((w as f32) * scale).round().max(1.0) as u32;
    let nh = ((h as f32) * scale).round().max(1.0) as u32;
    simd_resize_dynamic(img, nw, nh, FilterType::Bilinear)
}

fn to_image_filter(filter: FilterType) -> imageops::FilterType {
    match filter {
        FilterType::Bilinear => imageops::FilterType::Triangle,
        FilterType::CatmullRom => imageops::FilterType::CatmullRom,
        FilterType::Lanczos3 => imageops::FilterType::Lanczos3,
        _ => imageops::FilterType::Triangle,
    }
}

pub(crate) fn simd_resize_rgb(
    src: &RgbImage,
    dst_w: u32,
    dst_h: u32,
    filter: FilterType,
) -> RgbImage {
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 || dst_w == 0 || dst_h == 0 {
        return src.clone();
    }
    if sw == dst_w && sh == dst_h {
        return src.clone();
    }

    let src_view = match ImageRef::new(sw, sh, src.as_raw(), PixelType::U8x3) {
        Ok(img) => img,
        Err(_) => return imageops::resize(src, dst_w, dst_h, to_image_filter(filter)),
    };
    let mut dst_img = Image::new(dst_w, dst_h, PixelType::U8x3);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter));
    if resizer.resize(&src_view, &mut dst_img, Some(&opts)).is_err() {
        return imageops::resize(src, dst_w, dst_h, to_image_filter(filter));
    }
    ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(dst_w, dst_h, dst_img.into_vec())
        .unwrap_or_else(|| imageops::resize(src, dst_w, dst_h, to_image_filter(filter)))
}

pub(crate) fn simd_resize_luma(
    src: &GrayImage,
    dst_w: u32,
    dst_h: u32,
    filter: FilterType,
) -> GrayImage {
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 || dst_w == 0 || dst_h == 0 {
        return src.clone();
    }
    if sw == dst_w && sh == dst_h {
        return src.clone();
    }

    let src_view = match ImageRef::new(sw, sh, src.as_raw(), PixelType::U8) {
        Ok(img) => img,
        Err(_) => return imageops::resize(src, dst_w, dst_h, to_image_filter(filter)),
    };
    let mut dst_img = Image::new(dst_w, dst_h, PixelType::U8);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(filter));
    if resizer.resize(&src_view, &mut dst_img, Some(&opts)).is_err() {
        return imageops::resize(src, dst_w, dst_h, to_image_filter(filter));
    }
    ImageBuffer::<Luma<u8>, Vec<u8>>::from_raw(dst_w, dst_h, dst_img.into_vec())
        .unwrap_or_else(|| imageops::resize(src, dst_w, dst_h, to_image_filter(filter)))
}

pub(crate) fn simd_resize_dynamic(
    src: &DynamicImage,
    dst_w: u32,
    dst_h: u32,
    filter: FilterType,
) -> DynamicImage {
    match src {
        DynamicImage::ImageLuma8(gray) => {
            DynamicImage::ImageLuma8(simd_resize_luma(gray, dst_w, dst_h, filter))
        }
        DynamicImage::ImageRgb8(rgb) => {
            DynamicImage::ImageRgb8(simd_resize_rgb(rgb, dst_w, dst_h, filter))
        }
        _ => DynamicImage::ImageRgb8(simd_resize_rgb(&src.to_rgb8(), dst_w, dst_h, filter)),
    }
}
